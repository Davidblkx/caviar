//! The `sql_query` node against a real (in-memory) database.

mod common;

use caviar_protocol::jobs::JobStatus;
use common::{Harness, node};
use serde_json::{Value, json};

async fn harness() -> Harness {
    let h = Harness::new(|r| {
        caviar_nodes::register_io_external_nodes(r, common::http()).unwrap();
    })
    .await;
    for name in ["Utilities", "Groceries", "Rent"] {
        add_category(&h, name).await;
    }
    h
}

async fn add_category(h: &Harness, name: &str) {
    let input = serde_json::from_value(json!({ "name": name })).unwrap();
    let finance = &h.engine.domain().finance;
    finance.create_category(input).await.unwrap();
}

async fn run(h: &Harness, input: Value) -> Result<(String, Value), String> {
    let wf = h
        .workflow("sql", &[], vec![node("sql", "sql_query", input, &[])])
        .await;
    let job = h.run(wf, json!({})).await;
    if !h.history_of(wf).await.is_empty() {
        return Ok((h.branch(job, "sql").await, h.output(job).await));
    }
    let live = h.live(job).await;
    assert_eq!(live.status, JobStatus::Failed);
    Err(live.last_error.unwrap())
}

#[tokio::test]
async fn rows_values_and_params() {
    let h = harness().await;
    let query = "SELECT name, color FROM categories ORDER BY name";
    let (branch, out) = run(&h, json!({ "query": query })).await.unwrap();
    assert_eq!(branch, "ok");
    assert_eq!(out["values"], json!(["Groceries", "Rent", "Utilities"]));
    assert_eq!(out["rows"][1], json!({ "name": "Rent", "color": null }));
    assert_eq!(out["columns"], json!(["name", "color"]));
    assert_eq!(
        (&out["count"], &out["truncated"]),
        (&json!(3), &json!(false))
    );

    let capped = json!({ "query": query, "max_rows": 2 });
    let (_, out) = run(&h, capped).await.unwrap();
    assert_eq!(
        (&out["count"], &out["truncated"]),
        (&json!(2), &json!(true))
    );

    let by_name = |name: &str| {
        json!({ "query": "WITH c AS (SELECT * FROM categories) SELECT id, name FROM c WHERE name = ?",
                "params": [name] })
    };
    let (branch, out) = run(&h, by_name("Utilities")).await.unwrap();
    assert_eq!(
        (branch.as_str(), &out["rows"][0]["name"]),
        ("ok", &json!("Utilities"))
    );
    let (branch, out) = run(&h, by_name("Nope")).await.unwrap();
    assert_eq!(
        (branch.as_str(), &out["rows"], &out["count"]),
        ("empty", &json!([]), &json!(0))
    );
}

#[tokio::test]
async fn writes_and_credentials_are_refused() {
    let h = harness().await;
    for query in [
        "DELETE FROM categories",
        "PRAGMA query_only = OFF",
        "SELECT 1; DROP TABLE categories",
        "SELECT * FROM api_tokens",
        "SELECT * FROM \"sessions\"",
        "SELECT * FROM missing_table",
    ] {
        let error = run(&h, json!({ "query": query })).await.unwrap_err();
        assert!(error.contains("SQL query failed"), "{query}: {error}");
    }
    for input in [
        json!({ "query": "SELECT 1", "max_rows": 0 }),
        json!({ "query": "SELECT 1", "max_rows": 5001 }),
        json!({ "query": "SELECT 1", "params": "x" }),
        json!({ "query": "SELECT ?" }),
    ] {
        run(&h, input).await.unwrap_err();
    }
    // The same pool still writes.
    add_category(&h, "Later").await;
    let (_, out) = run(&h, json!({ "query": "SELECT count(*) FROM categories" }))
        .await
        .unwrap();
    assert_eq!(out["values"], json!([4]));
}
