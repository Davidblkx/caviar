//! Pure finance domain helpers (EUR cents parsing, bank CSV parsing & deduplication
//! fingerprinting, deterministic rule matching, reconciliation scoring) and the
//! [`FinanceStore`] persistence trait implemented by `caviar-storage`.

use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use caviar_protocol::{
    BudgetAlertEvent, CreateAccountRequest, CreateLedgerEntryRequest, CreateRuleRequest,
    CsvImportResponse, CsvProfile, DocumentMatchStatus, Essentiality, FinanceAccount,
    FinanceBudget, FinanceCategory, FinanceDocument, FinanceLedgerEntry, FinanceMonthlySummary,
    FinanceRule, LedgerEntryStatus, RecordDocumentRequest, RecordDocumentResult,
    UpdateLedgerEntryRequest, UpsertBudgetRequest, UpsertCategoryRequest,
};
use sha2::{Digest, Sha256};

use crate::store::StoreError;

/// One normalized row parsed from a bank CSV statement, ready for deduplicated import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedBankCsvRow {
    pub tx_date: String,
    pub amount_cents: i64,
    pub raw_description: String,
    pub fingerprint: String,
}

/// Optional query filters for listing ledger entries.
#[derive(Debug, Clone, Default)]
pub struct LedgerQueryFilter {
    pub year_month: Option<String>,
    pub account_id: Option<String>,
    pub category_id: Option<String>,
    pub essentiality: Option<Essentiality>,
    pub status: Option<LedgerEntryStatus>,
    pub needs_review: Option<bool>,
    pub limit: u32,
}

/// Persisted merchant classification memory learned from confirmed manual entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MerchantMemoryMatch {
    pub merchant_name: String,
    pub category_id: Option<String>,
    pub essentiality: Essentiality,
}

/// Persistence port for all Caviar Finance tables (`finance_*`).
#[async_trait]
pub trait FinanceStore: Send + Sync {
    // Accounts
    async fn list_accounts(&self) -> Result<Vec<FinanceAccount>, StoreError>;
    async fn get_account(&self, account_id: &str) -> Result<Option<FinanceAccount>, StoreError>;
    async fn create_account(
        &self,
        req: &CreateAccountRequest,
    ) -> Result<FinanceAccount, StoreError>;
    async fn update_account_csv_profile(
        &self,
        account_id: &str,
        profile: &CsvProfile,
    ) -> Result<FinanceAccount, StoreError>;
    async fn delete_account(&self, account_id: &str) -> Result<bool, StoreError>;

    // Categories
    async fn list_categories(&self) -> Result<Vec<FinanceCategory>, StoreError>;
    async fn upsert_category(
        &self,
        req: &UpsertCategoryRequest,
    ) -> Result<FinanceCategory, StoreError>;
    async fn delete_category(&self, category_id: &str) -> Result<bool, StoreError>;

    // Classification rules
    async fn list_rules(&self) -> Result<Vec<FinanceRule>, StoreError>;
    async fn create_rule(&self, req: &CreateRuleRequest) -> Result<FinanceRule, StoreError>;
    async fn delete_rule(&self, rule_id: &str) -> Result<bool, StoreError>;

    // Ledger entries
    async fn list_ledger_entries(
        &self,
        filter: &LedgerQueryFilter,
    ) -> Result<Vec<FinanceLedgerEntry>, StoreError>;
    async fn get_ledger_entry(&self, id: &str) -> Result<Option<FinanceLedgerEntry>, StoreError>;
    async fn create_ledger_entry(
        &self,
        req: &CreateLedgerEntryRequest,
    ) -> Result<FinanceLedgerEntry, StoreError>;
    async fn update_ledger_entry(
        &self,
        id: &str,
        req: &UpdateLedgerEntryRequest,
    ) -> Result<Option<FinanceLedgerEntry>, StoreError>;
    async fn delete_ledger_entry(&self, id: &str) -> Result<bool, StoreError>;
    async fn find_merchant_memory(
        &self,
        merchant_or_desc: &str,
    ) -> Result<Option<MerchantMemoryMatch>, StoreError>;

    // Documents & reconciliation
    async fn list_documents(
        &self,
        match_status: Option<DocumentMatchStatus>,
    ) -> Result<Vec<FinanceDocument>, StoreError>;
    async fn get_document(&self, id: &str) -> Result<Option<FinanceDocument>, StoreError>;
    async fn record_document_and_reconcile(
        &self,
        req: &RecordDocumentRequest,
    ) -> Result<RecordDocumentResult, StoreError>;
    async fn link_document_to_entry(
        &self,
        doc_id: &str,
        ledger_entry_id: &str,
    ) -> Result<Option<FinanceDocument>, StoreError>;

    // Bank CSV import
    async fn import_bank_csv_rows(
        &self,
        account_id: &str,
        filename: &str,
        rows: &[ParsedBankCsvRow],
    ) -> Result<CsvImportResponse, StoreError>;

    // Budgets & summaries
    async fn list_budgets(&self) -> Result<Vec<FinanceBudget>, StoreError>;
    async fn upsert_budget(&self, req: &UpsertBudgetRequest) -> Result<FinanceBudget, StoreError>;
    async fn delete_budget(&self, budget_id: &str) -> Result<bool, StoreError>;
    async fn monthly_summary(&self, year_month: &str) -> Result<FinanceMonthlySummary, StoreError>;
    async fn evaluate_and_record_budget_alerts(
        &self,
        year_month: &str,
    ) -> Result<Vec<BudgetAlertEvent>, StoreError>;
}

/// Parses a monetary string (e.g. `"-12,45"`, `"1.234,56 EUR"`, `"(9.39)"`, `"+2500.00"`)
/// into exact integer cents without using floating-point arithmetic.
#[must_use]
pub fn parse_eur_to_cents(
    raw: &str,
    decimal_sep: &str,
    thousands_sep: Option<&str>,
) -> Option<i64> {
    let mut s = raw
        .trim()
        .replace(['€', '\u{00a0}'], "")
        .replace("EUR", "")
        .replace("eur", "");
    s = s.trim().to_string();
    if s.is_empty() {
        return None;
    }

    let mut negative = false;
    if s.starts_with('(') && s.ends_with(')') && s.len() >= 2 {
        negative = true;
        s = s[1..s.len() - 1].trim().to_string();
    }
    if let Some(rest) = s.strip_prefix('-') {
        negative = true;
        s = rest.trim().to_string();
    } else if let Some(rest) = s.strip_prefix('+') {
        s = rest.trim().to_string();
    }

    if let Some(sep) = thousands_sep.filter(|t| !t.is_empty() && *t != decimal_sep) {
        s = s.replace(sep, "");
    }
    // Strip spaces inside numbers (e.g. "1 234,56")
    s = s.replace(' ', "");

    let normalized = if decimal_sep != "." && !decimal_sep.is_empty() {
        // Also strip stray '.' thousands separators when decimal is ','
        let no_dots = if decimal_sep == "," && s.contains(',') {
            s.replace('.', "")
        } else {
            s
        };
        no_dots.replace(decimal_sep, ".")
    } else {
        // If decimal is '.', strip ',' thousands separators when '.' is present or ',' is followed by 3 digits
        if s.contains('.') {
            s.replace(',', "")
        } else if let Some((_, tail)) = s.rsplit_once(',')
            && tail.len() == 2
        {
            // Fallback: handle unconfigured European comma decimals gracefully (e.g. "9,39")
            s.replace(',', ".")
        } else {
            s.replace(',', "")
        }
    };

    let (whole_str, frac_str) = match normalized.split_once('.') {
        Some((w, f)) => (w, f),
        None => (normalized.as_str(), ""),
    };

    if whole_str.is_empty() && frac_str.is_empty() {
        return None;
    }
    let whole: i64 = if whole_str.is_empty() {
        0
    } else {
        whole_str.parse().ok()?
    };

    let cents: i64 = match frac_str.len() {
        0 => 0,
        1 => frac_str.parse::<i64>().ok()? * 10,
        2 => frac_str.parse::<i64>().ok()?,
        _ => {
            // Round half-up on 3rd decimal digit
            let first_two: i64 = frac_str[..2].parse().ok()?;
            let third: u32 = frac_str.as_bytes()[2].checked_sub(b'0')?.into();
            if third >= 5 { first_two + 1 } else { first_two }
        }
    };

    let total = whole.checked_mul(100)?.checked_add(cents)?;
    Some(if negative { -total } else { total })
}

/// Formats integer cents as a human-readable EUR string (e.g. `-939` -> `"-9.39 EUR"`).
#[must_use]
pub fn format_eur_cents(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    format!("{sign}{}.{:02} EUR", abs / 100, abs % 100)
}

/// Parses common bank date strings into canonical ISO `YYYY-MM-DD`.
#[must_use]
pub fn parse_date_iso(raw: &str, format: &str) -> Option<String> {
    let trimmed = raw.trim().split(['T', ' ']).next().unwrap_or("").trim();
    if trimmed.is_empty() {
        return None;
    }

    let parts: Vec<&str> = trimmed.split(['-', '/', '.']).collect();
    if parts.len() != 3 {
        return None;
    }

    let fmt_lower = format.to_ascii_lowercase();
    let (y_str, m_str, d_str) = if fmt_lower.starts_with("%d") {
        (parts[2], parts[1], parts[0])
    } else if fmt_lower.starts_with("%m") {
        (parts[2], parts[0], parts[1])
    } else if parts[0].len() == 4 {
        (parts[0], parts[1], parts[2])
    } else if parts[2].len() == 4 {
        // Fallback for DD-MM-YYYY or DD/MM/YYYY when format wasn't customized
        (parts[2], parts[1], parts[0])
    } else {
        return None;
    };

    let year: u32 = y_str.parse().ok()?;
    let month: u32 = m_str.parse().ok()?;
    let day: u32 = d_str.parse().ok()?;

    if !(1970..=2100).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    Some(format!("{year:04}-{month:02}-{day:02}"))
}

/// Converts a `YYYY-MM-DD` date string to a monotonic Julian Day Number for exact day deltas.
#[must_use]
pub fn iso_date_to_days(iso: &str) -> Option<i64> {
    let mut parts = iso.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    // Howard Hinnant's civil-from-days formula (exact across leap years)
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = y_adj.div_euclid(400);
    let yoe = y_adj.rem_euclid(400);
    let m_adj = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * m_adj + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Parses a bank CSV statement according to [`CsvProfile`], computing deterministic
/// SHA-256 fingerprints with per-day occurrence indices so overlapping CSV uploads
/// deduplicate safely without dropping legitimate same-day identical charges.
pub fn parse_bank_csv(
    csv_text: &str,
    account_id: &str,
    profile: &CsvProfile,
) -> Result<Vec<ParsedBankCsvRow>, String> {
    let delimiter = profile
        .delimiter
        .chars()
        .next()
        .ok_or_else(|| "csv_profile delimiter must not be empty".to_string())?;

    let mut lines = csv_text.lines();
    for _ in 0..profile.skip_rows {
        lines.next();
    }
    if profile.has_header {
        lines.next();
    }

    let mut occurrence_counts: HashMap<(String, i64, String), u32> = HashMap::new();
    let mut rows = Vec::new();

    for raw_line in lines {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols = split_csv_line(trimmed, delimiter);
        let Some(raw_date) = cols.get(profile.date_column) else {
            continue;
        };
        let Some(tx_date) = parse_date_iso(raw_date, &profile.date_format) else {
            continue;
        };

        let raw_description = cols
            .get(profile.description_column)
            .map(|s| s.trim().to_string())
            .unwrap_or_default();

        let amount_cents = if let Some(amt_col) = profile.amount_column {
            let Some(raw_amt) = cols.get(amt_col) else {
                continue;
            };
            let Some(cents) = parse_eur_to_cents(
                raw_amt,
                &profile.decimal_separator,
                profile.thousands_separator.as_deref(),
            ) else {
                continue;
            };
            cents
        } else {
            let debit = profile
                .debit_column
                .and_then(|c| cols.get(c))
                .and_then(|v| {
                    parse_eur_to_cents(
                        v,
                        &profile.decimal_separator,
                        profile.thousands_separator.as_deref(),
                    )
                })
                .map(|c| -c.abs());
            let credit = profile
                .credit_column
                .and_then(|c| cols.get(c))
                .and_then(|v| {
                    parse_eur_to_cents(
                        v,
                        &profile.decimal_separator,
                        profile.thousands_separator.as_deref(),
                    )
                })
                .map(i64::abs);

            match (debit, credit) {
                (Some(d), None) if d != 0 => d,
                (None, Some(c)) if c != 0 => c,
                (Some(d), Some(c)) => d + c,
                _ => continue,
            }
        };

        let norm_desc = normalize_text(&raw_description);
        let occ_key = (tx_date.clone(), amount_cents, norm_desc.clone());
        let occ_idx = occurrence_counts.entry(occ_key).or_insert(0);
        let fingerprint =
            compute_bank_row_fingerprint(account_id, &tx_date, amount_cents, &norm_desc, *occ_idx);
        *occ_idx += 1;

        rows.push(ParsedBankCsvRow {
            tx_date,
            amount_cents,
            raw_description,
            fingerprint,
        });
    }

    Ok(rows)
}

/// Splits a single RFC-4180-style CSV line respecting double-quoted fields.
#[must_use]
pub fn split_csv_line(line: &str, delimiter: char) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                let _ = chars.next();
                current.push('"');
            } else {
                in_quotes = !in_quotes;
            }
        } else if ch == delimiter && !in_quotes {
            fields.push(current.trim().to_string());
            current.clear();
        } else {
            current.push(ch);
        }
    }
    fields.push(current.trim().to_string());
    fields
}

/// Computes a deterministic SHA-256 deduplication fingerprint for a bank CSV row.
#[must_use]
pub fn compute_bank_row_fingerprint(
    account_id: &str,
    tx_date: &str,
    amount_cents: i64,
    normalized_desc: &str,
    occurrence_index: u32,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(account_id.as_bytes());
    hasher.update(b"|");
    hasher.update(tx_date.as_bytes());
    hasher.update(b"|");
    hasher.update(amount_cents.to_string().as_bytes());
    hasher.update(b"|");
    hasher.update(normalized_desc.as_bytes());
    hasher.update(b"|");
    hasher.update(occurrence_index.to_string().as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// Lowercases and collapses whitespace for stable matching & fingerprinting.
#[must_use]
pub fn normalize_text(input: &str) -> String {
    input
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// Evaluates deterministic [`FinanceRule`]s in priority order against an entry/document.
#[must_use]
pub fn match_classification_rule<'a>(
    rules: &'a [FinanceRule],
    raw_description: &str,
    merchant_name: &str,
    vendor: &str,
) -> Option<&'a FinanceRule> {
    let desc_lower = raw_description.to_ascii_lowercase();
    let merch_lower = merchant_name.to_ascii_lowercase();
    let vendor_lower = vendor.to_ascii_lowercase();

    for rule in rules {
        if !rule.enabled || rule.pattern.trim().is_empty() {
            continue;
        }
        let pattern = rule.pattern.trim().to_ascii_lowercase();
        let haystack = match rule.match_field.as_str() {
            "merchant_name" => &merch_lower,
            "vendor" => &vendor_lower,
            _ => &desc_lower,
        };
        let matched = match rule.match_type.as_str() {
            "exact" => haystack == &pattern,
            "starts_with" => haystack.starts_with(&pattern),
            _ => haystack.contains(&pattern),
        };
        if matched {
            return Some(rule);
        }
    }
    None
}

/// Scores how well an invoice/document matches a ledger entry with the same `amount_cents`.
///
/// Returns `None` if dates are more than `max_day_delta` days apart, otherwise a score in `0.50..=1.0`.
#[must_use]
pub fn score_reconciliation_candidate(
    doc_date: &str,
    doc_vendor: &str,
    entry_date: &str,
    entry_merchant: &str,
    entry_desc: &str,
    max_day_delta: i64,
) -> Option<f64> {
    let d1 = iso_date_to_days(doc_date)?;
    let d2 = iso_date_to_days(entry_date)?;
    let diff = (d1 - d2).abs();
    if diff > max_day_delta {
        return None;
    }

    // Date proximity score: 0.75 on exact day, decaying down to 0.55 at ±5 days
    let date_score = 0.75 - (diff as f64 * 0.04).min(0.20);

    // Token overlap bonus (up to +0.25)
    let doc_tokens = significant_tokens(doc_vendor);
    let entry_tokens = significant_tokens(&format!("{entry_merchant} {entry_desc}"));
    let overlap = if doc_tokens.is_empty() || entry_tokens.is_empty() {
        0.0
    } else {
        let hits = doc_tokens
            .iter()
            .filter(|t| {
                entry_tokens
                    .iter()
                    .any(|et| et.contains(t.as_str()) || t.contains(et.as_str()))
            })
            .count();
        (hits as f64) / (doc_tokens.len() as f64)
    };

    Some((date_score + overlap * 0.25).clamp(0.0, 1.0))
}

fn significant_tokens(input: &str) -> HashSet<String> {
    input
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_ascii_lowercase)
        .filter(|tok| tok.len() >= 3)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_european_and_us_eur_amounts_into_exact_cents() {
        assert_eq!(parse_eur_to_cents("-12,45", ",", Some(".")), Some(-1245));
        assert_eq!(
            parse_eur_to_cents("1.234,56 EUR", ",", Some(".")),
            Some(123_456)
        );
        assert_eq!(parse_eur_to_cents("(9.39)", ".", Some(",")), Some(-939));
        assert_eq!(
            parse_eur_to_cents("+2500.00", ".", Some(",")),
            Some(250_000)
        );
        assert_eq!(parse_eur_to_cents("9,39 €", ".", None), Some(939));
        assert_eq!(format_eur_cents(-939), "-9.39 EUR");
    }

    #[test]
    fn parses_bank_csv_with_eu_format_and_same_day_duplicate_preservation() {
        let csv = "\
Account Statement Export\n\
Data;Descrição;Débito;Crédito\n\
05-12-2026;\"COMPRA CONTINENTE LISBOA\";42,10;\n\
05-12-2026;\"CAFE CENTRAL\";1,50;\n\
05-12-2026;\"CAFE CENTRAL\";1,50;\n\
06-12-2026;\"VENCIMENTO\";;2.500,00\n";

        let profile = CsvProfile {
            delimiter: ";".to_string(),
            has_header: true,
            skip_rows: 1,
            date_column: 0,
            date_format: "%d-%m-%Y".to_string(),
            description_column: 1,
            amount_column: None,
            debit_column: Some(2),
            credit_column: Some(3),
            decimal_separator: ",".to_string(),
            thousands_separator: Some(".".to_string()),
        };

        let rows = parse_bank_csv(csv, "millennium", &profile).expect("parse csv");
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].tx_date, "2026-12-05");
        assert_eq!(rows[0].amount_cents, -4210);
        assert_eq!(rows[1].amount_cents, -150);
        assert_eq!(rows[2].amount_cents, -150);
        // Same-day identical coffees get distinct fingerprints (occurrence 0 vs 1)!
        assert_ne!(rows[1].fingerprint, rows[2].fingerprint);
        assert_eq!(rows[3].amount_cents, 250_000);

        // Re-parsing the same CSV yields identical fingerprints for deduplication.
        let rows2 = parse_bank_csv(csv, "millennium", &profile).expect("reparse");
        assert_eq!(rows[1].fingerprint, rows2[1].fingerprint);
        assert_eq!(rows[2].fingerprint, rows2[2].fingerprint);
    }

    #[test]
    fn scores_reconciliation_candidates_by_date_and_vendor_overlap() {
        let strong = score_reconciliation_candidate(
            "2026-12-05",
            "BMW Public Charging",
            "2026-12-07",
            "COMPRA BMW CHARGING PT",
            "COMPRA 9821 BMW CHARGING PT",
            5,
        )
        .expect("within 5 days");
        assert!(strong >= 0.80, "expected strong score, got {strong}");

        let too_far = score_reconciliation_candidate(
            "2026-12-01",
            "BMW Charging",
            "2026-12-10",
            "BMW Charging",
            "",
            5,
        );
        assert!(too_far.is_none());
    }
}
