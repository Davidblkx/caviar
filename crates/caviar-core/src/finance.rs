//! Personal finance domain service: validation, provider → category auto-mapping, invoice
//! consolidation, budget periods and transactional `finance.*` events.
//!
//! Every mutation runs in one SQLite transaction together with the events it emits, so a
//! subscribed workflow starts if and only if the change is committed.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use caviar_protocol::finance::*;
use caviar_storage::finance as db;
use caviar_storage::{SqlitePool, time};
use chrono::{Datelike, Days, Months, NaiveDate};
use sqlx::{Sqlite, Transaction};
use uuid::Uuid;

use crate::config::ConfigStore;
use crate::domain::{commit_with_events, entity_event};
use crate::event_bus::EventDispatcher;
use crate::node::EmittedEvent;
use crate::sse::SseHub;

pub const DOMAIN: &str = "finance";

pub use crate::domain::{DomainError as FinanceError, MutationCtx};

type Res<T> = Result<T, FinanceError>;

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

/// How far ahead the summary lists upcoming invoices.
const UPCOMING_DAYS: u64 = 30;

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

/// Every provider rule in memory, resolving like [`db::lookup_mapping`]: an exact pattern
/// wins, then the longest `contains` one (ties: alphabetical).
struct ProviderMatcher {
    exact: HashMap<String, Uuid>,
    contains: Vec<(String, Uuid)>,
}

impl ProviderMatcher {
    fn new(mappings: Vec<ProviderMappingDto>) -> Self {
        let mut exact = HashMap::new();
        let mut contains = Vec::new();
        for m in mappings {
            match m.match_mode {
                MatchMode::Exact => {
                    exact.insert(m.provider_pattern, m.category_id);
                }
                MatchMode::Contains if m.provider_pattern.is_empty() => {}
                MatchMode::Contains => contains.push((m.provider_pattern, m.category_id)),
            }
        }
        // SQLite's `length` counts characters, not bytes.
        contains.sort_by_cached_key(|(p, _)| (std::cmp::Reverse(p.chars().count()), p.clone()));
        Self { exact, contains }
    }

    /// Category for `text`, which need not be normalized.
    fn resolve(&self, text: &str) -> Option<Uuid> {
        let text = normalize_provider(text);
        if text.is_empty() {
            return None;
        }
        self.exact.get(&text).copied().or_else(|| {
            self.contains
                .iter()
                .find(|(pattern, _)| text.contains(pattern.as_str()))
                .map(|(_, category)| *category)
        })
    }

    /// The category to write to `candidate`, if a rule matches and would change it.
    fn new_category(&self, candidate: &db::CategoryCandidate) -> Option<Uuid> {
        candidate
            .texts
            .iter()
            .find_map(|text| self.resolve(text))
            .filter(|category| candidate.category_id != Some(*category))
    }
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
        Ok(caviar_storage::begin_write(&self.pool).await?)
    }

    /// Dispatches `events` (if enabled) in the transaction, commits, then announces the
    /// change and any jobs it started.
    async fn finish(
        &self,
        tx: Transaction<'static, Sqlite>,
        ctx: &MutationCtx,
        events: &[EmittedEvent],
    ) -> Res<()> {
        commit_with_events(tx, &self.dispatcher, &self.sse, DOMAIN, ctx, events).await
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

    /// Re-applies every rule to stored invoices and/or ledger rows. Items matching no rule
    /// keep their category. Emits no per-item events, only one `domain.changed`.
    pub async fn apply_provider_mappings(
        &self,
        req: ApplyProviderMappingsRequest,
    ) -> Res<ApplyProviderMappingsResponse> {
        if !req.apply_to_invoices && !req.apply_to_ledger {
            return Err(FinanceError::Invalid(
                "select at least one target (invoices or ledger rows)".into(),
            ));
        }
        let only_empty = !req.override_existing;
        let now = time::now();
        let mut updated = ApplyProviderMappingsResponse {
            invoices_updated: 0,
            ledger_rows_updated: 0,
        };
        let mut tx = self.begin().await?;
        let mappings = db::list_mappings(&mut tx).await?;
        if mappings.is_empty() {
            return Ok(updated);
        }
        let matcher = ProviderMatcher::new(mappings);
        if req.apply_to_invoices {
            for item in db::list_invoice_category_candidates(&mut tx, only_empty).await? {
                if let Some(category) = matcher.new_category(&item) {
                    db::update_invoice_category(&mut tx, item.id, category, now).await?;
                    updated.invoices_updated += 1;
                }
            }
        }
        if req.apply_to_ledger {
            for item in db::list_ledger_category_candidates(&mut tx, only_empty).await? {
                if let Some(category) = matcher.new_category(&item) {
                    db::update_ledger_category(&mut tx, item.id, category, now).await?;
                    updated.ledger_rows_updated += 1;
                }
            }
        }
        if updated.invoices_updated == 0 && updated.ledger_rows_updated == 0 {
            return Ok(updated);
        }
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(updated)
    }

    /// Category mapped to `text`: an exact pattern wins, then the longest `contains` one.
    pub async fn match_provider(&self, text: &str) -> Res<Option<ProviderMappingDto>> {
        Ok(db::lookup_mapping(&mut *self.pool.acquire().await?, &normalize_provider(text)).await?)
    }

    /// Category mapped to `text` (see [`Self::match_provider`]).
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
        self.finish(tx, ctx, &[entity_event("finance.budget.created", &dto)])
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
        self.finish(tx, ctx, &[entity_event("finance.budget.updated", &dto)])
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

    /// Rejects statuses that only follow from payments and dates.
    fn check_manual_status(status: Option<InvoiceStatus>) -> Res<()> {
        if let Some(status @ (InvoiceStatus::PartiallyPaid | InvoiceStatus::Overdue)) = status {
            return Err(FinanceError::Invalid(format!(
                "status `{}` is derived automatically: set undefined, unpaid, paid or cancelled",
                status.as_str()
            )));
        }
        Ok(())
    }

    fn clean_invoice(input: InvoiceInput) -> Res<InvoiceInput> {
        Self::check_manual_status(input.status)?;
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
        self.finish(tx, ctx, &[entity_event("finance.invoice.created", &dto)])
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
        let current = Self::load_invoice(&mut tx, id, today).await?;
        // Payments decide the status: unlink them before setting one by hand.
        if input.status.is_some() && current.paid_cents > 0 {
            return Err(FinanceError::Conflict(
                "cannot manually change status of an invoice with linked payments".into(),
            ));
        }
        if !db::update_invoice(&mut tx, id, &input, now).await? {
            return Err(FinanceError::NotFound("invoice"));
        }
        // The stored status may already be the new one: compare with the one before the edit.
        let (_, new) = db::recompute_invoice_status(&mut tx, id, now, true)
            .await?
            .ok_or(FinanceError::NotFound("invoice"))?;
        let dto = Self::load_invoice(&mut tx, id, today).await?;
        let event = invoice_change_event(current.status, new);
        self.finish(tx, ctx, &[entity_event(event, &dto)]).await?;
        Ok(dto)
    }

    pub async fn delete_invoice(&self, id: Uuid, ctx: &MutationCtx) -> Res<()> {
        let today = self.today().await;
        let mut tx = self.begin().await?;
        let dto = Self::load_invoice(&mut tx, id, today).await?;
        db::delete_invoice(&mut tx, id).await?;
        self.finish(tx, ctx, &[entity_event("finance.invoice.deleted", &dto)])
            .await
    }

    fn bulk_ids(field: &str, ids: Vec<Uuid>) -> Res<BTreeSet<Uuid>> {
        if ids.is_empty() {
            return Err(FinanceError::Invalid(format!("{field} must not be empty")));
        }
        Ok(ids.into_iter().collect())
    }

    /// Applies one change to several invoices, or to none if any is missing or (when
    /// setting the status) has linked payments. Emits no per-invoice events.
    pub async fn bulk_update_invoices(
        &self,
        req: BulkUpdateInvoicesRequest,
    ) -> Res<BulkInvoicesResponse> {
        let ids = Self::bulk_ids("invoice_ids", req.invoice_ids)?;
        Self::check_manual_status(req.status)?;
        let patch = db::InvoiceBulkPatch {
            provider: req
                .provider
                .map(|p| required_text("provider", &p))
                .transpose()?,
            category_id: req.update_category.then_some(req.category_id),
            user_id: req.update_user.then_some(req.user_id),
            status: req.status,
        };
        if patch == db::InvoiceBulkPatch::default() {
            return Err(FinanceError::Invalid(
                "select at least one field to update".into(),
            ));
        }
        let today = self.today().await;
        let now = time::now();
        let mut tx = self.begin().await?;
        for &id in &ids {
            let current = Self::load_invoice(&mut tx, id, today).await?;
            if patch.status.is_some() && current.paid_cents > 0 {
                return Err(FinanceError::Conflict(
                    "cannot manually change status of invoices with linked payments".into(),
                ));
            }
            db::patch_invoice(&mut tx, id, &patch, now).await?;
            if patch.status.is_some() {
                db::recompute_invoice_status(&mut tx, id, now, true).await?;
            }
        }
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(BulkInvoicesResponse {
            affected: ids.len() as u64,
        })
    }

    /// Deletes several invoices, or none if any is missing. Emits no per-invoice events.
    pub async fn bulk_delete_invoices(
        &self,
        req: BulkDeleteInvoicesRequest,
    ) -> Res<BulkInvoicesResponse> {
        let ids = Self::bulk_ids("invoice_ids", req.invoice_ids)?;
        let mut tx = self.begin().await?;
        for &id in &ids {
            if !db::delete_invoice(&mut tx, id).await? {
                return Err(FinanceError::NotFound("invoice"));
            }
        }
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(BulkInvoicesResponse {
            affected: ids.len() as u64,
        })
    }

    /// Records a payment as a new expense (or `transfer_out`) row linked to the invoice.
    pub async fn pay_invoice(
        &self,
        id: Uuid,
        req: PayInvoiceRequest,
        ctx: &MutationCtx,
    ) -> Res<PayInvoiceResponse> {
        let kind = req.kind.unwrap_or(LedgerKind::Expense);
        if !kind.can_pay_invoice() {
            return Err(FinanceError::Invalid(
                "invoice payments must be `expense` or `transfer_out`".into(),
            ));
        }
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
            kind,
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
        let (old, new) = db::recompute_invoice_status(&mut tx, id, now, false)
            .await?
            .ok_or(FinanceError::NotFound("invoice"))?;
        let ledger_row = db::get_ledger_row(&mut tx, row_id)
            .await?
            .ok_or(FinanceError::NotFound("ledger row"))?;
        let invoice = Self::load_invoice(&mut tx, id, today).await?;
        let events = [
            entity_event("finance.ledger.created", &ledger_row),
            entity_event(invoice_change_event(old, new), &invoice),
        ];
        self.finish(tx, ctx, &events).await?;
        Ok(PayInvoiceResponse {
            invoice,
            ledger_row,
        })
    }

    /// Links invoices and the ledger rows that paid them (1:1, N:1 or 1:N). Fails without
    /// changing anything if a ledger row would allocate more than its amount. A row without
    /// a category takes the one its matched invoices agree on.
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
        // Categories of the invoices matched to each row in this call.
        let mut rows: BTreeMap<Uuid, BTreeSet<Uuid>> = BTreeMap::new();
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
            if !row.kind.can_pay_invoice() {
                return Err(FinanceError::Invalid(
                    "only expense or transfer_out ledger rows can pay invoices".into(),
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
            rows.entry(link.ledger_row_id)
                .or_default()
                .extend(invoice.category_id);
        }
        let mut events = Vec::new();
        for (row_id, categories) in rows {
            let row = db::get_ledger_row(&mut tx, row_id)
                .await?
                .ok_or(FinanceError::NotFound("ledger row"))?;
            if row.allocated_cents > row.amount_cents {
                return Err(FinanceError::Invalid(format!(
                    "ledger row {row_id} would allocate {} cents but its amount is {} cents",
                    row.allocated_cents, row.amount_cents
                )));
            }
            if row.category_id.is_none()
                && categories.len() == 1
                && let Some(category_id) = categories.first()
            {
                db::update_ledger_category(&mut tx, row_id, *category_id, now).await?;
                let row = db::get_ledger_row(&mut tx, row_id)
                    .await?
                    .ok_or(FinanceError::NotFound("ledger row"))?;
                events.push(entity_event("finance.ledger.updated", &row));
            }
        }
        let mut updated = Vec::new();
        for invoice_id in invoices {
            let (old, new) = db::recompute_invoice_status(&mut tx, invoice_id, now, false)
                .await?
                .ok_or(FinanceError::NotFound("invoice"))?;
            let dto = Self::load_invoice(&mut tx, invoice_id, today).await?;
            events.push(entity_event(invoice_change_event(old, new), &dto));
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
        db::recompute_invoice_status(&mut tx, invoice_id, now, false).await?;
        let dto = Self::load_invoice(&mut tx, invoice_id, today).await?;
        self.finish(tx, ctx, &[entity_event("finance.invoice.updated", &dto)])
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
        self.finish(tx, ctx, &[entity_event("finance.ledger.created", &dto)])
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
        if current.allocated_cents > 0 && !input.kind.can_pay_invoice() {
            return Err(FinanceError::Invalid(
                "a row paying invoices must stay an expense or transfer_out".into(),
            ));
        }
        db::update_ledger_row(&mut tx, id, &input, time::now()).await?;
        let dto = db::get_ledger_row(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("ledger row"))?;
        self.finish(tx, ctx, &[entity_event("finance.ledger.updated", &dto)])
            .await?;
        Ok(dto)
    }

    /// Deletes a ledger row; invoices it paid are re-derived (e.g. back to undefined).
    pub async fn delete_ledger_row(&self, id: Uuid, ctx: &MutationCtx) -> Res<()> {
        let today = self.today().await;
        let now = time::now();
        let mut tx = self.begin().await?;
        let row = db::get_ledger_row(&mut tx, id)
            .await?
            .ok_or(FinanceError::NotFound("ledger row"))?;
        db::delete_ledger_row(&mut tx, id).await?;
        let mut events = vec![entity_event("finance.ledger.deleted", &row)];
        for invoice_id in &row.linked_invoice_ids {
            db::recompute_invoice_status(&mut tx, *invoice_id, now, false).await?;
            let dto = Self::load_invoice(&mut tx, *invoice_id, today).await?;
            events.push(entity_event("finance.invoice.updated", &dto));
        }
        self.finish(tx, ctx, &events).await
    }

    /// Applies one change to several ledger rows, or to none if any is missing or cannot
    /// take it. Emits no per-row events.
    pub async fn bulk_update_ledger(
        &self,
        req: BulkUpdateLedgerRequest,
    ) -> Res<BulkLedgerResponse> {
        let ids = Self::bulk_ids("ledger_row_ids", req.ledger_row_ids)?;
        let patch = db::LedgerBulkPatch {
            kind: req.kind,
            category_id: req.update_category.then_some(req.category_id),
            user_id: req.update_user.then_some(req.user_id),
            account_id: req.account_id,
            credit_card_id: req.update_credit_card.then_some(req.credit_card_id),
            excluded_from_budget: req.excluded_from_budget,
        };
        if patch == db::LedgerBulkPatch::default() {
            return Err(FinanceError::Invalid(
                "select at least one field to update".into(),
            ));
        }
        let now = time::now();
        let mut tx = self.begin().await?;
        if let Some(account_id) = patch.account_id {
            db::get_account(&mut tx, account_id)
                .await?
                .ok_or(FinanceError::NotFound("account"))?;
        }
        for &id in &ids {
            let current = db::get_ledger_row(&mut tx, id)
                .await?
                .ok_or(FinanceError::NotFound("ledger row"))?;
            if current.allocated_cents > 0 && patch.kind.is_some_and(|k| !k.can_pay_invoice()) {
                return Err(FinanceError::Conflict(
                    "cannot change rows with linked invoices to income or transfer_in".into(),
                ));
            }
            db::patch_ledger_row(&mut tx, id, &patch, now).await?;
        }
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(BulkLedgerResponse {
            affected: ids.len() as u64,
        })
    }

    /// Deletes several ledger rows, or none if any is missing; invoices they paid are
    /// re-derived. Emits no per-row events.
    pub async fn bulk_delete_ledger(
        &self,
        req: BulkDeleteLedgerRequest,
    ) -> Res<BulkLedgerResponse> {
        let ids = Self::bulk_ids("ledger_row_ids", req.ledger_row_ids)?;
        let now = time::now();
        let mut tx = self.begin().await?;
        let mut invoices = BTreeSet::new();
        for &id in &ids {
            let row = db::get_ledger_row(&mut tx, id)
                .await?
                .ok_or(FinanceError::NotFound("ledger row"))?;
            invoices.extend(row.linked_invoice_ids);
            db::delete_ledger_row(&mut tx, id).await?;
        }
        for invoice_id in invoices {
            db::recompute_invoice_status(&mut tx, invoice_id, now, false).await?;
        }
        self.finish(tx, &MutationCtx::api(), &[]).await?;
        Ok(BulkLedgerResponse {
            affected: ids.len() as u64,
        })
    }

    // ================================================================== summary

    /// Totals for `month` (`YYYY-MM`, default: this month) plus open and upcoming invoices
    /// (relative to today), optionally for one user or shared items only. Monthly and yearly
    /// budgets follow `month`; daily and weekly ones are only included for the current month,
    /// for today's day and week.
    pub async fn summary(&self, month: Option<&str>, owner: db::Owner) -> Res<FinanceSummaryDto> {
        let today = self.today().await;
        let first = match month {
            Some(m) => NaiveDate::parse_from_str(&format!("{m}-01"), "%Y-%m-%d")
                .map_err(|_| FinanceError::Invalid(format!("month must be YYYY-MM, got `{m}`")))?,
            None => today.with_day(1).unwrap_or(today),
        };
        let (start, end) = month_bounds(first);
        let mut conn = self.pool.acquire().await?;
        let (income_cents, expense_cents) = db::ledger_totals(&mut conn, start, end, owner).await?;
        let (unpaid_invoices_count, unpaid_invoices_total_cents, overdue_invoices_count) =
            db::open_invoice_stats(&mut conn, today, owner).await?;
        let is_current_month = (start..=end).contains(&today);
        let budget_day = if is_current_month { today } else { first };
        let mut budgets = Vec::new();
        for budget in db::list_budgets(&mut conn).await? {
            // Another month has no single day or week to show.
            let has_period = is_current_month
                || matches!(
                    budget.frequency,
                    BudgetFrequency::Monthly | BudgetFrequency::Yearly
                );
            if !has_period || !owner.includes(budget.user_id) {
                continue;
            }
            budgets.push(Self::status_of(&mut conn, budget, budget_day).await?);
        }
        let upcoming_end = today
            .checked_add_days(Days::new(UPCOMING_DAYS))
            .unwrap_or(today);
        let upcoming_invoices =
            db::list_upcoming_invoices(&mut conn, today, upcoming_end, owner).await?;
        let upcoming_invoices_total_cents = upcoming_invoices
            .iter()
            .map(|i| (i.amount_cents - i.paid_cents).max(0))
            .sum();
        Ok(FinanceSummaryDto {
            month: first.format("%Y-%m").to_string(),
            income_cents,
            expense_cents,
            net_cents: income_cents - expense_cents,
            unpaid_invoices_count,
            unpaid_invoices_total_cents,
            overdue_invoices_count,
            currency: self.config.default_currency().await,
            budgets,
            upcoming_invoices,
            upcoming_invoices_total_cents,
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
    fn provider_matcher_precedence() {
        let rule = |pattern: &str, match_mode, n: u128| ProviderMappingDto {
            id: Uuid::nil(),
            provider_pattern: pattern.into(),
            match_mode,
            category_id: Uuid::from_u128(n),
            category_name: None,
            created_at: time::now(),
            updated_at: time::now(),
        };
        let matcher = ProviderMatcher::new(vec![
            rule("", MatchMode::Contains, 9),
            rule("edp", MatchMode::Contains, 1),
            rule("edp mobility", MatchMode::Contains, 2),
            rule("edp mobility sa", MatchMode::Exact, 3),
            rule("água", MatchMode::Contains, 4),
            rule("luz e", MatchMode::Contains, 5),
            rule("aaa", MatchMode::Contains, 6),
            rule("bbb", MatchMode::Contains, 7),
        ]);
        let cat = |text: &str| matcher.resolve(text).map(|u| u.as_u128());
        assert_eq!(cat("  EDP Comercial "), Some(1));
        assert_eq!(cat("EDP Mobility"), Some(2));
        assert_eq!(cat("EDP Mobility SA"), Some(3));
        assert_eq!(cat("EDP Mobility SA Lda"), Some(2));
        // Length counts characters: "luz e" (5) beats "água" (4 characters, 5 bytes).
        assert_eq!(cat("água luz e gás"), Some(5));
        assert_eq!(cat("bbb aaa"), Some(6));
        assert_eq!((cat("   "), cat("Vodafone")), (None, None));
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
