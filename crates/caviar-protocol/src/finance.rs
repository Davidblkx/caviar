//! WASM-compatible DTOs and enums for Caviar's personal expense ledger,
//! bank CSV imports, invoice reconciliation, classification rules, and EUR budgets.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;

/// Spending bucket used to separate essential expenses from non-essential spending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Essentiality {
    Essential,
    NonEssential,
    Excluded,
}

impl Essentiality {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Essential => "essential",
            Self::NonEssential => "non_essential",
            Self::Excluded => "excluded",
        }
    }
}

impl fmt::Display for Essentiality {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Essentiality {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "essential" => Ok(Self::Essential),
            "non_essential" | "non-essential" => Ok(Self::NonEssential),
            "excluded" => Ok(Self::Excluded),
            other => Err(format!("unknown essentiality: '{other}'")),
        }
    }
}

/// Direction / accounting kind of a canonical ledger entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Expense,
    Income,
    Transfer,
}

impl EntryKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Expense => "expense",
            Self::Income => "income",
            Self::Transfer => "transfer",
        }
    }
}

impl fmt::Display for EntryKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EntryKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "expense" => Ok(Self::Expense),
            "income" => Ok(Self::Income),
            "transfer" => Ok(Self::Transfer),
            other => Err(format!("unknown entry kind: '{other}'")),
        }
    }
}

/// Reconciliation lifecycle of a canonical ledger entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerEntryStatus {
    /// Created provisionally from an invoice/receipt before the bank statement arrived.
    Provisional,
    /// Posted from a bank statement without an attached invoice/receipt.
    Posted,
    /// Backed by both a bank statement row and one or more linked invoices/documents.
    Reconciled,
}

impl LedgerEntryStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Provisional => "provisional",
            Self::Posted => "posted",
            Self::Reconciled => "reconciled",
        }
    }
}

impl fmt::Display for LedgerEntryStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LedgerEntryStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "provisional" => Ok(Self::Provisional),
            "posted" => Ok(Self::Posted),
            "reconciled" => Ok(Self::Reconciled),
            other => Err(format!("unknown ledger entry status: '{other}'")),
        }
    }
}

/// How a ledger entry's category/essentiality was determined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassificationSource {
    Unclassified,
    Rule,
    Memory,
    Ai,
    Manual,
}

impl ClassificationSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unclassified => "unclassified",
            Self::Rule => "rule",
            Self::Memory => "memory",
            Self::Ai => "ai",
            Self::Manual => "manual",
        }
    }
}

impl fmt::Display for ClassificationSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ClassificationSource {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "unclassified" => Ok(Self::Unclassified),
            "rule" => Ok(Self::Rule),
            "memory" => Ok(Self::Memory),
            "ai" => Ok(Self::Ai),
            "manual" => Ok(Self::Manual),
            other => Err(format!("unknown classification source: '{other}'")),
        }
    }
}

/// Reconciliation state of an invoice/receipt document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentMatchStatus {
    Unmatched,
    Provisional,
    AutoMatched,
    ManualMatched,
}

impl DocumentMatchStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unmatched => "unmatched",
            Self::Provisional => "provisional",
            Self::AutoMatched => "auto_matched",
            Self::ManualMatched => "manual_matched",
        }
    }
}

impl fmt::Display for DocumentMatchStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for DocumentMatchStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "unmatched" => Ok(Self::Unmatched),
            "provisional" => Ok(Self::Provisional),
            "auto_matched" => Ok(Self::AutoMatched),
            "manual_matched" => Ok(Self::ManualMatched),
            other => Err(format!("unknown document match status: '{other}'")),
        }
    }
}

/// Saved bank CSV column & number-format mapping stored per account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CsvProfile {
    #[serde(default = "default_comma")]
    pub delimiter: String,
    #[serde(default = "default_true_flag")]
    pub has_header: bool,
    #[serde(default)]
    pub skip_rows: usize,
    pub date_column: usize,
    #[serde(default = "default_iso_date_fmt")]
    pub date_format: String,
    pub description_column: usize,
    #[serde(default)]
    pub amount_column: Option<usize>,
    #[serde(default)]
    pub debit_column: Option<usize>,
    #[serde(default)]
    pub credit_column: Option<usize>,
    #[serde(default = "default_dot")]
    pub decimal_separator: String,
    #[serde(default)]
    pub thousands_separator: Option<String>,
}

fn default_comma() -> String {
    ",".to_string()
}

fn default_dot() -> String {
    ".".to_string()
}

fn default_iso_date_fmt() -> String {
    "%Y-%m-%d".to_string()
}

const fn default_true_flag() -> bool {
    true
}

/// Bank or card account tracked in Caviar Finance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinanceAccount {
    pub id: String,
    pub name: String,
    pub account_type: String,
    pub institution: String,
    pub currency: String,
    #[serde(default)]
    pub csv_profile: Option<CsvProfile>,
    pub created_at_ms: i64,
}

/// Payload for `POST /api/v1/finance/accounts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateAccountRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default = "default_checking")]
    pub account_type: String,
    #[serde(default)]
    pub institution: String,
    #[serde(default = "default_eur")]
    pub currency: String,
    #[serde(default)]
    pub csv_profile: Option<CsvProfile>,
}

fn default_checking() -> String {
    "checking".to_string()
}

fn default_eur() -> String {
    "EUR".to_string()
}

/// Expense/income category with a default essentiality bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinanceCategory {
    pub id: String,
    pub name: String,
    pub default_essentiality: Essentiality,
    pub sort_order: i32,
}

/// Payload for creating or updating a category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpsertCategoryRequest {
    pub id: String,
    pub name: String,
    pub default_essentiality: Essentiality,
    #[serde(default)]
    pub sort_order: i32,
}

/// Deterministic classification rule evaluated before AI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinanceRule {
    pub id: String,
    pub priority: i32,
    pub match_field: String,
    pub match_type: String,
    pub pattern: String,
    #[serde(default)]
    pub merchant_override: Option<String>,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default)]
    pub essentiality: Option<Essentiality>,
    #[serde(default)]
    pub kind_override: Option<EntryKind>,
    pub enabled: bool,
    pub created_at_ms: i64,
}

/// Payload for `POST /api/v1/finance/rules`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateRuleRequest {
    #[serde(default = "default_priority")]
    pub priority: i32,
    #[serde(default = "default_match_field")]
    pub match_field: String,
    #[serde(default = "default_match_type")]
    pub match_type: String,
    pub pattern: String,
    #[serde(default)]
    pub merchant_override: Option<String>,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default)]
    pub essentiality: Option<Essentiality>,
    #[serde(default)]
    pub kind_override: Option<EntryKind>,
}

const fn default_priority() -> i32 {
    100
}

fn default_match_field() -> String {
    "raw_description".to_string()
}

fn default_match_type() -> String {
    "contains".to_string()
}

/// Canonical ledger entry (1 row per real-world financial transaction).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinanceLedgerEntry {
    pub id: String,
    pub entry_date: String,
    /// Signed EUR cents (negative = expense, positive = income/refund).
    pub amount_cents: i64,
    pub currency: String,
    pub kind: EntryKind,
    #[serde(default)]
    pub account_id: Option<String>,
    pub merchant_name: String,
    pub description: String,
    #[serde(default)]
    pub category_id: Option<String>,
    pub essentiality: Essentiality,
    pub status: LedgerEntryStatus,
    pub classification_source: ClassificationSource,
    #[serde(default)]
    pub classification_confidence: Option<f64>,
    #[serde(default)]
    pub classification_reason: Option<String>,
    pub needs_review: bool,
    pub notes: String,
    #[serde(default)]
    pub document_count: usize,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Payload for creating a manual ledger entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateLedgerEntryRequest {
    pub entry_date: String,
    pub amount_cents: i64,
    #[serde(default = "default_eur")]
    pub currency: String,
    #[serde(default = "default_expense")]
    pub kind: EntryKind,
    #[serde(default)]
    pub account_id: Option<String>,
    pub merchant_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default = "default_non_essential")]
    pub essentiality: Essentiality,
    #[serde(default)]
    pub notes: String,
}

const fn default_expense() -> EntryKind {
    EntryKind::Expense
}

const fn default_non_essential() -> Essentiality {
    Essentiality::NonEssential
}

/// Payload for `PATCH /api/v1/finance/entries/{id}`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateLedgerEntryRequest {
    #[serde(default)]
    pub merchant_name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub kind: Option<EntryKind>,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default)]
    pub essentiality: Option<Essentiality>,
    #[serde(default)]
    pub needs_review: Option<bool>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub classification_source: Option<ClassificationSource>,
    #[serde(default)]
    pub classification_confidence: Option<f64>,
    #[serde(default)]
    pub classification_reason: Option<String>,
}

/// Invoice or receipt record stored in `finance_documents`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinanceDocument {
    pub id: String,
    #[serde(default)]
    pub job_id: Option<String>,
    pub source: String,
    #[serde(default)]
    pub external_id: Option<String>,
    pub vendor: String,
    pub invoice_date: String,
    pub amount_cents: i64,
    pub currency: String,
    pub extracted_json: JsonValue,
    #[serde(default)]
    pub artifact_path: Option<String>,
    #[serde(default)]
    pub ledger_entry_id: Option<String>,
    pub match_status: DocumentMatchStatus,
    #[serde(default)]
    pub match_confidence: Option<f64>,
    pub created_at_ms: i64,
}

/// Input parameters for recording an extracted invoice/receipt document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordDocumentRequest {
    #[serde(default)]
    pub job_id: Option<String>,
    #[serde(default = "default_email_source")]
    pub source: String,
    #[serde(default)]
    pub external_id: Option<String>,
    pub vendor: String,
    pub invoice_date: String,
    pub amount_cents: i64,
    #[serde(default = "default_eur")]
    pub currency: String,
    #[serde(default)]
    pub extracted_json: JsonValue,
    #[serde(default)]
    pub artifact_path: Option<String>,
    #[serde(default = "default_true_flag")]
    pub create_provisional: bool,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default)]
    pub essentiality: Option<Essentiality>,
}

fn default_email_source() -> String {
    "email".to_string()
}

/// Result returned when recording a document (with optional reconciliation outcome).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordDocumentResult {
    pub document: FinanceDocument,
    pub deduplicated: bool,
    pub reconciled: bool,
    #[serde(default)]
    pub ledger_entry_id: Option<String>,
}

/// Summary of one bank CSV import batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinanceBankImportSummary {
    pub id: String,
    pub account_id: String,
    pub filename: String,
    pub row_count: usize,
    pub imported_count: usize,
    pub duplicate_count: usize,
    pub created_at_ms: i64,
}

/// Response returned by `POST /api/v1/finance/imports/csv`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CsvImportResponse {
    pub import_summary: FinanceBankImportSummary,
    pub reconciled_count: usize,
    pub unclassified_entry_ids: Vec<String>,
    pub classified_count: usize,
    pub alerts: Vec<BudgetAlertEvent>,
}

/// Response returned when auto-detecting a bank CSV column layout via AI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CsvProfileDetectResponse {
    pub profile: CsvProfile,
    pub sample_rows_parsed: usize,
}

/// Monthly EUR budget cap (either by essentiality bucket or category).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinanceBudget {
    pub id: String,
    pub name: String,
    /// `"essentiality"` (e.g. `"non_essential"`) or `"category"` (category ID).
    pub scope_type: String,
    pub scope_value: String,
    pub monthly_limit_cents: i64,
    pub warn_threshold_pct: i32,
    pub alert_threshold_pct: i32,
    pub enabled: bool,
}

/// Payload for creating or updating a monthly budget.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpsertBudgetRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub scope_type: String,
    pub scope_value: String,
    pub monthly_limit_cents: i64,
    #[serde(default = "default_warn_pct")]
    pub warn_threshold_pct: i32,
    #[serde(default = "default_alert_pct")]
    pub alert_threshold_pct: i32,
    #[serde(default = "default_true_flag")]
    pub enabled: bool,
}

const fn default_warn_pct() -> i32 {
    80
}

const fn default_alert_pct() -> i32 {
    100
}

/// Current-month progress against one [`FinanceBudget`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BudgetProgress {
    pub budget: FinanceBudget,
    pub spent_cents: i64,
    pub percent_used: f64,
    pub remaining_cents: i64,
}

/// Newly crossed budget threshold alert emitted once per `(budget_id, year_month, threshold_pct)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BudgetAlertEvent {
    pub budget_id: String,
    pub budget_name: String,
    pub year_month: String,
    pub threshold_pct: i32,
    pub spent_cents: i64,
    pub limit_cents: i64,
    pub percent_used: f64,
}

/// Spend total for one category in a monthly summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategorySpendSummary {
    pub category_id: Option<String>,
    pub category_name: String,
    pub essentiality: Essentiality,
    pub spent_cents: i64,
    pub entry_count: usize,
}

/// Monthly finance dashboard overview returned by `GET /api/v1/finance/summary`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinanceMonthlySummary {
    pub year_month: String,
    pub total_income_cents: i64,
    pub total_expense_cents: i64,
    pub essential_cents: i64,
    pub non_essential_cents: i64,
    pub needs_review_count: usize,
    pub unmatched_documents_count: usize,
    pub budgets: Vec<BudgetProgress>,
    pub by_category: Vec<CategorySpendSummary>,
}
