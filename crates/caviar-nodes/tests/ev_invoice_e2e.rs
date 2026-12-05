//! End-to-end integration test for the MVP EV charging invoice pipeline:
//! `protonmail_imap` -> `pdf_parser` (`pdftotext`) -> `ev_invoice_extractor`
//! -> `telegram_sender` (`wiremock`) -> `cleanup`.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use caviar_core::{
    RetryPolicy, TriggerScheduler, WorkerConfig, Workflow, WorkflowEngine, WorkflowRegistry,
    WorkflowStore, WorkspaceManager,
};
use caviar_nodes::{
    CleanupNode, EvInvoiceExtractorConfig, EvInvoiceExtractorNode, ImapError, ImapFetchBatch,
    ImapFetcher, PdfParserConfig, PdfParserNode, ProtonMailImapConfig, ProtonMailImapTrigger,
    RawImapMessage, TOPIC_EV_CHARGING_INVOICE, TelegramSenderConfig, TelegramSenderNode,
};
use caviar_protocol::HistoryStatus;
use caviar_storage::SqliteStore;
use serde_json::json;
use tempfile::TempDir;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct MockImapFetcher {
    batch: ImapFetchBatch,
}

#[async_trait]
impl ImapFetcher for MockImapFetcher {
    async fn fetch_matching(
        &self,
        _folder: &str,
        _query: &str,
    ) -> Result<ImapFetchBatch, ImapError> {
        Ok(self.batch.clone())
    }
}

fn build_synthetic_invoice_pdf(lines: &[&str]) -> Vec<u8> {
    let mut content = String::from("BT\n/F1 12 Tf\n72 720 Td\n");
    for (idx, line) in lines.iter().enumerate() {
        let escaped = line
            .replace('\\', "\\\\")
            .replace('(', "\\(")
            .replace(')', "\\)");
        if idx > 0 {
            content.push_str("0 -18 Td\n");
        }
        content.push_str(&format!("({escaped}) Tj\n"));
    }
    content.push_str("ET\n");

    let objects = [
        "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
        "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_string(),
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n".to_string(),
        format!(
            "4 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n",
            content.len(),
            content
        ),
        "5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_string(),
    ];

    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = Vec::with_capacity(objects.len());
    for obj in &objects {
        offsets.push(pdf.len());
        pdf.extend_from_slice(obj.as_bytes());
    }

    let xref_offset = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn build_multipart_invoice_email(
    message_id: &str,
    sender: &str,
    subject: &str,
    pdf: &[u8],
) -> Vec<u8> {
    let encoded_pdf = base64_encode(pdf);
    format!(
        "From: EV Billing <{sender}>\r\n\
         To: user@proton.me\r\n\
         Subject: {subject}\r\n\
         Date: Sat, 05 Dec 2026 19:00:00 +0000\r\n\
         Message-ID: <{message_id}>\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"CAVIAR_BOUNDARY\"\r\n\
         \r\n\
         --CAVIAR_BOUNDARY\r\n\
         Content-Type: text/plain; charset=\"utf-8\"\r\n\
         \r\n\
         Your EV charging invoice is attached.\r\n\
         --CAVIAR_BOUNDARY\r\n\
         Content-Type: application/pdf; name=\"charge_invoice.pdf\"\r\n\
         Content-Disposition: attachment; filename=\"charge_invoice.pdf\"\r\n\
         Content-Transfer-Encoding: base64\r\n\
         \r\n\
         {encoded_pdf}\r\n\
         --CAVIAR_BOUNDARY--\r\n"
    )
    .into_bytes()
}

fn test_worker_config() -> WorkerConfig {
    WorkerConfig {
        max_concurrent_jobs: 2,
        poll_interval_secs: 1,
        default_max_attempts: 4,
        shutdown_timeout_secs: 5,
    }
}

#[tokio::test]
async fn ev_charging_invoice_end_to_end_pipeline() {
    let temp = TempDir::new().expect("temp dir");
    let store = Arc::new(SqliteStore::connect_in_memory().await.expect("sqlite"));
    let workspaces = Arc::new(WorkspaceManager::new(temp.path().join("workspace")));

    let telegram_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/botE2E_TOKEN/sendMessage"))
        .and(body_partial_json(json!({
            "chat_id": "999888",
            "parse_mode": "HTML"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ok": true,
            "result": { "message_id": 7701 }
        })))
        .expect(1)
        .mount(&telegram_server)
        .await;

    let mut registry = WorkflowRegistry::new();
    registry
        .register(
            Workflow::new("ev_charging_invoice", TOPIC_EV_CHARGING_INVOICE)
                .add_step(Arc::new(PdfParserNode::from_config(
                    PdfParserConfig::default(),
                )))
                .add_step(Arc::new(
                    EvInvoiceExtractorNode::from_config(EvInvoiceExtractorConfig::default())
                        .expect("extractor"),
                ))
                .add_step(Arc::new(
                    TelegramSenderNode::from_config(TelegramSenderConfig {
                        api_base_url: telegram_server.uri(),
                        bot_token: "E2E_TOKEN".to_string(),
                        chat_id: "999888".to_string(),
                        timeout_secs: 5,
                    })
                    .expect("telegram"),
                ))
                .add_step(Arc::new(CleanupNode)),
        )
        .expect("register workflow");
    let registry = Arc::new(registry);

    let engine = WorkflowEngine::new(
        store.clone(),
        registry.clone(),
        workspaces.clone(),
        test_worker_config(),
    );

    let invoice_pdf = build_synthetic_invoice_pdf(&[
        "MOBI EV Charging Receipt",
        "Invoice Date: 2026-12-05",
        "Energy Delivered: 32.50 kWh",
        "Total Paid: 14,75 EUR",
    ]);
    let matching_email = build_multipart_invoice_email(
        "ev-inv-2026-12-05@billing.example",
        "billing@evcharge.example",
        "Your EV Charging Invoice #1042",
        &invoice_pdf,
    );
    let unrelated_email = build_multipart_invoice_email(
        "newsletter-1@other.example",
        "news@other.example",
        "Weekly Digest",
        &invoice_pdf,
    );

    let fetcher = Arc::new(MockImapFetcher {
        batch: ImapFetchBatch {
            uid_validity: Some(42),
            messages: vec![
                RawImapMessage {
                    uid: 101,
                    raw_rfc822: unrelated_email,
                },
                RawImapMessage {
                    uid: 102,
                    raw_rfc822: matching_email,
                },
            ],
        },
    });

    let trigger_cfg = ProtonMailImapConfig {
        sender_filter: "billing@evcharge.example".to_string(),
        subject_contains: "Invoice".to_string(),
        topic: TOPIC_EV_CHARGING_INVOICE.to_string(),
        ..Default::default()
    };

    let mut scheduler = TriggerScheduler::new(
        store.clone(),
        registry,
        workspaces.clone(),
        engine.enqueue_notify(),
    );
    scheduler.register(Arc::new(ProtonMailImapTrigger::with_fetcher(
        trigger_cfg,
        fetcher,
    )));

    // First poll enqueues only the matching email
    let report = scheduler
        .run_trigger_now("protonmail_imap")
        .await
        .expect("run trigger");
    assert_eq!(report.jobs_enqueued, 1);
    assert_eq!(report.events_skipped, 1);

    // Second poll deduplicates the already-processed email
    let second_report = scheduler
        .run_trigger_now("protonmail_imap")
        .await
        .expect("second trigger run");
    assert_eq!(second_report.jobs_enqueued, 0);
    assert_eq!(second_report.events_skipped, 2);

    // Run all 4 workflow steps to completion: pdf_parser -> extractor -> telegram -> cleanup
    for _ in 0..4 {
        assert!(engine.process_one_due_job().await.expect("process step"));
    }
    assert!(!engine.process_one_due_job().await.expect("queue drained"));

    // Verify clean queue, removed workspace, and rich history summary
    assert!(store.list_queue_jobs().await.unwrap().is_empty());
    let history = store.list_history(10, 0).await.unwrap();
    assert_eq!(history.len(), 1);
    let entry = &history[0];
    assert_eq!(entry.status, HistoryStatus::Completed);
    assert_eq!(entry.summary["amount"], "14.75");
    assert_eq!(entry.summary["currency"], "EUR");
    assert_eq!(entry.summary["kwh"], "32.50");
    assert_eq!(entry.summary["invoice_date"], "2026-12-05");
    assert_eq!(entry.summary["telegram_message_id"], 7701);
    assert_eq!(entry.node_trace.len(), 4);
    assert!(!workspaces.workspace_dir(entry.id).exists());

    // Inspect exact Telegram request received by wiremock
    let received = telegram_server
        .received_requests()
        .await
        .expect("received requests");
    assert_eq!(received.len(), 1);
    let body: serde_json::Value = serde_json::from_slice(&received[0].body).unwrap();
    let text = body["text"].as_str().unwrap();
    assert!(text.contains("<b>14.75 EUR</b>"));
    assert!(text.contains("32.50 kWh"));
    assert!(text.contains("2026-12-05"));
}

#[tokio::test]
async fn ev_invoice_pipeline_retries_transient_telegram_outage() {
    let temp = TempDir::new().expect("temp dir");
    let store = Arc::new(SqliteStore::connect_in_memory().await.expect("sqlite"));
    let workspaces = Arc::new(WorkspaceManager::new(temp.path().join("workspace")));

    let telegram_server = MockServer::start().await;
    // First call fails with 503, second succeeds with 200
    Mock::given(method("POST"))
        .and(path("/botRETRY_TOKEN/sendMessage"))
        .respond_with(ResponseTemplate::new(503).set_body_string("temporarily down"))
        .up_to_n_times(1)
        .mount(&telegram_server)
        .await;
    Mock::given(method("POST"))
        .and(path("/botRETRY_TOKEN/sendMessage"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ok": true,
            "result": { "message_id": 8802 }
        })))
        .mount(&telegram_server)
        .await;

    let mut registry = WorkflowRegistry::new();
    registry
        .register(
            Workflow::new("ev_charging_invoice", TOPIC_EV_CHARGING_INVOICE)
                .add_step(Arc::new(PdfParserNode::from_config(
                    PdfParserConfig::default(),
                )))
                .add_step(Arc::new(
                    EvInvoiceExtractorNode::from_config(EvInvoiceExtractorConfig::default())
                        .expect("extractor"),
                ))
                .add_step_with_retry(
                    Arc::new(
                        TelegramSenderNode::from_config(TelegramSenderConfig {
                            api_base_url: telegram_server.uri(),
                            bot_token: "RETRY_TOKEN".to_string(),
                            chat_id: "555".to_string(),
                            timeout_secs: 5,
                        })
                        .expect("telegram"),
                    ),
                    RetryPolicy::new(3, Duration::from_millis(10), Duration::from_millis(20)),
                )
                .add_step(Arc::new(CleanupNode)),
        )
        .expect("register");
    let registry = Arc::new(registry);

    let engine = WorkflowEngine::new(
        store.clone(),
        registry.clone(),
        workspaces.clone(),
        test_worker_config(),
    );

    let pdf = build_synthetic_invoice_pdf(&["Total: 9.99 EUR"]);
    let email = build_multipart_invoice_email(
        "ev-retry@billing.example",
        "billing@evcharge.example",
        "EV Receipt",
        &pdf,
    );
    let fetcher = Arc::new(MockImapFetcher {
        batch: ImapFetchBatch {
            uid_validity: Some(7),
            messages: vec![RawImapMessage {
                uid: 1,
                raw_rfc822: email,
            }],
        },
    });

    let mut scheduler =
        TriggerScheduler::new(store.clone(), registry, workspaces, engine.enqueue_notify());
    scheduler.register(Arc::new(ProtonMailImapTrigger::with_fetcher(
        ProtonMailImapConfig::default(),
        fetcher,
    )));
    scheduler.run_trigger_now("protonmail_imap").await.unwrap();

    // pdf_parser -> extractor -> telegram (503 -> waiting_retry)
    assert!(engine.process_one_due_job().await.unwrap());
    assert!(engine.process_one_due_job().await.unwrap());
    assert!(engine.process_one_due_job().await.unwrap());

    tokio::time::sleep(Duration::from_millis(25)).await;

    // telegram retry (200 OK) -> cleanup
    assert!(engine.process_one_due_job().await.unwrap());
    assert!(engine.process_one_due_job().await.unwrap());

    let history = store.list_history(10, 0).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status, HistoryStatus::Completed);
    assert_eq!(history[0].summary["amount"], "9.99");
    assert_eq!(history[0].summary["telegram_message_id"], 8802);
    assert_eq!(history[0].node_trace.len(), 5);
}

#[tokio::test]
async fn ev_invoice_pipeline_via_http_sidecar_deduplicates_before_downloading_pdf() {
    let temp = TempDir::new().expect("temp dir");
    let store = Arc::new(SqliteStore::connect_in_memory().await.expect("sqlite"));
    let workspaces = Arc::new(WorkspaceManager::new(temp.path().join("workspace")));

    let sidecar_server = MockServer::start().await;
    let pdf_bytes = build_synthetic_invoice_pdf(&[
        "Sidecar EV Invoice",
        "Date: 2026-12-05",
        "Energy: 19.5 kWh",
        "Total: 11.20 EUR",
    ]);

    Mock::given(method("POST"))
        .and(path("/messages/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "uid_validity": 99,
            "messages": [
                {
                    "uid": 501,
                    "message_id": "sidecar-msg-1@example.com",
                    "from": "billing@ev.example",
                    "subject": "EV Charging Invoice",
                    "date": "2026-12-05T20:00:00Z",
                    "body_text": "See attached invoice.",
                    "attachments": [
                        {
                            "index": 0,
                            "filename": "sidecar_invoice.pdf",
                            "content_type": "application/pdf",
                            "size_bytes": pdf_bytes.len()
                        }
                    ]
                }
            ]
        })))
        .mount(&sidecar_server)
        .await;

    // Attachment download MUST only be invoked once across two polls (deduped on poll 2!)
    Mock::given(method("GET"))
        .and(path("/messages/501/attachments/0"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/pdf")
                .set_body_bytes(pdf_bytes),
        )
        .expect(1)
        .mount(&sidecar_server)
        .await;

    let telegram_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/botSIDECAR_TG/sendMessage"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ok": true,
            "result": { "message_id": 9901 }
        })))
        .expect(1)
        .mount(&telegram_server)
        .await;

    let mut registry = WorkflowRegistry::new();
    registry
        .register(
            Workflow::new("ev_charging_invoice", TOPIC_EV_CHARGING_INVOICE)
                .add_step(Arc::new(PdfParserNode::from_config(
                    PdfParserConfig::default(),
                )))
                .add_step(Arc::new(
                    EvInvoiceExtractorNode::from_config(EvInvoiceExtractorConfig::default())
                        .expect("extractor"),
                ))
                .add_step(Arc::new(
                    TelegramSenderNode::from_config(TelegramSenderConfig {
                        api_base_url: telegram_server.uri(),
                        bot_token: "SIDECAR_TG".to_string(),
                        chat_id: "123".to_string(),
                        timeout_secs: 5,
                    })
                    .expect("telegram"),
                ))
                .add_step(Arc::new(CleanupNode)),
        )
        .expect("register");
    let registry = Arc::new(registry);

    let engine = WorkflowEngine::new(
        store.clone(),
        registry.clone(),
        workspaces.clone(),
        test_worker_config(),
    );

    let mut scheduler = TriggerScheduler::new(
        store.clone(),
        registry,
        workspaces.clone(),
        engine.enqueue_notify(),
    );
    scheduler.register(Arc::new(ProtonMailImapTrigger::from_config(
        ProtonMailImapConfig {
            sidecar_url: sidecar_server.uri(),
            topic: TOPIC_EV_CHARGING_INVOICE.to_string(),
            ..Default::default()
        },
    )));

    // Poll 1: enqueues & downloads attachment
    let r1 = scheduler.run_trigger_now("protonmail_imap").await.unwrap();
    assert_eq!(r1.jobs_enqueued, 1);

    // Poll 2: deduplicated -> attachment endpoint NOT called a second time
    let r2 = scheduler.run_trigger_now("protonmail_imap").await.unwrap();
    assert_eq!(r2.jobs_enqueued, 0);
    assert_eq!(r2.events_skipped, 1);

    for _ in 0..4 {
        assert!(engine.process_one_due_job().await.unwrap());
    }

    let history = store.list_history(10, 0).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status, HistoryStatus::Completed);
    assert_eq!(history[0].summary["amount"], "11.20");
    assert_eq!(history[0].summary["kwh"], "19.5");
    assert_eq!(history[0].summary["telegram_message_id"], 9901);
}
