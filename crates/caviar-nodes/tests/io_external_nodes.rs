mod common;

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use caviar_core::debug::DebugState;
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType, NodeOutcome,
    NodeRegistry,
};
use caviar_nodes::files::{PdfReader, PdfTextExtractor, Pdftotext};
use caviar_protocol::jobs::JobStatus;
use caviar_storage::dedup::DedupRepo;
use common::{Harness, hold, http, node, rr};
use rr_value::RRValue;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// Test-only node that writes `{ files: { path: text } }` into the job workspace.
struct Seed;

#[async_trait]
impl Node for Seed {
    fn key(&self) -> &'static str {
        "seed"
    }
    fn name(&self) -> &'static str {
        "Seed"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "test"
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![NodeField::required(
            "files",
            NodeFieldType::Map,
            "path → text",
        )]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![NodeBranch::new("ok", "ok", "ok")]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        for (rel_path, text) in input.get("files").and_then(RRValue::as_map).unwrap() {
            let text = text.as_str().unwrap();
            ctx.workspace
                .write_bytes(rel_path, text.as_bytes())
                .await
                .unwrap();
        }
        NodeOutcome::next("ok", RRValue::empty_map())
    }
}

struct FakePdf;

#[async_trait]
impl PdfTextExtractor for FakePdf {
    async fn extract(&self, path: &Path) -> Result<String, String> {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        Ok(format!("{name} page one\n\x0c{name} page two\n\x0c"))
    }
}

async fn harness(extra: impl FnOnce(&mut NodeRegistry)) -> Harness {
    Harness::new(|r| {
        caviar_nodes::register_flow_and_human_nodes(r).unwrap();
        r.register(Arc::new(Seed)).unwrap();
        extra(r);
    })
    .await
}

async fn with_io(extra: impl FnOnce(&mut NodeRegistry)) -> Harness {
    harness(|r| {
        caviar_nodes::register_io_external_nodes(r, http()).unwrap();
        extra(r);
    })
    .await
}

/// A single node whose branches all pause at `hold`, keeping the workspace.
async fn held(h: &Harness, key: &str, input: Value, branches: &[&str]) -> uuid::Uuid {
    let wired: Vec<(&str, &str)> = branches.iter().map(|b| (*b, "hold")).collect();
    h.workflow(
        key,
        &[],
        vec![node("step", key, input, &wired), hold("hold")],
    )
    .await
}

/// A workflow with a single node whose branches all end the job.
async fn single(h: &Harness, key: &str, input: Value, branches: &[&str]) -> uuid::Uuid {
    let wired: Vec<(&str, &str)> = branches.iter().map(|b| (*b, "done")).collect();
    h.workflow(
        key,
        &[],
        vec![
            node("step", key, input, &wired),
            node("done", "end", json!({}), &[]),
        ],
    )
    .await
}

async fn live_error(h: &Harness, job: uuid::Uuid) -> (JobStatus, String) {
    let live = h.live(job).await;
    (live.status, live.last_error.unwrap_or_default())
}

// 1
#[tokio::test]
async fn proton_mail_reader_results_auth_errors_and_retries() {
    let sidecar = MockServer::start().await;
    let h = with_io(|_| {}).await;
    h.set_config(
        json!({ "nodes": { "proton": { "sidecar_url": sidecar.uri(), "sidecar_token": "tok" } } }),
    )
    .await;
    let message = json!({
        "uid": 42, "message_id": "<m1@example.test>", "from": "billing@example.test",
        "subject": "Your invoice", "date": "2026-01-01T10:00:00Z", "body_text": "Total 12,50",
        "attachments": [{ "index": 0, "filename": "invoice.pdf", "content_type": "application/pdf", "size_bytes": 10 }]
    });
    let search = |folder: &str| {
        Mock::given(method("POST"))
            .and(path("/messages/search"))
            .and(header("x-sidecar-token", "tok"))
            .and(body_partial_json(json!({ "folder": folder })))
    };
    search("INBOX")
        .and(body_partial_json(
            json!({ "lookback_hours": 48, "require_pdf": true, "sender_filter": "billing" }),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "uid_validity": 7, "messages": [message] })),
        )
        .mount(&sidecar)
        .await;
    search("Empty")
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "uid_validity": 7, "messages": [] })),
        )
        .mount(&sidecar)
        .await;
    search("Locked")
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({ "error": "Proton Mail Bridge is not authenticated" })),
        )
        .mount(&sidecar)
        .await;
    search("Down")
        .respond_with(ResponseTemplate::new(503))
        .mount(&sidecar)
        .await;

    let listener = h
        .workflow(
            "auth alerts",
            &["system.proton.auth_error"],
            vec![node("s", "start", json!({}), &[])],
        )
        .await;
    let wf = single(
        &h,
        "proton_mail_reader",
        json!({ "folder": "{{$input.folder}}", "lookback_hours": 48, "require_pdf": true, "sender_filter": "billing" }),
        &["ok", "empty"],
    )
    .await;

    let job = h.run(wf, json!({ "folder": "INBOX" })).await;
    assert_eq!(h.branch(job, "step").await, "ok");
    let out = h.output(job).await;
    assert_eq!(
        (out["count"].as_i64(), out["uid_validity"].as_i64()),
        (Some(1), Some(7))
    );
    assert_eq!(out["messages"][0], message);

    let job = h.run(wf, json!({ "folder": "Empty" })).await;
    assert_eq!(h.branch(job, "step").await, "empty");
    assert_eq!(h.output(job).await["count"], 0);

    let job = h.run(wf, json!({ "folder": "Locked" })).await;
    let (status, error) = live_error(&h, job).await;
    assert_eq!(status, JobStatus::Failed, "auth errors are not retried");
    assert!(error.contains("not authenticated"), "{error}");
    let alerts = h.history_of(listener).await;
    assert_eq!(alerts.len(), 1);
    let alert: Value = serde_json::from_str(&alerts[0].output_json).unwrap();
    assert_eq!(alert["job_id"], job.to_string());
    assert!(
        alert["error"]
            .as_str()
            .unwrap()
            .contains("not authenticated")
    );

    let job = h.run(wf, json!({ "folder": "Down" })).await;
    let (status, error) = live_error(&h, job).await;
    assert_eq!(status, JobStatus::WaitingRetry);
    assert!(error.contains("503"), "{error}");

    // Unconfigured sidecar fails permanently.
    h.set_config(json!({ "nodes": { "proton": { "sidecar_url": "" } } }))
        .await;
    let job = h.run(wf, json!({ "folder": "INBOX" })).await;
    assert!(live_error(&h, job).await.1.contains("not configured"));
}

#[tokio::test]
async fn proton_mail_reader_skips_seen_emails() {
    let sidecar = MockServer::start().await;
    let h = with_io(|_| {}).await;
    h.set_config(json!({ "nodes": { "proton": { "sidecar_url": sidecar.uri() } } }))
        .await;
    let serve = async |messages: Value| {
        sidecar.reset().await;
        Mock::given(method("POST"))
            .and(path("/messages/search"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "uid_validity": 7, "messages": messages })),
            )
            .mount(&sidecar)
            .await;
    };
    let m1 = json!({ "uid": 1, "message_id": " <m1@example.test> ", "from": "a@example.test",
                     "subject": "é".repeat(300), "date": "2026-01-01T10:00:00Z" });
    let m2 = json!({ "uid": 2, "message_id": "", "subject": "No id" });
    let m3 = json!({ "uid": 3, "message_id": "<m3@example.test>" });
    let anonymous = json!({ "subject": "neither id nor uid" });
    let input =
        json!({ "folder": "All Mail", "skip_seen": "{{$input.skip}}", "lookback_hours": 24 });
    let wf = single(&h, "proton_mail_reader", input.clone(), &["ok", "empty"]).await;
    let repo = DedupRepo::new(h.db.clone());
    let scope = format!("proton_reader:{wf}");
    let run = async |wf, skip: bool| {
        let job = h.run(wf, json!({ "skip": skip })).await;
        let out = h.output(job).await;
        assert_eq!(out["folder"], "All Mail");
        (
            h.branch(job, "step").await,
            out["count"].as_i64().unwrap(),
            out["skipped_count"].as_i64().unwrap(),
        )
    };
    let outcome = |branch: &str, count, skipped| (branch.to_owned(), count, skipped);

    // Off: nothing is remembered.
    serve(json!([m1, m2])).await;
    for _ in 0..2 {
        assert_eq!(run(wf, false).await, outcome("ok", 2, 0));
    }
    assert!(repo.list(None, 50, 0).await.unwrap().is_empty());

    // An expired key of this scope is dropped by the run.
    let before = caviar_storage::time::now();
    let past = before - chrono::Duration::hours(1);
    repo.check_and_insert(&scope, "expired", None, Some(past), past)
        .await
        .unwrap();

    assert_eq!(run(wf, true).await, outcome("ok", 2, 0));
    let keys = repo.list(Some(&scope), 50, 0).await.unwrap();
    let mut names: Vec<&str> = keys.iter().map(|k| k.key.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["7:2", "<m1@example.test>"]);
    let first = keys.iter().find(|k| k.key.starts_with('<')).unwrap();
    let metadata: Value = serde_json::from_str(first.metadata_json.as_deref().unwrap()).unwrap();
    assert_eq!(
        metadata,
        json!({ "folder": "All Mail", "from": "a@example.test", "subject": "é".repeat(200),
                "date": "2026-01-01T10:00:00Z" })
    );
    let ttl = first.expires_at.unwrap() - first.created_at;
    assert_eq!(ttl, chrono::Duration::days(30), "at least 30 days");

    assert_eq!(run(wf, true).await, outcome("empty", 0, 2));
    serve(json!([m1, m2, m3, anonymous])).await;
    assert_eq!(run(wf, true).await, outcome("ok", 2, 2));
    assert_eq!(run(wf, true).await, outcome("ok", 1, 3), "no identity");

    // Each workflow has its own cache; a long lookback is remembered for twice as long.
    let mut long = input;
    long["lookback_hours"] = json!(1000);
    let definition = vec![node("step", "proton_mail_reader", long, &[])];
    let other = h.workflow("other reader", &[], definition).await;
    assert_eq!(run(other, true).await, outcome("ok", 4, 0));
    let key = &repo
        .list(Some(&format!("proton_reader:{other}")), 50, 0)
        .await
        .unwrap()[0];
    assert_eq!(
        key.expires_at.unwrap() - key.created_at,
        chrono::Duration::hours(2000)
    );

    // Debug runs that bypass deduplication neither read nor write the cache.
    repo.delete(&scope, "7:2").await.unwrap();
    let debug = DebugState {
        bypass_dedup: true,
        ..DebugState::default()
    };
    let job = h
        .engine
        .start_debug(wf, None, &rr(json!({ "skip": true })), &debug)
        .await
        .unwrap()
        .id;
    h.engine.run_until_idle().await.unwrap();
    let out = h.live_result(job, "step").await;
    assert_eq!(
        (out["count"].as_i64(), out["skipped_count"].as_i64()),
        (Some(4), Some(0))
    );
    assert_eq!(repo.list(Some(&scope), 50, 0).await.unwrap().len(), 2);
}

// 2
#[tokio::test]
async fn proton_mail_download_saves_attachments() {
    let sidecar = MockServer::start().await;
    let h = with_io(|_| {}).await;
    h.set_config(json!({ "nodes": { "proton": { "sidecar_url": sidecar.uri() } } }))
        .await;
    let blobs: [&[u8]; 4] = [
        b"%PDF-1.4 first",
        b"%PDF-1.4 second",
        b"\x89PNG",
        b"col\n1\n",
    ];
    for (index, bytes) in blobs.iter().enumerate() {
        let mut response = ResponseTemplate::new(200).set_body_bytes(bytes.to_vec());
        if index == 3 {
            response = response
                .insert_header("content-type", "text/csv")
                .insert_header(
                    "content-disposition",
                    "attachment; filename=\"bank export.csv\"",
                );
        }
        Mock::given(method("GET"))
            .and(path(format!("/messages/42/attachments/{index}")))
            .and(query_param("folder", "Bills"))
            .respond_with(response)
            .mount(&sidecar)
            .await;
    }

    let attachments = json!([
        { "index": 0, "filename": "invoice.pdf", "content_type": "application/pdf", "size_bytes": 14 },
        { "index": 1, "filename": "invoice.pdf", "content_type": "application/pdf", "size_bytes": 15 },
        { "index": 2, "filename": "logo.png", "content_type": "image/png", "size_bytes": 4 },
    ]);
    let wf = held(
        &h,
        "proton_mail_download",
        json!({ "folder": "Bills", "uid": 42, "attachments": attachments, "extensions": ["PDF"] }),
        &["ok"],
    )
    .await;
    let job = h.run(wf, json!({})).await;
    let out = h.live_result(job, "step").await;
    assert_eq!(out["count"], 2, "png filtered out");
    assert_eq!(
        out["files"],
        json!([
            { "filename": "invoice.pdf", "rel_path": "invoice.pdf", "content_type": "application/pdf", "size_bytes": 14 },
            { "filename": "invoice.pdf", "rel_path": "invoice-2.pdf", "content_type": "application/pdf", "size_bytes": 15 },
        ])
    );
    let ws = h.workspaces.open_job(job);
    assert_eq!(ws.read_bytes("invoice.pdf").await.unwrap(), blobs[0]);
    assert_eq!(ws.read_bytes("invoice-2.pdf").await.unwrap(), blobs[1]);
    assert!(ws.read_bytes("logo.png").await.is_err());

    // Explicit index without metadata: name and type come from the response headers.
    let wf = held(
        &h,
        "proton_mail_download",
        json!({ "folder": "Bills", "uid": 42, "attachment_indices": [3] }),
        &["ok"],
    )
    .await;
    let job = h.run(wf, json!({})).await;
    let file = &h.live_result(job, "step").await["files"][0];
    assert_eq!(
        (file["filename"].as_str(), file["rel_path"].as_str()),
        (Some("bank export.csv"), Some("bank_export.csv"))
    );
    assert_eq!(file["content_type"], "text/csv");
    assert_eq!(
        h.workspaces
            .open_job(job)
            .read_bytes("bank_export.csv")
            .await
            .unwrap(),
        blobs[3]
    );

    // Unknown attachment: 404 fails permanently.
    let wf = single(
        &h,
        "proton_mail_download",
        json!({ "folder": "Bills", "uid": 42, "attachment_indices": [9] }),
        &["ok"],
    )
    .await;
    let job = h.run(wf, json!({})).await;
    assert_eq!(live_error(&h, job).await.0, JobStatus::Failed);
}

// 3
#[tokio::test]
async fn pdf_reader_writes_page_json() {
    let h = harness(|r| {
        r.register(Arc::new(PdfReader::new(Arc::new(FakePdf))))
            .unwrap()
    })
    .await;
    let wf = h
        .workflow(
            "pdf",
            &[],
            vec![
                node(
                    "seed",
                    "seed",
                    json!({ "files": { "a.pdf": "%PDF", "docs/b.PDF": "%PDF", "notes.txt": "x" } }),
                    &[("ok", "read")],
                ),
                node(
                    "read",
                    "pdf_reader",
                    json!({}),
                    &[("ok", "hold"), ("empty", "hold")],
                ),
                hold("hold"),
            ],
        )
        .await;
    let job = h.run(wf, json!({})).await;
    let out = h.live_result(job, "read").await;
    assert_eq!(out["count"], 2);
    assert_eq!(
        out["files"][0],
        json!({ "source_file": "a.pdf", "json_file": "a.pdf.json", "page_count": 2 })
    );
    assert_eq!(out["files"][1]["source_file"], "docs/b.PDF");
    assert_eq!(
        out["full_text"],
        "a.pdf page one\n\na.pdf page two\n\nb.PDF page one\n\nb.PDF page two"
    );
    let doc: Value = serde_json::from_slice(
        &h.workspaces
            .open_job(job)
            .read_bytes("a.pdf.json")
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        doc,
        json!({
            "source_file": "a.pdf", "page_count": 2, "full_text": "a.pdf page one\n\na.pdf page two",
            "pages": [{ "page": 1, "text": "a.pdf page one" }, { "page": 2, "text": "a.pdf page two" }]
        })
    );

    let empty = single(&h, "pdf_reader", json!({}), &["ok", "empty"]).await;
    let job = h.run(empty, json!({})).await;
    assert_eq!(h.branch(job, "step").await, "empty");
    let strict = single(
        &h,
        "pdf_reader",
        json!({ "fail_if_empty": true }),
        &["ok", "empty"],
    )
    .await;
    let job = h.run(strict, json!({})).await;
    assert_eq!(live_error(&h, job).await.0, JobStatus::Failed);
}

/// A minimal valid PDF with one text line per page (synthetic fixture).
fn tiny_pdf(pages: &[&str]) -> Vec<u8> {
    let n = pages.len();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {n} >>",
            (0..n)
                .map(|i| format!("{} 0 R", 4 + 2 * i))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    for (i, text) in pages.iter().enumerate() {
        let stream = format!("BT /F1 18 Tf 72 720 Td ({text}) Tj ET");
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            5 + 2 * i
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ));
    }
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

#[tokio::test]
async fn real_pdftotext_when_installed() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("synthetic.pdf");
    std::fs::write(
        &file,
        tiny_pdf(&["Invoice 2026-001", "Total due 12.50 EUR"]),
    )
    .unwrap();
    match Pdftotext.extract(&file).await {
        Ok(text) => {
            let pages: Vec<&str> = text
                .split('\x0c')
                .filter(|p| !p.trim().is_empty())
                .collect();
            assert_eq!(pages.len(), 2, "{text:?}");
            assert!(
                pages[0].contains("Invoice 2026-001") && pages[1].contains("Total due 12.50 EUR")
            );
        }
        Err(e) if e.contains("not installed") => eprintln!("skipping: {e}"),
        Err(e) => panic!("{e}"),
    }
}

// 4
#[tokio::test]
async fn csv_reader_parses_bank_export() {
    let h = with_io(|_| {}).await;
    let csv = "\u{feff}Data;Descrição;Montante;Saldo\n\
               02-01-2026;\"EDP Comercial; fatura \"\"jan\"\"\";-45,99;1000,01\n\
               03-01-2026;Salário;1500,00;2500,01\n";
    let wf = h
        .workflow(
            "csv",
            &[],
            vec![
                node(
                    "seed",
                    "seed",
                    json!({ "files": { "export.csv": csv } }),
                    &[("ok", "parse")],
                ),
                node(
                    "parse",
                    "csv_reader",
                    json!({ "delimiter": ";" }),
                    &[("ok", "done"), ("empty", "done")],
                ),
                node("done", "end", json!({}), &[]),
            ],
        )
        .await;
    let job = h.run(wf, json!({})).await;
    let out = h.output(job).await;
    assert_eq!(
        out["headers"],
        json!(["Data", "Descrição", "Montante", "Saldo"]),
        "BOM stripped"
    );
    assert_eq!(out["count"], 2);
    assert_eq!(
        out["rows"][0],
        json!({ "Data": "02-01-2026", "Descrição": "EDP Comercial; fatura \"jan\"", "Montante": "-45,99", "Saldo": "1000,01" })
    );
    assert_eq!(out["file"], "export.csv");

    let empty = h
        .workflow(
            "csv empty",
            &[],
            vec![
                node(
                    "seed",
                    "seed",
                    json!({ "files": { "e.csv": "a,b\n" } }),
                    &[("ok", "parse")],
                ),
                node(
                    "parse",
                    "csv_reader",
                    json!({}),
                    &[("ok", "done"), ("empty", "done")],
                ),
                node("done", "end", json!({}), &[]),
            ],
        )
        .await;
    let job = h.run(empty, json!({})).await;
    assert_eq!(h.branch(job, "parse").await, "empty");
}

// 5
#[tokio::test]
async fn backup_stores_workspace_files() {
    let h = with_io(|_| {}).await;
    let wf = h
        .workflow(
            "backup",
            &[],
            vec![
                node(
                    "seed",
                    "seed",
                    json!({ "files": { "bill.pdf": "%PDF-1.4 synthetic", "bill.pdf.json": "{}" } }),
                    &[("ok", "keep")],
                ),
                node("keep", "backup", json!({}), &[("ok", "done")]),
                node("done", "end", json!({}), &[]),
            ],
        )
        .await;
    let job = h.run(wf, json!({})).await;
    let out = h.output(job).await;
    assert_eq!(
        out["file_ids"].as_array().unwrap().len(),
        1,
        "derived json skipped"
    );
    let id: uuid::Uuid = out["file_ids"][0].as_str().unwrap().parse().unwrap();
    let (meta, bytes) = h.services.files.read_bytes(id).await.unwrap().unwrap();
    assert_eq!(bytes, b"%PDF-1.4 synthetic");
    assert_eq!(meta.mime_type, "application/pdf");
    assert_eq!(out["files"][0]["filename"], "bill.pdf");
    assert_eq!(out["files"][0]["sha256"], meta.sha256);

    let explicit = h
        .workflow(
            "backup explicit",
            &[],
            vec![
                node(
                    "seed",
                    "seed",
                    json!({ "files": { "a.txt": "a", "b.pdf.json": "{}" } }),
                    &[("ok", "keep")],
                ),
                node(
                    "keep",
                    "backup",
                    json!({ "files": ["b.pdf.json"] }),
                    &[("ok", "done")],
                ),
                node("done", "end", json!({}), &[]),
            ],
        )
        .await;
    let job = h.run(explicit, json!({})).await;
    assert_eq!(h.output(job).await["files"][0]["filename"], "b.pdf.json");
}

// 6
#[tokio::test]
async fn openrouter_parses_json_and_classifies_errors() {
    let api = MockServer::start().await;
    let h = with_io(|_| {}).await;
    h.set_config(json!({ "nodes": { "openrouter": { "api_key": "sk-test", "base_url": api.uri(), "default_model": "test/default" } } }))
        .await;
    let completion = |model: &str| {
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(header("authorization", "Bearer sk-test"))
            .and(body_partial_json(json!({ "model": model })))
    };
    completion("test/default")
        .and(body_partial_json(json!({ "messages": [{ "role": "system", "content": "Extract invoices" }, { "role": "user", "content": "Total 12" }] })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "model": "test/default",
            "choices": [{ "message": { "role": "assistant", "content": "```json\n{\"provider\": \"EDP\", \"total\": \"12.50\"}\n```" } }],
            "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
        })))
        .mount(&api)
        .await;
    completion("chatty/model")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "model": "chatty/model",
            "choices": [{ "message": { "role": "assistant", "content": "Sorry, I cannot find an invoice here." } }]
        })))
        .mount(&api)
        .await;
    completion("busy/model")
        .respond_with(ResponseTemplate::new(429))
        .mount(&api)
        .await;
    completion("broken/model")
        .respond_with(ResponseTemplate::new(500))
        .mount(&api)
        .await;
    completion("denied/model")
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "error": { "message": "No auth" } })),
        )
        .mount(&api)
        .await;

    let wf = single(
        &h,
        "openrouter",
        json!({ "prompt": "{{$input.prompt}}", "system_prompt": "Extract invoices", "model": "{{$input.model}}",
                "expect_json": true, "max_input_chars": 8 }),
        &["ok"],
    )
    .await;
    let job = h
        .run(wf, json!({ "prompt": "Total 12.50 EUR", "model": "" }))
        .await;
    let out = h.output(job).await;
    assert_eq!(
        out["parsed"],
        json!({ "provider": "EDP", "total": "12.50" })
    );
    assert_eq!(out["model"], "test/default");
    assert_eq!(out["usage"]["prompt_tokens"], 10);

    for model in ["busy/model", "broken/model"] {
        let job = h.run(wf, json!({ "prompt": "x", "model": model })).await;
        assert_eq!(
            live_error(&h, job).await.0,
            JobStatus::WaitingRetry,
            "{model}"
        );
    }
    // An unparseable reply is retried, and the raw reply stays inspectable in the trace.
    let job = h
        .run(wf, json!({ "prompt": "x", "model": "chatty/model" }))
        .await;
    let live = h.live(job).await;
    assert_eq!(live.status, JobStatus::WaitingRetry);
    assert!(
        live.last_error
            .unwrap_or_default()
            .contains("not valid JSON")
    );
    assert!(
        !live.results_json.contains("\"step\""),
        "{}",
        live.results_json
    );
    let trace: Vec<Value> = serde_json::from_str(&live.trace_json).unwrap();
    let attempt = trace.last().unwrap();
    assert_eq!(attempt["outcome"], "retry");
    assert_eq!(
        attempt["output"],
        json!({ "text": "Sorry, I cannot find an invoice here.", "model": "chatty/model" })
    );
    // Successful attempts keep the trace lean.
    let ok_trace: Vec<Value> = serde_json::from_str(
        &h.history(
            h.run(wf, json!({ "prompt": "Total 12.50 EUR", "model": "" }))
                .await,
        )
        .await
        .trace_json,
    )
    .unwrap();
    assert!(ok_trace.iter().all(|t| t.get("output").is_none()));

    let job = h
        .run(wf, json!({ "prompt": "x", "model": "denied/model" }))
        .await;
    let (status, error) = live_error(&h, job).await;
    assert_eq!(status, JobStatus::Failed);
    assert!(
        error.contains("401") && error.contains("No auth"),
        "{error}"
    );

    h.set_config(json!({ "nodes": { "openrouter": { "api_key": "" } } }))
        .await;
    let job = h.run(wf, json!({ "prompt": "x", "model": "" })).await;
    let (status, error) = live_error(&h, job).await;
    assert_eq!(status, JobStatus::Failed);
    assert!(error.contains("not configured"));
}

// 7
#[tokio::test]
async fn telegram_sends_and_respects_rate_limits() {
    let api = MockServer::start().await;
    let uri = api.uri();
    let h = harness(|r| {
        r.register(Arc::new(caviar_nodes::external::Telegram::with_api_base(
            http(),
            &uri,
        )))
        .unwrap()
    })
    .await;
    h.set_config(
        json!({ "nodes": { "telegram": { "bot_token": "123:secret", "default_chat_id": "99" } } }),
    )
    .await;
    let send = |chat: &str| {
        Mock::given(method("POST"))
            .and(path("/bot123:secret/sendMessage"))
            .and(body_partial_json(json!({ "chat_id": chat })))
    };
    send("99")
        .and(body_partial_json(
            json!({ "text": "Paid <b>EDP</b>", "parse_mode": "HTML" }),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "ok": true, "result": { "message_id": 555 } })),
        )
        .mount(&api)
        .await;
    send("slow")
        .respond_with(ResponseTemplate::new(429).set_body_json(json!({
            "ok": false, "description": "Too Many Requests: retry after 7", "parameters": { "retry_after": 7 }
        })))
        .mount(&api)
        .await;
    send("bad")
        .respond_with(
            ResponseTemplate::new(400).set_body_json(
                json!({ "ok": false, "description": "Bad Request: chat not found" }),
            ),
        )
        .mount(&api)
        .await;

    let wf = single(
        &h,
        "telegram",
        json!({ "text": "Paid <b>{{$input.who}}</b>", "chat_id": "{{$input.chat}}" }),
        &["ok"],
    )
    .await;
    let job = h.run(wf, json!({ "who": "EDP", "chat": "" })).await;
    assert_eq!(
        h.output(job).await,
        json!({ "message_id": 555 }),
        "default chat used"
    );

    let before = chrono::Utc::now();
    let job = h.run(wf, json!({ "who": "EDP", "chat": "slow" })).await;
    let live = h.live(job).await;
    assert_eq!(live.status, JobStatus::WaitingRetry);
    let wait = live.next_run_at.unwrap() - before;
    assert!(
        wait >= chrono::TimeDelta::seconds(6) && wait <= chrono::TimeDelta::seconds(9),
        "{wait}"
    );

    let job = h.run(wf, json!({ "who": "EDP", "chat": "bad" })).await;
    let (status, error) = live_error(&h, job).await;
    assert_eq!(status, JobStatus::Failed);
    assert!(error.contains("chat not found"), "{error}");
    assert!(!error.contains("secret"), "token leaked: {error}");

    // Transport errors do not leak the token either.
    let offline = Harness::new(|r| {
        r.register(Arc::new(caviar_nodes::external::Telegram::with_api_base(
            http(),
            "http://127.0.0.1:9",
        )))
        .unwrap();
        caviar_nodes::register_flow_and_human_nodes(r).unwrap();
    })
    .await;
    offline.set_config(json!({ "nodes": { "telegram": { "bot_token": "123:secret", "default_chat_id": "99" } } })).await;
    let wf = single(&offline, "telegram", json!({ "text": "hi" }), &["ok"]).await;
    let job = offline.run(wf, json!({})).await;
    let (status, error) = live_error(&offline, job).await;
    assert_eq!(status, JobStatus::WaitingRetry);
    assert!(!error.contains("secret"), "token leaked: {error}");
}

// 8
#[tokio::test]
async fn request_node_branches_on_status() {
    let api = MockServer::start().await;
    let h = with_io(|_| {}).await;
    Mock::given(method("GET"))
        .and(path("/items"))
        .and(query_param("page", "2"))
        .and(header("x-api-key", "abc"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "items": [1, 2] }))
                .insert_header("x-total", "2"),
        )
        .mount(&api)
        .await;
    Mock::given(method("POST"))
        .and(path("/items"))
        .and(body_partial_json(
            json!({ "name": "lamp", "price_cents": 1999 }),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_string("created"))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/missing"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({ "error": "nope" })))
        .mount(&api)
        .await;

    let base = api.uri();
    let get = single(
        &h,
        "request",
        json!({ "url": format!("{base}/items"), "query": { "page": 2 }, "headers": { "X-Api-Key": "abc" } }),
        &["ok", "http_error"],
    )
    .await;
    let job = h.run(get, json!({})).await;
    assert_eq!(h.branch(job, "step").await, "ok");
    let out = h.output(job).await;
    assert_eq!(
        (out["status"].as_i64(), out["body"].clone()),
        (Some(200), json!({ "items": [1, 2] }))
    );
    assert_eq!(out["headers"]["x-total"], "2");

    let post = single(
        &h,
        "request",
        json!({ "method": "post", "url": format!("{base}/items"), "body": { "name": "{{$input.name}}", "price_cents": "{{$input.cents}}" } }),
        &["ok", "http_error"],
    )
    .await;
    let job = h.run(post, json!({ "name": "lamp", "cents": 1999 })).await;
    let out = h.output(job).await;
    assert_eq!(
        (
            out["status"].as_i64(),
            out["body"].as_str(),
            out["text"].as_str()
        ),
        (Some(201), Some("created"), Some("created"))
    );

    let missing = single(
        &h,
        "request",
        json!({ "url": format!("{base}/missing") }),
        &["ok", "http_error"],
    )
    .await;
    let job = h.run(missing, json!({})).await;
    assert_eq!(h.branch(job, "step").await, "http_error");
    assert_eq!(h.output(job).await["body"], json!({ "error": "nope" }));

    let bad = single(
        &h,
        "request",
        json!({ "url": "ftp://example.test/x" }),
        &["ok", "http_error"],
    )
    .await;
    let job = h.run(bad, json!({})).await;
    assert_eq!(live_error(&h, job).await.0, JobStatus::Failed);
}

#[tokio::test]
async fn gemini_structured_output_and_errors() {
    use caviar_core::custom_types::CustomTypeService;
    use caviar_core::sse::SseHub;
    use caviar_nodes::gemini::Gemini;
    use caviar_protocol::types::{CustomTypeInput, TypeFieldKind, TypeFieldSpec};

    let api = MockServer::start().await;
    let uri = api.uri();
    let h = harness(move |r| {
        r.register(Arc::new(Gemini::with_base_url(http(), uri)))
            .unwrap();
    })
    .await;
    h.set_config(json!({ "nodes": { "gemini": { "api_key": "AIza-test", "default_model": "gemini-test" } } }))
        .await;
    let types = CustomTypeService::new(h.db.clone(), SseHub::new());
    let ty = types
        .create(CustomTypeInput {
            name: "Invoice".into(),
            description: String::new(),
            fields: vec![TypeFieldSpec {
                name: "provider".into(),
                description: String::new(),
                required: true,
                field_type: TypeFieldKind::String,
            }],
            ..Default::default()
        })
        .await
        .unwrap();

    let generate = |model: &str| {
        Mock::given(method("POST"))
            .and(path(format!("/models/{model}:generateContent")))
            .and(header("x-goog-api-key", "AIza-test"))
    };
    generate("gemini-test")
        .and(body_partial_json(json!({
            "systemInstruction": { "parts": [{ "text": "Extract" }] },
            "contents": [{ "role": "user", "parts": [{ "text": "Total 12" }] }],
            "generationConfig": {
                "responseMimeType": "application/json",
                "responseJsonSchema": { "type": "object", "required": ["provider"] }
            }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "candidates": [{ "content": { "parts": [{ "text": "{\"provider\": \"EDP\"}" }] }, "finishReason": "STOP" }],
            "usageMetadata": { "promptTokenCount": 3, "candidatesTokenCount": 4, "totalTokenCount": 7 }
        })))
        .mount(&api)
        .await;
    generate("busy-model")
        .respond_with(ResponseTemplate::new(503))
        .mount(&api)
        .await;
    generate("bad-model")
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_json(json!({ "error": { "message": "model not found" } })),
        )
        .mount(&api)
        .await;
    generate("bad-schema")
        .respond_with(ResponseTemplate::new(400))
        .mount(&api)
        .await;

    let wf = single(
        &h,
        "gemini",
        json!({ "prompt": "{{$input.prompt}}", "system_prompt": "Extract", "model": "{{$input.model}}",
                "output_type_id": "{{$input.type_id}}", "max_input_chars": 8 }),
        &["ok"],
    )
    .await;
    let type_id = ty.id.to_string();
    let job = h
        .run(
            wf,
            json!({ "prompt": "Total 12.50 EUR", "model": "", "type_id": type_id }),
        )
        .await;
    let out = h.output(job).await;
    assert_eq!(out["parsed"], json!({ "provider": "EDP" }));
    assert_eq!(out["model"], "gemini-test");
    assert_eq!(out["usage"]["total_tokens"], 7);

    let job = h
        .run(
            wf,
            json!({ "prompt": "x", "model": "busy-model", "type_id": "" }),
        )
        .await;
    assert_eq!(live_error(&h, job).await.0, JobStatus::WaitingRetry);
    for model in ["bad-model", "bad-schema"] {
        let job = h
            .run(wf, json!({ "prompt": "x", "model": model, "type_id": "" }))
            .await;
        let (status, error) = live_error(&h, job).await;
        assert_eq!(status, JobStatus::Failed, "{model}");
        assert!(!error.contains("AIza-test"), "{error}");
    }
    let job = h
        .run(
            wf,
            json!({ "prompt": "x", "model": "", "type_id": uuid::Uuid::nil().to_string() }),
        )
        .await;
    let (status, error) = live_error(&h, job).await;
    assert_eq!(status, JobStatus::Failed);
    assert!(error.contains("unknown type"), "{error}");

    h.set_config(json!({ "nodes": { "gemini": { "api_key": "" } } }))
        .await;
    let job = h
        .run(wf, json!({ "prompt": "x", "model": "", "type_id": "" }))
        .await;
    let (status, error) = live_error(&h, job).await;
    assert_eq!(status, JobStatus::Failed);
    assert!(error.contains("Settings → Gemini"), "{error}");
}
