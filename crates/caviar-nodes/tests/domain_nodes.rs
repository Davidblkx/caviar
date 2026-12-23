//! Finance and package nodes against the real services (synthetic data).

mod common;

use caviar_core::domain::MutationCtx;
use caviar_protocol::jobs::JobStatus;
use common::{Harness, node};
use serde_json::{Value, json};
use uuid::Uuid;

async fn harness() -> Harness {
    Harness::new(|r| {
        caviar_nodes::register_flow_and_human_nodes(r).unwrap();
        caviar_nodes::register_domain_nodes(r).unwrap();
    })
    .await
}

/// Runs `key` once with `input` and returns (branch, output) of the step.
async fn step(h: &Harness, key: &str, input: Value) -> (String, Value) {
    let wf = h
        .workflow(key, &[], vec![node("step", key, input, &[])])
        .await;
    let job = h.run(wf, json!({})).await;
    (h.branch(job, "step").await, h.output(job).await)
}

async fn step_error(h: &Harness, key: &str, input: Value) -> String {
    let wf = h
        .workflow(key, &[], vec![node("step", key, input, &[])])
        .await;
    let job = h.run(wf, json!({})).await;
    let live = h.live(job).await;
    assert_eq!(live.status, JobStatus::Failed);
    live.last_error.unwrap()
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

#[tokio::test]
async fn invoice_nodes_find_update_and_consolidate() {
    let h = harness().await;
    h.set_config(json!({ "general": { "default_currency": "usd" } }))
        .await;
    let finance = &h.engine.domain().finance;
    let account = finance
        .create_account(from_value(json!({ "name": "Main" })))
        .await
        .unwrap();

    let (_, water) = step(
        &h,
        "finance_create_invoice",
        json!({ "provider": "Synthetic Water", "amount_cents": 5000, "invoice_date": "2099-03-01T08:00:00Z", "due_date": "2099-03-20" }),
    )
    .await;
    assert_eq!(
        (water["currency"].as_str(), water["status"].as_str()),
        (Some("USD"), Some("undefined"))
    );
    assert_eq!(water["invoice_date"], "2099-03-01");
    let (_, power) = step(
        &h,
        "finance_create_invoice",
        json!({ "provider": "Synthetic Power", "amount_cents": "3000" }),
    )
    .await;
    assert_eq!(
        power["due_date"], power["invoice_date"],
        "due date defaults to the invoice date"
    );

    let (branch, found) = step(
        &h,
        "finance_find_invoices",
        json!({ "provider": "synthetic", "min_amount_cents": 4000 }),
    )
    .await;
    assert_eq!((branch.as_str(), found["count"].as_i64()), ("ok", Some(1)));
    assert_eq!(found["invoices"][0]["id"], water["id"]);
    let (branch, _) = step(
        &h,
        "finance_find_invoices",
        json!({ "due_before": "2000-01-01" }),
    )
    .await;
    assert_eq!(branch, "empty");

    let (branch, updated) = step(
        &h,
        "finance_update_invoice",
        json!({ "id": water["id"], "description": "March", "due_date": "2099-03-31" }),
    )
    .await;
    assert_eq!(branch, "ok");
    assert_eq!(
        (
            updated["description"].as_str(),
            updated["due_date"].as_str()
        ),
        (Some("March"), Some("2099-03-31"))
    );
    assert_eq!(
        (
            updated["provider"].as_str(),
            updated["amount_cents"].as_i64()
        ),
        (Some("Synthetic Water"), Some(5000)),
        "kept"
    );
    let (branch, out) = step(
        &h,
        "finance_update_invoice",
        json!({ "id": Uuid::now_v7() }),
    )
    .await;
    assert_eq!(branch, "not_found");
    assert!(out["id"].is_string());
    assert!(
        step_error(
            &h,
            "finance_update_invoice",
            json!({ "id": water["id"], "status": "overdue" })
        )
        .await
        .contains("cannot be set")
    );

    // Pay mode: creates the expense row.
    let (_, paid) = step(
        &h,
        "finance_consolidate_invoice",
        json!({ "invoice_id": water["id"], "account_id": account.id, "date": "2026-03-05" }),
    )
    .await;
    assert_eq!(paid["invoices"][0]["status"], "paid");
    let payment_row = paid["ledger_row_id"].as_str().unwrap().to_owned();

    // Match mode: an imported bank row settles the other invoice.
    let (branch, row) = step(
        &h,
        "finance_create_ledger_row",
        json!({ "kind": "expense", "amount_cents": 3000, "account_id": account.id, "date": "2026-03-06",
                "description": "DD SYNTHETIC POWER", "external_fingerprint": "bank-1" }),
    )
    .await;
    assert_eq!(branch, "created");
    let (_, matched) = step(
        &h,
        "finance_consolidate_invoice",
        json!({ "ledger_row_id": row["id"], "invoice_ids": [power["id"]] }),
    )
    .await;
    assert_eq!(matched["invoices"][0]["status"], "paid");
    assert_eq!(matched["ledger_row_id"], row["id"]);
    assert!(
        step_error(
            &h,
            "finance_consolidate_invoice",
            json!({ "ledger_row_id": row["id"], "invoice_ids": [power["id"]] })
        )
        .await
        .contains("nothing left")
    );

    let (branch, rows) = step(
        &h,
        "finance_find_ledger_rows",
        json!({ "account_id": account.id, "kind": "expense" }),
    )
    .await;
    assert_eq!(
        (
            branch.as_str(),
            rows["count"].as_i64(),
            rows["total_cents"].as_i64()
        ),
        ("ok", Some(2), Some(8000))
    );
    let ids: Vec<&str> = rows["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&payment_row.as_str()));
    let (branch, _) = step(&h, "finance_find_ledger_rows", json!({ "kind": "income" })).await;
    assert_eq!(branch, "empty");

    // Transfers are returned, but only totalled when asked for by kind.
    for (kind, cents) in [("transfer_out", 700), ("transfer_in", 900)] {
        let (branch, row) = step(
            &h,
            "finance_create_ledger_row",
            json!({ "kind": kind, "amount_cents": cents, "account_id": account.id,
                    "date": "2026-03-07", "description": "Card bill" }),
        )
        .await;
        assert_eq!((branch.as_str(), &row["kind"]), ("created", &json!(kind)));
        let (_, rows) = step(&h, "finance_find_ledger_rows", json!({ "kind": kind })).await;
        assert_eq!(
            (&rows["count"], &rows["total_cents"]),
            (&json!(1), &json!(cents))
        );
    }
    let (_, rows) = step(&h, "finance_find_ledger_rows", json!({})).await;
    assert_eq!(
        (&rows["count"], &rows["total_cents"]),
        (&json!(4), &json!(8000))
    );

    // Outgoing transfers settle invoices in both modes.
    let new_bill = async || {
        let bill = json!({ "provider": "Card bill", "amount_cents": 700,
                           "invoice_date": "2026-03-01", "due_date": "2026-03-31" });
        step(&h, "finance_create_invoice", bill).await.1
    };
    let bill = new_bill().await;
    let (_, paid) = step(
        &h,
        "finance_consolidate_invoice",
        json!({ "invoice_id": bill["id"], "account_id": account.id, "kind": "transfer_out" }),
    )
    .await;
    assert_eq!(paid["invoices"][0]["status"], "paid");
    let (_, out) = step(
        &h,
        "finance_find_ledger_rows",
        json!({ "kind": "transfer_out" }),
    )
    .await;
    assert_eq!(out["count"], 2);
    let imported = out["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] != paid["ledger_row_id"])
        .unwrap();
    let bill = new_bill().await;
    let (_, matched) = step(
        &h,
        "finance_consolidate_invoice",
        json!({ "ledger_row_id": imported["id"], "invoice_id": bill["id"] }),
    )
    .await;
    assert_eq!(matched["invoices"][0]["status"], "paid");

    let (branch, dup) = step(
        &h,
        "finance_create_ledger_row",
        json!({ "kind": "expense", "amount_cents": 3000, "account_id": account.id, "date": "2026-03-06",
                "description": "again", "external_fingerprint": "bank-1" }),
    )
    .await;
    assert_eq!((branch.as_str(), &dup["id"]), ("duplicate", &row["id"]));

    let (branch, out) = step(
        &h,
        "finance_lookup_category",
        json!({ "provider": "Nobody" }),
    )
    .await;
    assert_eq!(
        (branch.as_str(), out["provider"].as_str()),
        ("unmatched", Some("Nobody"))
    );
    let (_, budgets) = step(&h, "finance_budget_status", json!({})).await;
    assert_eq!(
        budgets,
        json!({ "budgets": [], "over_threshold": [], "has_alerts": false })
    );
}

#[tokio::test]
async fn finance_find_invoices_detects_duplicates() {
    let h = harness().await;
    let mut ids = Vec::new();
    for (provider, reference, date, status) in [
        (
            "Synthetic Water",
            json!("INV-2026-001"),
            "2026-03-01",
            "undefined",
        ),
        (
            "Synthetic Water",
            json!(" inv-2026-002 "),
            "2026-03-15",
            "cancelled",
        ),
        ("Synthetic Power", json!(null), "2026-03-31", "unpaid"),
    ] {
        let (_, invoice) = step(
            &h,
            "finance_create_invoice",
            json!({ "provider": provider, "amount_cents": 1000, "reference": reference,
                    "invoice_date": date, "due_date": "2099-01-01", "status": status }),
        )
        .await;
        ids.push(invoice["id"].as_str().unwrap().to_owned());
    }
    // Indexes into `ids` of the invoices found, in creation order.
    let find = async |input: Value| -> Vec<usize> {
        let (branch, out) = step(&h, "finance_find_invoices", input).await;
        let mut found: Vec<usize> = out["invoices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| ids.iter().position(|id| i["id"] == *id.as_str()).unwrap())
            .collect();
        found.sort_unstable();
        assert_eq!(out["count"], found.len());
        assert_eq!(branch, if found.is_empty() { "empty" } else { "ok" });
        found
    };

    // Whole reference, ignoring case and surrounding whitespace on both sides.
    assert_eq!(find(json!({ "reference": "  inv-2026-001  " })).await, [0]);
    assert_eq!(find(json!({ "reference": "INV-2026-002" })).await, [1]);
    assert!(find(json!({ "reference": "2026" })).await.is_empty());
    assert!(find(json!({ "reference": "null" })).await.is_empty());
    // A blank reference is no filter, and cancelled invoices are included.
    assert_eq!(find(json!({ "reference": "  " })).await, [0, 1, 2]);

    assert_eq!(find(json!({ "invoice_date": "2026-03-15" })).await, [1]);
    assert!(
        find(json!({ "invoice_date": "2026-03-16" }))
            .await
            .is_empty()
    );
    assert_eq!(
        find(json!({ "invoice_date_after": "2026-03-15" })).await,
        [1, 2]
    );
    assert_eq!(
        find(json!({ "invoice_date_before": "2026-03-15" })).await,
        [0, 1]
    );
    assert_eq!(
        find(json!({ "invoice_date_after": "2026-03-02", "invoice_date_before": "2026-03-30" }))
            .await,
        [1]
    );

    let duplicate = json!({ "provider": "synthetic water", "invoice_date": "2026-03-01",
                            "reference": "inv-2026-001" });
    assert_eq!(find(duplicate.clone()).await, [0]);
    for (field, other) in [
        ("provider", "Synthetic Power"),
        ("invoice_date", "2026-03-02"),
        ("reference", "INV-2026-002"),
    ] {
        let mut input = duplicate.clone();
        input[field] = json!(other);
        assert!(find(input).await.is_empty(), "different {field}");
    }

    for bound in ["invoice_date_after", "invoice_date_before"] {
        let input = json!({ "invoice_date": "2026-03-01", bound: "2026-03-01" });
        let error = step_error(&h, "finance_find_invoices", input).await;
        assert!(error.contains("cannot be combined"), "{error}");
    }
}

#[tokio::test]
async fn finance_create_invoice_accepts_manual_status() {
    let h = harness().await;
    let invoice = |status: Value, due_date: &str| {
        json!({ "provider": "Synthetic Gas", "amount_cents": 1000, "invoice_date": "2020-01-01",
                "due_date": due_date, "status": status })
    };
    for (status, due_date, expected) in [
        (json!(null), "2099-01-31", "undefined"),
        (json!("undefined"), "2020-01-31", "undefined"),
        (json!("unpaid"), "2099-01-31", "unpaid"),
        // Not Paid past its due date reads as overdue.
        (json!("unpaid"), "2020-01-31", "overdue"),
        (json!("cancelled"), "2099-01-31", "cancelled"),
        (json!("paid"), "2099-01-31", "paid"),
        (json!("paid"), "2020-01-31", "paid"),
        (
            json!("{{if(is_after_today(\"2099-01-31\"), \"unpaid\", \"undefined\")}}"),
            "2099-01-31",
            "unpaid",
        ),
    ] {
        let input = invoice(status.clone(), due_date);
        let (branch, created) = step(&h, "finance_create_invoice", input).await;
        assert_eq!(branch, "ok");
        assert_eq!(created["status"], expected, "{status} due {due_date}");
        assert_eq!(created["paid_at"].is_string(), expected == "paid");
        assert_eq!(created["paid_cents"], 0);
    }

    let finance = &h.engine.domain().finance;
    let before = finance.list_invoices(&Default::default()).await.unwrap();
    for status in ["partially_paid", "overdue"] {
        let input = invoice(json!(status), "2099-01-31");
        let error = step_error(&h, "finance_create_invoice", input).await;
        assert!(error.contains("cannot be set directly"), "{error}");
    }
    let after = finance.list_invoices(&Default::default()).await.unwrap();
    assert_eq!(after.len(), before.len(), "rejected invoices are not saved");
}

#[tokio::test]
async fn finance_update_invoice_accepts_manual_paid() {
    let h = harness().await;
    let mut on_event = Vec::new();
    for event in ["finance.invoice.paid", "finance.invoice.updated"] {
        let echo = vec![node("echo", "end", json!({}), &[])];
        on_event.push(h.workflow(event, &[event], echo).await);
    }
    // How many (`paid`, `updated`) events were emitted so far.
    let events = async || {
        (
            h.history_of(on_event[0]).await.len(),
            h.history_of(on_event[1]).await.len(),
        )
    };
    let update = async |id: &Value, fields: Value| {
        let mut input = json!({ "id": id });
        let map = input.as_object_mut().unwrap();
        map.extend(fields.as_object().unwrap().clone());
        let (branch, out) = step(&h, "finance_update_invoice", input).await;
        assert_eq!(branch, "ok");
        out
    };
    let (_, invoice) = step(
        &h,
        "finance_create_invoice",
        json!({ "provider": "Synthetic Gas", "amount_cents": 1000, "status": "unpaid" }),
    )
    .await;
    let id = &invoice["id"];
    assert!(invoice["paid_at"].is_null());

    let paid = update(id, json!({ "status": "paid" })).await;
    assert_eq!(
        (&paid["status"], &paid["paid_cents"]),
        (&json!("paid"), &json!(0))
    );
    assert!(paid["paid_at"].is_string());
    assert_eq!(events().await, (1, 0));

    // Editing other fields, or setting `paid` again, keeps the status and `paid_at`.
    for fields in [
        json!({ "description": "March", "amount_cents": 1100 }),
        json!({ "provider": "Synthetic Gas & Co", "status": "paid" }),
    ] {
        let edited = update(id, fields).await;
        assert_eq!(edited["status"], "paid");
        assert_eq!(edited["paid_at"], paid["paid_at"]);
    }
    assert_eq!(events().await, (1, 2));

    // Any other status clears `paid_at`.
    for status in ["unpaid", "cancelled", "undefined"] {
        update(id, json!({ "status": "paid" })).await;
        let edited = update(id, json!({ "status": status })).await;
        assert_eq!(edited["status"], status);
        assert!(edited["paid_at"].is_null(), "{status}");
    }
    // It was already paid the first time, so only two of the three became paid.
    assert_eq!(events().await, (3, 6));

    // Linked payments decide the status.
    let finance = &h.engine.domain().finance;
    let account = finance
        .create_account(from_value(json!({ "name": "Checking" })))
        .await
        .unwrap();
    finance
        .pay_invoice(
            from_value(id.clone()),
            from_value(json!({ "account_id": account.id, "amount_cents": 100 })),
            &MutationCtx::api(),
        )
        .await
        .unwrap();
    let input = json!({ "id": id, "status": "paid" });
    let error = step_error(&h, "finance_update_invoice", input).await;
    assert!(error.contains("linked payments"), "{error}");
}

#[tokio::test]
async fn node_events_respect_emit_flag_and_loop_guard() {
    let h = harness().await;
    // Reacts to every new invoice by creating another one: without lineage on node
    // events this would loop until max_event_depth.
    let echo = h
        .workflow(
            "echo invoices",
            &["finance.invoice.created"],
            vec![node(
                "copy",
                "finance_create_invoice",
                json!({ "provider": "Copy of {{$input.provider}}", "amount_cents": "{{$input.amount_cents}}" }),
                &[],
            )],
        )
        .await;
    let quiet = h
        .workflow(
            "quiet",
            &[],
            vec![node(
                "make",
                "finance_create_invoice",
                json!({ "provider": "Silent", "amount_cents": 1, "emit_events": false }),
                &[],
            )],
        )
        .await;
    h.run(quiet, json!({})).await;
    assert!(h.history_of(echo).await.is_empty(), "emit_events: false");

    let finance = &h.engine.domain().finance;
    finance
        .create_invoice(
            from_value(json!({ "provider": "Original", "amount_cents": 700, "invoice_date": "2026-01-01", "due_date": "2026-01-01" })),
            &MutationCtx::api(),
        )
        .await
        .unwrap();
    h.engine.run_until_idle().await.unwrap();
    assert_eq!(
        h.history_of(echo).await.len(),
        1,
        "the copy's own event is blocked"
    );
    let invoices = finance.list_invoices(&Default::default()).await.unwrap();
    let mut providers: Vec<&str> = invoices.iter().map(|i| i.provider.as_str()).collect();
    providers.sort();
    assert_eq!(providers, ["Copy of Original", "Original", "Silent"]);
}

#[tokio::test]
async fn package_nodes() {
    let h = harness().await;
    let (_, invoice) = step(
        &h,
        "finance_create_invoice",
        json!({ "provider": "Synthetic Shop", "amount_cents": 2599 }),
    )
    .await;
    let (_, pkg) = step(
        &h,
        "package_create",
        json!({ "description": "Desk lamp", "provider": "Synthetic Post", "tracking_id": "SP123",
                "invoice_id": invoice["id"], "expected_delivery": "2026-04-02" }),
    )
    .await;
    assert_eq!(
        (pkg["status"].as_str(), pkg["invoice_id"].clone()),
        (Some("ordered"), invoice["id"].clone())
    );

    let (branch, found) = step(
        &h,
        "package_find",
        json!({ "tracking_id": "SP123", "active_only": true }),
    )
    .await;
    assert_eq!((branch.as_str(), found["count"].as_i64()), ("ok", Some(1)));

    let (_, moving) = step(
        &h,
        "package_update",
        json!({ "id": pkg["id"], "status": "in_transit", "notes": "left hub" }),
    )
    .await;
    assert_eq!(
        (moving["status"].as_str(), moving["notes"].as_str()),
        (Some("in_transit"), Some("left hub"))
    );
    assert_eq!(moving["description"], "Desk lamp", "kept");

    let (_, delivered) = step(
        &h,
        "package_update",
        json!({ "id": pkg["id"], "status": "delivered", "delivered_at": "2026-04-01T15:30:00Z" }),
    )
    .await;
    assert_eq!(delivered["delivered_at"], "2026-04-01T15:30:00Z");
    let (branch, _) = step(&h, "package_find", json!({ "active_only": true })).await;
    assert_eq!(branch, "empty");
    let (branch, found) = step(
        &h,
        "package_find",
        json!({ "invoice_id": invoice["id"], "status": "delivered" }),
    )
    .await;
    assert_eq!((branch.as_str(), found["count"].as_i64()), ("ok", Some(1)));

    let (branch, _) = step(
        &h,
        "package_update",
        json!({ "id": Uuid::now_v7(), "status": "shipped" }),
    )
    .await;
    assert_eq!(branch, "not_found");
    assert!(
        step_error(
            &h,
            "package_update",
            json!({ "id": pkg["id"], "status": "lost" })
        )
        .await
        .contains("unknown value")
    );
}

/// The output fields a branch declares (for the editor's variable picker) are exactly
/// the keys the node puts out on it.
#[tokio::test]
async fn entity_branches_declare_their_output() {
    let h = harness().await;
    let registry = caviar_nodes::build_default_registry(common::http()).unwrap();
    let account = h
        .engine
        .domain()
        .finance
        .create_account(from_value(json!({ "name": "Main" })))
        .await
        .unwrap();
    let check = |key: &str, branch: &str, output: &Value| {
        let node = registry.get(key).unwrap();
        let declared = node
            .branches(&rr_value::RRValue::empty_map())
            .into_iter()
            .find(|b| b.key == branch)
            .unwrap_or_else(|| panic!("{key} has no branch {branch}"))
            .output;
        let mut declared: Vec<&str> = declared.iter().map(|f| f.name.as_str()).collect();
        let mut actual: Vec<&str> = output
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        declared.sort_unstable();
        actual.sort_unstable();
        assert_eq!(declared, actual, "{key} → {branch}");
    };

    let (branch, invoice) = step(
        &h,
        "finance_create_invoice",
        json!({ "provider": "Synthetic Co", "amount_cents": 1000 }),
    )
    .await;
    check("finance_create_invoice", &branch, &invoice);
    let (branch, updated) = step(
        &h,
        "finance_update_invoice",
        json!({ "id": invoice["id"], "description": "Water" }),
    )
    .await;
    check("finance_update_invoice", &branch, &updated);

    let row = json!({ "kind": "expense", "amount_cents": 500, "account_id": account.id, "date": "2026-03-06",
                      "description": "SYNTHETIC", "external_fingerprint": "fp-1" });
    let (branch, created) = step(&h, "finance_create_ledger_row", row.clone()).await;
    assert_eq!(branch, "created");
    check("finance_create_ledger_row", &branch, &created);
    let (branch, duplicate) = step(&h, "finance_create_ledger_row", row).await;
    assert_eq!(branch, "duplicate");
    check("finance_create_ledger_row", &branch, &duplicate);

    let (branch, pkg) = step(
        &h,
        "package_create",
        json!({ "description": "Lamp", "provider": "Synthetic Post" }),
    )
    .await;
    check("package_create", &branch, &pkg);
    let (branch, moved) = step(
        &h,
        "package_update",
        json!({ "id": pkg["id"], "status": "in_transit" }),
    )
    .await;
    check("package_update", &branch, &moved);
}

#[tokio::test]
async fn categories_are_listed_with_lookup_shapes() {
    let h = harness().await;
    let key = "finance_list_categories";
    let (branch, out) = step(&h, key, json!({})).await;
    assert_eq!(branch, "empty");
    assert_eq!(
        out,
        json!({ "categories": [], "names": [], "by_name": {}, "count": 0 })
    );

    let finance = &h.engine.domain().finance;
    let mut ids = Vec::new();
    for name in ["Utilities", "Água"] {
        let category = from_value(json!({ "name": name }));
        ids.push(finance.create_category(category).await.unwrap().id);
    }
    let (branch, out) = step(&h, key, json!({ "search": "" })).await;
    assert_eq!((branch.as_str(), &out["count"]), ("ok", &json!(2)));
    assert_eq!(out["names"].as_array().unwrap().len(), 2);
    assert_eq!(
        out["by_name"],
        json!({ "Utilities": ids[0], "Água": ids[1] })
    );
    let (_, out) = step(&h, key, json!({ "search": "ÁGUA" })).await;
    assert_eq!(out["names"], json!(["Água"]));
    assert_eq!(out["categories"][0]["id"], json!(ids[1]));
}
