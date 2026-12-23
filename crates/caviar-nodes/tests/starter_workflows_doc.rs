//! Verifies that every starter workflow JSON documented in `docs/workflows/README.md`
//! deserializes as `WorkflowInput` and passes static DAG validation cleanly, and runs the
//! bank and card statement importers on synthetic data.

mod common;

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use caviar_core::events::EventCatalog;
use caviar_core::workflow::{WorkflowDefinition, validate_workflow};
use caviar_nodes::build_default_registry;
use caviar_nodes::external::OpenRouter;
use caviar_nodes::files::{CsvReader, PdfReader, PdfTextExtractor};
use caviar_nodes::gemini::Gemini;
use caviar_protocol::finance::{AccountInput, LedgerKind, LedgerQuery};
use caviar_protocol::workflows::WorkflowInput;
use common::{Harness, http, rr};
use serde_json::{Value, json};
use uuid::Uuid;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn extract_json_blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut in_json = false;
    let mut current = String::new();
    for line in markdown.lines() {
        if !in_json && line.trim() == "```json" {
            in_json = true;
            current.clear();
        } else if in_json && line.trim() == "```" {
            in_json = false;
            blocks.push(std::mem::take(&mut current));
        } else if in_json {
            current.push_str(line);
            current.push('\n');
        }
    }
    blocks
}

fn doc_blocks() -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/workflows/README.md");
    let doc = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    extract_json_blocks(&doc)
}

#[test]
fn documented_starter_workflows_are_valid() {
    let blocks = doc_blocks();
    assert_eq!(
        blocks.len(),
        8,
        "expected 8 workflow JSON examples in docs/workflows/README.md"
    );

    let registry = build_default_registry(common::http()).expect("registry builds");
    let catalog = EventCatalog::new();

    for (index, raw) in blocks.iter().enumerate() {
        let input: WorkflowInput = serde_json::from_str(raw)
            .unwrap_or_else(|e| panic!("workflow example #{index} is invalid JSON: {e}"));
        let definition: WorkflowDefinition = serde_json::to_value(&input.definition)
            .and_then(serde_json::from_value)
            .unwrap_or_else(|e| panic!("workflow `{}` definition failed: {e}", input.name));
        let issues = validate_workflow(
            &definition,
            input.cron.as_deref(),
            &input.subscribed_events,
            &registry,
            &catalog,
        );
        assert!(
            issues.is_ok(),
            "workflow `{}` failed validation: {:?}",
            input.name,
            issues.unwrap_err()
        );
    }
}

struct FakePdf;

#[async_trait]
impl PdfTextExtractor for FakePdf {
    async fn extract(&self, _: &Path) -> Result<String, String> {
        Ok("SYNTHETIC CARD STATEMENT 2026-05\n".into())
    }
}

async fn harness(mock: &MockServer) -> Harness {
    let uri = mock.uri();
    let h = Harness::new(|r| {
        caviar_nodes::register_flow_and_human_nodes(r).unwrap();
        caviar_nodes::register_domain_nodes(r).unwrap();
        r.register(Arc::new(CsvReader)).unwrap();
        r.register(Arc::new(PdfReader::new(Arc::new(FakePdf))))
            .unwrap();
        r.register(Arc::new(OpenRouter::new(http()))).unwrap();
        r.register(Arc::new(Gemini::with_base_url(http(), uri.clone())))
            .unwrap();
    })
    .await;
    h.set_config(json!({ "nodes": {
        "openrouter": { "api_key": "sk-synthetic", "base_url": uri },
        "gemini": { "api_key": "synthetic", "default_model": "gemini-test" },
    } }))
    .await;
    h
}

/// Installs the documented workflow called `name` with `account` filled in.
async fn install(h: &Harness, name: &str, account: Uuid) -> Uuid {
    let input = doc_blocks()
        .iter()
        .map(|raw| {
            let raw = raw
                .replace("REPLACE_WITH_ACCOUNT_UUID", &account.to_string())
                .replace("REPLACE_WITH_CARD_ACCOUNT_UUID", &account.to_string());
            serde_json::from_str::<WorkflowInput>(&raw).unwrap()
        })
        .find(|w| w.name == name)
        .unwrap_or_else(|| panic!("`{name}` is documented"));
    let definition: WorkflowDefinition =
        serde_json::from_value(serde_json::to_value(&input.definition).unwrap()).unwrap();
    let events: Vec<&str> = input.subscribed_events.iter().map(String::as_str).collect();
    h.workflow(name, &events, definition.nodes.into_values().collect())
        .await
}

/// Runs `workflow` with one uploaded file, and every job it starts.
async fn run_with_file(h: &Harness, workflow: Uuid, file: &str, bytes: &[u8]) {
    let job = h
        .engine
        .trigger_manual(workflow, &rr(json!({})))
        .await
        .unwrap()
        .id;
    h.workspaces
        .open_job(job)
        .write_bytes(file, bytes)
        .await
        .unwrap();
    h.engine.run_until_idle().await.unwrap();
    h.history(job).await;
}

async fn account(h: &Harness, name: &str) -> Uuid {
    let input: AccountInput = serde_json::from_value(json!({ "name": name })).unwrap();
    let finance = &h.engine.domain().finance;
    finance.create_account(input).await.unwrap().id
}

/// `(description, kind, cents)` of every ledger row, sorted.
async fn ledger(h: &Harness) -> Vec<(String, LedgerKind, i64)> {
    let finance = &h.engine.domain().finance;
    let rows = finance.list_ledger(&LedgerQuery::default()).await.unwrap();
    let mut rows: Vec<_> = rows
        .into_iter()
        .map(|r| (r.description, r.kind, r.amount_cents))
        .collect();
    rows.sort_by(|a, b| (&a.0, a.2).cmp(&(&b.0, b.2)));
    rows
}

fn row(description: &str, kind: LedgerKind, cents: i64) -> (String, LedgerKind, i64) {
    (description.to_owned(), kind, cents)
}

#[tokio::test]
async fn documented_bank_csv_import_runs() {
    let mock = MockServer::start().await;
    let reply = json!({ "merchant": "Synthetic" }).to_string();
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "model": "test/model",
            "choices": [{ "message": { "role": "assistant", "content": reply } }],
        })))
        .mount(&mock)
        .await;
    let h = harness(&mock).await;
    let bank = account(&h, "Bank").await;
    let importer = install(&h, "Bank CSV Importer", bank).await;
    install(&h, "Bank CSV Row Processor", bank).await;

    let header = "Date;Description;Amount;TransactionId\n";
    let first = "2026-05-02;Groceries;-60,00;T1\n2026-05-03;Salary;1.500,00;T2\n";
    let second = "2026-05-04;CREDIT CARD PAYMENT Visa;-840,00;T3\n\
                  2026-05-05;Own transfer from savings;200,00;T4\n";
    let csv = format!("{header}{first}{second}");
    run_with_file(&h, importer, "uploads/may.csv", csv.as_bytes()).await;
    let expected = [
        row("CREDIT CARD PAYMENT Visa", LedgerKind::TransferOut, 84000),
        row("Groceries", LedgerKind::Expense, 6000),
        row("Own transfer from savings", LedgerKind::TransferIn, 20000),
        row("Salary", LedgerKind::Income, 150000),
    ];
    assert_eq!(ledger(&h).await, expected);

    // An export that overlaps, with its rows at other positions, adds only the new one.
    let csv = format!("{header}{second}2026-05-06;Bakery;-1,20;T5\n");
    run_with_file(&h, importer, "uploads/late-may.csv", csv.as_bytes()).await;
    let rows = ledger(&h).await;
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0], row("Bakery", LedgerKind::Expense, 120));
}

#[tokio::test]
async fn documented_card_statement_import_runs() {
    let mock = MockServer::start().await;
    let tx = |date: &str, description: &str, cents: i64, kind: &str, occurrence: i64| {
        json!({ "date": date, "description": description, "merchant": null,
                "amount_cents": cents, "kind": kind, "occurrence": occurrence })
    };
    let statement: Value = json!({ "statement_month": "2026-05", "transactions": [
        tx("2026-05-02", "SHOP 1", 6000, "expense", 1),
        tx("2026-05-03", "COFFEE", 120, "expense", 1),
        tx("2026-05-03", "COFFEE", 120, "expense", 2),
        tx("2026-05-04", "SHOP 1 REFUND", 500, "income", 1),
        tx("2026-05-05", "PAYMENT RECEIVED", 84000, "transfer_in", 1),
    ] });
    Mock::given(method("POST"))
        .and(path("/models/gemini-test:generateContent"))
        .and(body_string_contains("SYNTHETIC CARD STATEMENT"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "candidates": [{ "finishReason": "STOP",
                             "content": { "parts": [{ "text": statement.to_string() }] } }],
        })))
        .expect(2)
        .mount(&mock)
        .await;
    let h = harness(&mock).await;
    let card = account(&h, "Visa Card").await;
    let importer = install(&h, "Card Statement Importer", card).await;
    install(&h, "Card Statement Transaction Processor", card).await;

    // The second import of the same statement adds nothing.
    for _ in 0..2 {
        run_with_file(&h, importer, "uploads/may.pdf", b"%PDF-1.4 synthetic").await;
        assert_eq!(
            ledger(&h).await,
            [
                row("COFFEE", LedgerKind::Expense, 120),
                row("COFFEE", LedgerKind::Expense, 120),
                row("PAYMENT RECEIVED", LedgerKind::TransferIn, 84000),
                row("SHOP 1", LedgerKind::Expense, 6000),
                row("SHOP 1 REFUND", LedgerKind::Income, 500),
            ]
        );
    }
}
