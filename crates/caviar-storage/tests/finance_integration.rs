//! Integration tests for SQLite personal finance ledger, CSV deduplication,
//! symmetric invoice <-> bank reconciliation, rules & merchant memory, and budget alerts.

use caviar_core::{FinanceStore, LedgerQueryFilter, parse_bank_csv};
use caviar_protocol::{
    ClassificationSource, CreateAccountRequest, CreateRuleRequest, CsvProfile, DocumentMatchStatus,
    EntryKind, Essentiality, LedgerEntryStatus, RecordDocumentRequest, UpdateLedgerEntryRequest,
    UpsertBudgetRequest,
};
use caviar_storage::SqliteStore;
use serde_json::json;

fn eu_csv_profile() -> CsvProfile {
    CsvProfile {
        delimiter: ";".to_string(),
        has_header: true,
        skip_rows: 0,
        date_column: 0,
        date_format: "%d-%m-%Y".to_string(),
        description_column: 1,
        amount_column: Some(2),
        debit_column: None,
        credit_column: None,
        decimal_separator: ",".to_string(),
        thousands_separator: Some(".".to_string()),
    }
}

#[tokio::test]
async fn seeds_categories_and_reconciles_invoice_and_bank_csv_without_double_counting() {
    let store = SqliteStore::connect_in_memory().await.expect("sqlite");

    // 1. Default categories seeded by migration 0004
    let categories = store.list_categories().await.expect("categories");
    assert!(categories.iter().any(|c| c.id == "groceries"));
    assert!(categories.iter().any(|c| c.id == "dining_out"));

    // 2. Create bank account & deterministic rule
    let acct = store
        .create_account(&CreateAccountRequest {
            id: Some("millennium".to_string()),
            name: "Millennium Checking".to_string(),
            account_type: "checking".to_string(),
            institution: "Millennium BCP".to_string(),
            currency: "EUR".to_string(),
            csv_profile: Some(eu_csv_profile()),
        })
        .await
        .expect("create account");
    assert_eq!(acct.id, "millennium");

    store
        .create_rule(&CreateRuleRequest {
            priority: 10,
            match_field: "raw_description".to_string(),
            match_type: "contains".to_string(),
            pattern: "CONTINENTE".to_string(),
            merchant_override: Some("Continente".to_string()),
            category_id: Some("groceries".to_string()),
            essentiality: Some(Essentiality::Essential),
            kind_override: None,
        })
        .await
        .expect("create rule");

    // 3. Invoice email arrives FIRST (Dec 5, -14.99 EUR from Amazon) -> creates provisional entry
    let doc_res = store
        .record_document_and_reconcile(&RecordDocumentRequest {
            job_id: None,
            source: "email".to_string(),
            external_id: Some("msg-amazon-1".to_string()),
            vendor: "Amazon EU".to_string(),
            invoice_date: "2026-12-05".to_string(),
            amount_cents: -1499,
            currency: "EUR".to_string(),
            extracted_json: json!({ "order_id": "AMZ-42" }),
            artifact_path: Some("documents/doc1/invoice.pdf".to_string()),
            create_provisional: true,
            category_id: Some("shopping".to_string()),
            essentiality: Some(Essentiality::NonEssential),
        })
        .await
        .expect("record doc");
    assert!(!doc_res.deduplicated);
    assert!(!doc_res.reconciled);
    assert_eq!(
        doc_res.document.match_status,
        DocumentMatchStatus::Provisional
    );

    // Recording same external_id again deduplicates cleanly
    let dup_doc = store
        .record_document_and_reconcile(&RecordDocumentRequest {
            job_id: None,
            source: "email".to_string(),
            external_id: Some("msg-amazon-1".to_string()),
            vendor: "Amazon EU".to_string(),
            invoice_date: "2026-12-05".to_string(),
            amount_cents: -1499,
            currency: "EUR".to_string(),
            extracted_json: json!({}),
            artifact_path: None,
            create_provisional: true,
            category_id: None,
            essentiality: None,
        })
        .await
        .expect("dup doc");
    assert!(dup_doc.deduplicated);

    // 4. Bank CSV arrives 2 days later with Amazon charge + Continente + 2 identical coffees + salary
    let csv = "\
Data;Descricao;Montante\n\
07-12-2026;COMPRA AMAZON EU LUX;-14,99\n\
06-12-2026;COMPRA CONTINENTE LISBOA;-45,20\n\
06-12-2026;CAFE CENTRAL;-1,50\n\
06-12-2026;CAFE CENTRAL;-1,50\n\
01-12-2026;SALARIO EMPRESA;2.500,00\n";
    let parsed = parse_bank_csv(csv, "millennium", &eu_csv_profile()).expect("parse csv");
    let import1 = store
        .import_bank_csv_rows("millennium", "dec_2026.csv", &parsed)
        .await
        .expect("import 1");
    assert_eq!(import1.import_summary.imported_count, 5);
    assert_eq!(import1.import_summary.duplicate_count, 0);
    // Amazon provisional entry upgraded to reconciled instead of creating a duplicate!
    assert_eq!(import1.reconciled_count, 1);
    // Continente classified by rule; 2 coffees await AI classification
    assert_eq!(import1.classified_count, 1);
    assert_eq!(import1.unclassified_entry_ids.len(), 2);

    // Re-uploading the exact same CSV imports 0 new rows and skips all 5 duplicates!
    let import2 = store
        .import_bank_csv_rows("millennium", "dec_2026.csv", &parsed)
        .await
        .expect("import 2");
    assert_eq!(import2.import_summary.imported_count, 0);
    assert_eq!(import2.import_summary.duplicate_count, 5);

    // Verify canonical ledger has exactly 5 entries (NO double-counted Amazon 14.99!)
    let entries = store
        .list_ledger_entries(&LedgerQueryFilter {
            year_month: Some("2026-12".to_string()),
            ..Default::default()
        })
        .await
        .expect("list entries");
    assert_eq!(entries.len(), 5);

    let amz = entries
        .iter()
        .find(|e| e.amount_cents == -1499)
        .expect("amazon entry");
    assert_eq!(amz.status, LedgerEntryStatus::Reconciled);
    assert_eq!(amz.account_id.as_deref(), Some("millennium"));
    assert_eq!(amz.document_count, 1);

    let cont = entries
        .iter()
        .find(|e| e.amount_cents == -4520)
        .expect("continente entry");
    assert_eq!(cont.merchant_name, "Continente");
    assert_eq!(cont.category_id.as_deref(), Some("groceries"));
    assert_eq!(cont.essentiality, Essentiality::Essential);
    assert_eq!(cont.classification_source, ClassificationSource::Rule);
}

#[tokio::test]
async fn bank_first_reconciliation_many_to_one_sessions_and_deduped_budget_alerts() {
    let store = SqliteStore::connect_in_memory().await.expect("sqlite");
    store
        .create_account(&CreateAccountRequest {
            id: Some("card".to_string()),
            name: "Main Card".to_string(),
            account_type: "debit_card".to_string(),
            institution: "Bank".to_string(),
            currency: "EUR".to_string(),
            csv_profile: Some(eu_csv_profile()),
        })
        .await
        .unwrap();

    // Non-essential monthly budget: 100.00 EUR (warn at 80%, alert at 100%)
    store
        .upsert_budget(&UpsertBudgetRequest {
            id: Some("non_essential_cap".to_string()),
            name: "Monthly Non-Essentials".to_string(),
            scope_type: "essentiality".to_string(),
            scope_value: "non_essential".to_string(),
            monthly_limit_cents: 10_000,
            warn_threshold_pct: 80,
            alert_threshold_pct: 100,
            enabled: true,
        })
        .await
        .unwrap();

    // Import bank CSV with an 85.00 EUR restaurant charge and a 20.00 EUR BMW consolidated bill
    let csv = "\
Data;Descricao;Montante\n\
10-12-2026;RESTAURANTE LISBOA;-85,00\n\
31-12-2026;BMW PUBLIC CHARGING;-20,00\n";
    let rows = parse_bank_csv(csv, "card", &eu_csv_profile()).unwrap();
    store
        .import_bank_csv_rows("card", "dec.csv", &rows)
        .await
        .unwrap();

    let entries = store
        .list_ledger_entries(&LedgerQueryFilter::default())
        .await
        .unwrap();
    let bmw_entry = entries
        .iter()
        .find(|e| e.amount_cents == -2000)
        .expect("bmw entry");
    // Classify BMW as essential EV transport (manual)
    store
        .update_ledger_entry(
            &bmw_entry.id,
            &UpdateLedgerEntryRequest {
                category_id: Some("ev_transport".to_string()),
                essentiality: Some(Essentiality::Essential),
                kind: Some(EntryKind::Expense),
                ..Default::default()
            },
        )
        .await
        .unwrap();

    // Attach TWO non-provisional session receipts many-to-one to the single month-end BMW charge!
    let s1 = store
        .record_document_and_reconcile(&RecordDocumentRequest {
            job_id: None,
            source: "email".to_string(),
            external_id: Some("bmw-s1".to_string()),
            vendor: "BMW Public Charging".to_string(),
            invoice_date: "2026-12-05".to_string(),
            amount_cents: -939,
            currency: "EUR".to_string(),
            extracted_json: json!({ "kwh": "23.66" }),
            artifact_path: None,
            create_provisional: false,
            category_id: None,
            essentiality: None,
        })
        .await
        .unwrap();
    let s2 = store
        .record_document_and_reconcile(&RecordDocumentRequest {
            job_id: None,
            source: "email".to_string(),
            external_id: Some("bmw-s2".to_string()),
            vendor: "BMW Public Charging".to_string(),
            invoice_date: "2026-12-18".to_string(),
            amount_cents: -1061,
            currency: "EUR".to_string(),
            extracted_json: json!({ "kwh": "26.10" }),
            artifact_path: None,
            create_provisional: false,
            category_id: None,
            essentiality: None,
        })
        .await
        .unwrap();
    store
        .link_document_to_entry(&s1.document.id, &bmw_entry.id)
        .await
        .unwrap();
    store
        .link_document_to_entry(&s2.document.id, &bmw_entry.id)
        .await
        .unwrap();
    let updated_bmw = store
        .get_ledger_entry(&bmw_entry.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated_bmw.status, LedgerEntryStatus::Reconciled);
    assert_eq!(updated_bmw.document_count, 2);

    // Check monthly summary: essential = 20.00 EUR, non_essential = 85.00 EUR (85% of 100 EUR!)
    let summary = store.monthly_summary("2026-12").await.unwrap();
    assert_eq!(summary.essential_cents, 2000);
    assert_eq!(summary.non_essential_cents, 8500);

    // First alert evaluation emits the 80% warning once
    let alerts1 = store
        .evaluate_and_record_budget_alerts("2026-12")
        .await
        .unwrap();
    assert_eq!(alerts1.len(), 1);
    assert_eq!(alerts1[0].threshold_pct, 80);

    // Re-evaluating immediately emits 0 duplicate alerts!
    let alerts2 = store
        .evaluate_and_record_budget_alerts("2026-12")
        .await
        .unwrap();
    assert!(alerts2.is_empty());

    // Now add another 25.00 EUR non-essential spend -> crosses 100% threshold!
    let csv2 = "Data;Descricao;Montante\n15-12-2026;CINEMA NOS;-25,00\n";
    let rows2 = parse_bank_csv(csv2, "card", &eu_csv_profile()).unwrap();
    store
        .import_bank_csv_rows("card", "dec2.csv", &rows2)
        .await
        .unwrap();

    let alerts3 = store
        .evaluate_and_record_budget_alerts("2026-12")
        .await
        .unwrap();
    assert_eq!(alerts3.len(), 1);
    assert_eq!(alerts3[0].threshold_pct, 100);
    assert_eq!(alerts3[0].spent_cents, 11_000);
}
