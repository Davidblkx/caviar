mod common;

use axum::http::{HeaderName, Method, StatusCode};
use caviar_core::workflow::{WorkflowDefinition, WorkflowRecord};
use caviar_protocol::workflows::WorkflowStatus;
use caviar_storage::jobs::JobFilter;
use caviar_storage::workflows::WorkflowRepo;
use common::TestApp;
use serde_json::{Value, json};
use uuid::Uuid;

type Auth = (HeaderName, String);

struct Api {
    app: TestApp,
    auth: Auth,
}

impl Api {
    async fn new() -> Self {
        let app = TestApp::new().await;
        let auth = app.login().await;
        Self { app, auth }
    }

    async fn call(&self, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let res = self
            .app
            .send(method, uri, Some(self.auth.clone()), body)
            .await;
        let status = res.status;
        let body = if status == StatusCode::NO_CONTENT {
            Value::Null
        } else {
            res.json()
        };
        (status, body)
    }

    async fn get(&self, uri: &str) -> Value {
        let (status, body) = self.call(Method::GET, uri, None).await;
        assert_eq!(status, StatusCode::OK, "GET {uri}: {body}");
        body
    }

    async fn post(&self, uri: &str, body: Value) -> Value {
        let (status, res) = self.call(Method::POST, uri, Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "POST {uri}: {res}");
        res
    }

    async fn put(&self, uri: &str, body: Value) -> Value {
        let (status, res) = self.call(Method::PUT, uri, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "PUT {uri}: {res}");
        res
    }

    async fn delete(&self, uri: &str) -> StatusCode {
        self.call(Method::DELETE, uri, None).await.0
    }

    async fn id_of(&self, uri: &str, body: Value) -> String {
        self.post(uri, body).await["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn account(&self) -> String {
        self.id_of(
            "/api/v1/finance/accounts",
            json!({ "name": "Main", "bank": "Synthetic Bank" }),
        )
        .await
    }

    async fn invoice(&self, provider: &str, amount: i64) -> Value {
        self.post(
            "/api/v1/finance/invoices",
            json!({
                "provider": provider, "amount_cents": amount,
                "invoice_date": "2099-01-01", "due_date": "2099-01-31"
            }),
        )
        .await
    }

    async fn reconcile(&self, links: Value) -> Value {
        let uri = "/api/v1/finance/invoices/reconcile";
        let body = json!({ "links": links });
        let (status, body) = self.call(Method::POST, uri, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn expense(&self, account: &str, amount: i64, extra: Value) -> Value {
        let mut body = json!({
            "kind": "expense", "amount_cents": amount, "date": today(), "account_id": account
        });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        self.post("/api/v1/finance/ledger", body).await
    }
}

fn today() -> String {
    chrono::Utc::now().date_naive().to_string()
}

#[tokio::test]
async fn crud_for_every_entity() {
    let api = Api::new().await;
    let f = "/api/v1/finance";

    // Users
    let ana = api
        .id_of(&format!("{f}/users"), json!({ "name": "Ana" }))
        .await;
    api.put(&format!("{f}/users/{ana}"), json!({ "name": "Ana Silva" }))
        .await;
    let (status, _) = api
        .call(
            Method::POST,
            &format!("{f}/users"),
            Some(json!({ "name": "Ana Silva" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = api
        .call(
            Method::POST,
            &format!("{f}/users"),
            Some(json!({ "name": "  " })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Categories
    let cat = api
        .id_of(
            &format!("{f}/categories"),
            json!({ "name": "Utilities", "color": "#61afef" }),
        )
        .await;
    let updated = api
        .put(
            &format!("{f}/categories/{cat}"),
            json!({ "name": "Home", "icon": "house" }),
        )
        .await;
    assert_eq!(
        (updated["name"].as_str(), updated["color"].as_str()),
        (Some("Home"), None)
    );

    // Accounts & cards
    let acc = api
        .id_of(
            &format!("{f}/accounts"),
            json!({ "name": "Joint", "user_id": ana, "currency": "eur", "iban": "pt50 0000 0000" }),
        )
        .await;
    let accounts = api.get(&format!("{f}/accounts")).await;
    assert_eq!(accounts[0]["currency"], "EUR");
    assert_eq!(accounts[0]["iban"], "PT5000000000");
    let card = api
        .id_of(
            &format!("{f}/credit-cards"),
            json!({ "name": "Visa", "account_id": acc, "last4": "4242" }),
        )
        .await;
    let (status, _) = api
        .call(
            Method::POST,
            &format!("{f}/credit-cards"),
            Some(json!({ "name": "Bad", "last4": "42" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let card_dto = api
        .put(
            &format!("{f}/credit-cards/{card}"),
            json!({ "name": "Visa Gold", "physical": false }),
        )
        .await;
    assert_eq!(card_dto["physical"], false);

    // Budgets
    let budget = api
        .post(
            &format!("{f}/budgets"),
            json!({ "name": "Home", "amount_cents": 50000, "frequency": "monthly", "category_ids": [cat, cat] }),
        )
        .await;
    assert_eq!(budget["category_ids"], json!([cat]));
    let budget_id = budget["id"].as_str().unwrap();
    api.put(
        &format!("{f}/budgets/{budget_id}"),
        json!({ "name": "Home", "amount_cents": 60000, "frequency": "weekly" }),
    )
    .await;
    assert_eq!(
        api.get(&format!("{f}/budgets")).await[0]["category_ids"],
        json!([])
    );
    let (status, _) = api
        .call(
            Method::POST,
            &format!("{f}/budgets"),
            Some(json!({ "name": "x", "amount_cents": -1, "frequency": "daily" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Invoices
    let invoice = api.invoice("Water Co", 2500).await;
    let inv = invoice["id"].as_str().unwrap();
    assert_eq!(invoice["status"], "undefined");
    let fetched = api.get(&format!("{f}/invoices/{inv}")).await;
    assert_eq!(fetched, invoice);
    let edited = api
        .put(
            &format!("{f}/invoices/{inv}"),
            json!({ "provider": "Water Co", "amount_cents": 2600, "invoice_date": "2099-01-01",
                    "due_date": "2099-01-31", "status": "cancelled" }),
        )
        .await;
    assert_eq!(
        (edited["status"].as_str(), edited["amount_cents"].as_i64()),
        (Some("cancelled"), Some(2600))
    );
    let (status, _) = api
        .call(
            Method::POST,
            &format!("{f}/invoices"),
            Some(json!({ "provider": "x", "amount_cents": 1, "invoice_date": "2099-02-01", "due_date": "2099-01-01" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let past = api
        .post(
            &format!("{f}/invoices"),
            json!({ "provider": "Gas", "amount_cents": 900, "invoice_date": "2020-01-01", "due_date": "2020-01-31" }),
        )
        .await;
    // `undefined` never becomes overdue; a manual "Not Paid" (`unpaid`) past due does.
    assert_eq!(past["status"], "undefined");
    let past_id = past["id"].as_str().unwrap();
    let count = |q: &'static str| {
        let api = &api;
        async move {
            api.get(&format!("{f}/invoices?status={q}"))
                .await
                .as_array()
                .unwrap()
                .len()
        }
    };
    assert_eq!((count("overdue").await, count("undefined").await), (0, 1));
    let not_paid = api
        .put(
            &format!("{f}/invoices/{past_id}"),
            json!({ "provider": "Gas", "amount_cents": 900, "invoice_date": "2020-01-01",
                    "due_date": "2020-01-31", "status": "unpaid" }),
        )
        .await;
    assert_eq!(not_paid["status"], "overdue");
    assert_eq!((count("overdue").await, count("undefined").await), (1, 0));
    // Editing other fields keeps the manual status.
    let renamed = api
        .put(
            &format!("{f}/invoices/{past_id}"),
            json!({ "provider": "Gas & Co", "amount_cents": 900, "invoice_date": "2020-01-01",
                    "due_date": "2020-01-31" }),
        )
        .await;
    assert_eq!(renamed["status"], "overdue");
    // Derived statuses cannot be set by hand.
    for derived in ["partially_paid", "overdue"] {
        let (status, _) = api
            .call(
                Method::POST,
                &format!("{f}/invoices"),
                Some(
                    json!({ "provider": "x", "amount_cents": 1, "invoice_date": "2099-01-01",
                             "due_date": "2099-01-01", "status": derived }),
                ),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{derived}");
        let (status, _) = api
            .call(
                Method::PUT,
                &format!("{f}/invoices/{past_id}"),
                Some(
                    json!({ "provider": "Gas", "amount_cents": 900, "invoice_date": "2020-01-01",
                             "due_date": "2020-01-31", "status": derived }),
                ),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{derived}");
    }

    // Ledger
    let row = api
        .expense(
            &acc,
            1234,
            json!({ "description": "Groceries", "user_id": ana }),
        )
        .await;
    let row_id = row["id"].as_str().unwrap();
    let edited = api
        .put(
            &format!("{f}/ledger/{row_id}"),
            json!({ "kind": "expense", "amount_cents": 1300, "date": today(), "account_id": acc, "notes": "weekly shop" }),
        )
        .await;
    assert_eq!(edited["notes"], "weekly shop");
    assert_eq!(
        api.get(&format!("{f}/ledger?account_id={acc}"))
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (status, body) = api
        .call(Method::DELETE, &format!("{f}/accounts/{acc}"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    // Deletes
    assert_eq!(
        api.delete(&format!("{f}/ledger/{row_id}")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        api.delete(&format!("{f}/invoices/{inv}")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        api.delete(&format!("{f}/invoices/{inv}")).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        api.delete(&format!("{f}/budgets/{budget_id}")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        api.delete(&format!("{f}/credit-cards/{card}")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        api.delete(&format!("{f}/accounts/{acc}")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        api.delete(&format!("{f}/categories/{cat}")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        api.delete(&format!("{f}/users/{ana}")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        api.delete(&format!("{f}/users/not-a-uuid")).await,
        StatusCode::NOT_FOUND
    );

    // Read-only tokens can read but not write.
    let reader = api.app.api_token("read_only").await;
    let res = api
        .app
        .send(
            Method::GET,
            &format!("{f}/summary"),
            Some(reader.clone()),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let res = api
        .app
        .send(
            Method::POST,
            &format!("{f}/users"),
            Some(reader),
            Some(json!({ "name": "x" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn provider_mappings_auto_assign_categories() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let energy = api
        .id_of(&format!("{f}/categories"), json!({ "name": "Energy" }))
        .await;
    let ev = api
        .id_of(&format!("{f}/categories"), json!({ "name": "EV charging" }))
        .await;
    let other = api
        .id_of(&format!("{f}/categories"), json!({ "name": "Other" }))
        .await;

    let mapping = api
        .post(
            &format!("{f}/provider-mappings"),
            json!({ "provider_pattern": "  EDP ", "match_mode": "contains", "category_id": energy }),
        )
        .await;
    assert_eq!(mapping["provider_pattern"], "edp");
    assert_eq!(mapping["category_name"], "Energy");
    api.post(
        &format!("{f}/provider-mappings"),
        json!({ "provider_pattern": "edp mobility", "match_mode": "contains", "category_id": ev }),
    )
    .await;
    api.post(
        &format!("{f}/provider-mappings"),
        json!({ "provider_pattern": "EDP Comercial", "match_mode": "exact", "category_id": other }),
    )
    .await;
    let (status, _) = api
        .call(
            Method::POST,
            &format!("{f}/provider-mappings"),
            Some(json!({ "provider_pattern": "edp", "match_mode": "exact", "category_id": other })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "patterns are unique");
    let (status, _) = api
        .call(
            Method::POST,
            &format!("{f}/provider-mappings"),
            Some(json!({ "provider_pattern": " ", "match_mode": "exact", "category_id": other })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Exact beats contains; the longest contains pattern wins; no match stays empty.
    assert_eq!(
        api.invoice(" EDP Comercial ", 100).await["category_id"],
        other.as_str()
    );
    assert_eq!(
        api.invoice("EDP Mobility Lda", 100).await["category_id"],
        ev.as_str()
    );
    assert_eq!(
        api.invoice("Fatura EDP", 100).await["category_id"],
        energy.as_str()
    );
    assert_eq!(api.invoice("Bakery", 100).await["category_id"], Value::Null);

    // An explicit category is never overwritten.
    let explicit = api
        .post(
            &format!("{f}/invoices"),
            json!({ "provider": "EDP", "amount_cents": 1, "invoice_date": "2099-01-01",
                    "due_date": "2099-01-01", "category_id": ev }),
        )
        .await;
    assert_eq!(explicit["category_id"], ev.as_str());

    // Ledger rows: merchant first, then description.
    let acc = api.account().await;
    let by_merchant = api
        .expense(
            &acc,
            500,
            json!({ "merchant": "EDP Mobility", "description": "edp comercial" }),
        )
        .await;
    assert_eq!(by_merchant["category_id"], ev.as_str());
    let by_description = api
        .expense(
            &acc,
            500,
            json!({ "merchant": "Unknown shop", "description": "DD EDP COMERCIAL" }),
        )
        .await;
    assert_eq!(by_description["category_id"], energy.as_str());
    let kept = api
        .expense(
            &acc,
            500,
            json!({ "merchant": "EDP", "category_id": other }),
        )
        .await;
    assert_eq!(kept["category_id"], other.as_str());
}

#[tokio::test]
async fn invoice_consolidation() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let acc = api.account().await;

    // 1:1 — paying creates the ledger row and marks the invoice paid.
    let inv = api.invoice("Internet", 3999).await;
    let inv_id = inv["id"].as_str().unwrap();
    let paid = api
        .post(
            &format!("{f}/invoices/{inv_id}/pay"),
            json!({ "account_id": acc }),
        )
        .await;
    assert_eq!(paid["invoice"]["status"], "paid");
    assert_eq!(paid["invoice"]["paid_cents"], 3999);
    assert!(paid["invoice"]["paid_at"].is_string());
    assert_eq!(paid["ledger_row"]["amount_cents"], 3999);
    assert_eq!(paid["ledger_row"]["allocated_cents"], 3999);
    assert_eq!(paid["ledger_row"]["linked_invoice_ids"], json!([inv_id]));
    assert_eq!(paid["ledger_row"]["merchant"], "Internet");
    let (status, _) = api
        .call(
            Method::POST,
            &format!("{f}/invoices/{inv_id}/pay"),
            Some(json!({ "account_id": acc })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "already paid");
    // While payments are linked, the status cannot be changed by hand.
    for manual in ["undefined", "unpaid", "paid", "cancelled"] {
        let (status, body) = api
            .call(
                Method::PUT,
                &format!("{f}/invoices/{inv_id}"),
                Some(json!({ "provider": "Internet", "amount_cents": 3999,
                             "invoice_date": inv["invoice_date"], "due_date": inv["due_date"],
                             "status": manual })),
            )
            .await;
        assert_eq!(status, StatusCode::CONFLICT, "{manual}: {body}");
    }

    // N:1 — one bank debit pays two EV charging invoices.
    let ev1 = api.invoice("EV charging", 1200).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let ev2 = api.invoice("EV charging", 800).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let debit = api
        .expense(&acc, 2000, json!({ "description": "EV MONTHLY" }))
        .await;
    let debit_id = debit["id"].as_str().unwrap();
    let (status, body) = api
        .call(
            Method::POST,
            &format!("{f}/invoices/reconcile"),
            Some(json!({ "links": [
                { "invoice_id": ev1, "ledger_row_id": debit_id, "allocated_cents": 1200 },
                { "invoice_id": ev2, "ledger_row_id": debit_id, "allocated_cents": 800 },
            ] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body.as_array()
            .unwrap()
            .iter()
            .all(|i| i["status"] == "paid")
    );
    let row = api.get(&format!("{f}/ledger/{debit_id}")).await;
    assert_eq!(row["allocated_cents"], 2000);
    // Each invoice lists the ledger rows paying it.
    let allocations = api.get(&format!("{f}/invoices/{ev1}")).await["allocations"].clone();
    assert_eq!(
        allocations,
        json!([{ "ledger_row_id": debit_id, "allocated_cents": 1200,
                 "date": today(), "description": "EV MONTHLY" }])
    );
    assert_eq!(row["linked_invoice_ids"].as_array().unwrap().len(), 2);

    // Over-allocating a ledger row is rejected and changes nothing.
    let ev3 = api.invoice("EV charging", 500).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, body) = api
        .call(
            Method::POST,
            &format!("{f}/invoices/reconcile"),
            Some(json!({ "links": [{ "invoice_id": ev3, "ledger_row_id": debit_id, "allocated_cents": 1 }] })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        api.get(&format!("{f}/invoices/{ev3}")).await["status"],
        "undefined"
    );
    assert_eq!(
        api.get(&format!("{f}/ledger/{debit_id}")).await["allocated_cents"],
        2000
    );
    let (status, _) = api
        .call(
            Method::POST,
            &format!("{f}/invoices/reconcile"),
            Some(json!({ "links": [{ "invoice_id": ev3, "ledger_row_id": debit_id, "allocated_cents": 0 }] })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Unlinking the last payment reverts the status to `undefined`.
    let (status, body) = api
        .call(
            Method::DELETE,
            &format!("{f}/reconciliations/{ev2}/{debit_id}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (body["status"].as_str(), body["paid_at"].is_null()),
        (Some("undefined"), true)
    );
    assert_eq!(
        api.delete(&format!("{f}/reconciliations/{ev2}/{debit_id}"))
            .await,
        StatusCode::NOT_FOUND
    );

    // 1:N — two installments: partially paid, then paid.
    let tv = api.invoice("TV", 10000).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let first = api
        .post(
            &format!("{f}/invoices/{tv}/pay"),
            json!({ "account_id": acc, "amount_cents": 4000 }),
        )
        .await;
    assert_eq!(first["invoice"]["status"], "partially_paid");
    assert_eq!(first["invoice"]["paid_cents"], 4000);
    let second = api
        .expense(&acc, 6000, json!({ "description": "TV 2/2" }))
        .await;
    let (status, body) = api
        .call(
            Method::POST,
            &format!("{f}/invoices/reconcile"),
            Some(json!({ "links": [{ "invoice_id": tv, "ledger_row_id": second["id"], "allocated_cents": 6000 }] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body[0]["status"], "paid");

    // Deleting a paying ledger row re-opens the invoice; lowering below allocation is refused.
    let (status, _) = api
        .call(
            Method::PUT,
            &format!("{f}/ledger/{}", second["id"].as_str().unwrap()),
            Some(json!({ "kind": "expense", "amount_cents": 10, "date": today(), "account_id": acc })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        api.delete(&format!("{f}/ledger/{}", second["id"].as_str().unwrap()))
            .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        api.get(&format!("{f}/invoices/{tv}")).await["status"],
        "partially_paid"
    );
}

#[tokio::test]
async fn manually_paid_invoices() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let acc = api.account().await;
    let body = |provider: &str, status: Value| {
        json!({ "provider": provider, "amount_cents": 3000, "invoice_date": "2020-01-01",
                "due_date": "2020-01-31", "status": status })
    };

    let created = api
        .post(&format!("{f}/invoices"), body("Gas", json!("paid")))
        .await;
    assert_eq!(
        (&created["status"], &created["paid_cents"]),
        (&json!("paid"), &json!(0))
    );
    assert!(created["paid_at"].is_string());
    let summary = api.get(&format!("{f}/summary")).await;
    assert_eq!(summary["unpaid_invoices_count"], 0, "{summary}");
    assert_eq!(summary["upcoming_invoices"], json!([]));

    // Editing keeps it paid; changing the status clears or sets `paid_at`.
    let uri = format!("{f}/invoices/{}", created["id"].as_str().unwrap());
    let edited = api.put(&uri, body("Gas & Co", Value::Null)).await;
    assert_eq!(edited["provider"], "Gas & Co");
    assert_eq!(
        (&edited["status"], &edited["paid_at"]),
        (&json!("paid"), &created["paid_at"])
    );
    let open = api.put(&uri, body("Gas", json!("undefined"))).await;
    assert_eq!(
        (&open["status"], &open["paid_at"]),
        (&json!("undefined"), &Value::Null)
    );
    let paid = api.put(&uri, body("Gas", json!("paid"))).await;
    assert_eq!(paid["status"], "paid");
    assert!(paid["paid_at"].is_string());

    // Its bank debit can still be linked; removing it (either way) re-opens the invoice.
    for delete_row in [false, true] {
        let paid = api.put(&uri, body("Gas", json!("paid"))).await;
        let row = api
            .expense(&acc, 3000, json!({ "description": "GAS" }))
            .await;
        let row_id = row["id"].as_str().unwrap();
        let linked = api
            .call(
                Method::POST,
                &format!("{f}/invoices/reconcile"),
                Some(
                    json!({ "links": [{ "invoice_id": paid["id"], "ledger_row_id": row_id,
                                         "allocated_cents": 3000 }] }),
                ),
            )
            .await;
        assert_eq!(linked.0, StatusCode::OK, "{}", linked.1);
        let linked = &linked.1[0];
        assert_eq!(
            (&linked["status"], &linked["paid_cents"], &linked["paid_at"]),
            (&json!("paid"), &json!(3000), &paid["paid_at"])
        );
        let link = format!(
            "{f}/reconciliations/{}/{row_id}",
            paid["id"].as_str().unwrap()
        );
        let row = format!("{f}/ledger/{row_id}");
        let (status, _) = api
            .call(Method::DELETE, if delete_row { &row } else { &link }, None)
            .await;
        assert!(status.is_success());
        let reopened = api.get(&uri).await;
        assert_eq!(
            (&reopened["status"], &reopened["paid_at"]),
            (&json!("undefined"), &Value::Null)
        );
    }

    // Recording a new payment works too; a partial one decides the status.
    api.put(&uri, body("Gas", json!("paid"))).await;
    let res = api
        .post(
            &format!("{uri}/pay"),
            json!({ "account_id": acc, "amount_cents": 1000 }),
        )
        .await;
    assert_eq!(
        (&res["invoice"]["status"], &res["invoice"]["paid_at"]),
        (&json!("partially_paid"), &Value::Null)
    );
}

#[tokio::test]
async fn budget_status_rules() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let acc = api.account().await;
    let ana = api
        .id_of(&format!("{f}/users"), json!({ "name": "Ana" }))
        .await;
    let rui = api
        .id_of(&format!("{f}/users"), json!({ "name": "Rui" }))
        .await;
    let food = api
        .id_of(&format!("{f}/categories"), json!({ "name": "Food" }))
        .await;
    let fun = api
        .id_of(&format!("{f}/categories"), json!({ "name": "Fun" }))
        .await;

    let shared = api
        .id_of(&format!("{f}/budgets"), json!({ "name": "Food", "amount_cents": 10000, "frequency": "monthly", "category_ids": [food] }))
        .await;
    let personal = api
        .id_of(&format!("{f}/budgets"), json!({ "name": "Ana food", "amount_cents": 4000, "frequency": "monthly", "user_id": ana, "category_ids": [food] }))
        .await;
    let everything = api
        .id_of(
            &format!("{f}/budgets"),
            json!({ "name": "All", "amount_cents": 1000, "frequency": "weekly" }),
        )
        .await;

    api.expense(&acc, 3000, json!({ "category_id": food, "user_id": ana }))
        .await;
    api.expense(&acc, 2000, json!({ "category_id": food, "user_id": rui }))
        .await;
    api.expense(&acc, 500, json!({ "category_id": food })).await;
    api.expense(&acc, 700, json!({ "category_id": fun, "user_id": ana }))
        .await;
    api.expense(
        &acc,
        9999,
        json!({ "category_id": food, "excluded_from_budget": true }),
    )
    .await;
    api.expense(&acc, 4444, json!({ "category_id": food, "kind": "income" }))
        .await;
    api.expense(
        &acc,
        8888,
        json!({ "category_id": food, "date": "2001-01-01" }),
    )
    .await;
    api.expense(
        &acc,
        7777,
        json!({ "category_id": food, "currency": "USD" }),
    )
    .await;

    let statuses = api.get(&format!("{f}/budgets/status")).await;
    let status_of = |id: &str| {
        statuses
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["budget"]["id"] == id)
            .unwrap()
            .clone()
    };
    let s = status_of(&shared);
    assert_eq!(
        (s["spent_cents"].as_i64(), s["remaining_cents"].as_i64()),
        (Some(5500), Some(4500))
    );
    assert_eq!(s["percent_used"], 55.0);
    let p = status_of(&personal);
    assert_eq!(p["spent_cents"], 3000);
    let e = status_of(&everything);
    assert_eq!(
        (e["spent_cents"].as_i64(), e["remaining_cents"].as_i64()),
        (Some(6200), Some(0))
    );
    assert_eq!(e["percent_used"], 620.0);

    let summary = api.get(&format!("{f}/summary")).await;
    assert_eq!(summary["budgets"].as_array().unwrap().len(), 3);
    assert_eq!(summary["income_cents"], 4444);
    assert_eq!(
        summary["currency"], "EUR",
        "the default currency labels the totals"
    );
    assert_eq!(
        summary["expense_cents"],
        3000 + 2000 + 500 + 700 + 9999 + 7777
    );
    let (status, _) = api
        .call(Method::GET, &format!("{f}/summary?month=2026-13"), None)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let old = api.get(&format!("{f}/summary?month=2001-01")).await;
    assert_eq!(
        (old["month"].as_str(), old["expense_cents"].as_i64()),
        (Some("2001-01"), Some(8888))
    );
}

#[tokio::test]
async fn transfers_are_listed_but_never_totalled() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let acc = api.account().await;
    api.id_of(
        &format!("{f}/budgets"),
        json!({ "name": "All", "amount_cents": 10000, "frequency": "monthly" }),
    )
    .await;
    api.expense(&acc, 1000, json!({})).await;
    api.expense(&acc, 5000, json!({ "kind": "income" })).await;
    let out = api
        .expense(&acc, 20000, json!({ "kind": "transfer_out" }))
        .await;
    let back = api
        .expense(&acc, 30000, json!({ "kind": "transfer_in" }))
        .await;
    assert_eq!(out["kind"], "transfer_out");

    for (kind, row) in [("transfer_out", &out), ("transfer_in", &back)] {
        let rows = api.get(&format!("{f}/ledger?kind={kind}")).await;
        assert_eq!(rows.as_array().unwrap().len(), 1, "{kind}");
        assert_eq!(rows[0]["id"], row["id"]);
    }
    let all = api.get(&format!("{f}/ledger")).await;
    assert_eq!(all.as_array().unwrap().len(), 4);

    let summary = api.get(&format!("{f}/summary")).await;
    assert_eq!(
        [
            &summary["income_cents"],
            &summary["expense_cents"],
            &summary["net_cents"]
        ],
        [5000, 1000, 4000]
    );
    assert_eq!(summary["budgets"][0]["spent_cents"], 1000);
}

#[tokio::test]
async fn outgoing_transfers_pay_invoices() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let acc = api.account().await;
    let unprocessable = async |method: Method, uri: String, body: Value| {
        let (status, body) = api.call(method, &uri, Some(body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {body}");
    };

    // Pay: a transfer settles the invoice without becoming an expense.
    let bill = api.invoice("Card bill", 5000).await;
    let pay = format!("{f}/invoices/{}/pay", bill["id"].as_str().unwrap());
    for kind in ["income", "transfer_in"] {
        unprocessable(
            Method::POST,
            pay.clone(),
            json!({ "account_id": acc, "kind": kind }),
        )
        .await;
    }
    let paid = api
        .post(&pay, json!({ "account_id": acc, "kind": "transfer_out" }))
        .await;
    assert_eq!(paid["invoice"]["status"], "paid");
    assert_eq!(paid["ledger_row"]["kind"], "transfer_out");
    let summary = api.get(&format!("{f}/summary")).await;
    assert_eq!(summary["expense_cents"], 0);

    // Match: only money leaving the account can pay.
    let invoice = api.invoice("Insurance", 700).await;
    let link = |row: &Value| json!([{ "invoice_id": invoice["id"], "ledger_row_id": row["id"], "allocated_cents": 700 }]);
    let reconcile = format!("{f}/invoices/reconcile");
    for kind in ["income", "transfer_in"] {
        let row = api.expense(&acc, 700, json!({ "kind": kind })).await;
        unprocessable(
            Method::POST,
            reconcile.clone(),
            json!({ "links": link(&row) }),
        )
        .await;
    }
    let row = api
        .expense(&acc, 700, json!({ "kind": "transfer_out" }))
        .await;
    let updated = api.reconcile(link(&row)).await;
    assert_eq!(updated[0]["status"], "paid");

    // Once allocated, the row can only switch between the kinds that pay.
    let uri = format!("{f}/ledger/{}", row["id"].as_str().unwrap());
    let body = |kind: &str| json!({ "kind": kind, "amount_cents": 700, "date": today(), "account_id": acc });
    for kind in ["expense", "transfer_out"] {
        assert_eq!(api.put(&uri, body(kind)).await["kind"], kind);
    }
    for kind in ["income", "transfer_in"] {
        unprocessable(Method::PUT, uri.clone(), body(kind)).await;
    }
}

#[tokio::test]
async fn matching_fills_an_empty_ledger_category() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let acc = api.account().await;
    let mut categories = Vec::new();
    for name in ["A", "B", "C"] {
        categories.push(
            api.id_of(&format!("{f}/categories"), json!({ "name": name }))
                .await,
        );
    }
    let [a, b, c] = [0, 1, 2].map(|i| categories[i].as_str());
    let cases = [
        (None, vec![Some(a)], Some(a)),
        (None, vec![Some(a), Some(a)], Some(a)),
        (None, vec![Some(a), None], Some(a)),
        (None, vec![Some(a), Some(b)], None),
        (None, vec![None], None),
        (Some(c), vec![Some(a)], Some(c)),
        (Some(c), vec![Some(a), Some(b)], Some(c)),
    ];
    for (own, invoices, expected) in cases {
        let row = api.expense(&acc, 1000, json!({ "category_id": own })).await;
        let mut links = Vec::new();
        for category in &invoices {
            let invoice = api
                .post(
                    &format!("{f}/invoices"),
                    json!({ "provider": "Synthetic", "amount_cents": 100, "category_id": category,
                            "invoice_date": "2099-01-01", "due_date": "2099-01-31" }),
                )
                .await;
            links.push(
                json!({ "invoice_id": invoice["id"], "ledger_row_id": row["id"],
                               "allocated_cents": 100 }),
            );
        }
        api.reconcile(Value::from(links)).await;
        let row = api
            .get(&format!("{f}/ledger/{}", row["id"].as_str().unwrap()))
            .await;
        assert_eq!(
            row["category_id"].as_str(),
            expected,
            "{own:?} matched to {invoices:?}"
        );
    }
}

#[tokio::test]
async fn duplicate_fingerprint_conflicts() {
    let api = Api::new().await;
    let acc = api.account().await;
    let other = api.account().await;
    let first = api
        .expense(&acc, 100, json!({ "external_fingerprint": "bank-123" }))
        .await;
    let (status, body) = api
        .call(
            Method::POST,
            "/api/v1/finance/ledger",
            Some(
                json!({ "kind": "expense", "amount_cents": 100, "date": today(),
                         "account_id": acc, "external_fingerprint": "bank-123" }),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "duplicate_ledger_row");
    assert_eq!(body["details"]["existing"]["id"], first["id"]);
    assert_eq!(
        api.get("/api/v1/finance/ledger")
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // The same fingerprint on another account is a different transaction.
    api.expense(&other, 100, json!({ "external_fingerprint": "bank-123" }))
        .await;
}

#[tokio::test]
async fn creating_invoice_starts_subscribed_workflow() {
    let api = Api::new().await;
    let now = caviar_storage::time::now();
    let definition: WorkflowDefinition = serde_json::from_value(json!({
        "nodes": { "e": { "id": "e", "node_key": "echo" } }
    }))
    .unwrap();
    let record = WorkflowRecord {
        id: Uuid::now_v7(),
        name: "On invoice".into(),
        description: String::new(),
        status: WorkflowStatus::Active,
        validation_errors: vec![],
        cron: None,
        subscribed_events: vec!["finance.invoice.created".into()],
        input_type_id: None,
        folder_id: None,
        definition,
        created_at: now,
        updated_at: now,
    };
    WorkflowRepo::new(api.app.state.db.clone())
        .create(&record.to_row().unwrap())
        .await
        .unwrap();
    let mut sse = api.app.state.engine.sse().subscribe();

    let invoice = api.invoice("Synthetic Telecom", 2999).await;
    let jobs = api
        .app
        .state
        .engine
        .jobs()
        .list(&JobFilter::default())
        .await
        .unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].workflow_id, record.id);
    assert_eq!(jobs[0].trigger_source, "finance.invoice.created");
    let input: Value = serde_json::from_str(&jobs[0].input_json).unwrap();
    assert_eq!(input["id"], invoice["id"]);
    assert_eq!(input["provider"], "Synthetic Telecom");
    assert_eq!(input["amount_cents"], 2999);

    let mut seen_domain = false;
    while let Ok(event) = sse.try_recv() {
        if matches!(event, caviar_protocol::sse::SseEvent::DomainChanged { ref domain } if domain == "finance")
        {
            seen_domain = true;
        }
    }
    assert!(seen_domain);
}

#[tokio::test]
async fn owner_filters_and_search() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let acc = api.account().await;
    let ana = api
        .id_of(&format!("{f}/users"), json!({ "name": "Ana" }))
        .await;
    let budget = |name: &str, user: Option<&str>| json!({ "name": name, "amount_cents": 10000, "frequency": "monthly", "user_id": user });
    api.post(&format!("{f}/budgets"), budget("Hers", Some(&ana)))
        .await;
    api.post(&format!("{f}/budgets"), budget("Home", None))
        .await;
    api.expense(
        &acc,
        1000,
        json!({ "description": "Market", "user_id": ana }),
    )
    .await;
    api.expense(
        &acc,
        300,
        json!({ "description": "Bakery", "merchant": "Synthetic Breads" }),
    )
    .await;
    let mut shared = api.invoice("Water", 500).await;
    let mut hers = api.invoice("Gym", 700).await;
    hers["user_id"] = json!(ana);
    let hers_id = hers["id"].as_str().unwrap().to_owned();
    api.put(&format!("{f}/invoices/{hers_id}"), hers).await;
    shared["user_id"] = Value::Null;

    let names = |v: &Value, key: &str| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|x| x[key].as_str().unwrap().to_owned())
            .collect()
    };
    let all = api.get(&format!("{f}/summary")).await;
    assert_eq!(all["expense_cents"], 1300);
    assert_eq!(all["unpaid_invoices_total_cents"], 1200);
    assert_eq!(all["budgets"].as_array().unwrap().len(), 2);

    let mine = api.get(&format!("{f}/summary?user_id={ana}")).await;
    assert_eq!(mine["expense_cents"], 1000);
    assert_eq!(mine["unpaid_invoices_total_cents"], 700);
    let budgets: Vec<_> = mine["budgets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["budget"]["name"].clone())
        .collect();
    assert_eq!(budgets, vec![json!("Hers")]);

    let home = api.get(&format!("{f}/summary?shared_only=true")).await;
    assert_eq!(home["expense_cents"], 300);
    assert_eq!(home["unpaid_invoices_total_cents"], 500);
    assert_eq!(home["budgets"][0]["budget"]["name"], "Home");

    let invoices = api.get(&format!("{f}/invoices?shared_only=true")).await;
    assert_eq!(names(&invoices, "provider"), vec!["Water"]);
    let ledger = api.get(&format!("{f}/ledger?shared_only=true")).await;
    assert_eq!(names(&ledger, "description"), vec!["Bakery"]);
    // Search covers the merchant as well as the description, ignoring case.
    let found = api.get(&format!("{f}/ledger?search=breads")).await;
    assert_eq!(names(&found, "description"), vec!["Bakery"]);
    let found = api.get(&format!("{f}/ledger?search=MARK")).await;
    assert_eq!(names(&found, "description"), vec!["Market"]);
}

#[tokio::test]
async fn summary_lists_upcoming_invoices() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let account = api.account().await;
    let ana = api
        .id_of(&format!("{f}/users"), json!({ "name": "Ana" }))
        .await;
    let due =
        |days: i64| (chrono::Utc::now().date_naive() + chrono::Duration::days(days)).to_string();
    let invoice = |provider: &'static str, days: i64, extra: Value| {
        let mut body = json!({
            "provider": provider, "amount_cents": 1000, "invoice_date": "2020-01-01",
            "due_date": due(days),
        });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        api.id_of("/api/v1/finance/invoices", body)
    };
    let pay = |id: String, cents: i64| {
        let body = json!({ "account_id": account, "amount_cents": cents });
        let api = &api;
        async move {
            api.post(&format!("/api/v1/finance/invoices/{id}/pay"), body)
                .await
        }
    };
    // Created out of order: the list is sorted by due date.
    let partial = invoice("Last day", 30, json!({})).await;
    pay(partial, 400).await;
    invoice("In ten days", 10, json!({ "user_id": ana })).await;
    invoice("Today", 0, json!({ "status": "unpaid" })).await;
    invoice("Overdue", -1, json!({ "status": "unpaid" })).await;
    invoice("Too late", 31, json!({ "status": "unpaid" })).await;
    invoice("Cancelled", 5, json!({ "status": "cancelled" })).await;
    let paid = invoice("Paid", 5, json!({})).await;
    pay(paid, 1000).await;
    invoice("Marked paid", 5, json!({ "status": "paid" })).await;

    let upcoming = |query: String| {
        let api = &api;
        async move {
            let s = api.get(&format!("/api/v1/finance/summary{query}")).await;
            let providers: Vec<String> = s["upcoming_invoices"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["provider"].as_str().unwrap().to_owned())
                .collect();
            (
                providers,
                s["upcoming_invoices_total_cents"].as_i64().unwrap(),
            )
        }
    };
    let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // Only what is still owed on the partially paid one counts.
    assert_eq!(
        upcoming(String::new()).await,
        (names(&["Today", "In ten days", "Last day"]), 2600)
    );
    // The selected month does not move the window.
    assert_eq!(
        upcoming(format!("?month=2020-01&user_id={ana}")).await,
        (names(&["In ten days"]), 1000)
    );
    assert_eq!(
        upcoming("?shared_only=true".into()).await,
        (names(&["Today", "Last day"]), 1600)
    );
}

#[tokio::test]
async fn apply_provider_mappings_to_stored_items() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let account = api.account().await;
    let category =
        |name: &'static str| api.id_of("/api/v1/finance/categories", json!({ "name": name }));
    let utilities = category("Utilities").await;
    let internet = category("Internet").await;
    let other = category("Other").await;
    // Created before the rules, so nothing is auto-assigned.
    let invoice = |provider: &'static str, category: Option<&str>| {
        let body = json!({
            "provider": provider, "amount_cents": 100, "invoice_date": "2099-01-01",
            "due_date": "2099-01-31", "category_id": category,
        });
        api.id_of("/api/v1/finance/invoices", body)
    };
    let inv_empty = invoice("EDP Comercial", None).await;
    let inv_other = invoice("Vodafone", Some(&other)).await;
    let inv_unmatched = invoice("Bakery", Some(&other)).await;
    let inv_same = invoice("EDP", Some(&utilities)).await;
    let row = |extra: Value| {
        let (api, account) = (&api, &account);
        async move {
            api.expense(account, 100, extra).await["id"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    let row_merchant = row(json!({ "merchant": "Vodafone", "description": "edp" })).await;
    let row_description = row(json!({ "merchant": "Unknown", "description": "DD EDP 123" })).await;
    let row_other = row(json!({ "description": "EDP", "category_id": other })).await;
    let row_unmatched = row(json!({ "description": "Bakery" })).await;

    let apply = |body: Value| {
        let api = &api;
        async move {
            let (status, body) = api
                .call(
                    Method::POST,
                    "/api/v1/finance/provider-mappings/apply",
                    Some(body),
                )
                .await;
            (
                status,
                body["invoices_updated"].as_u64(),
                body["ledger_rows_updated"].as_u64(),
            )
        }
    };
    let category_of = |kind: &'static str, id: &str| {
        let uri = format!("/api/v1/finance/{kind}/{id}");
        let api = &api;
        async move {
            api.get(&uri).await["category_id"]
                .as_str()
                .map(str::to_owned)
        }
    };
    // No rules yet: nothing to do.
    assert_eq!(apply(json!({})).await, (StatusCode::OK, Some(0), Some(0)));
    for (pattern, mode, cat) in [
        ("edp", "contains", &utilities),
        ("vodafone", "exact", &internet),
    ] {
        api.post(
            &format!("{f}/provider-mappings"),
            json!({ "provider_pattern": pattern, "match_mode": mode, "category_id": cat }),
        )
        .await;
    }

    // Targets can be left out, but not both.
    assert_eq!(
        apply(json!({ "apply_to_ledger": false })).await,
        (StatusCode::OK, Some(1), Some(0))
    );
    assert_eq!(
        category_of("invoices", &inv_empty).await.as_ref(),
        Some(&utilities)
    );
    assert_eq!(category_of("ledger", &row_merchant).await, None);
    assert_eq!(
        apply(json!({ "apply_to_invoices": false, "apply_to_ledger": false }))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // Only empty categories by default; the merchant wins over the description.
    assert_eq!(apply(json!({})).await, (StatusCode::OK, Some(0), Some(2)));
    assert_eq!(
        category_of("ledger", &row_merchant).await.as_ref(),
        Some(&internet)
    );
    assert_eq!(
        category_of("ledger", &row_description).await.as_ref(),
        Some(&utilities)
    );
    assert_eq!(category_of("ledger", &row_unmatched).await, None);
    assert_eq!(
        category_of("ledger", &row_other).await.as_ref(),
        Some(&other)
    );
    assert_eq!(
        category_of("invoices", &inv_other).await.as_ref(),
        Some(&other)
    );

    // Overriding changes matching items only, and does not count unchanged ones.
    let all = json!({ "override_existing": true });
    assert_eq!(apply(all.clone()).await, (StatusCode::OK, Some(1), Some(1)));
    assert_eq!(
        category_of("invoices", &inv_other).await.as_ref(),
        Some(&internet)
    );
    assert_eq!(
        category_of("invoices", &inv_unmatched).await.as_ref(),
        Some(&other)
    );
    assert_eq!(
        category_of("invoices", &inv_same).await.as_ref(),
        Some(&utilities)
    );
    assert_eq!(
        category_of("ledger", &row_other).await.as_ref(),
        Some(&utilities)
    );
    assert_eq!(apply(all).await, (StatusCode::OK, Some(0), Some(0)));
}

#[tokio::test]
async fn bulk_invoice_update_and_delete() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let account = api.account().await;
    let ana = api
        .id_of(&format!("{f}/users"), json!({ "name": "Ana" }))
        .await;
    let cat = api
        .id_of(&format!("{f}/categories"), json!({ "name": "Home" }))
        .await;
    let mut ids = Vec::new();
    for provider in ["One", "Two", "Three"] {
        ids.push(api.invoice(provider, 1000).await["id"].clone());
    }
    let bulk = |action: &'static str, body: Value| {
        let api = &api;
        async move {
            let (status, body) = api
                .call(
                    Method::POST,
                    &format!("/api/v1/finance/invoices/bulk-{action}"),
                    Some(body),
                )
                .await;
            (status, body["affected"].as_u64())
        }
    };
    // The given field of every invoice, in creation order.
    let field = |name: &'static str| {
        let (api, ids) = (&api, &ids);
        async move {
            let mut out = Vec::new();
            for id in ids {
                let uri = format!("/api/v1/finance/invoices/{}", id.as_str().unwrap());
                out.push(api.get(&uri).await[name].clone());
            }
            Value::from(out)
        }
    };
    let ok = (StatusCode::OK, Some(3));

    let res = bulk(
        "update",
        json!({ "invoice_ids": ids, "update_category": true, "category_id": cat,
                "update_user": true, "user_id": ana }),
    )
    .await;
    assert_eq!(res, ok);
    assert_eq!(field("category_id").await, json!([cat, cat, cat]));
    assert_eq!(field("user_id").await, json!([ana, ana, ana]));
    assert_eq!(field("provider").await, json!(["One", "Two", "Three"]));
    assert_eq!(
        field("status").await,
        json!(["undefined", "undefined", "undefined"])
    );

    // Clearing, and repeated ids count once.
    let repeated: Vec<_> = ids.iter().chain(&ids).collect();
    let res = bulk(
        "update",
        json!({ "invoice_ids": repeated, "update_category": true, "update_user": true,
                "provider": " Unified Corp ", "status": "unpaid" }),
    )
    .await;
    assert_eq!(res, ok);
    assert_eq!(field("category_id").await, json!([null, null, null]));
    assert_eq!(field("user_id").await, json!([null, null, null]));
    assert_eq!(
        field("provider").await,
        json!(["Unified Corp", "Unified Corp", "Unified Corp"])
    );
    assert_eq!(field("status").await, json!(["unpaid", "unpaid", "unpaid"]));

    // Marking all paid by hand, and back.
    for (status, is_paid) in [("paid", true), ("unpaid", false)] {
        let res = bulk("update", json!({ "invoice_ids": ids, "status": status })).await;
        assert_eq!(res, ok);
        assert_eq!(field("status").await, json!([status, status, status]));
        let paid_at = field("paid_at").await;
        assert!(
            paid_at
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t.is_string() == is_paid)
        );
    }

    // A linked payment on the last one blocks status changes for all, but nothing else.
    api.post(
        &format!("{f}/invoices/{}/pay", ids[2].as_str().unwrap()),
        json!({ "account_id": account, "amount_cents": 10 }),
    )
    .await;
    for status in ["cancelled", "paid"] {
        let res = bulk(
            "update",
            json!({ "invoice_ids": ids, "status": status, "provider": "Rolled back" }),
        )
        .await;
        assert_eq!(res.0, StatusCode::CONFLICT);
    }
    assert_eq!(
        field("provider").await,
        json!(["Unified Corp", "Unified Corp", "Unified Corp"])
    );
    assert_eq!(
        field("status").await,
        json!(["unpaid", "unpaid", "partially_paid"])
    );
    let res = bulk(
        "update",
        json!({ "invoice_ids": ids, "update_category": true, "category_id": cat }),
    )
    .await;
    assert_eq!(res, ok);

    let missing = Uuid::now_v7();
    for (body, expected) in [
        (json!({ "invoice_ids": [], "provider": "x" }), 422),
        (json!({ "invoice_ids": ids }), 422),
        (json!({ "invoice_ids": ids, "provider": "   " }), 422),
        (json!({ "invoice_ids": ids, "status": "overdue" }), 422),
        (
            json!({ "invoice_ids": ids, "update_category": true, "category_id": missing }),
            422,
        ),
        (
            json!({ "invoice_ids": [ids[0], missing], "provider": "x" }),
            404,
        ),
    ] {
        let status = bulk("update", body.clone()).await.0;
        assert_eq!(status.as_u16(), expected, "{body}");
    }
    assert_eq!(
        field("provider").await,
        json!(["Unified Corp", "Unified Corp", "Unified Corp"])
    );
    assert_eq!(field("category_id").await, json!([cat, cat, cat]));

    let count = || async {
        let list = api.get("/api/v1/finance/invoices").await;
        list.as_array().unwrap().len()
    };
    assert_eq!(
        bulk("delete", json!({ "invoice_ids": [] })).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let res = bulk("delete", json!({ "invoice_ids": [ids[0], missing] })).await;
    assert_eq!(res.0, StatusCode::NOT_FOUND);
    assert_eq!(count().await, 3);
    let res = bulk("delete", json!({ "invoice_ids": [ids[0], ids[2]] })).await;
    assert_eq!(res, (StatusCode::OK, Some(2)));
    let left = api.get("/api/v1/finance/invoices").await;
    assert_eq!(
        (left.as_array().unwrap().len(), &left[0]["id"]),
        (1, &ids[1])
    );
}

#[tokio::test]
async fn bulk_ledger_update_and_delete() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let main = api.account().await;
    let savings = api
        .id_of(&format!("{f}/accounts"), json!({ "name": "Savings" }))
        .await;
    let card = api
        .id_of(&format!("{f}/credit-cards"), json!({ "name": "Visa" }))
        .await;
    let ana = api
        .id_of(&format!("{f}/users"), json!({ "name": "Ana" }))
        .await;
    let cat = api
        .id_of(&format!("{f}/categories"), json!({ "name": "Home" }))
        .await;
    let mut ids = Vec::new();
    for fingerprint in ["one", "two", "three"] {
        let row = api
            .expense(&main, 1000, json!({ "external_fingerprint": fingerprint }))
            .await;
        ids.push(row["id"].clone());
    }
    let bulk = |action: &'static str, body: Value| {
        let api = &api;
        async move {
            let uri = format!("/api/v1/finance/ledger/bulk-{action}");
            let (status, body) = api.call(Method::POST, &uri, Some(body)).await;
            (status.as_u16(), body["affected"].as_u64())
        }
    };
    // The given field of every row, in creation order.
    let field = |name: &'static str| {
        let (api, ids) = (&api, &ids);
        async move {
            let mut out = Vec::new();
            for id in ids {
                let uri = format!("/api/v1/finance/ledger/{}", id.as_str().unwrap());
                out.push(api.get(&uri).await[name].clone());
            }
            Value::from(out)
        }
    };
    let ok = (200, Some(3));

    let res = bulk(
        "update",
        json!({ "ledger_row_ids": ids, "kind": "transfer_out", "account_id": savings,
                "update_category": true, "category_id": cat,
                "update_user": true, "user_id": ana,
                "update_credit_card": true, "credit_card_id": card,
                "excluded_from_budget": true }),
    )
    .await;
    assert_eq!(res, ok);
    let all = |v: Value| json!([v, v, v]);
    assert_eq!(field("kind").await, all(json!("transfer_out")));
    assert_eq!(field("account_id").await, all(json!(savings)));
    assert_eq!(field("category_id").await, all(json!(cat)));
    assert_eq!(field("user_id").await, all(json!(ana)));
    assert_eq!(field("credit_card_id").await, all(json!(card)));
    assert_eq!(field("excluded_from_budget").await, all(json!(true)));
    assert_eq!(field("amount_cents").await, all(json!(1000)));

    // Clearing leaves the other fields alone, and repeated ids count once.
    let repeated: Vec<_> = ids.iter().chain(&ids).collect();
    let res = bulk(
        "update",
        json!({ "ledger_row_ids": repeated, "update_category": true, "update_user": true,
                "update_credit_card": true, "excluded_from_budget": false }),
    )
    .await;
    assert_eq!(res, ok);
    for cleared in ["category_id", "user_id", "credit_card_id"] {
        assert_eq!(field(cleared).await, all(Value::Null), "{cleared}");
    }
    assert_eq!(field("excluded_from_budget").await, all(json!(false)));
    assert_eq!(field("kind").await, all(json!("transfer_out")));
    assert_eq!(field("account_id").await, all(json!(savings)));

    // The last row pays an invoice: it can only be a kind that pays.
    let invoice = api.invoice("Card bill", 1000).await;
    api.reconcile(
        json!([{ "invoice_id": invoice["id"], "ledger_row_id": ids[2],
                           "allocated_cents": 1000 }]),
    )
    .await;
    for kind in ["income", "transfer_in"] {
        let body = json!({ "ledger_row_ids": ids, "kind": kind, "excluded_from_budget": true });
        assert_eq!(bulk("update", body).await.0, 409, "{kind}");
    }
    assert_eq!(field("kind").await, all(json!("transfer_out")));
    assert_eq!(field("excluded_from_budget").await, all(json!(false)));
    for kind in ["expense", "transfer_out"] {
        let body = json!({ "ledger_row_ids": ids, "kind": kind });
        assert_eq!(bulk("update", body).await, ok, "{kind}");
        assert_eq!(field("kind").await, all(json!(kind)));
    }

    // Moving to an account that already has the last fingerprint changes nothing.
    api.expense(&main, 5, json!({ "external_fingerprint": "three" }))
        .await;
    let missing = Uuid::now_v7();
    for (body, expected) in [
        (json!({ "ledger_row_ids": ids, "account_id": main }), 409),
        (json!({ "ledger_row_ids": [], "kind": "expense" }), 422),
        (json!({ "ledger_row_ids": ids }), 422),
        (json!({ "ledger_row_ids": ids, "category_id": cat }), 422),
        (json!({ "ledger_row_ids": ids, "account_id": missing }), 404),
        (
            json!({ "ledger_row_ids": [ids[0], missing], "kind": "expense" }),
            404,
        ),
    ] {
        assert_eq!(bulk("update", body.clone()).await.0, expected, "{body}");
    }
    assert_eq!(field("account_id").await, all(json!(savings)));
    assert_eq!(field("kind").await, all(json!("transfer_out")));

    // Deleting: all or none, and the paid invoice is open again.
    let count = async || {
        let rows = api.get("/api/v1/finance/ledger").await;
        rows.as_array().unwrap().len()
    };
    let invoice_uri = format!("{f}/invoices/{}", invoice["id"].as_str().unwrap());
    assert_eq!(bulk("delete", json!({ "ledger_row_ids": [] })).await.0, 422);
    let body = json!({ "ledger_row_ids": [ids[2], missing] });
    assert_eq!(bulk("delete", body).await.0, 404);
    assert_eq!(count().await, 4);
    assert_eq!(api.get(&invoice_uri).await["status"], "paid");
    let body = json!({ "ledger_row_ids": [ids[0], ids[2]] });
    assert_eq!(bulk("delete", body).await, (200, Some(2)));
    assert_eq!(count().await, 2);
    let invoice = api.get(&invoice_uri).await;
    assert_eq!(
        (&invoice["status"], &invoice["paid_cents"]),
        (&json!("undefined"), &json!(0))
    );
}

#[tokio::test]
async fn budgets_follow_the_selected_month() {
    let api = Api::new().await;
    let f = "/api/v1/finance";
    let acc = api.account().await;
    for frequency in ["daily", "weekly", "monthly", "yearly"] {
        api.id_of(
            &format!("{f}/budgets"),
            json!({ "name": frequency, "amount_cents": 10000, "frequency": frequency }),
        )
        .await;
    }
    for (date, cents) in [
        ("2021-11-15", 1000),
        ("2021-11-30", 200),
        ("2021-02-01", 30),
        ("2021-12-01", 4),
        ("2022-01-01", 5000),
    ] {
        api.expense(&acc, cents, json!({ "date": date })).await;
    }
    api.expense(&acc, 700, json!({})).await;
    // (frequency, start, end, spent) of every budget, by frequency.
    let periods = |statuses: &Value| {
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        let mut out: Vec<_> = statuses
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    text(&s["budget"]["frequency"]),
                    text(&s["period_start"]),
                    text(&s["period_end"]),
                    s["spent_cents"].as_i64().unwrap(),
                )
            })
            .collect();
        out.sort();
        out
    };
    let period = |frequency: &str, start: &str, end: &str, spent: i64| {
        (
            frequency.to_owned(),
            start.to_owned(),
            end.to_owned(),
            spent,
        )
    };

    let past = api.get(&format!("{f}/summary?month=2021-11")).await;
    assert_eq!(past["expense_cents"], 1200);
    assert_eq!(
        periods(&past["budgets"]),
        [
            period("monthly", "2021-11-01", "2021-11-30", 1200),
            period("yearly", "2021-01-01", "2021-12-31", 1234),
        ]
    );
    // A month that has not started yet works the same way.
    let future = api.get(&format!("{f}/summary?month=2099-02")).await;
    assert_eq!(
        periods(&future["budgets"]),
        [
            period("monthly", "2099-02-01", "2099-02-28", 0),
            period("yearly", "2099-01-01", "2099-12-31", 0),
        ]
    );

    // The current month, by default or by name, has every budget as of today.
    let current = api.get(&format!("{f}/summary")).await;
    let named = api
        .get(&format!(
            "{f}/summary?month={}",
            current["month"].as_str().unwrap()
        ))
        .await;
    let statuses = periods(&api.get(&format!("{f}/budgets/status")).await);
    assert_eq!(statuses.len(), 4);
    assert!(statuses.iter().all(|s| s.3 == 700), "{statuses:?}");
    assert_eq!(periods(&current["budgets"]), statuses);
    assert_eq!(periods(&named["budgets"]), statuses);
}
