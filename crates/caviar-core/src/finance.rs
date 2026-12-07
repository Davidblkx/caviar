//! Personal finance domain service: validation, provider → category auto-mapping, invoice
//! consolidation, budget periods and transactional `finance.*` events.
//!
//! Every mutation runs in one SQLite transaction together with the events it emits, so a
//! subscribed workflow starts if and only if the change is committed.

use std::collections::BTreeSet;
use std::sync::Arc;

use caviar_protocol::finance::*;
use caviar_protocol::jobs::JobStatus;
use caviar_protocol::sse::SseEvent;
use caviar_storage::finance as db;
use caviar_storage::{SqlitePool, StorageError, time};
use chrono::{Datelike, Days, Months, NaiveDate};
use rr_value::RRValue;
use serde::Serialize;
use sqlx::{Sqlite, Transaction};
use uuid::Uuid;

use crate::config::ConfigStore;
use crate::event_bus::{EngineError, EventDispatcher, EventOrigin};
use crate::node::EmittedEvent;
use crate::sse::SseHub;

pub const DOMAIN: &str = "finance";

#[derive(Debug, thiserror::Error)]
pub enum FinanceError {
    #[error("{0} not found")]
    NotFound(&'static str),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Conflict(String),
    #[error(transparent)]
    Storage(StorageError),
    #[error(transparent)]
    Engine(#[from] EngineError),
}

impl From<StorageError> for FinanceError {
    fn from(e: StorageError) -> Self {
        if let StorageError::Sqlx(sqlx::Error::Database(db_err)) = &e {
            if db_err.is_unique_violation() {
                return Self::Conflict("a record with the same unique value already exists".into());
            }
            // `ON DELETE RESTRICT` reports SQLITE_CONSTRAINT_TRIGGER (1811), which sqlx does
            // not classify as a foreign-key violation.
            if db_err.is_foreign_key_violation()
                || db_err.message().contains("FOREIGN KEY constraint failed")
            {
                return Self::Invalid("a referenced record does not exist".into());
            }
        }
        Self::Storage(e)
    }
}

impl From<sqlx::Error> for FinanceError {
    fn from(e: sqlx::Error) -> Self {
        StorageError::from(e).into()
    }
}

type Res<T> = Result<T, FinanceError>;

/// How a mutation reports itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutationCtx {
    /// Dispatch `finance.*` events to subscribed workflows.
    pub emit_events: bool,
    /// The job performing the change, so its event chain (depth, lineage) continues.
    pub origin: Option<EventOrigin>,
}

impl MutationCtx {
    /// A change made through the REST API: always emits, starting a new chain.
    pub fn api() -> Self {
        Self {
            emit_events: true,
            origin: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CreateLedgerOutcome {
    Created(LedgerRowDto),
    /// A row with the same `(account_id, external_fingerprint)` already exists.
    Duplicate(LedgerRowDto),
}

/// Inclusive date bounds of the budget period containing `today`.
pub fn budget_period(frequency: BudgetFrequency, today: NaiveDate) -> (NaiveDate, NaiveDate) {
    let first_of_month = today.with_day(1).unwrap_or(today);
    match frequency {
        BudgetFrequency::Daily => (today, today),
        BudgetFrequency::Weekly => {
            let start = today - Days::new(u64::from(today.weekday().num_days_from_monday()));
            (start, start + Days::new(6))
        }
        BudgetFrequency::Monthly => month_bounds(first_of_month),
        BudgetFrequency::Yearly => {
            let start = NaiveDate::from_ymd_opt(today.year(), 1, 1).unwrap_or(today);
            let end = NaiveDate::from_ymd_opt(today.year(), 12, 31).unwrap_or(today);
            (start, end)
        }
    }
}

fn month_bounds(first: NaiveDate) -> (NaiveDate, NaiveDate) {
    let end = first
        .checked_add_months(Months::new(1))
        .and_then(|next| next.pred_opt())
        .unwrap_or(first);
    (first, end)
}

/// Text normalization used for provider patterns and lookups.
pub fn normalize_provider(text: &str) -> String {
    text.trim().to_lowercase()
}

fn event<T: Serialize>(name: &str, dto: &T) -> EmittedEvent {
    let data = serde_json::to_value(dto)
        .and_then(serde_json::from_value::<RRValue>)
        .unwrap_or_else(|_| RRValue::empty_map());
    EmittedEvent::new(name, data)
}

fn invoice_change_event(old: InvoiceStatus, new: InvoiceStatus) -> &'static str {
    if new == InvoiceStatus::Paid && old != InvoiceStatus::Paid {
        "finance.invoice.paid"
    } else {
        "finance.invoice.updated"
    }
}

fn required_text(field: &str, value: &str) -> Res<String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(FinanceError::Invalid(format!("{field} must not be empty")));
    }
    Ok(value.to_owned())
}

fn currency(value: &str) -> Res<String> {
    let value = value.trim().to_uppercase();
    if value.len() != 3 || !value.chars().all(|c| c.is_ascii_uppercase()) {
        return Err(FinanceError::Invalid(format!(
            "currency must be a 3-letter ISO 4217 code, got `{value}`"
        )));
    }
    Ok(value)
}

fn amount(field: &str, cents: i64) -> Res<i64> {
    if cents < 0 {
        return Err(FinanceError::Invalid(format!(
            "{field} must not be negative"
        )));
    }
    Ok(cents)
}

fn blank_to_none(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

pub struct FinanceService {
    pool: SqlitePool,
    config: Arc<ConfigStore>,
    dispatcher: EventDispatcher,
    sse: SseHub,
}

impl FinanceService {
    pub fn new(
        pool: SqlitePool,
        config: Arc<ConfigStore>,
        dispatcher: EventDispatcher,
        sse: SseHub,
    ) -> Self {
        Self {
            pool,
            config,
            dispatcher,
            sse,
        }
    }

    async fn begin(&self) -> Res<Transaction<'static, Sqlite>> {
        Ok(self.pool.begin().await?)
    }

    /// Dispatches `events` (if enabled) in the transaction, commits, then announces the
    /// change and any jobs it started.
    async fn finish(
        &self,
        mut tx: Transaction<'static, Sqlite>,
        ctx: &MutationCtx,
        events: &[EmittedEvent],
    ) -> Res<()> {
        let spawned = if ctx.emit_events && !events.is_empty() {
            self.dispatcher
                .dispatch_in_tx(&mut tx, events, ctx.origin.as_ref())
                .await?
        } else {
            Vec::new()
        };
        tx.commit().await?;
        self.sse.send(SseEvent::DomainChanged {
            domain: DOMAIN.into(),
        });
        for job in &spawned {
            self.sse.send(SseEvent::JobUpdated {
                job_id: job.job_id,
                workflow_id: job.workflow_id,
                status: JobStatus::Ready,
            });
        }
        if !spawned.is_empty() {
            self.dispatcher.notify_worker();
        }
        Ok(())
    }

    async fn today(&self) -> NaiveDate {
        self.config.today().await
    }

    // ================================================================== users

    pub async fn list_users(&self) -> Res<Vec<FinanceUserDto>> {
        Ok(db::list_users(&mut *self.pool.acquire().await?).await?)
    }

    pub async fn create_user(&self, input: FinanceUserInput) -> Res<FinanceUserDto> {
        let input = FinanceUserInput {
            name: required_text("name", &input.name)?,
        };
        let mut tx = self.begin().await?;
        let id = db::insert_user(&mut tx, &input, time::now()).await?;
        let dto = db::get_user(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("user"))?;
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(dto)
    }

    pub async fn update_user(&self, id: Uuid, input: FinanceUserInput) -> Res<FinanceUserDto> {
        let input = FinanceUserInput {
            name: required_text("name", &input.name)?,
        };
        let mut tx = self.begin().await?;
        if !db::update_user(&mut tx, id, &input, time::now()).await? {
            return Err(FinanceError::NotFound("user"));
        }
        let dto = db::get_user(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("user"))?;
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(dto)
    }

    /// Owned accounts, cards, budgets, invoices and ledger rows become shared.
    pub async fn delete_user(&self, id: Uuid) -> Res<()> {
        let mut tx = self.begin().await?;
        if !db::delete_user(&mut tx, id).await? {
            return Err(FinanceError::NotFound("user"));
        }
        self.finish(tx, &MutationCtx::api(), &[]).await
    }

    // ================================================================== categories

    pub async fn list_categories(&self) -> Res<Vec<CategoryDto>> {
        Ok(db::list_categories(&mut *self.pool.acquire().await?).await?)
    }

    fn clean_category(input: CategoryInput) -> Res<CategoryInput> {
        Ok(CategoryInput {
            name: required_text("name", &input.name)?,
            color: blank_to_none(input.color),
            icon: blank_to_none(input.icon),
        })
    }

    pub async fn create_category(&self, input: CategoryInput) -> Res<CategoryDto> {
        let input = Self::clean_category(input)?;
        let mut tx = self.begin().await?;
        let id = db::insert_category(&mut tx, &input, time::now()).await?;
        let dto = db::get_category(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("category"))?;
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(dto)
    }

    pub async fn update_category(&self, id: Uuid, input: CategoryInput) -> Res<CategoryDto> {
        let input = Self::clean_category(input)?;
        let mut tx = self.begin().await?;
        if !db::update_category(&mut tx, id, &input).await? {
            return Err(FinanceError::NotFound("category"));
        }
        let dto = db::get_category(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("category"))?;
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(dto)
    }

    /// Its provider mappings are removed; invoices and ledger rows become uncategorized.
    pub async fn delete_category(&self, id: Uuid) -> Res<()> {
        let mut tx = self.begin().await?;
        if !db::delete_category(&mut tx, id).await? {
            return Err(FinanceError::NotFound("category"));
        }
        self.finish(tx, &MutationCtx::api(), &[]).await
    }

    // ================================================================== provider mappings

    pub async fn list_mappings(&self) -> Res<Vec<ProviderMappingDto>> {
        Ok(db::list_mappings(&mut *self.pool.acquire().await?).await?)
    }

    fn clean_mapping(input: ProviderMappingInput) -> Res<ProviderMappingInput> {
        let provider_pattern = normalize_provider(&input.provider_pattern);
        if provider_pattern.is_empty() {
            return Err(FinanceError::Invalid(
                "provider_pattern must not be empty".into(),
            ));
        }
        Ok(ProviderMappingInput {
            provider_pattern,
            ..input
        })
    }

    pub async fn create_mapping(&self, input: ProviderMappingInput) -> Res<ProviderMappingDto> {
        let input = Self::clean_mapping(input)?;
        let mut tx = self.begin().await?;
        let id = db::insert_mapping(&mut tx, &input, time::now()).await?;
        let dto = db::get_mapping(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("provider mapping"))?;
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(dto)
    }

    pub async fn update_mapping(
        &self,
        id: Uuid,
        input: ProviderMappingInput,
    ) -> Res<ProviderMappingDto> {
        let input = Self::clean_mapping(input)?;
        let mut tx = self.begin().await?;
        if !db::update_mapping(&mut tx, id, &input, time::now()).await? {
            return Err(FinanceError::NotFound("provider mapping"));
        }
        let dto = db::get_mapping(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("provider mapping"))?;
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(dto)
    }

    pub async fn delete_mapping(&self, id: Uuid) -> Res<()> {
        let mut tx = self.begin().await?;
        if !db::delete_mapping(&mut tx, id).await? {
            return Err(FinanceError::NotFound("provider mapping"));
        }
        self.finish(tx, &MutationCtx::api(), &[]).await
    }

    /// Category mapped to `text`: an exact pattern wins, then the longest `contains` one.
    pub async fn lookup_provider_category(&self, text: &str) -> Res<Option<Uuid>> {
        Ok(
            db::lookup_category(&mut *self.pool.acquire().await?, &normalize_provider(text))
                .await?,
        )
    }

    // ================================================================== accounts

    pub async fn list_accounts(&self) -> Res<Vec<AccountDto>> {
        Ok(db::list_accounts(&mut *self.pool.acquire().await?).await?)
    }

    fn clean_account(input: AccountInput) -> Res<AccountInput> {
        Ok(AccountInput {
            name: required_text("name", &input.name)?,
            bank: input.bank.trim().to_owned(),
            currency: currency(&input.currency)?,
            iban: blank_to_none(input.iban).map(|v| v.replace(' ', "").to_uppercase()),
            bic: blank_to_none(input.bic),
            swift: blank_to_none(input.swift),
            account_number: blank_to_none(input.account_number),
            ..input
        })
    }

    pub async fn create_account(&self, input: AccountInput) -> Res<AccountDto> {
        let input = Self::clean_account(input)?;
        let mut tx = self.begin().await?;
        let id = db::insert_account(&mut tx, &input, time::now()).await?;
        let dto = db::get_account(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("account"))?;
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(dto)
    }

    pub async fn update_account(&self, id: Uuid, input: AccountInput) -> Res<AccountDto> {
        let input = Self::clean_account(input)?;
        let mut tx = self.begin().await?;
        if !db::update_account(&mut tx, id, &input, time::now()).await? {
            return Err(FinanceError::NotFound("account"));
        }
        let dto = db::get_account(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("account"))?;
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(dto)
    }

    /// Refused while ledger rows still belong to the account.
    pub async fn delete_account(&self, id: Uuid) -> Res<()> {
        let mut tx = self.begin().await?;
        match db::delete_account(&mut tx, id)
            .await
            .map_err(FinanceError::from)
        {
            Ok(true) => {}
            Ok(false) => return Err(FinanceError::NotFound("account")),
            Err(FinanceError::Invalid(_)) => {
                return Err(FinanceError::Conflict(
                    "the account still has ledger rows; delete or move them first".into(),
                ));
            }
            Err(e) => return Err(e),
        }
        self.finish(tx, &MutationCtx::api(), &[]).await
    }

    // ================================================================== credit cards

    pub async fn list_cards(&self) -> Res<Vec<CreditCardDto>> {
        Ok(db::list_cards(&mut *self.pool.acquire().await?).await?)
    }

    fn clean_card(input: CreditCardInput) -> Res<CreditCardInput> {
        let last4 = blank_to_none(input.last4);
        if let Some(digits) = &last4
            && (digits.len() != 4 || !digits.chars().all(|c| c.is_ascii_digit()))
        {
            return Err(FinanceError::Invalid(
                "last4 must be exactly 4 digits".into(),
            ));
        }
        Ok(CreditCardInput {
            name: required_text("name", &input.name)?,
            provider: input.provider.trim().to_owned(),
            last4,
            valid_until: blank_to_none(input.valid_until),
            ..input
        })
    }

    pub async fn create_card(&self, input: CreditCardInput) -> Res<CreditCardDto> {
        let input = Self::clean_card(input)?;
        let mut tx = self.begin().await?;
        let id = db::insert_card(&mut tx, &input, time::now()).await?;
        let dto = db::get_card(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("credit card"))?;
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(dto)
    }

    pub async fn update_card(&self, id: Uuid, input: CreditCardInput) -> Res<CreditCardDto> {
        let input = Self::clean_card(input)?;
        let mut tx = self.begin().await?;
        if !db::update_card(&mut tx, id, &input, time::now()).await? {
            return Err(FinanceError::NotFound("credit card"));
        }
        let dto = db::get_card(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("credit card"))?;
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(dto)
    }

    pub async fn delete_card(&self, id: Uuid) -> Res<()> {
        let mut tx = self.begin().await?;
        if !db::delete_card(&mut tx, id).await? {
            return Err(FinanceError::NotFound("credit card"));
        }
        self.finish(tx, &MutationCtx::api(), &[]).await
    }

    // ================================================================== budgets

    pub async fn list_budgets(&self) -> Res<Vec<BudgetDto>> {
        Ok(db::list_budgets(&mut *self.pool.acquire().await?).await?)
    }

    fn clean_budget(input: BudgetInput) -> Res<BudgetInput> {
        let mut category_ids = input.category_ids.clone();
        category_ids.sort();
        category_ids.dedup();
        Ok(BudgetInput {
            name: required_text("name", &input.name)?,
            amount_cents: amount("amount_cents", input.amount_cents)?,
            currency: currency(&input.currency)?,
            category_ids,
            ..input
        })
    }

    pub async fn create_budget(&self, input: BudgetInput, ctx: &MutationCtx) -> Res<BudgetDto> {
        let input = Self::clean_budget(input)?;
        let mut tx = self.begin().await?;
        let id = db::insert_budget(&mut tx, &input, time::now()).await?;
        let dto = db::get_budget(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("budget"))?;
        self.finish(tx, ctx, &[event("finance.budget.created", &dto)])
            .await?;
        Ok(dto)
    }

    pub async fn update_budget(
        &self,
        id: Uuid,
        input: BudgetInput,
        ctx: &MutationCtx,
    ) -> Res<BudgetDto> {
        let input = Self::clean_budget(input)?;
        let mut tx = self.begin().await?;
        if !db::update_budget(&mut tx, id, &input, time::now()).await? {
            return Err(FinanceError::NotFound("budget"));
        }
        let dto = db::get_budget(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("budget"))?;
        self.finish(tx, ctx, &[event("finance.budget.updated", &dto)])
            .await?;
        Ok(dto)
    }

    pub async fn delete_budget(&self, id: Uuid) -> Res<()> {
        let mut tx = self.begin().await?;
        if !db::delete_budget(&mut tx, id).await? {
            return Err(FinanceError::NotFound("budget"));
        }
        self.finish(tx, &MutationCtx::api(), &[]).await
    }

    /// Current-period status of every budget.
    pub async fn budget_statuses(&self) -> Res<Vec<BudgetStatusDto>> {
        let today = self.today().await;
        let mut conn = self.pool.acquire().await?;
        let mut out = Vec::new();
        for budget in db::list_budgets(&mut conn).await? {
            out.push(Self::status_of(&mut conn, budget, today).await?);
        }
        Ok(out)
    }

    async fn status_of(
        conn: &mut sqlx::SqliteConnection,
        budget: BudgetDto,
        today: NaiveDate,
    ) -> Res<BudgetStatusDto> {
        let (period_start, period_end) = budget_period(budget.frequency, today);
        let spent_cents = db::budget_spent(conn, &budget, period_start, period_end).await?;
        let percent_used = if budget.amount_cents > 0 {
            spent_cents as f64 * 100.0 / budget.amount_cents as f64
        } else if spent_cents > 0 {
            100.0
        } else {
            0.0
        };
        Ok(BudgetStatusDto {
            remaining_cents: (budget.amount_cents - spent_cents).max(0),
            budget,
            period_start,
            period_end,
            spent_cents,
            percent_used,
        })
    }

    // ================================================================== invoices

    pub async fn list_invoices(&self, q: &InvoiceQuery) -> Res<Vec<InvoiceDto>> {
        let today = self.today().await;
        Ok(db::list_invoices(&mut *self.pool.acquire().await?, q, today).await?)
    }

    pub async fn get_invoice(&self, id: Uuid) -> Res<InvoiceDto> {
        let today = self.today().await;
        db::get_invoice(&mut *self.pool.acquire().await?, id, today)
            .await?
            .ok_or(FinanceError::NotFound("invoice"))
    }

    fn clean_invoice(input: InvoiceInput) -> Res<InvoiceInput> {
        if input.due_date < input.invoice_date {
            return Err(FinanceError::Invalid(
                "due_date must not be before invoice_date".into(),
            ));
        }
        let mut file_ids = input.file_ids.clone();
        file_ids.sort();
        file_ids.dedup();
        Ok(InvoiceInput {
            provider: required_text("provider", &input.provider)?,
            reference: blank_to_none(input.reference),
            description: blank_to_none(input.description),
            amount_cents: amount("amount_cents", input.amount_cents)?,
            currency: currency(&input.currency)?,
            file_ids,
            ..input
        })
    }

    async fn load_invoice(
        tx: &mut sqlx::SqliteConnection,
        id: Uuid,
        today: NaiveDate,
    ) -> Res<InvoiceDto> {
        db::get_invoice(tx, id, today)
            .await?
            .ok_or(FinanceError::NotFound("invoice"))
    }

    /// Creates an invoice; without a category, one is looked up from its provider.
    pub async fn create_invoice(&self, input: InvoiceInput, ctx: &MutationCtx) -> Res<InvoiceDto> {
        let mut input = Self::clean_invoice(input)?;
        let today = self.today().await;
        let mut tx = self.begin().await?;
        if input.category_id.is_none() {
            input.category_id =
                db::lookup_category(&mut tx, &normalize_provider(&input.provider)).await?;
        }
        let id = db::insert_invoice(&mut tx, &input, time::now()).await?;
        let dto = Self::load_invoice(&mut tx, id, today).await?;
        self.finish(tx, ctx, &[event("finance.invoice.created", &dto)])
            .await?;
        Ok(dto)
    }

    /// Replaces an invoice's fields (the category is kept as given, even if empty).
    pub async fn update_invoice(
        &self,
        id: Uuid,
        input: InvoiceInput,
        ctx: &MutationCtx,
    ) -> Res<InvoiceDto> {
        let input = Self::clean_invoice(input)?;
        let today = self.today().await;
        let now = time::now();
        let mut tx = self.begin().await?;
        if !db::update_invoice(&mut tx, id, &input, now).await? {
            return Err(FinanceError::NotFound("invoice"));
        }
        let (old, new) = db::recompute_invoice_status(&mut tx, id, now)
            .await?
            .ok_or(FinanceError::NotFound("invoice"))?;
        let dto = Self::load_invoice(&mut tx, id, today).await?;
        self.finish(tx, ctx, &[event(invoice_change_event(old, new), &dto)])
            .await?;
        Ok(dto)
    }

    pub async fn delete_invoice(&self, id: Uuid, ctx: &MutationCtx) -> Res<()> {
        let today = self.today().await;
        let mut tx = self.begin().await?;
        let dto = Self::load_invoice(&mut tx, id, today).await?;
        db::delete_invoice(&mut tx, id).await?;
        self.finish(tx, ctx, &[event("finance.invoice.deleted", &dto)])
            .await
    }

    /// Records a payment as a new expense ledger row linked to the invoice.
    pub async fn pay_invoice(
        &self,
        id: Uuid,
        req: PayInvoiceRequest,
        ctx: &MutationCtx,
    ) -> Res<PayInvoiceResponse> {
        let today = self.today().await;
        let now = time::now();
        let mut tx = self.begin().await?;
        let invoice = Self::load_invoice(&mut tx, id, today).await?;
        if invoice.status == InvoiceStatus::Cancelled {
            return Err(FinanceError::Invalid(
                "a cancelled invoice cannot be paid".into(),
            ));
        }
        let remaining = invoice.amount_cents - invoice.paid_cents;
        if remaining <= 0 {
            return Err(FinanceError::Invalid(
                "the invoice is already fully paid".into(),
            ));
        }
        let paid = req.amount_cents.unwrap_or(remaining);
        if paid <= 0 {
            return Err(FinanceError::Invalid(
                "amount_cents must be positive".into(),
            ));
        }
        let description =
            blank_to_none(req.description).unwrap_or_else(|| match &invoice.reference {
                Some(reference) => format!("{} {reference}", invoice.provider),
                None => invoice.provider.clone(),
            });
        let row_input = LedgerRowInput {
            kind: LedgerKind::Expense,
            amount_cents: paid,
            currency: invoice.currency.clone(),
            date: req.date.unwrap_or(today),
            description,
            merchant: Some(invoice.provider.clone()),
            notes: None,
            account_id: req.account_id,
            credit_card_id: req.credit_card_id,
            category_id: invoice.category_id,
            user_id: invoice.user_id,
            external_fingerprint: None,
            excluded_from_budget: false,
        };
        let row_id = db::insert_ledger_row(&mut tx, &row_input, now).await?;
        db::upsert_link(&mut tx, id, row_id, paid.min(remaining), now).await?;
        let (old, new) = db::recompute_invoice_status(&mut tx, id, now)
            .await?
            .ok_or(FinanceError::NotFound("invoice"))?;
        let ledger_row = db::get_ledger_row(&mut tx, row_id)
            .await?
            .ok_or(FinanceError::NotFound("ledger row"))?;
        let invoice = Self::load_invoice(&mut tx, id, today).await?;
        let events = [
            event("finance.ledger.created", &ledger_row),
            event(invoice_change_event(old, new), &invoice),
        ];
        self.finish(tx, ctx, &events).await?;
        Ok(PayInvoiceResponse {
            invoice,
            ledger_row,
        })
    }

    /// Links invoices and expense ledger rows (1:1, N:1 or 1:N). Fails without changing
    /// anything if a ledger row would allocate more than its amount.
    pub async fn reconcile(
        &self,
        req: ReconcileRequest,
        ctx: &MutationCtx,
    ) -> Res<Vec<InvoiceDto>> {
        if req.links.is_empty() {
            return Err(FinanceError::Invalid("links must not be empty".into()));
        }
        let today = self.today().await;
        let now = time::now();
        let mut tx = self.begin().await?;
        let mut invoices = BTreeSet::new();
        let mut rows = BTreeSet::new();
        for link in &req.links {
            if link.allocated_cents <= 0 {
                return Err(FinanceError::Invalid(
                    "allocated_cents must be positive".into(),
                ));
            }
            let invoice = Self::load_invoice(&mut tx, link.invoice_id, today).await?;
            if invoice.status == InvoiceStatus::Cancelled {
                return Err(FinanceError::Invalid(format!(
                    "invoice {} is cancelled",
                    invoice.id
                )));
            }
            let row = db::get_ledger_row(&mut tx, link.ledger_row_id)
                .await?
                .ok_or(FinanceError::NotFound("ledger row"))?;
            if row.kind != LedgerKind::Expense {
                return Err(FinanceError::Invalid(
                    "only expense ledger rows can pay invoices".into(),
                ));
            }
            db::upsert_link(
                &mut tx,
                link.invoice_id,
                link.ledger_row_id,
                link.allocated_cents,
                now,
            )
            .await?;
            invoices.insert(link.invoice_id);
            rows.insert(link.ledger_row_id);
        }
        for row_id in rows {
            let row = db::get_ledger_row(&mut tx, row_id)
                .await?
                .ok_or(FinanceError::NotFound("ledger row"))?;
            if row.allocated_cents > row.amount_cents {
                return Err(FinanceError::Invalid(format!(
                    "ledger row {row_id} would allocate {} cents but its amount is {} cents",
                    row.allocated_cents, row.amount_cents
                )));
            }
        }
        let mut updated = Vec::new();
        let mut events = Vec::new();
        for invoice_id in invoices {
            let (old, new) = db::recompute_invoice_status(&mut tx, invoice_id, now)
                .await?
                .ok_or(FinanceError::NotFound("invoice"))?;
            let dto = Self::load_invoice(&mut tx, invoice_id, today).await?;
            events.push(event(invoice_change_event(old, new), &dto));
            updated.push(dto);
        }
        self.finish(tx, ctx, &events).await?;
        Ok(updated)
    }

    /// Removes one invoice ↔ ledger link and re-derives the invoice status.
    pub async fn unlink_reconciliation(
        &self,
        invoice_id: Uuid,
        ledger_row_id: Uuid,
        ctx: &MutationCtx,
    ) -> Res<InvoiceDto> {
        let today = self.today().await;
        let now = time::now();
        let mut tx = self.begin().await?;
        if !db::delete_link(&mut tx, invoice_id, ledger_row_id).await? {
            return Err(FinanceError::NotFound("reconciliation"));
        }
        db::recompute_invoice_status(&mut tx, invoice_id, now).await?;
        let dto = Self::load_invoice(&mut tx, invoice_id, today).await?;
        self.finish(tx, ctx, &[event("finance.invoice.updated", &dto)])
            .await?;
        Ok(dto)
    }

    // ================================================================== ledger

    pub async fn list_ledger(&self, q: &LedgerQuery) -> Res<Vec<LedgerRowDto>> {
        Ok(db::list_ledger(&mut *self.pool.acquire().await?, q).await?)
    }

    pub async fn get_ledger_row(&self, id: Uuid) -> Res<LedgerRowDto> {
        db::get_ledger_row(&mut *self.pool.acquire().await?, id)
            .await?
            .ok_or(FinanceError::NotFound("ledger row"))
    }

    fn clean_ledger(input: LedgerRowInput) -> Res<LedgerRowInput> {
        Ok(LedgerRowInput {
            amount_cents: amount("amount_cents", input.amount_cents)?,
            currency: currency(&input.currency)?,
            description: input.description.trim().to_owned(),
            merchant: blank_to_none(input.merchant),
            notes: blank_to_none(input.notes),
            external_fingerprint: blank_to_none(input.external_fingerprint),
            ..input
        })
    }

    /// Records a ledger row; without a category, one is looked up from the merchant, then
    /// the description. A known `(account, fingerprint)` returns the existing row instead.
    pub async fn create_ledger_row(
        &self,
        input: LedgerRowInput,
        ctx: &MutationCtx,
    ) -> Res<CreateLedgerOutcome> {
        let mut input = Self::clean_ledger(input)?;
        let mut tx = self.begin().await?;
        if let Some(fingerprint) = &input.external_fingerprint
            && let Some(existing) =
                db::find_ledger_by_fingerprint(&mut tx, input.account_id, fingerprint).await?
        {
            return Ok(CreateLedgerOutcome::Duplicate(existing));
        }
        if input.category_id.is_none() {
            if let Some(merchant) = &input.merchant {
                input.category_id =
                    db::lookup_category(&mut tx, &normalize_provider(merchant)).await?;
            }
            if input.category_id.is_none() {
                input.category_id =
                    db::lookup_category(&mut tx, &normalize_provider(&input.description)).await?;
            }
        }
        let id = db::insert_ledger_row(&mut tx, &input, time::now()).await?;
        let dto = db::get_ledger_row(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("ledger row"))?;
        self.finish(tx, ctx, &[event("finance.ledger.created", &dto)])
            .await?;
        Ok(CreateLedgerOutcome::Created(dto))
    }

    pub async fn update_ledger_row(
        &self,
        id: Uuid,
        input: LedgerRowInput,
        ctx: &MutationCtx,
    ) -> Res<LedgerRowDto> {
        let input = Self::clean_ledger(input)?;
        let mut tx = self.begin().await?;
        let current = db::get_ledger_row(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("ledger row"))?;
        if input.amount_cents < current.allocated_cents {
            return Err(FinanceError::Invalid(format!(
                "{} cents are allocated to invoices; unlink them before lowering the amount",
                current.allocated_cents
            )));
        }
        if current.allocated_cents > 0 && input.kind != LedgerKind::Expense {
            return Err(FinanceError::Invalid(
                "a row paying invoices must stay an expense".into(),
            ));
        }
        db::update_ledger_row(&mut tx, id, &input, time::now()).await?;
        let dto = db::get_ledger_row(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("ledger row"))?;
        self.finish(tx, ctx, &[event("finance.ledger.updated", &dto)])
            .await?;
        Ok(dto)
    }

    /// Deletes a ledger row; invoices it paid are re-derived (e.g. back to unpaid).
    pub async fn delete_ledger_row(&self, id: Uuid, ctx: &MutationCtx) -> Res<()> {
        let today = self.today().await;
        let now = time::now();
        let mut tx = self.begin().await?;
        let row = db::get_ledger_row(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("ledger row"))?;
        db::delete_ledger_row(&mut tx, id).await?;
        let mut events = vec![event("finance.ledger.deleted", &row)];
        for invoice_id in &row.linked_invoice_ids {
            db::recompute_invoice_status(&mut tx, *invoice_id, now).await?;
            let dto = Self::load_invoice(&mut tx, *invoice_id, today).await?;
            events.push(event("finance.invoice.updated", &dto));
        }
        self.finish(tx, ctx, &events).await
    }

    // ================================================================== summary

    /// Totals for `month` (`YYYY-MM`, default: this month) plus open invoices and current
    /// budget periods.
    pub async fn summary(&self, month: Option<&str>) -> Res<FinanceSummaryDto> {
        let today = self.today().await;
        let first = match month {
            Some(m) => NaiveDate::parse_from_str(&format!("{m}-01"), "%Y-%m-%d")
                .map_err(|_| FinanceError::Invalid(format!("month must be YYYY-MM, got `{m}`")))?,
            None => today.with_day(1).unwrap_or(today),
        };
        let (start, end) = month_bounds(first);
        let mut conn = self.pool.acquire().await?;
        let (income_cents, expense_cents) = db::ledger_totals(&mut conn, start, end).await?;
        let (unpaid_invoices_count, unpaid_invoices_total_cents, overdue_invoices_count) =
            db::open_invoice_stats(&mut conn, today).await?;
        let mut budgets = Vec::new();
        for budget in db::list_budgets(&mut conn).await? {
            budgets.push(Self::status_of(&mut conn, budget, today).await?);
        }
        Ok(FinanceSummaryDto {
            month: first.format("%Y-%m").to_string(),
            income_cents,
            expense_cents,
            net_cents: income_cents - expense_cents,
            unpaid_invoices_count,
            unpaid_invoices_total_cents,
            overdue_invoices_count,
            budgets,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn budget_periods() {
        // 2026-12-07 is a Monday; 2026-12-10 a Thursday.
        assert_eq!(
            budget_period(BudgetFrequency::Daily, d("2026-12-10")),
            (d("2026-12-10"), d("2026-12-10"))
        );
        assert_eq!(
            budget_period(BudgetFrequency::Weekly, d("2026-12-10")),
            (d("2026-12-07"), d("2026-12-13"))
        );
        assert_eq!(
            budget_period(BudgetFrequency::Weekly, d("2026-12-07")),
            (d("2026-12-07"), d("2026-12-13"))
        );
        assert_eq!(
            budget_period(BudgetFrequency::Monthly, d("2028-02-15")),
            (d("2028-02-01"), d("2028-02-29"))
        );
        assert_eq!(
            budget_period(BudgetFrequency::Monthly, d("2026-12-31")),
            (d("2026-12-01"), d("2026-12-31"))
        );
        assert_eq!(
            budget_period(BudgetFrequency::Yearly, d("2026-06-01")),
            (d("2026-01-01"), d("2026-12-31"))
        );
    }

    #[test]
    fn validation_helpers() {
        assert_eq!(currency(" eur ").unwrap(), "EUR");
        assert!(currency("EURO").is_err() && currency("E1R").is_err());
        assert!(amount("a", -1).is_err() && amount("a", 0).is_ok());
        assert_eq!(normalize_provider("  EDP Comercial "), "edp comercial");
        assert_eq!(
            invoice_change_event(InvoiceStatus::PartiallyPaid, InvoiceStatus::Paid),
            "finance.invoice.paid"
        );
        assert_eq!(
            invoice_change_event(InvoiceStatus::Paid, InvoiceStatus::Paid),
            "finance.invoice.updated"
        );
    }
}
