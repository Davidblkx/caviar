mod common;

use axum::http::{HeaderName, Method, StatusCode};
use common::TestApp;
use serde_json::{Value, json};

struct Api {
    app: TestApp,
    auth: (HeaderName, String),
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
        let body = if res.status == StatusCode::NO_CONTENT {
            Value::Null
        } else {
            res.json()
        };
        (res.status, body)
    }

    async fn expect(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
        status: StatusCode,
    ) -> Value {
        let (got, body) = self.call(method.clone(), uri, body).await;
        assert_eq!(got, status, "{method} {uri}: {body}");
        body
    }

    async fn create(&self, body: Value) -> Value {
        self.expect(
            Method::POST,
            "/api/v1/types",
            Some(body),
            StatusCode::CREATED,
        )
        .await
    }
}

fn string(name: &str) -> Value {
    json!({ "name": name, "field_type": { "kind": "string" } })
}

#[tokio::test]
async fn types_crud_schema_and_guards() {
    let api = Api::new().await;
    let line = api
        .create(json!({
            "name": "InvoiceLine", "description": "One line",
            "fields": [
                { "name": "label", "required": true, "field_type": { "kind": "string" } },
                { "name": "cents", "required": true, "field_type": { "kind": "integer" } }
            ]
        }))
        .await;
    let line_id = line["id"].as_str().unwrap().to_owned();
    let address = api
        .create(json!({ "name": "Address", "fields": [string("city")] }))
        .await;
    let address_id = address["id"].as_str().unwrap().to_owned();
    let invoice = api
        .create(json!({
            "name": "Invoice",
            "fields": [
                { "name": "provider", "required": true, "description": "Issuer",
                  "field_type": { "kind": "string" } },
                { "name": "vat", "field_type": { "kind": "number" } },
                { "name": "paid", "field_type": { "kind": "boolean" } },
                { "name": "kind", "required": true,
                  "field_type": { "kind": "enum", "values": ["energy", "water"] } },
                { "name": "tags", "field_type": { "kind": "array", "items": { "kind": "string" } } },
                { "name": "lines",
                  "field_type": { "kind": "array", "items": { "kind": "struct", "type_id": line_id } } },
                { "name": "billing", "field_type": { "kind": "struct", "type_id": address_id } }
            ]
        }))
        .await;
    let invoice_id = invoice["id"].as_str().unwrap().to_owned();
    assert_eq!(invoice["fields"].as_array().unwrap().len(), 7);
    assert_eq!(invoice["fields"][1]["required"], false);

    // Read back and list by name.
    let fetched = api
        .expect(
            Method::GET,
            &format!("/api/v1/types/{invoice_id}"),
            None,
            StatusCode::OK,
        )
        .await;
    assert_eq!(fetched, invoice);
    let list = api
        .expect(Method::GET, "/api/v1/types", None, StatusCode::OK)
        .await;
    let names: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].clone())
        .collect();
    assert_eq!(names, ["Address", "Invoice", "InvoiceLine"]);

    // The compiled schema inlines nested types.
    let schema = api
        .expect(
            Method::GET,
            &format!("/api/v1/types/{invoice_id}/schema"),
            None,
            StatusCode::OK,
        )
        .await;
    assert_eq!(schema["required"], json!(["provider", "kind"]));
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["properties"]["provider"]["description"], "Issuer");
    assert_eq!(
        schema["properties"]["kind"]["enum"],
        json!(["energy", "water"])
    );
    assert_eq!(
        schema["properties"]["lines"]["items"]["description"],
        "One line"
    );
    assert_eq!(
        schema["properties"]["lines"]["items"]["required"],
        json!(["label", "cents"])
    );
    assert_eq!(
        schema["properties"]["billing"]["properties"]["city"]["type"],
        "string"
    );

    // Validation: duplicate name, unknown reference, bad names.
    let (status, _) = api
        .call(
            Method::POST,
            "/api/v1/types",
            Some(json!({ "name": "Address", "fields": [string("x")] })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    for bad in [
        json!({ "name": "Bad", "fields": [{ "name": "x", "field_type": { "kind": "struct", "type_id": "00000000-0000-0000-0000-000000000000" } }] }),
        json!({ "name": "has space", "fields": [string("x")] }),
        json!({ "name": "Empty", "fields": [] }),
        json!({ "name": "Bad", "fields": [{ "name": "x", "field_type": { "kind": "enum", "values": [] } }] }),
    ] {
        let (status, body) = api
            .call(Method::POST, "/api/v1/types", Some(bad.clone()))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {body}");
    }

    // Cycles: Address → Address, and Address → Invoice → Address.
    for target in [&address_id, &invoice_id] {
        let (status, body) = api
            .call(
                Method::PUT,
                &format!("/api/v1/types/{address_id}"),
                Some(json!({ "name": "Address", "fields": [
                    { "name": "loop", "field_type": { "kind": "struct", "type_id": target } }
                ] })),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(
            body["error"].as_str().unwrap().contains("Address →"),
            "{body}"
        );
    }

    // Update keeps the id and created_at.
    let renamed = api
        .expect(
            Method::PUT,
            &format!("/api/v1/types/{address_id}"),
            Some(json!({ "name": "PostalAddress", "fields": [string("city"), string("zip")] })),
            StatusCode::OK,
        )
        .await;
    assert_eq!(
        (renamed["id"].clone(), renamed["created_at"].clone()),
        (address["id"].clone(), address["created_at"].clone())
    );

    // A workflow can use a type as its input type; unknown ids are rejected.
    let workflow = api
        .expect(
            Method::POST,
            "/api/v1/workflows",
            Some(json!({ "name": "typed", "input_type_id": invoice_id })),
            StatusCode::CREATED,
        )
        .await;
    assert_eq!(workflow["input_type_id"], invoice_id.as_str());
    let workflow_id = workflow["id"].as_str().unwrap().to_owned();
    let (status, _) = api
        .call(
            Method::POST,
            "/api/v1/workflows",
            Some(json!({ "name": "typo", "input_type_id": line_id.replace(&line_id[..8], "00000000") })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Deleting a nested type is refused; deleting the top type clears the workflow's input type.
    let (status, body) = api
        .call(Method::DELETE, &format!("/api/v1/types/{line_id}"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        body["error"].as_str().unwrap().contains("Invoice"),
        "{body}"
    );
    api.expect(
        Method::DELETE,
        &format!("/api/v1/types/{invoice_id}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let workflow = api
        .expect(
            Method::GET,
            &format!("/api/v1/workflows/{workflow_id}"),
            None,
            StatusCode::OK,
        )
        .await;
    assert!(workflow.get("input_type_id").is_none(), "{workflow}");
    api.expect(
        Method::DELETE,
        &format!("/api/v1/types/{line_id}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    api.expect(
        Method::GET,
        &format!("/api/v1/types/{line_id}"),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
}

#[tokio::test]
async fn node_output_type_round_trips_in_definition() {
    let api = Api::new().await;
    let ty = api
        .create(json!({ "name": "Out", "fields": [string("x")] }))
        .await;
    let workflow = api
        .expect(
            Method::POST,
            "/api/v1/workflows",
            Some(json!({ "name": "wf", "definition": { "nodes": {
                "a": { "id": "a", "node_key": "echo", "output_type_id": ty["id"] },
                "b": { "id": "b", "node_key": "echo" }
            } } })),
            StatusCode::CREATED,
        )
        .await;
    assert_eq!(
        workflow["definition"]["nodes"]["a"]["output_type_id"],
        ty["id"]
    );
    assert!(
        workflow["definition"]["nodes"]["b"]
            .get("output_type_id")
            .is_none()
    );
}

fn list_names(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn batch_creates_nested_types_atomically() {
    let api = Api::new().await;
    let stored = api
        .create(json!({ "name": "Address", "fields": [string("city")] }))
        .await;
    let (root, child, grandchild) = (
        "11111111-1111-4111-8111-111111111111",
        "22222222-2222-4222-8222-222222222222",
        "33333333-3333-4333-8333-333333333333",
    );
    let created = api
        .expect(
            Method::POST,
            "/api/v1/types/batch",
            Some(json!({ "items": [
                { "client_id": root, "name": "Order", "fields": [
                    { "name": "customer", "required": true,
                      "field_type": { "kind": "struct", "type_id": child } },
                    { "name": "ship_to", "field_type": { "kind": "struct", "type_id": stored["id"] } }
                ] },
                { "client_id": child, "name": "Customer", "fields": [
                    string("name"),
                    { "name": "lines", "field_type": { "kind": "array",
                      "items": { "kind": "struct", "type_id": grandchild } } }
                ] },
                { "client_id": grandchild, "name": "Line", "fields": [string("sku")] }
            ] })),
            StatusCode::CREATED,
        )
        .await;
    let created = created.as_array().unwrap();
    assert_eq!(list_names(&json!(created)), ["Order", "Customer", "Line"]);
    let ids: Vec<&str> = created.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert!(!ids.contains(&root) && !ids.contains(&child) && !ids.contains(&grandchild));
    assert_eq!(created[0]["fields"][0]["field_type"]["type_id"], ids[1]);
    assert_eq!(
        created[0]["fields"][1]["field_type"]["type_id"],
        stored["id"]
    );
    assert_eq!(
        created[1]["fields"][1]["field_type"]["items"]["type_id"],
        ids[2]
    );
    let schema = api
        .expect(
            Method::GET,
            &format!("/api/v1/types/{}/schema", ids[0]),
            None,
            StatusCode::OK,
        )
        .await;
    assert_eq!(
        schema["properties"]["customer"]["properties"]["lines"]["items"]["properties"]["sku"]["type"],
        "string"
    );

    // Rejected batches store nothing.
    let a = "44444444-4444-4444-8444-444444444444";
    let b = "55555555-5555-4555-8555-555555555555";
    let struct_of =
        |id: &str| json!({ "name": "x", "field_type": { "kind": "struct", "type_id": id } });
    let cases = [
        // The second item collides with a stored name.
        (
            json!({ "items": [
                { "client_id": a, "name": "Fresh", "fields": [string("x")] },
                { "client_id": b, "name": "Address", "fields": [string("x")] }
            ] }),
            StatusCode::CONFLICT,
        ),
        // Duplicate names inside the batch.
        (
            json!({ "items": [
                { "client_id": a, "name": "Fresh", "fields": [string("x")] },
                { "client_id": b, "name": "Fresh", "fields": [string("y")] }
            ] }),
            StatusCode::CONFLICT,
        ),
        // A → B → A.
        (
            json!({ "items": [
                { "client_id": a, "name": "Fresh", "fields": [struct_of(b)] },
                { "client_id": b, "name": "Other", "fields": [struct_of(a)] }
            ] }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        // Duplicate client_id.
        (
            json!({ "items": [
                { "client_id": a, "name": "Fresh", "fields": [string("x")] },
                { "client_id": a, "name": "Other", "fields": [string("x")] }
            ] }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        // Unknown reference.
        (
            json!({ "items": [
                { "client_id": a, "name": "Fresh", "fields": [struct_of(b)] }
            ] }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (json!({ "items": [] }), StatusCode::UNPROCESSABLE_ENTITY),
    ];
    for (body, status) in cases {
        let (got, res) = api
            .call(Method::POST, "/api/v1/types/batch", Some(body.clone()))
            .await;
        assert_eq!(got, status, "{body}: {res}");
    }
    let list = api
        .expect(Method::GET, "/api/v1/types", None, StatusCode::OK)
        .await;
    assert_eq!(list_names(&list), ["Address", "Customer", "Line", "Order"]);
}

#[tokio::test]
async fn enum_types_are_reusable() {
    let api = Api::new().await;
    let status = api
        .create(
            json!({ "name": "PackageStatus", "kind": "enum", "enum_values": [
            { "value": "in_transit", "description": "On its way" },
            { "value": "delivered" },
        ] }),
        )
        .await;
    assert_eq!(
        (&status["kind"], &status["fields"]),
        (&json!("enum"), &json!([]))
    );
    assert_eq!(
        status["enum_values"][1],
        json!({ "value": "delivered", "description": "" })
    );
    let status_id = status["id"].as_str().unwrap();
    let package = |field_type: Value| json!({ "name": "Package", "fields": [{ "name": "status", "field_type": field_type }] });
    let reference = package(json!({ "kind": "enum_ref", "type_id": status_id }));
    let created = api.create(reference).await;
    assert_eq!(created["kind"], "struct");
    let uri = format!("/api/v1/types/{}", created["id"].as_str().unwrap());
    let schema = api
        .expect(Method::GET, &format!("{uri}/schema"), None, StatusCode::OK)
        .await;
    assert_eq!(
        schema["properties"]["status"],
        json!({ "type": "string", "enum": ["in_transit", "delivered"] })
    );

    // Only structs describe a workflow's input.
    let body = json!({ "name": "wf", "input_type_id": status_id });
    let (code, body) = api
        .call(Method::POST, "/api/v1/workflows", Some(body))
        .await;
    assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["error"].as_str().unwrap().contains("struct"), "{body}");

    // Referenced enums cannot be deleted.
    let status_uri = format!("/api/v1/types/{status_id}");
    api.expect(Method::DELETE, &status_uri, None, StatusCode::CONFLICT)
        .await;
    let plain = package(json!({ "kind": "string" }));
    api.expect(Method::PUT, &uri, Some(plain), StatusCode::OK)
        .await;
    api.expect(Method::DELETE, &status_uri, None, StatusCode::NO_CONTENT)
        .await;

    // A batch may create an enum together with the struct that uses it.
    let client_id = "00000000-0000-4000-8000-000000000001";
    let batch = json!({ "items": [
        { "client_id": "00000000-0000-4000-8000-000000000002", "name": "Order", "fields": [
            { "name": "state", "field_type": { "kind": "enum_ref", "type_id": client_id } },
        ] },
        { "client_id": client_id, "name": "State", "kind": "enum", "enum_values": [{ "value": "a" }] },
    ] });
    let made = api
        .expect(
            Method::POST,
            "/api/v1/types/batch",
            Some(batch),
            StatusCode::CREATED,
        )
        .await;
    assert_eq!(made[0]["fields"][0]["field_type"]["type_id"], made[1]["id"]);
}
