//! SQLite implementation of [`caviar_core::FinanceStore`] for personal expense
//! tracking, bank CSV imports, invoice reconciliation, rules, and monthly EUR budgets.

use std::collections::HashMap;
use std::str::FromStr;

use async_trait::async_trait;
use caviar_core::engine::now_epoch_ms;
use caviar_core::{
    FinanceStore, LedgerQueryFilter, MerchantMemoryMatch, ParsedBankCsvRow, StoreError,
    match_classification_rule, score_reconciliation_candidate,
};
use caviar_protocol::{
    BudgetAlertEvent, BudgetProgress, CategorySpendSummary, ClassificationSource,
    CreateAccountRequest, CreateLedgerEntryRequest, CreateRuleRequest, CsvImportResponse,
    CsvProfile, DocumentMatchStatus, EntryKind, Essentiality, FinanceAccount,
    FinanceBankImportSummary, FinanceBudget, FinanceCategory, FinanceDocument, FinanceLedgerEntry,
    FinanceMonthlySummary, FinanceRule, LedgerEntryStatus, RecordDocumentRequest,
    RecordDocumentResult, UpdateLedgerEntryRequest, UpsertBudgetRequest, UpsertCategoryRequest,
};
use serde_json::Value as JsonValue;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::{SqliteStore, map_sqlx_err, serialize_json};

#[async_trait]
impl FinanceStore for SqliteStore {
    async fn list_accounts(&self) -> Result<Vec<FinanceAccount>, StoreError> {
        let rows = sqlx::query(
            "SELECT id, name, account_type, institution, currency, csv_profile_json, created_at
             FROM finance_accounts
             ORDER BY name ASC, id ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.into_iter().map(parse_account_row).collect()
    }

    async fn get_account(&self, account_id: &str) -> Result<Option<FinanceAccount>, StoreError> {
        let row = sqlx::query(
            "SELECT id, name, account_type, institution, currency, csv_profile_json, created_at
             FROM finance_accounts WHERE id = ?1",
        )
        .bind(account_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.map(parse_account_row).transpose()
    }

    async fn create_account(
        &self,
        req: &CreateAccountRequest,
    ) -> Result<FinanceAccount, StoreError> {
        let id = req
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| slugify_id(&req.name, "acct"));
        let now = now_epoch_ms();
        let profile_json = req.csv_profile.as_ref().map(serialize_json).transpose()?;

        sqlx::query(
            "INSERT INTO finance_accounts (
                id, name, account_type, institution, currency, csv_profile_json, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(&id)
        .bind(req.name.trim())
        .bind(req.account_type.trim())
        .bind(req.institution.trim())
        .bind(req.currency.trim())
        .bind(&profile_json)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        self.get_account(&id)
            .await?
            .ok_or_else(|| StoreError::Backend("created account not found".to_string()))
    }

    async fn update_account_csv_profile(
        &self,
        account_id: &str,
        profile: &CsvProfile,
    ) -> Result<FinanceAccount, StoreError> {
        let profile_json = serialize_json(profile)?;
        let res = sqlx::query("UPDATE finance_accounts SET csv_profile_json = ?1 WHERE id = ?2")
            .bind(&profile_json)
            .bind(account_id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

        if res.rows_affected() == 0 {
            return Err(StoreError::Backend(format!(
                "finance account '{account_id}' not found"
            )));
        }

        self.get_account(account_id)
            .await?
            .ok_or_else(|| StoreError::Backend("updated account not found".to_string()))
    }

    async fn delete_account(&self, account_id: &str) -> Result<bool, StoreError> {
        let res = sqlx::query("DELETE FROM finance_accounts WHERE id = ?1")
            .bind(account_id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn list_categories(&self) -> Result<Vec<FinanceCategory>, StoreError> {
        let rows = sqlx::query(
            "SELECT id, name, default_essentiality, sort_order
             FROM finance_categories
             ORDER BY sort_order ASC, name ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.into_iter().map(parse_category_row).collect()
    }

    async fn upsert_category(
        &self,
        req: &UpsertCategoryRequest,
    ) -> Result<FinanceCategory, StoreError> {
        let id = req.id.trim().to_string();
        sqlx::query(
            "INSERT INTO finance_categories (id, name, default_essentiality, sort_order)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
                 name = excluded.name,
                 default_essentiality = excluded.default_essentiality,
                 sort_order = excluded.sort_order",
        )
        .bind(&id)
        .bind(req.name.trim())
        .bind(req.default_essentiality.as_str())
        .bind(req.sort_order)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(FinanceCategory {
            id,
            name: req.name.trim().to_string(),
            default_essentiality: req.default_essentiality,
            sort_order: req.sort_order,
        })
    }

    async fn delete_category(&self, category_id: &str) -> Result<bool, StoreError> {
        let res = sqlx::query("DELETE FROM finance_categories WHERE id = ?1")
            .bind(category_id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn list_rules(&self) -> Result<Vec<FinanceRule>, StoreError> {
        let rows = sqlx::query(
            "SELECT id, priority, match_field, match_type, pattern, merchant_override,
                    category_id, essentiality, kind_override, enabled, created_at
             FROM finance_rules
             ORDER BY priority ASC, created_at ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.into_iter().map(parse_rule_row).collect()
    }

    async fn create_rule(&self, req: &CreateRuleRequest) -> Result<FinanceRule, StoreError> {
        let id = Uuid::now_v7().to_string();
        let now = now_epoch_ms();
        let ess = req.essentiality.map(Essentiality::as_str);
        let kind = req.kind_override.map(EntryKind::as_str);

        sqlx::query(
            "INSERT INTO finance_rules (
                id, priority, match_field, match_type, pattern, merchant_override,
                category_id, essentiality, kind_override, enabled, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, ?10)",
        )
        .bind(&id)
        .bind(req.priority)
        .bind(req.match_field.trim())
        .bind(req.match_type.trim())
        .bind(req.pattern.trim())
        .bind(&req.merchant_override)
        .bind(&req.category_id)
        .bind(ess)
        .bind(kind)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(FinanceRule {
            id,
            priority: req.priority,
            match_field: req.match_field.trim().to_string(),
            match_type: req.match_type.trim().to_string(),
            pattern: req.pattern.trim().to_string(),
            merchant_override: req.merchant_override.clone(),
            category_id: req.category_id.clone(),
            essentiality: req.essentiality,
            kind_override: req.kind_override,
            enabled: true,
            created_at_ms: now,
        })
    }

    async fn delete_rule(&self, rule_id: &str) -> Result<bool, StoreError> {
        let res = sqlx::query("DELETE FROM finance_rules WHERE id = ?1")
            .bind(rule_id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn list_ledger_entries(
        &self,
        filter: &LedgerQueryFilter,
    ) -> Result<Vec<FinanceLedgerEntry>, StoreError> {
        let month_prefix = filter.year_month.as_deref().map(|m| format!("{m}-%"));
        let ess_str = filter.essentiality.map(Essentiality::as_str);
        let status_str = filter.status.map(LedgerEntryStatus::as_str);
        let needs_review_int = filter.needs_review.map(i64::from);
        let limit = i64::from(if filter.limit == 0 {
            200
        } else {
            filter.limit.min(500)
        });

        let rows = sqlx::query(
            "SELECT e.id, e.entry_date, e.amount_cents, e.currency, e.kind, e.account_id,
                    e.merchant_name, e.description, e.category_id, e.essentiality, e.status,
                    e.classification_source, e.classification_confidence, e.classification_reason,
                    e.needs_review, e.notes, e.created_at, e.updated_at,
                    (SELECT COUNT(*) FROM finance_documents d WHERE d.ledger_entry_id = e.id) AS doc_count
             FROM finance_ledger_entries e
             WHERE (?1 IS NULL OR e.entry_date LIKE ?1)
               AND (?2 IS NULL OR e.account_id = ?2)
               AND (?3 IS NULL OR e.category_id = ?3)
               AND (?4 IS NULL OR e.essentiality = ?4)
               AND (?5 IS NULL OR e.status = ?5)
               AND (?6 IS NULL OR e.needs_review = ?6)
             ORDER BY e.entry_date DESC, e.created_at DESC
             LIMIT ?7",
        )
        .bind(&month_prefix)
        .bind(&filter.account_id)
        .bind(&filter.category_id)
        .bind(ess_str)
        .bind(status_str)
        .bind(needs_review_int)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.into_iter().map(parse_ledger_entry_row).collect()
    }

    async fn get_ledger_entry(&self, id: &str) -> Result<Option<FinanceLedgerEntry>, StoreError> {
        let row = sqlx::query(
            "SELECT e.id, e.entry_date, e.amount_cents, e.currency, e.kind, e.account_id,
                    e.merchant_name, e.description, e.category_id, e.essentiality, e.status,
                    e.classification_source, e.classification_confidence, e.classification_reason,
                    e.needs_review, e.notes, e.created_at, e.updated_at,
                    (SELECT COUNT(*) FROM finance_documents d WHERE d.ledger_entry_id = e.id) AS doc_count
             FROM finance_ledger_entries e
             WHERE e.id = ?1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.map(parse_ledger_entry_row).transpose()
    }

    async fn create_ledger_entry(
        &self,
        req: &CreateLedgerEntryRequest,
    ) -> Result<FinanceLedgerEntry, StoreError> {
        let id = Uuid::now_v7().to_string();
        let now = now_epoch_ms();
        let source = if req.category_id.is_some() {
            ClassificationSource::Manual
        } else {
            ClassificationSource::Unclassified
        };

        sqlx::query(
            "INSERT INTO finance_ledger_entries (
                id, entry_date, amount_cents, currency, kind, account_id,
                merchant_name, description, category_id, essentiality, status,
                classification_source, classification_confidence, classification_reason,
                needs_review, notes, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'posted', ?11, NULL, NULL, 0, ?12, ?13, ?13)",
        )
        .bind(&id)
        .bind(req.entry_date.trim())
        .bind(req.amount_cents)
        .bind(req.currency.trim())
        .bind(req.kind.as_str())
        .bind(&req.account_id)
        .bind(req.merchant_name.trim())
        .bind(req.description.trim())
        .bind(&req.category_id)
        .bind(req.essentiality.as_str())
        .bind(source.as_str())
        .bind(req.notes.trim())
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        self.get_ledger_entry(&id)
            .await?
            .ok_or_else(|| StoreError::Backend("created ledger entry not found".to_string()))
    }

    async fn update_ledger_entry(
        &self,
        id: &str,
        req: &UpdateLedgerEntryRequest,
    ) -> Result<Option<FinanceLedgerEntry>, StoreError> {
        let Some(existing) = self.get_ledger_entry(id).await? else {
            return Ok(None);
        };

        let merchant_name = req
            .merchant_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&existing.merchant_name);
        let description = req.description.as_deref().unwrap_or(&existing.description);
        let kind = req.kind.unwrap_or(existing.kind);
        let category_id = req.category_id.as_ref().or(existing.category_id.as_ref());
        let essentiality = req.essentiality.unwrap_or(existing.essentiality);
        let needs_review = req.needs_review.unwrap_or(existing.needs_review);
        let notes = req.notes.as_deref().unwrap_or(&existing.notes);
        let source = req.classification_source.unwrap_or(
            if req.category_id.is_some() || req.essentiality.is_some() {
                ClassificationSource::Manual
            } else {
                existing.classification_source
            },
        );
        let confidence = req
            .classification_confidence
            .or(existing.classification_confidence);
        let reason = req
            .classification_reason
            .as_ref()
            .or(existing.classification_reason.as_ref());
        let now = now_epoch_ms();

        sqlx::query(
            "UPDATE finance_ledger_entries
             SET merchant_name = ?1,
                 description = ?2,
                 kind = ?3,
                 category_id = ?4,
                 essentiality = ?5,
                 classification_source = ?6,
                 classification_confidence = ?7,
                 classification_reason = ?8,
                 needs_review = ?9,
                 notes = ?10,
                 updated_at = ?11
             WHERE id = ?12",
        )
        .bind(merchant_name)
        .bind(description)
        .bind(kind.as_str())
        .bind(category_id)
        .bind(essentiality.as_str())
        .bind(source.as_str())
        .bind(confidence)
        .bind(reason)
        .bind(i64::from(needs_review))
        .bind(notes)
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        self.get_ledger_entry(id).await
    }

    async fn delete_ledger_entry(&self, id: &str) -> Result<bool, StoreError> {
        let res = sqlx::query("DELETE FROM finance_ledger_entries WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn find_merchant_memory(
        &self,
        merchant_or_desc: &str,
    ) -> Result<Option<MerchantMemoryMatch>, StoreError> {
        let key = merchant_or_desc.trim().to_ascii_lowercase();
        if key.is_empty() {
            return Ok(None);
        }

        let row = sqlx::query(
            "SELECT merchant_name, category_id, essentiality
             FROM finance_ledger_entries
             WHERE classification_source = 'manual'
               AND (LOWER(merchant_name) = ?1 OR LOWER(description) = ?1)
             ORDER BY updated_at DESC
             LIMIT 1",
        )
        .bind(&key)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let ess_str: String = row.try_get("essentiality").map_err(map_sqlx_err)?;
        let essentiality = Essentiality::from_str(&ess_str).map_err(StoreError::CorruptData)?;
        Ok(Some(MerchantMemoryMatch {
            merchant_name: row.try_get("merchant_name").map_err(map_sqlx_err)?,
            category_id: row.try_get("category_id").map_err(map_sqlx_err)?,
            essentiality,
        }))
    }

    async fn list_documents(
        &self,
        match_status: Option<DocumentMatchStatus>,
    ) -> Result<Vec<FinanceDocument>, StoreError> {
        let status_str = match_status.map(DocumentMatchStatus::as_str);
        let rows = sqlx::query(
            "SELECT id, job_id, source, external_id, vendor, invoice_date, amount_cents,
                    currency, extracted_json, artifact_path, ledger_entry_id,
                    match_status, match_confidence, created_at
             FROM finance_documents
             WHERE (?1 IS NULL OR match_status = ?1)
             ORDER BY invoice_date DESC, created_at DESC
             LIMIT 200",
        )
        .bind(status_str)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.into_iter().map(parse_document_row).collect()
    }

    async fn get_document(&self, id: &str) -> Result<Option<FinanceDocument>, StoreError> {
        let row = sqlx::query(
            "SELECT id, job_id, source, external_id, vendor, invoice_date, amount_cents,
                    currency, extracted_json, artifact_path, ledger_entry_id,
                    match_status, match_confidence, created_at
             FROM finance_documents WHERE id = ?1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.map(parse_document_row).transpose()
    }

    async fn record_document_and_reconcile(
        &self,
        req: &RecordDocumentRequest,
    ) -> Result<RecordDocumentResult, StoreError> {
        if let Some(ext_id) = req
            .external_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let existing = sqlx::query(
                "SELECT id, job_id, source, external_id, vendor, invoice_date, amount_cents,
                        currency, extracted_json, artifact_path, ledger_entry_id,
                        match_status, match_confidence, created_at
                 FROM finance_documents WHERE external_id = ?1 LIMIT 1",
            )
            .bind(ext_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

            if let Some(row) = existing {
                let doc = parse_document_row(row)?;
                let entry_id = doc.ledger_entry_id.clone();
                return Ok(RecordDocumentResult {
                    document: doc,
                    deduplicated: true,
                    reconciled: false,
                    ledger_entry_id: entry_id,
                });
            }
        }

        let now = now_epoch_ms();
        let doc_id = Uuid::now_v7().to_string();
        let extracted_json = serialize_json(&req.extracted_json)?;

        // Try matching an existing unmatched `posted` bank ledger entry with the exact amount.
        let candidates = sqlx::query(
            "SELECT e.id, e.entry_date, e.merchant_name, e.description
             FROM finance_ledger_entries e
             WHERE e.status = 'posted'
               AND e.amount_cents = ?1
               AND NOT EXISTS (
                   SELECT 1 FROM finance_documents d WHERE d.ledger_entry_id = e.id
               )",
        )
        .bind(req.amount_cents)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut best_match: Option<(String, f64)> = None;
        for row in candidates {
            let entry_id: String = row.try_get("id").map_err(map_sqlx_err)?;
            let entry_date: String = row.try_get("entry_date").map_err(map_sqlx_err)?;
            let merchant: String = row.try_get("merchant_name").map_err(map_sqlx_err)?;
            let desc: String = row.try_get("description").map_err(map_sqlx_err)?;
            if let Some(score) = score_reconciliation_candidate(
                &req.invoice_date,
                &req.vendor,
                &entry_date,
                &merchant,
                &desc,
                5,
            ) && score >= 0.70
                && best_match.as_ref().is_none_or(|(_, prev)| score > *prev)
            {
                best_match = Some((entry_id, score));
            }
        }

        let (ledger_entry_id, match_status, match_confidence, reconciled) = if let Some((
            entry_id,
            score,
        )) = best_match
        {
            sqlx::query(
                "UPDATE finance_ledger_entries
                     SET status = 'reconciled', updated_at = ?1
                     WHERE id = ?2",
            )
            .bind(now)
            .bind(&entry_id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

            (
                Some(entry_id),
                DocumentMatchStatus::AutoMatched,
                Some(score),
                true,
            )
        } else if req.create_provisional {
            let rules = self.list_rules().await?;
            let categories = self.list_categories().await?;
            let cat_map: HashMap<String, Essentiality> = categories
                .into_iter()
                .map(|c| (c.id, c.default_essentiality))
                .collect();

            let matched_rule = match_classification_rule(&rules, "", &req.vendor, &req.vendor);
            let mut merchant_name = req.vendor.trim().to_string();
            let mut category_id = req.category_id.clone();
            let mut essentiality = req.essentiality.unwrap_or(Essentiality::NonEssential);
            let mut kind = if req.amount_cents > 0 {
                EntryKind::Income
            } else {
                EntryKind::Expense
            };
            let mut class_source = if req.category_id.is_some() {
                ClassificationSource::Ai
            } else {
                ClassificationSource::Unclassified
            };

            if let Some(rule) = matched_rule {
                if let Some(m) = &rule.merchant_override {
                    merchant_name = m.clone();
                }
                if let Some(c) = &rule.category_id {
                    category_id = Some(c.clone());
                }
                if let Some(e) = rule.essentiality {
                    essentiality = e;
                }
                if let Some(k) = rule.kind_override {
                    kind = k;
                }
                class_source = ClassificationSource::Rule;
            } else if let Some(cid) = &category_id
                && req.essentiality.is_none()
                && let Some(def_ess) = cat_map.get(cid)
            {
                essentiality = *def_ess;
            }

            let entry_id = Uuid::now_v7().to_string();
            sqlx::query(
                    "INSERT INTO finance_ledger_entries (
                        id, entry_date, amount_cents, currency, kind, account_id,
                        merchant_name, description, category_id, essentiality, status,
                        classification_source, classification_confidence, classification_reason,
                        needs_review, notes, created_at, updated_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, ?8, ?9, 'provisional', ?10, NULL, NULL, 0, '', ?11, ?11)",
                )
                .bind(&entry_id)
                .bind(req.invoice_date.trim())
                .bind(req.amount_cents)
                .bind(req.currency.trim())
                .bind(kind.as_str())
                .bind(&merchant_name)
                .bind(format!("Invoice from {}", req.vendor.trim()))
                .bind(&category_id)
                .bind(essentiality.as_str())
                .bind(class_source.as_str())
                .bind(now)
                .execute(&self.pool)
                .await
                .map_err(map_sqlx_err)?;

            (
                Some(entry_id),
                DocumentMatchStatus::Provisional,
                None,
                false,
            )
        } else {
            (None, DocumentMatchStatus::Unmatched, None, false)
        };

        sqlx::query(
            "INSERT INTO finance_documents (
                id, job_id, source, external_id, vendor, invoice_date, amount_cents,
                currency, extracted_json, artifact_path, ledger_entry_id,
                match_status, match_confidence, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        )
        .bind(&doc_id)
        .bind(&req.job_id)
        .bind(req.source.trim())
        .bind(&req.external_id)
        .bind(req.vendor.trim())
        .bind(req.invoice_date.trim())
        .bind(req.amount_cents)
        .bind(req.currency.trim())
        .bind(&extracted_json)
        .bind(&req.artifact_path)
        .bind(&ledger_entry_id)
        .bind(match_status.as_str())
        .bind(match_confidence)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let document = self
            .get_document(&doc_id)
            .await?
            .ok_or_else(|| StoreError::Backend("created document not found".to_string()))?;

        Ok(RecordDocumentResult {
            document,
            deduplicated: false,
            reconciled,
            ledger_entry_id,
        })
    }

    async fn link_document_to_entry(
        &self,
        doc_id: &str,
        ledger_entry_id: &str,
    ) -> Result<Option<FinanceDocument>, StoreError> {
        let Some(existing_doc) = self.get_document(doc_id).await? else {
            return Ok(None);
        };
        if self.get_ledger_entry(ledger_entry_id).await?.is_none() {
            return Err(StoreError::Backend(format!(
                "ledger entry '{ledger_entry_id}' not found"
            )));
        }

        let now = now_epoch_ms();
        // If the document previously owned a provisional entry, delete that superseded provisional entry!
        if let Some(old_entry_id) = &existing_doc.ledger_entry_id
            && old_entry_id != ledger_entry_id
        {
            sqlx::query(
                "DELETE FROM finance_ledger_entries WHERE id = ?1 AND status = 'provisional'",
            )
            .bind(old_entry_id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        }

        sqlx::query(
            "UPDATE finance_documents
             SET ledger_entry_id = ?1, match_status = 'manual_matched', match_confidence = 1.0
             WHERE id = ?2",
        )
        .bind(ledger_entry_id)
        .bind(doc_id)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        sqlx::query(
            "UPDATE finance_ledger_entries SET status = 'reconciled', updated_at = ?1 WHERE id = ?2",
        )
        .bind(now)
        .bind(ledger_entry_id)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        self.get_document(doc_id).await
    }

    async fn import_bank_csv_rows(
        &self,
        account_id: &str,
        filename: &str,
        rows: &[ParsedBankCsvRow],
    ) -> Result<CsvImportResponse, StoreError> {
        let Some(account) = self.get_account(account_id).await? else {
            return Err(StoreError::Backend(format!(
                "finance account '{account_id}' not found"
            )));
        };

        let now = now_epoch_ms();
        let import_id = Uuid::now_v7().to_string();
        sqlx::query(
            "INSERT INTO finance_bank_imports (
                id, account_id, filename, row_count, imported_count, duplicate_count, created_at
             ) VALUES (?1, ?2, ?3, ?4, 0, 0, ?5)",
        )
        .bind(&import_id)
        .bind(account_id)
        .bind(filename)
        .bind(i64::try_from(rows.len()).unwrap_or(0))
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let rules = self.list_rules().await?;
        let categories = self.list_categories().await?;
        let cat_ess_map: HashMap<String, Essentiality> = categories
            .into_iter()
            .map(|c| (c.id, c.default_essentiality))
            .collect();

        let mut imported_count = 0usize;
        let mut duplicate_count = 0usize;
        let mut reconciled_count = 0usize;
        let mut classified_count = 0usize;
        let mut unclassified_entry_ids = Vec::new();

        for row in rows {
            let bank_row_id = Uuid::now_v7().to_string();
            let inserted = sqlx::query(
                "INSERT OR IGNORE INTO finance_bank_rows (
                    id, import_id, account_id, tx_date, amount_cents,
                    raw_description, fingerprint, ledger_entry_id, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8)",
            )
            .bind(&bank_row_id)
            .bind(&import_id)
            .bind(account_id)
            .bind(&row.tx_date)
            .bind(row.amount_cents)
            .bind(&row.raw_description)
            .bind(&row.fingerprint)
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

            if inserted.rows_affected() == 0 {
                duplicate_count += 1;
                continue;
            }
            imported_count += 1;

            // 1. Look for a matching `provisional` ledger entry (invoice arrived before bank CSV).
            let prov_candidates = sqlx::query(
                "SELECT id, entry_date, merchant_name, description
                 FROM finance_ledger_entries
                 WHERE status = 'provisional' AND amount_cents = ?1",
            )
            .bind(row.amount_cents)
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

            let mut best_prov: Option<(String, f64)> = None;
            for cand in prov_candidates {
                let cid: String = cand.try_get("id").map_err(map_sqlx_err)?;
                let cdate: String = cand.try_get("entry_date").map_err(map_sqlx_err)?;
                let cmerch: String = cand.try_get("merchant_name").map_err(map_sqlx_err)?;
                let cdesc: String = cand.try_get("description").map_err(map_sqlx_err)?;
                if let Some(score) = score_reconciliation_candidate(
                    &cdate,
                    &cmerch,
                    &row.tx_date,
                    &row.raw_description,
                    &cdesc,
                    5,
                ) && score >= 0.65
                    && best_prov.as_ref().is_none_or(|(_, prev)| score > *prev)
                {
                    best_prov = Some((cid, score));
                }
            }

            if let Some((entry_id, score)) = best_prov {
                sqlx::query(
                    "UPDATE finance_ledger_entries
                     SET status = 'reconciled',
                         account_id = ?1,
                         entry_date = ?2,
                         updated_at = ?3
                     WHERE id = ?4",
                )
                .bind(account_id)
                .bind(&row.tx_date)
                .bind(now)
                .bind(&entry_id)
                .execute(&self.pool)
                .await
                .map_err(map_sqlx_err)?;

                sqlx::query(
                    "UPDATE finance_documents
                     SET match_status = 'auto_matched', match_confidence = ?1
                     WHERE ledger_entry_id = ?2",
                )
                .bind(score)
                .bind(&entry_id)
                .execute(&self.pool)
                .await
                .map_err(map_sqlx_err)?;

                sqlx::query("UPDATE finance_bank_rows SET ledger_entry_id = ?1 WHERE id = ?2")
                    .bind(&entry_id)
                    .bind(&bank_row_id)
                    .execute(&self.pool)
                    .await
                    .map_err(map_sqlx_err)?;

                reconciled_count += 1;
                continue;
            }

            // 2. Apply deterministic rules -> merchant memory for a new bank entry.
            let mut merchant_name = row.raw_description.clone();
            let mut kind = if row.amount_cents > 0 {
                EntryKind::Income
            } else {
                EntryKind::Expense
            };
            let mut category_id: Option<String> = if kind == EntryKind::Income {
                Some("income".to_string())
            } else {
                None
            };
            let mut essentiality = if kind == EntryKind::Income {
                Essentiality::Excluded
            } else {
                Essentiality::NonEssential
            };
            let mut class_source = ClassificationSource::Unclassified;
            let mut class_reason: Option<String> = None;

            if let Some(rule) =
                match_classification_rule(&rules, &row.raw_description, &merchant_name, "")
            {
                if let Some(m) = &rule.merchant_override {
                    merchant_name = m.clone();
                }
                if let Some(k) = rule.kind_override {
                    kind = k;
                }
                if let Some(c) = &rule.category_id {
                    category_id = Some(c.clone());
                }
                if let Some(e) = rule.essentiality {
                    essentiality = e;
                } else if let Some(cid) = &category_id
                    && let Some(def_ess) = cat_ess_map.get(cid)
                {
                    essentiality = *def_ess;
                }
                class_source = ClassificationSource::Rule;
                class_reason = Some(format!("Matched rule '{}'", rule.pattern));
                classified_count += 1;
            } else if let Some(mem) = self.find_merchant_memory(&row.raw_description).await? {
                merchant_name = mem.merchant_name;
                category_id = mem.category_id;
                essentiality = mem.essentiality;
                class_source = ClassificationSource::Memory;
                class_reason = Some("Matched previously confirmed merchant".to_string());
                classified_count += 1;
            }

            let entry_id = Uuid::now_v7().to_string();
            let mut status = LedgerEntryStatus::Posted;

            // Check for an unmatched standalone document (e.g. create_provisional = false)
            let doc_candidates = sqlx::query(
                "SELECT id, invoice_date, vendor
                 FROM finance_documents
                 WHERE match_status = 'unmatched' AND amount_cents = ?1",
            )
            .bind(row.amount_cents)
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

            let mut best_doc: Option<(String, f64)> = None;
            for drow in doc_candidates {
                let did: String = drow.try_get("id").map_err(map_sqlx_err)?;
                let ddate: String = drow.try_get("invoice_date").map_err(map_sqlx_err)?;
                let dvendor: String = drow.try_get("vendor").map_err(map_sqlx_err)?;
                if let Some(score) = score_reconciliation_candidate(
                    &ddate,
                    &dvendor,
                    &row.tx_date,
                    &merchant_name,
                    &row.raw_description,
                    5,
                ) && score >= 0.70
                    && best_doc.as_ref().is_none_or(|(_, prev)| score > *prev)
                {
                    best_doc = Some((did, score));
                }
            }

            if best_doc.is_some() {
                status = LedgerEntryStatus::Reconciled;
            }

            sqlx::query(
                "INSERT INTO finance_ledger_entries (
                    id, entry_date, amount_cents, currency, kind, account_id,
                    merchant_name, description, category_id, essentiality, status,
                    classification_source, classification_confidence, classification_reason,
                    needs_review, notes, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL, ?13, 0, '', ?14, ?14)",
            )
            .bind(&entry_id)
            .bind(&row.tx_date)
            .bind(row.amount_cents)
            .bind(&account.currency)
            .bind(kind.as_str())
            .bind(account_id)
            .bind(&merchant_name)
            .bind(&row.raw_description)
            .bind(&category_id)
            .bind(essentiality.as_str())
            .bind(status.as_str())
            .bind(class_source.as_str())
            .bind(&class_reason)
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

            sqlx::query("UPDATE finance_bank_rows SET ledger_entry_id = ?1 WHERE id = ?2")
                .bind(&entry_id)
                .bind(&bank_row_id)
                .execute(&self.pool)
                .await
                .map_err(map_sqlx_err)?;

            if let Some((doc_id, score)) = best_doc {
                sqlx::query(
                    "UPDATE finance_documents
                     SET ledger_entry_id = ?1, match_status = 'auto_matched', match_confidence = ?2
                     WHERE id = ?3",
                )
                .bind(&entry_id)
                .bind(score)
                .bind(&doc_id)
                .execute(&self.pool)
                .await
                .map_err(map_sqlx_err)?;
                reconciled_count += 1;
            }

            if class_source == ClassificationSource::Unclassified && kind == EntryKind::Expense {
                unclassified_entry_ids.push(entry_id);
            }
        }

        sqlx::query(
            "UPDATE finance_bank_imports
             SET imported_count = ?1, duplicate_count = ?2
             WHERE id = ?3",
        )
        .bind(i64::try_from(imported_count).unwrap_or(0))
        .bind(i64::try_from(duplicate_count).unwrap_or(0))
        .bind(&import_id)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(CsvImportResponse {
            import_summary: FinanceBankImportSummary {
                id: import_id,
                account_id: account_id.to_string(),
                filename: filename.to_string(),
                row_count: rows.len(),
                imported_count,
                duplicate_count,
                created_at_ms: now,
            },
            reconciled_count,
            unclassified_entry_ids,
            classified_count,
            alerts: vec![],
        })
    }

    async fn list_budgets(&self) -> Result<Vec<FinanceBudget>, StoreError> {
        let rows = sqlx::query(
            "SELECT id, name, scope_type, scope_value, monthly_limit_cents,
                    warn_threshold_pct, alert_threshold_pct, enabled
             FROM finance_budgets
             ORDER BY scope_type ASC, name ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.into_iter().map(parse_budget_row).collect()
    }

    async fn upsert_budget(&self, req: &UpsertBudgetRequest) -> Result<FinanceBudget, StoreError> {
        let id = req
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| slugify_id(&req.name, "budget"));

        sqlx::query(
            "INSERT INTO finance_budgets (
                id, name, scope_type, scope_value, monthly_limit_cents,
                warn_threshold_pct, alert_threshold_pct, enabled
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                 name = excluded.name,
                 scope_type = excluded.scope_type,
                 scope_value = excluded.scope_value,
                 monthly_limit_cents = excluded.monthly_limit_cents,
                 warn_threshold_pct = excluded.warn_threshold_pct,
                 alert_threshold_pct = excluded.alert_threshold_pct,
                 enabled = excluded.enabled",
        )
        .bind(&id)
        .bind(req.name.trim())
        .bind(req.scope_type.trim())
        .bind(req.scope_value.trim())
        .bind(req.monthly_limit_cents)
        .bind(req.warn_threshold_pct)
        .bind(req.alert_threshold_pct)
        .bind(i64::from(req.enabled))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(FinanceBudget {
            id,
            name: req.name.trim().to_string(),
            scope_type: req.scope_type.trim().to_string(),
            scope_value: req.scope_value.trim().to_string(),
            monthly_limit_cents: req.monthly_limit_cents,
            warn_threshold_pct: req.warn_threshold_pct,
            alert_threshold_pct: req.alert_threshold_pct,
            enabled: req.enabled,
        })
    }

    async fn delete_budget(&self, budget_id: &str) -> Result<bool, StoreError> {
        let res = sqlx::query("DELETE FROM finance_budgets WHERE id = ?1")
            .bind(budget_id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn monthly_summary(&self, year_month: &str) -> Result<FinanceMonthlySummary, StoreError> {
        let entries = self
            .list_ledger_entries(&LedgerQueryFilter {
                year_month: Some(year_month.to_string()),
                limit: 500,
                ..Default::default()
            })
            .await?;

        let categories = self.list_categories().await?;
        let cat_names: HashMap<String, String> =
            categories.into_iter().map(|c| (c.id, c.name)).collect();

        let mut total_income_cents = 0i64;
        let mut total_expense_cents = 0i64;
        let mut essential_cents = 0i64;
        let mut non_essential_cents = 0i64;
        let mut needs_review_count = 0usize;
        let mut by_cat: HashMap<(Option<String>, Essentiality), (i64, usize)> = HashMap::new();
        let mut spend_by_category_id: HashMap<String, i64> = HashMap::new();

        for e in &entries {
            if e.needs_review {
                needs_review_count += 1;
            }
            match e.kind {
                EntryKind::Income => {
                    total_income_cents += e.amount_cents.abs();
                }
                EntryKind::Transfer => {}
                EntryKind::Expense => {
                    // Expense outflows are negative; refunds on an expense reduce spend.
                    let spent = -e.amount_cents;
                    total_expense_cents += spent;
                    match e.essentiality {
                        Essentiality::Essential => essential_cents += spent,
                        Essentiality::NonEssential => non_essential_cents += spent,
                        Essentiality::Excluded => {}
                    }
                    if let Some(cid) = &e.category_id {
                        *spend_by_category_id.entry(cid.clone()).or_insert(0) += spent;
                    }
                    let slot = by_cat
                        .entry((e.category_id.clone(), e.essentiality))
                        .or_insert((0, 0));
                    slot.0 += spent;
                    slot.1 += 1;
                }
            }
        }

        let unmatched_row = sqlx::query(
            "SELECT COUNT(*) AS cnt FROM finance_documents WHERE match_status = 'unmatched'",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        let unmatched_cnt: i64 = unmatched_row.try_get("cnt").map_err(map_sqlx_err)?;

        let budgets = self.list_budgets().await?;
        let mut budget_progress = Vec::new();
        for b in budgets {
            if !b.enabled {
                continue;
            }
            let spent_cents = match b.scope_type.as_str() {
                "essentiality" => match b.scope_value.as_str() {
                    "essential" => essential_cents,
                    "non_essential" => non_essential_cents,
                    _ => total_expense_cents,
                },
                "category" => spend_by_category_id
                    .get(&b.scope_value)
                    .copied()
                    .unwrap_or(0),
                _ => total_expense_cents,
            };
            let percent_used = if b.monthly_limit_cents > 0 {
                (spent_cents as f64 / b.monthly_limit_cents as f64) * 100.0
            } else {
                0.0
            };
            let remaining_cents = b.monthly_limit_cents - spent_cents;
            budget_progress.push(BudgetProgress {
                budget: b,
                spent_cents,
                percent_used,
                remaining_cents,
            });
        }

        let mut by_category: Vec<CategorySpendSummary> = by_cat
            .into_iter()
            .map(|((cat_id, ess), (spent_cents, entry_count))| {
                let category_name = cat_id
                    .as_ref()
                    .and_then(|id| cat_names.get(id))
                    .cloned()
                    .unwrap_or_else(|| "Uncategorized".to_string());
                CategorySpendSummary {
                    category_id: cat_id,
                    category_name,
                    essentiality: ess,
                    spent_cents,
                    entry_count,
                }
            })
            .collect();
        by_category.sort_by_key(|a| std::cmp::Reverse(a.spent_cents));

        Ok(FinanceMonthlySummary {
            year_month: year_month.to_string(),
            total_income_cents,
            total_expense_cents,
            essential_cents,
            non_essential_cents,
            needs_review_count,
            unmatched_documents_count: usize::try_from(unmatched_cnt).unwrap_or(0),
            budgets: budget_progress,
            by_category,
        })
    }

    async fn evaluate_and_record_budget_alerts(
        &self,
        year_month: &str,
    ) -> Result<Vec<BudgetAlertEvent>, StoreError> {
        let summary = self.monthly_summary(year_month).await?;
        let now = now_epoch_ms();
        let mut emitted = Vec::new();

        for bp in summary.budgets {
            let mut thresholds = Vec::new();
            if bp.budget.warn_threshold_pct > 0 {
                thresholds.push(bp.budget.warn_threshold_pct);
            }
            if bp.budget.alert_threshold_pct > 0
                && bp.budget.alert_threshold_pct != bp.budget.warn_threshold_pct
            {
                thresholds.push(bp.budget.alert_threshold_pct);
            }
            thresholds.sort_unstable();

            for threshold in thresholds {
                if bp.percent_used < f64::from(threshold) {
                    continue;
                }
                let res = sqlx::query(
                    "INSERT OR IGNORE INTO finance_budget_alerts (
                        budget_id, year_month, threshold_pct, spent_cents, sent_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .bind(&bp.budget.id)
                .bind(year_month)
                .bind(threshold)
                .bind(bp.spent_cents)
                .bind(now)
                .execute(&self.pool)
                .await
                .map_err(map_sqlx_err)?;

                if res.rows_affected() > 0 {
                    emitted.push(BudgetAlertEvent {
                        budget_id: bp.budget.id.clone(),
                        budget_name: bp.budget.name.clone(),
                        year_month: year_month.to_string(),
                        threshold_pct: threshold,
                        spent_cents: bp.spent_cents,
                        limit_cents: bp.budget.monthly_limit_cents,
                        percent_used: bp.percent_used,
                    });
                }
            }
        }

        Ok(emitted)
    }
}

fn slugify_id(name: &str, prefix: &str) -> String {
    let mut slug = String::new();
    let mut last_sep = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_sep = false;
        } else if !last_sep && !slug.is_empty() {
            slug.push('_');
            last_sep = true;
        }
    }
    let slug = slug.trim_matches('_').chars().take(48).collect::<String>();
    if slug.is_empty() {
        format!("{prefix}_{}", Uuid::now_v7())
    } else {
        slug
    }
}

fn parse_account_row(row: SqliteRow) -> Result<FinanceAccount, StoreError> {
    let profile_raw: Option<String> = row.try_get("csv_profile_json").map_err(map_sqlx_err)?;
    let csv_profile = match profile_raw {
        Some(raw) if !raw.trim().is_empty() => {
            Some(serde_json::from_str::<CsvProfile>(&raw).map_err(|err| {
                StoreError::CorruptData(format!("invalid csv_profile_json: {err}"))
            })?)
        }
        _ => None,
    };

    Ok(FinanceAccount {
        id: row.try_get("id").map_err(map_sqlx_err)?,
        name: row.try_get("name").map_err(map_sqlx_err)?,
        account_type: row.try_get("account_type").map_err(map_sqlx_err)?,
        institution: row.try_get("institution").map_err(map_sqlx_err)?,
        currency: row.try_get("currency").map_err(map_sqlx_err)?,
        csv_profile,
        created_at_ms: row.try_get("created_at").map_err(map_sqlx_err)?,
    })
}

fn parse_category_row(row: SqliteRow) -> Result<FinanceCategory, StoreError> {
    let ess_str: String = row.try_get("default_essentiality").map_err(map_sqlx_err)?;
    let default_essentiality = Essentiality::from_str(&ess_str).map_err(StoreError::CorruptData)?;
    let sort_raw: i64 = row.try_get("sort_order").map_err(map_sqlx_err)?;
    Ok(FinanceCategory {
        id: row.try_get("id").map_err(map_sqlx_err)?,
        name: row.try_get("name").map_err(map_sqlx_err)?,
        default_essentiality,
        sort_order: i32::try_from(sort_raw).unwrap_or(0),
    })
}

fn parse_rule_row(row: SqliteRow) -> Result<FinanceRule, StoreError> {
    let priority_raw: i64 = row.try_get("priority").map_err(map_sqlx_err)?;
    let ess_raw: Option<String> = row.try_get("essentiality").map_err(map_sqlx_err)?;
    let essentiality = ess_raw
        .as_deref()
        .map(Essentiality::from_str)
        .transpose()
        .map_err(StoreError::CorruptData)?;
    let kind_raw: Option<String> = row.try_get("kind_override").map_err(map_sqlx_err)?;
    let kind_override = kind_raw
        .as_deref()
        .map(EntryKind::from_str)
        .transpose()
        .map_err(StoreError::CorruptData)?;
    let enabled_raw: i64 = row.try_get("enabled").map_err(map_sqlx_err)?;

    Ok(FinanceRule {
        id: row.try_get("id").map_err(map_sqlx_err)?,
        priority: i32::try_from(priority_raw).unwrap_or(100),
        match_field: row.try_get("match_field").map_err(map_sqlx_err)?,
        match_type: row.try_get("match_type").map_err(map_sqlx_err)?,
        pattern: row.try_get("pattern").map_err(map_sqlx_err)?,
        merchant_override: row.try_get("merchant_override").map_err(map_sqlx_err)?,
        category_id: row.try_get("category_id").map_err(map_sqlx_err)?,
        essentiality,
        kind_override,
        enabled: enabled_raw != 0,
        created_at_ms: row.try_get("created_at").map_err(map_sqlx_err)?,
    })
}

fn parse_ledger_entry_row(row: SqliteRow) -> Result<FinanceLedgerEntry, StoreError> {
    let kind_str: String = row.try_get("kind").map_err(map_sqlx_err)?;
    let kind = EntryKind::from_str(&kind_str).map_err(StoreError::CorruptData)?;
    let ess_str: String = row.try_get("essentiality").map_err(map_sqlx_err)?;
    let essentiality = Essentiality::from_str(&ess_str).map_err(StoreError::CorruptData)?;
    let status_str: String = row.try_get("status").map_err(map_sqlx_err)?;
    let status = LedgerEntryStatus::from_str(&status_str).map_err(StoreError::CorruptData)?;
    let source_str: String = row.try_get("classification_source").map_err(map_sqlx_err)?;
    let classification_source =
        ClassificationSource::from_str(&source_str).map_err(StoreError::CorruptData)?;
    let review_raw: i64 = row.try_get("needs_review").map_err(map_sqlx_err)?;
    let doc_count_raw: i64 = row.try_get("doc_count").unwrap_or(0);

    Ok(FinanceLedgerEntry {
        id: row.try_get("id").map_err(map_sqlx_err)?,
        entry_date: row.try_get("entry_date").map_err(map_sqlx_err)?,
        amount_cents: row.try_get("amount_cents").map_err(map_sqlx_err)?,
        currency: row.try_get("currency").map_err(map_sqlx_err)?,
        kind,
        account_id: row.try_get("account_id").map_err(map_sqlx_err)?,
        merchant_name: row.try_get("merchant_name").map_err(map_sqlx_err)?,
        description: row.try_get("description").map_err(map_sqlx_err)?,
        category_id: row.try_get("category_id").map_err(map_sqlx_err)?,
        essentiality,
        status,
        classification_source,
        classification_confidence: row
            .try_get("classification_confidence")
            .map_err(map_sqlx_err)?,
        classification_reason: row.try_get("classification_reason").map_err(map_sqlx_err)?,
        needs_review: review_raw != 0,
        notes: row.try_get("notes").map_err(map_sqlx_err)?,
        document_count: usize::try_from(doc_count_raw).unwrap_or(0),
        created_at_ms: row.try_get("created_at").map_err(map_sqlx_err)?,
        updated_at_ms: row.try_get("updated_at").map_err(map_sqlx_err)?,
    })
}

fn parse_document_row(row: SqliteRow) -> Result<FinanceDocument, StoreError> {
    let extracted_raw: String = row.try_get("extracted_json").map_err(map_sqlx_err)?;
    let extracted_json: JsonValue = serde_json::from_str(&extracted_raw)
        .map_err(|err| StoreError::CorruptData(format!("invalid extracted_json: {err}")))?;
    let status_str: String = row.try_get("match_status").map_err(map_sqlx_err)?;
    let match_status =
        DocumentMatchStatus::from_str(&status_str).map_err(StoreError::CorruptData)?;

    Ok(FinanceDocument {
        id: row.try_get("id").map_err(map_sqlx_err)?,
        job_id: row.try_get("job_id").map_err(map_sqlx_err)?,
        source: row.try_get("source").map_err(map_sqlx_err)?,
        external_id: row.try_get("external_id").map_err(map_sqlx_err)?,
        vendor: row.try_get("vendor").map_err(map_sqlx_err)?,
        invoice_date: row.try_get("invoice_date").map_err(map_sqlx_err)?,
        amount_cents: row.try_get("amount_cents").map_err(map_sqlx_err)?,
        currency: row.try_get("currency").map_err(map_sqlx_err)?,
        extracted_json,
        artifact_path: row.try_get("artifact_path").map_err(map_sqlx_err)?,
        ledger_entry_id: row.try_get("ledger_entry_id").map_err(map_sqlx_err)?,
        match_status,
        match_confidence: row.try_get("match_confidence").map_err(map_sqlx_err)?,
        created_at_ms: row.try_get("created_at").map_err(map_sqlx_err)?,
    })
}

fn parse_budget_row(row: SqliteRow) -> Result<FinanceBudget, StoreError> {
    let warn_raw: i64 = row.try_get("warn_threshold_pct").map_err(map_sqlx_err)?;
    let alert_raw: i64 = row.try_get("alert_threshold_pct").map_err(map_sqlx_err)?;
    let enabled_raw: i64 = row.try_get("enabled").map_err(map_sqlx_err)?;

    Ok(FinanceBudget {
        id: row.try_get("id").map_err(map_sqlx_err)?,
        name: row.try_get("name").map_err(map_sqlx_err)?,
        scope_type: row.try_get("scope_type").map_err(map_sqlx_err)?,
        scope_value: row.try_get("scope_value").map_err(map_sqlx_err)?,
        monthly_limit_cents: row.try_get("monthly_limit_cents").map_err(map_sqlx_err)?,
        warn_threshold_pct: i32::try_from(warn_raw).unwrap_or(80),
        alert_threshold_pct: i32::try_from(alert_raw).unwrap_or(100),
        enabled: enabled_raw != 0,
    })
}
