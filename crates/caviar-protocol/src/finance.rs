//! Personal finance DTOs. Money is always `i64` minor units (cents) and never negative,
//! except the signed `net_cents` of a summary.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! str_enum {
    ($(#[$doc:meta])* $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }

        impl std::str::FromStr for $name {
            type Err = String;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($text => Ok(Self::$variant),)+
                    other => Err(format!(concat!("unknown ", stringify!($name), " `{}`"), other)),
                }
            }
        }
    };
}

str_enum!(MatchMode { Exact => "exact", Contains => "contains" });
str_enum!(BudgetFrequency { Daily => "daily", Weekly => "weekly", Monthly => "monthly", Yearly => "yearly" });
str_enum!(
    /// `undefined` is the default until a payment is linked (`paid` / `partially_paid`) or
    /// the user marks it `unpaid` ("Not Paid") or `paid`. `overdue` is derived: an `unpaid` invoice
    /// whose due date has passed.
    InvoiceStatus {
        Undefined => "undefined",
        Unpaid => "unpaid",
        PartiallyPaid => "partially_paid",
        Paid => "paid",
        Overdue => "overdue",
        Cancelled => "cancelled",
    }
);
str_enum!(
    /// `transfer_out` and `transfer_in` move money between own accounts (e.g. paying a
    /// credit card bill): they count in no budget and no income or expense total.
    LedgerKind {
        Expense => "expense",
        Income => "income",
        TransferOut => "transfer_out",
        TransferIn => "transfer_in",
    }
);

impl LedgerKind {
    pub fn is_transfer(self) -> bool {
        matches!(self, Self::TransferOut | Self::TransferIn)
    }

    /// Money leaving an account, so it can settle invoices.
    pub fn can_pay_invoice(self) -> bool {
        matches!(self, Self::Expense | Self::TransferOut)
    }
}

fn default_currency() -> String {
    "EUR".into()
}

fn default_true() -> bool {
    true
}

// ----------------------------------------------------------------- users

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct FinanceUserDto {
    pub id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct FinanceUserInput {
    pub name: String,
}

// ----------------------------------------------------------------- categories

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CategoryDto {
    pub id: Uuid,
    pub name: String,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CategoryInput {
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
}

// ----------------------------------------------------------------- provider mappings

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ProviderMappingDto {
    pub id: Uuid,
    /// Normalized (trimmed, lowercase).
    pub provider_pattern: String,
    pub match_mode: MatchMode,
    pub category_id: Uuid,
    pub category_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ProviderMappingInput {
    pub provider_pattern: String,
    pub match_mode: MatchMode,
    pub category_id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ApplyProviderMappingsRequest {
    /// Update invoices whose `provider` matches a rule.
    #[serde(default = "default_true")]
    pub apply_to_invoices: bool,
    /// Update ledger rows whose `merchant` (or else `description`) matches a rule.
    #[serde(default = "default_true")]
    pub apply_to_ledger: bool,
    /// `false`: only rows without a category are updated. `true`: rows matching a rule are
    /// reassigned too. Rows matching no rule always keep their category.
    #[serde(default)]
    pub override_existing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ApplyProviderMappingsResponse {
    pub invoices_updated: u64,
    pub ledger_rows_updated: u64,
}

// ----------------------------------------------------------------- accounts & cards

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AccountDto {
    pub id: Uuid,
    pub name: String,
    pub user_id: Option<Uuid>,
    pub bank: String,
    pub currency: String,
    pub iban: Option<String>,
    pub bic: Option<String>,
    pub swift: Option<String>,
    pub account_number: Option<String>,
    pub last_sync: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AccountInput {
    pub name: String,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub bank: String,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default)]
    pub iban: Option<String>,
    #[serde(default)]
    pub bic: Option<String>,
    #[serde(default)]
    pub swift: Option<String>,
    #[serde(default)]
    pub account_number: Option<String>,
    #[serde(default)]
    pub last_sync: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreditCardDto {
    pub id: Uuid,
    pub name: String,
    pub user_id: Option<Uuid>,
    pub account_id: Option<Uuid>,
    pub provider: String,
    pub last4: Option<String>,
    /// Expiry as printed on the card, e.g. `08/29`.
    pub valid_until: Option<String>,
    pub physical: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreditCardInput {
    pub name: String,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub account_id: Option<Uuid>,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub last4: Option<String>,
    #[serde(default)]
    pub valid_until: Option<String>,
    #[serde(default = "default_true")]
    pub physical: bool,
}

// ----------------------------------------------------------------- budgets

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BudgetDto {
    pub id: Uuid,
    pub name: String,
    pub amount_cents: i64,
    pub currency: String,
    pub frequency: BudgetFrequency,
    /// `None` = shared budget counting everyone's spending.
    pub user_id: Option<Uuid>,
    /// Empty = every category.
    pub category_ids: Vec<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BudgetInput {
    pub name: String,
    pub amount_cents: i64,
    #[serde(default = "default_currency")]
    pub currency: String,
    pub frequency: BudgetFrequency,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub category_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BudgetStatusDto {
    pub budget: BudgetDto,
    pub period_start: NaiveDate,
    pub period_end: NaiveDate,
    pub spent_cents: i64,
    /// Never negative; `percent_used` above 100 shows overspending.
    pub remaining_cents: i64,
    pub percent_used: f64,
}

// ----------------------------------------------------------------- invoices

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct InvoiceDto {
    pub id: Uuid,
    pub provider: String,
    pub reference: Option<String>,
    pub description: Option<String>,
    pub amount_cents: i64,
    /// Sum allocated from linked ledger rows.
    pub paid_cents: i64,
    pub currency: String,
    pub invoice_date: NaiveDate,
    pub due_date: NaiveDate,
    pub paid_at: Option<DateTime<Utc>>,
    pub status: InvoiceStatus,
    pub category_id: Option<Uuid>,
    pub user_id: Option<Uuid>,
    pub file_ids: Vec<Uuid>,
    /// Ledger rows paying this invoice, oldest first.
    pub allocations: Vec<InvoiceAllocationDto>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// One ledger row's share of an invoice payment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct InvoiceAllocationDto {
    pub ledger_row_id: Uuid,
    pub allocated_cents: i64,
    pub date: NaiveDate,
    pub description: String,
}

/// Body of `POST` and `PUT` (full replacement). Linked ledger rows make an invoice `paid` /
/// `partially_paid`; without any, `undefined`, `unpaid`, `paid` and `cancelled` can be set by
/// hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct InvoiceInput {
    pub provider: String,
    #[serde(default)]
    pub reference: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    pub amount_cents: i64,
    #[serde(default = "default_currency")]
    pub currency: String,
    pub invoice_date: NaiveDate,
    pub due_date: NaiveDate,
    /// `None` → resolved from provider mappings.
    #[serde(default)]
    pub category_id: Option<Uuid>,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub file_ids: Vec<Uuid>,
    /// Manual status: `undefined`, `unpaid`, `paid` or `cancelled`. `None` defaults to
    /// `undefined` on create and keeps the current status on update. Rejected while payments
    /// are linked.
    #[serde(default)]
    pub status: Option<InvoiceStatus>,
}

/// Change applied atomically to several invoices. At least one field must be changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkUpdateInvoicesRequest {
    pub invoice_ids: Vec<Uuid>,
    /// Replaces the provider (must not be blank).
    #[serde(default)]
    pub provider: Option<String>,
    /// Whether to set `category_id` (`None` clears the category).
    #[serde(default)]
    pub update_category: bool,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    /// Whether to set `user_id` (`None` makes the invoices shared).
    #[serde(default)]
    pub update_user: bool,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    /// Manual status: `undefined`, `unpaid`, `paid` or `cancelled`. Rejected with `409` if any
    /// of the invoices has linked payments.
    #[serde(default)]
    pub status: Option<InvoiceStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkDeleteInvoicesRequest {
    pub invoice_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkInvoicesResponse {
    pub affected: u64,
}

#[derive(
    Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema, utoipa::IntoParams,
)]
#[into_params(parameter_in = Query)]
pub struct InvoiceQuery {
    pub status: Option<InvoiceStatus>,
    pub user_id: Option<Uuid>,
    /// Only invoices not assigned to a user (shared by the household).
    #[serde(default)]
    pub shared_only: bool,
    pub category_id: Option<Uuid>,
    /// Case-insensitive substring of the provider.
    pub provider: Option<String>,
    /// Case-insensitive exact match on `reference` (trimmed).
    pub reference: Option<String>,
    /// Inclusive bounds on `invoice_date`.
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    /// Inclusive bounds on `due_date`.
    pub due_from: Option<NaiveDate>,
    pub due_to: Option<NaiveDate>,
    /// Inclusive bounds on `amount_cents`.
    pub min_amount_cents: Option<i64>,
    pub max_amount_cents: Option<i64>,
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: u32,
}

/// Change applied atomically to several ledger rows. At least one field must be changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkUpdateLedgerRequest {
    pub ledger_row_ids: Vec<Uuid>,
    /// `income` and `transfer_in` are rejected with `409` if any of the rows pays invoices.
    #[serde(default)]
    pub kind: Option<LedgerKind>,
    /// Whether to set `category_id` (`None` clears the category).
    #[serde(default)]
    pub update_category: bool,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    /// Whether to set `user_id` (`None` makes the rows shared).
    #[serde(default)]
    pub update_user: bool,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    /// Rejected with `409` if the account already has one of the rows' fingerprints.
    #[serde(default)]
    pub account_id: Option<Uuid>,
    /// Whether to set `credit_card_id` (`None` clears the card).
    #[serde(default)]
    pub update_credit_card: bool,
    #[serde(default)]
    pub credit_card_id: Option<Uuid>,
    #[serde(default)]
    pub excluded_from_budget: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkDeleteLedgerRequest {
    pub ledger_row_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkLedgerResponse {
    pub affected: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct PayInvoiceRequest {
    pub account_id: Uuid,
    #[serde(default)]
    pub credit_card_id: Option<Uuid>,
    /// Defaults to the remaining amount. Anything above it is recorded but not allocated.
    #[serde(default)]
    pub amount_cents: Option<i64>,
    /// Defaults to today.
    #[serde(default)]
    pub date: Option<NaiveDate>,
    #[serde(default)]
    pub description: Option<String>,
    /// `expense` (default) or `transfer_out`.
    #[serde(default)]
    pub kind: Option<LedgerKind>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct PayInvoiceResponse {
    pub invoice: InvoiceDto,
    pub ledger_row: LedgerRowDto,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ReconcileLink {
    pub invoice_id: Uuid,
    pub ledger_row_id: Uuid,
    pub allocated_cents: i64,
}

/// Links invoices to ledger rows: 1:1, N:1 (one debit paying several invoices) or 1:N
/// (installments). Re-linking an existing pair replaces its allocation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ReconcileRequest {
    pub links: Vec<ReconcileLink>,
}

// ----------------------------------------------------------------- ledger

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct LedgerRowDto {
    pub id: Uuid,
    pub kind: LedgerKind,
    pub amount_cents: i64,
    /// Sum allocated to invoices.
    pub allocated_cents: i64,
    pub currency: String,
    pub date: NaiveDate,
    pub description: String,
    pub merchant: Option<String>,
    pub notes: Option<String>,
    pub account_id: Uuid,
    pub credit_card_id: Option<Uuid>,
    pub category_id: Option<Uuid>,
    pub user_id: Option<Uuid>,
    pub external_fingerprint: Option<String>,
    pub excluded_from_budget: bool,
    pub linked_invoice_ids: Vec<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct LedgerRowInput {
    pub kind: LedgerKind,
    pub amount_cents: i64,
    #[serde(default = "default_currency")]
    pub currency: String,
    pub date: NaiveDate,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub merchant: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    pub account_id: Uuid,
    #[serde(default)]
    pub credit_card_id: Option<Uuid>,
    /// `None` → resolved from provider mappings (merchant, then description).
    #[serde(default)]
    pub category_id: Option<Uuid>,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    /// Bank-import identity; unique per account.
    #[serde(default)]
    pub external_fingerprint: Option<String>,
    #[serde(default)]
    pub excluded_from_budget: bool,
}

#[derive(
    Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema, utoipa::IntoParams,
)]
#[into_params(parameter_in = Query)]
pub struct LedgerQuery {
    pub kind: Option<LedgerKind>,
    pub account_id: Option<Uuid>,
    pub credit_card_id: Option<Uuid>,
    pub category_id: Option<Uuid>,
    pub user_id: Option<Uuid>,
    /// Only rows not assigned to a user (shared by the household).
    #[serde(default)]
    pub shared_only: bool,
    /// Case-insensitive substring of the description or merchant.
    pub search: Option<String>,
    /// Inclusive bounds on `date`.
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: u32,
}

// ----------------------------------------------------------------- summary

#[derive(
    Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema, utoipa::IntoParams,
)]
#[into_params(parameter_in = Query)]
pub struct SummaryQuery {
    /// `YYYY-MM`; defaults to the current month in the configured timezone.
    pub month: Option<String>,
    /// Only this user's ledger rows, invoices and budgets.
    pub user_id: Option<Uuid>,
    /// Only shared (unassigned) ledger rows, invoices and budgets.
    #[serde(default)]
    pub shared_only: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct FinanceSummaryDto {
    /// `YYYY-MM`.
    pub month: String,
    pub income_cents: i64,
    pub expense_cents: i64,
    /// `income_cents - expense_cents` (may be negative).
    pub net_cents: i64,
    pub unpaid_invoices_count: i64,
    /// Outstanding amount (amount minus paid) of unpaid, partially paid and overdue invoices.
    pub unpaid_invoices_total_cents: i64,
    pub overdue_invoices_count: i64,
    /// `general.default_currency`, for displaying the totals.
    pub currency: String,
    /// Monthly and yearly budgets for `month`. Daily and weekly ones (for today) are only
    /// included when `month` is the current month.
    pub budgets: Vec<BudgetStatusDto>,
    /// Open invoices (`undefined`, `unpaid`, `partially_paid`) due in `today..=today+30d`,
    /// ordered soonest first (`due_date ASC, id ASC`). Excludes overdue, paid and cancelled.
    pub upcoming_invoices: Vec<InvoiceDto>,
    /// Sum of remaining (`max(amount_cents - paid_cents, 0)`) across `upcoming_invoices`.
    pub upcoming_invoices_total_cents: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enums_and_defaults() {
        assert_eq!(
            "partially_paid".parse::<InvoiceStatus>().unwrap(),
            InvoiceStatus::PartiallyPaid
        );
        assert_eq!(
            serde_json::to_value(BudgetFrequency::Weekly).unwrap(),
            "weekly"
        );
        let input: InvoiceInput = serde_json::from_value(serde_json::json!({
            "provider": "EDP", "amount_cents": 4599,
            "invoice_date": "2026-03-01", "due_date": "2026-03-20"
        }))
        .unwrap();
        assert_eq!(input.currency, "EUR");
        assert!(input.status.is_none() && input.file_ids.is_empty());
        assert_eq!(
            "undefined".parse::<InvoiceStatus>().unwrap(),
            InvoiceStatus::Undefined
        );
        let card: CreditCardInput =
            serde_json::from_value(serde_json::json!({ "name": "Visa" })).unwrap();
        assert!(card.physical);
    }
}
