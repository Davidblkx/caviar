//! End-to-end pipelines: real SQLite and engine, every built-in node, and `wiremock`
//! standing in for the Proton sidecar, OpenRouter and Telegram. All data is synthetic.

mod common;

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use caviar_core::node::NodeRegistry;
use caviar_nodes::external::{OpenRouter, Request, Telegram};
use caviar_nodes::files::{Backup, CsvReader, PdfReader, PdfTextExtractor};
use caviar_nodes::proton::{ProtonMailDownload, ProtonMailReader};
use caviar_protocol::finance::{InvoiceQuery, LedgerQuery};
use caviar_protocol::jobs::HistoryStatus;
use caviar_storage::jobs::JobFilter;
use common::{Harness, http, node};
use serde_json::{Value, json};
use uuid::Uuid;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const BOT_TOKEN: &str = "123:synthetic";

struct FakePdf;

#[async_trait]
impl PdfTextExtractor for FakePdf {
    async fn extract(&self, _: &Path) -> Result<String, String> {
        Ok("EDP Comercial\nFatura FT 2026/0042\nTotal a pagar: 45,99 EUR\n\x0c".into())
    }
}

/// Every built-in node, with external services pointed at `mock`.
async fn harness(mock: &MockServer) -> Harness {
    let uri = mock.uri();
    let h = Harness::new(|r: &mut NodeRegistry| {
        let client = http();
        caviar_nodes::register_flow_and_human_nodes(r).unwrap();
        caviar_nodes::register_domain_nodes(r).unwrap();
        r.register(Arc::new(ProtonMailReader::new(client.clone())))
            .unwrap();
        r.register(Arc::new(ProtonMailDownload::new(client.clone())))
            .unwrap();
        r.register(Arc::new(PdfReader::new(Arc::new(FakePdf))))
            .unwrap();
        r.register(Arc::new(CsvReader)).unwrap();
        r.register(Arc::new(Backup)).unwrap();
        r.register(Arc::new(OpenRouter::new(client.clone())))
            .unwrap();
        r.register(Arc::new(Telegram::with_api_base(client.clone(), &uri)))
            .unwrap();
        r.register(Arc::new(Request::new(client))).unwrap();
    })
    .await;
    h.set_config(json!({ "nodes": {
        "proton": { "sidecar_url": uri },
        "openrouter": { "api_key": "sk-synthetic", "base_url": uri, "default_model": "test/model" },
        "telegram": { "bot_token": BOT_TOKEN, "default_chat_id": "1001" },
    } }))
    .await;
    h
}

fn llm_reply(content: &Value) -> ResponseTemplate {
    let text = format!("```json\n{content}\n```");
    ResponseTemplate::new(200).set_body_json(json!({
        "model": "test/model",
        "choices": [{ "message": { "role": "assistant", "content": text } }],
    }))
}

fn telegram_ok() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "ok": true, "result": { "message_id": 1 } }))
}

async fn telegram_texts(mock: &MockServer) -> Vec<String> {
    mock.received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path().ends_with("/sendMessage"))
        .map(|r| {
            r.body_json::<Value>().unwrap()["text"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

async fn assert_all_archived(h: &Harness, workflows: &[Uuid]) {
    let live = h.jobs.list(&JobFilter::default()).await.unwrap();
    assert!(
        live.is_empty(),
        "live jobs left: {:?}",
        live.iter()
            .map(|j| (&j.workflow_name, j.status, &j.last_error))
            .collect::<Vec<_>>()
    );
    for wf in workflows {
        for record in h.history_of(*wf).await {
            assert_eq!(
                record.status,
                HistoryStatus::Completed,
                "{}: {:?}",
                record.workflow_name,
                record.last_error
            );
        }
    }
}

// 1
#[tokio::test]
async fn email_invoice_pipeline() {
    let mock = MockServer::start().await;
    let h = harness(&mock).await;
    let finance = &h.engine.domain().finance;
    let energy = finance
        .create_category(from_value(json!({ "name": "Energy" })))
        .await
        .unwrap();
    finance
        .create_mapping(from_value(json!({ "provider_pattern": "edp", "match_mode": "contains", "category_id": energy.id })))
        .await
        .unwrap();

    let pdf_bytes = b"%PDF-1.4 synthetic invoice".to_vec();
    Mock::given(method("POST"))
        .and(path("/messages/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "uid_validity": 1,
            "messages": [{
                "uid": 42, "message_id": "<ft-2026-0042@edp.example>", "from": "faturas@edp.example",
                "subject": "A sua fatura", "date": "2026-01-10T09:00:00Z", "body_text": "Segue a fatura.",
                "attachments": [
                    { "index": 0, "filename": "fatura.pdf", "content_type": "application/pdf", "size_bytes": pdf_bytes.len() },
                    { "index": 1, "filename": "logo.png", "content_type": "image/png", "size_bytes": 3 }
                ]
            }]
        })))
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/messages/42/attachments/0"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(pdf_bytes.clone()))
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(body_string_contains("Total a pagar"))
        .respond_with(llm_reply(&json!({
            "provider": "EDP Comercial", "total": "45,99", "reference": "FT 2026/0042",
            "invoice_date": "2026-01-10", "due_date": "2026-01-25"
        })))
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/bot{BOT_TOKEN}/sendMessage")))
        .respond_with(telegram_ok())
        .expect(1)
        .mount(&mock)
        .await;

    let process = h
        .workflow(
            "process_invoice",
            &["custom.email_received"],
            vec![
                node(
                    "download",
                    "proton_mail_download",
                    json!({ "uid": "{{$input.item.uid}}", "attachments": "{{$input.item.attachments}}", "extensions": [".pdf"] }),
                    &[("ok", "pdf")],
                ),
                node("pdf", "pdf_reader", json!({}), &[("ok", "llm")]),
                node(
                    "llm",
                    "openrouter",
                    json!({
                        "system_prompt": "Extract provider, total, reference, invoice_date and due_date as JSON.",
                        "prompt": "{{pdf.full_text}}",
                        "expect_json": true
                    }),
                    &[("ok", "shape")],
                ),
                node(
                    "shape",
                    "transform",
                    json!({ "eval_expressions": true, "fields": { "amount_cents": "to_cents($parsed.total)" } }),
                    &[("ok", "keep")],
                ),
                node("keep", "backup", json!({}), &[("ok", "invoice")]),
                node(
                    "invoice",
                    "finance_create_invoice",
                    json!({
                        "provider": "{{llm.parsed.provider}}",
                        "amount_cents": "{{shape.amount_cents}}",
                        "reference": "{{llm.parsed.reference}}",
                        "invoice_date": "{{llm.parsed.invoice_date}}",
                        "due_date": "{{llm.parsed.due_date}}",
                        "file_ids": "{{keep.file_ids}}"
                    }),
                    &[("ok", "notify")],
                ),
                node(
                    "notify",
                    "telegram",
                    json!({ "text": "New invoice: {{invoice.provider}}, {{invoice.amount_cents}} cents, due {{invoice.due_date}}" }),
                    &[],
                ),
            ],
        )
        .await;
    let poll = h
        .workflow(
            "poll_emails",
            &[],
            vec![
                node("read", "proton_mail_reader", json!({ "require_pdf": true }), &[("ok", "dedup")]),
                node(
                    "dedup",
                    "deduplicate",
                    json!({ "scope": "proton-invoices", "items": "{{read.messages}}", "key_path": "message_id" }),
                    &[("has_new", "emit")],
                ),
                node(
                    "emit",
                    "emit_event",
                    json!({ "events": "custom.email_received", "data": "{{dedup.items}}", "split_array": true }),
                    &[],
                ),
            ],
        )
        .await;

    h.run(poll, json!({})).await;
    h.run(poll, json!({})).await;

    let invoices = finance
        .list_invoices(&InvoiceQuery::default())
        .await
        .unwrap();
    assert_eq!(invoices.len(), 1, "the second poll found nothing new");
    let invoice = &invoices[0];
    assert_eq!(
        (invoice.provider.as_str(), invoice.amount_cents),
        ("EDP Comercial", 4599)
    );
    assert_eq!(invoice.reference.as_deref(), Some("FT 2026/0042"));
    assert_eq!(invoice.due_date.to_string(), "2026-01-25");
    assert_eq!(
        invoice.category_id,
        Some(energy.id),
        "category auto-mapped from the provider"
    );
    assert_eq!(invoice.file_ids.len(), 1);
    let (stored, bytes) = h
        .services
        .files
        .read_bytes(invoice.file_ids[0])
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (stored.original_filename.as_str(), bytes),
        ("fatura.pdf", pdf_bytes)
    );

    assert_eq!(
        telegram_texts(&mock).await,
        ["New invoice: EDP Comercial, 4599 cents, due 2026-01-25"]
    );
    let polls = h.history_of(poll).await;
    assert_eq!(polls.len(), 2);
    let mut dedup_branches = Vec::new();
    for record in &polls {
        dedup_branches.push(h.branch(record.id, "dedup").await);
    }
    dedup_branches.sort();
    assert_eq!(dedup_branches, ["empty", "has_new"]);
    let processed = h.history_of(process).await;
    assert_eq!(processed.len(), 1);
    assert!(
        polls
            .iter()
            .any(|p| p.correlation_id == processed[0].correlation_id),
        "the invoice job belongs to the poll that emitted it"
    );
    assert_all_archived(&h, &[poll, process]).await;
    mock.verify().await;
}

// 2
#[tokio::test]
async fn bank_csv_import_with_budget_alert() {
    let mock = MockServer::start().await;
    let h = harness(&mock).await;
    let finance = &h.engine.domain().finance;
    let groceries = finance
        .create_category(from_value(json!({ "name": "Groceries" })))
        .await
        .unwrap();
    finance
        .create_mapping(from_value(json!({ "provider_pattern": "continente", "match_mode": "contains", "category_id": groceries.id })))
        .await
        .unwrap();
    let account = finance
        .create_account(from_value(
            json!({ "name": "Main account", "bank": "Synthetic Bank" }),
        ))
        .await
        .unwrap();
    let ctx = caviar_core::domain::MutationCtx::api();
    finance
        .create_budget(
            from_value(json!({ "name": "Groceries", "amount_cents": 10000, "frequency": "monthly", "category_ids": [groceries.id] })),
            &ctx,
        )
        .await
        .unwrap();

    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(llm_reply(&json!({ "category_id": groceries.id })))
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/bot{BOT_TOKEN}/sendMessage")))
        .respond_with(telegram_ok())
        .mount(&mock)
        .await;

    let row_wf = h
        .workflow(
            "import_row",
            &["custom.csv_row"],
            vec![
                node(
                    "shape",
                    "transform",
                    json!({ "eval_expressions": true, "fields": { "amount_cents": "to_cents($input.item.Debito)" } }),
                    &[("ok", "lookup")],
                ),
                node(
                    "lookup",
                    "finance_lookup_category",
                    json!({ "provider": "{{$input.item.Descricao}}" }),
                    &[("matched", "known"), ("unmatched", "llm")],
                ),
                node("known", "transform", json!({ "fields": { "category_id": "{{lookup.category_id}}" } }), &[("ok", "create")]),
                node(
                    "llm",
                    "openrouter",
                    json!({ "prompt": "Pick a category id for: {{$input.item.Descricao}}", "expect_json": true }),
                    &[("ok", "suggested")],
                ),
                node("suggested", "transform", json!({ "fields": { "category_id": "{{llm.parsed.category_id}}" } }), &[("ok", "create")]),
                node(
                    "create",
                    "finance_create_ledger_row",
                    json!({
                        "kind": "expense",
                        "amount_cents": "{{shape.amount_cents}}",
                        "account_id": "{{$input.context.account_id}}",
                        "date": "{{$input.item.Data}}",
                        "description": "{{$input.item.Descricao}}",
                        "category_id": "{{$category_id}}",
                        "external_fingerprint": "{{$input.item.Ref}}"
                    }),
                    &[("created", "budget")],
                ),
                node("budget", "finance_budget_status", json!({ "threshold_percent": 80 }), &[("ok", "check")]),
                node(
                    "check",
                    "switch",
                    json!({ "cases": [{ "key": "alert", "expr": "$has_alerts == true" }] }),
                    &[("alert", "notify")],
                ),
                node(
                    "notify",
                    "telegram",
                    json!({ "text": "Budget alert: {{budget.over_threshold.0.budget.name}} at {{budget.over_threshold.0.spent_cents}} cents" }),
                    &[],
                ),
            ],
        )
        .await;
    let import = h
        .workflow(
            "import_csv",
            &[],
            vec![
                node(
                    "upload",
                    "file_upload",
                    json!({ "title": "Bank export", "message": "Upload the CSV", "accepted_extensions": [".csv"] }),
                    &[("uploaded", "parse")],
                ),
                node("parse", "csv_reader", json!({ "delimiter": ";" }), &[("ok", "emit")]),
                node(
                    "emit",
                    "emit_event",
                    json!({ "events": "custom.csv_row", "data": "{{parse.rows}}", "split_array": true,
                            "context": { "account_id": "{{$input.account_id}}" } }),
                    &[],
                ),
            ],
        )
        .await;

    let today = h.config.today().await;
    let csv = format!(
        "\u{feff}Data;Descricao;Debito;Ref\n\
         {today};\"Continente Hipermercado, Lisboa\";45,99;TX-0001\n\
         {today};Mercearia da Esquina;40,00;TX-0002\n"
    );
    let import_once = |csv: String| {
        let h = &h;
        async move {
            let job = h.run(import, json!({ "account_id": account.id })).await;
            h.workspaces
                .open_job(job)
                .write_bytes("uploads/extrato.csv", csv.as_bytes())
                .await
                .unwrap();
            h.resume(job, json!({ "files": [{ "filename": "extrato.csv", "rel_path": "uploads/extrato.csv", "size_bytes": csv.len() }] }))
                .await;
            job
        }
    };

    import_once(csv.clone()).await;
    let rows = finance.list_ledger(&LedgerQuery::default()).await.unwrap();
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert_eq!(row.category_id, Some(groceries.id), "{}", row.description);
        assert_eq!(row.account_id, account.id);
    }
    assert_eq!(rows.iter().map(|r| r.amount_cents).sum::<i64>(), 8599);
    // Only the unknown merchant needed the LLM.
    let prompts: Vec<String> = mock
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/chat/completions")
        .map(|r| String::from_utf8_lossy(&r.body).into_owned())
        .collect();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("Mercearia da Esquina"));
    // 45,99 alone is under 80 %; both rows (85,99 of 100,00) cross it once.
    assert_eq!(
        telegram_texts(&mock).await,
        ["Budget alert: Groceries at 8599 cents"]
    );

    import_once(csv).await;
    assert_eq!(
        finance
            .list_ledger(&LedgerQuery::default())
            .await
            .unwrap()
            .len(),
        2
    );
    let runs = h.history_of(row_wf).await;
    assert_eq!(runs.len(), 4);
    let mut branches = Vec::new();
    for record in &runs {
        branches.push(h.branch(record.id, "create").await);
    }
    branches.sort();
    assert_eq!(branches, ["created", "created", "duplicate", "duplicate"]);
    assert_eq!(
        telegram_texts(&mock).await.len(),
        1,
        "no new alert for duplicates"
    );
    assert_all_archived(&h, &[import, row_wf]).await;
}

#[test]
fn default_registry_has_every_builtin_node() {
    let registry = caviar_nodes::build_default_registry(http()).unwrap();
    let mut keys: Vec<String> = registry.all_metadata().into_iter().map(|m| m.key).collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "await_input",
            "await_validation",
            "backup",
            "csv_reader",
            "deduplicate",
            "delay",
            "emit_event",
            "end",
            "file_upload",
            "finance_budget_status",
            "finance_consolidate_invoice",
            "finance_create_invoice",
            "finance_create_ledger_row",
            "finance_find_invoices",
            "finance_find_ledger_rows",
            "finance_list_categories",
            "finance_lookup_category",
            "finance_update_invoice",
            "for_each",
            "gemini",
            "gemini_decision",
            "invoke_workflow",
            "merge",
            "notify",
            "openrouter",
            "package_create",
            "package_find",
            "package_update",
            "pdf_reader",
            "proton_mail_download",
            "proton_mail_reader",
            "request",
            "sql_query",
            "start",
            "switch",
            "telegram",
            "tickets_add_ticket",
            "tickets_create_event",
            "tickets_find_events",
            "tickets_update_event",
            "transform",
        ]
    );
    // Registering a set twice is refused.
    let mut again = caviar_nodes::build_default_registry(http()).unwrap();
    assert!(caviar_nodes::register_domain_nodes(&mut again).is_err());
}
