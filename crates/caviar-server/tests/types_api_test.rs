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

const FOLDERS: &str = "/api/v1/type-folders";

impl Api {
    async fn folder(&self, name: &str, parent_id: Option<&str>) -> String {
        let body = json!({ "name": name, "parent_id": parent_id });
        let dto = self
            .expect(Method::POST, FOLDERS, Some(body), StatusCode::CREATED)
            .await;
        dto["id"].as_str().unwrap().to_owned()
    }

    async fn get(&self, uri: &str) -> Value {
        self.expect(Method::GET, uri, None, StatusCode::OK).await
    }
}

fn filed(name: &str, folder_id: Option<&str>) -> Value {
    json!({ "name": name, "folder_id": folder_id, "fields": [string("x")] })
}

#[tokio::test]
async fn type_folders_crud() {
    let api = Api::new().await;
    let email = api.folder("  email ", None).await;
    let sub = api.folder("sub", Some(&email)).await;
    let finance = api.folder("finance", None).await;
    api.folder("sub", Some(&finance)).await;

    let list = api.get(FOLDERS).await;
    assert_eq!(list_names(&list), ["email", "finance", "sub", "sub"]);
    assert!(list[0].get("parent_id").is_none(), "{list}");

    let missing = "00000000-0000-0000-0000-000000000000";
    for (body, status) in [
        (json!({ "name": " " }), StatusCode::UNPROCESSABLE_ENTITY),
        (
            json!({ "name": "x", "parent_id": missing }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (json!({ "name": "EMAIL" }), StatusCode::CONFLICT),
    ] {
        let res = api.expect(Method::POST, FOLDERS, Some(body), status).await;
        if status == StatusCode::CONFLICT {
            assert_eq!(res["code"], "duplicate_folder_name");
        }
    }

    let email_uri = format!("{FOLDERS}/{email}");
    for (parent, status) in [
        (&email, StatusCode::UNPROCESSABLE_ENTITY),
        (&sub, StatusCode::UNPROCESSABLE_ENTITY),
        (&finance, StatusCode::OK),
    ] {
        let body = json!({ "name": "mail", "parent_id": parent });
        api.expect(Method::PUT, &email_uri, Some(body), status)
            .await;
    }
    let list = api.get(FOLDERS).await;
    let mail = list
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == email.as_str())
        .unwrap();
    assert_eq!(
        (&mail["name"], &mail["parent_id"]),
        (&json!("mail"), &json!(finance))
    );

    // Deleting `finance` moves both its folders to the root; `mail` keeps its own `sub`.
    let finance_uri = format!("{FOLDERS}/{finance}");
    api.expect(Method::DELETE, &finance_uri, None, StatusCode::NO_CONTENT)
        .await;
    api.expect(Method::DELETE, &finance_uri, None, StatusCode::NOT_FOUND)
        .await;
    let body = Some(json!({ "name": "x" }));
    api.expect(Method::PUT, &finance_uri, body, StatusCode::NOT_FOUND)
        .await;
    api.expect(Method::DELETE, &email_uri, None, StatusCode::NO_CONTENT)
        .await;
    assert_eq!(list_names(&api.get(FOLDERS).await), ["sub", "sub (2)"]);

    // Reading needs a token, writing needs full access.
    let reader = api.app.api_token("read_only").await;
    assert_eq!(
        api.app.get(FOLDERS, Some(reader.clone())).await.status,
        StatusCode::OK
    );
    let body = Some(json!({ "name": "x" }));
    let res = api
        .app
        .send(Method::POST, FOLDERS, Some(reader), body)
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn type_names_are_unique_within_their_folder() {
    let api = Api::new().await;
    let email = api.folder("email", None).await;
    let finance = api.folder("finance", None).await;
    let missing = "00000000-0000-0000-0000-000000000000";

    let root = api.create(filed("result", None)).await;
    assert!(root.get("folder_id").is_none(), "{root}");
    let in_email = api.create(filed("result", Some(&email))).await;
    assert_eq!(in_email["folder_id"], email.as_str());
    let in_finance = api.create(filed("result", Some(&finance))).await;
    for (body, status) in [
        (filed("Result", Some(&email)), StatusCode::CONFLICT),
        (
            filed("other", Some(missing)),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        api.expect(Method::POST, "/api/v1/types", Some(body), status)
            .await;
    }

    // Batches follow the same rules.
    let batch = |name: &str, folders: [Option<&str>; 2]| {
        let item = |client_id: &str, folder_id| {
            let mut item = filed(name, folder_id);
            item["client_id"] = json!(client_id);
            item
        };
        Some(json!({ "items": [
            item("00000000-0000-4000-8000-000000000001", folders[0]),
            item("00000000-0000-4000-8000-000000000002", folders[1]),
        ] }))
    };
    let uri = "/api/v1/types/batch";
    let made = api
        .expect(
            Method::POST,
            uri,
            batch("line", [Some(&email), Some(&finance)]),
            StatusCode::CREATED,
        )
        .await;
    assert_eq!(made[1]["folder_id"], finance.as_str());
    for (name, folders, status) in [
        ("pair", [Some(&*email); 2], StatusCode::CONFLICT),
        ("LINE", [None, Some(&*email)], StatusCode::CONFLICT),
        (
            "pair",
            [None, Some(missing)],
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        api.expect(Method::POST, uri, batch(name, folders), status)
            .await;
    }

    // Moving: to root and back, refused when the name is taken or the folder is unknown.
    let uri = |ty: &Value| format!("/api/v1/types/{}/folder", ty["id"].as_str().unwrap());
    let line = &made[0];
    let to = |folder: Option<&str>| Some(json!({ "folder_id": folder }));
    let moved = api
        .expect(Method::PATCH, &uri(line), to(None), StatusCode::OK)
        .await;
    assert!(moved.get("folder_id").is_none(), "{moved}");
    assert_eq!(moved["fields"], line["fields"]);
    let moved = api
        .expect(Method::PATCH, &uri(line), to(Some(&email)), StatusCode::OK)
        .await;
    assert_eq!(moved["folder_id"], email.as_str());
    for (ty, folder, status) in [
        (line, Some(&*finance), StatusCode::CONFLICT),
        (line, Some(missing), StatusCode::UNPROCESSABLE_ENTITY),
        (&in_finance, None, StatusCode::CONFLICT),
        (&json!({ "id": missing }), None, StatusCode::NOT_FOUND),
    ] {
        api.expect(Method::PATCH, &uri(ty), to(folder), status)
            .await;
    }

    // Deleting a folder renames what collides; references by id survive.
    let body = json!({ "name": "wf", "input_type_id": in_email["id"] });
    let workflow = api
        .expect(
            Method::POST,
            "/api/v1/workflows",
            Some(body),
            StatusCode::CREATED,
        )
        .await;
    let holder = api
        .create(json!({ "name": "holder", "fields": [
            { "name": "r", "field_type": { "kind": "struct", "type_id": in_email["id"] } },
        ] }))
        .await;
    api.expect(
        Method::DELETE,
        &format!("{FOLDERS}/{email}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let path = |kind: &str, dto: &Value| format!("/api/v1/{kind}/{}", dto["id"].as_str().unwrap());
    let ty = api.get(&path("types", &in_email)).await;
    assert_eq!(ty["name"], "result_2");
    assert!(ty.get("folder_id").is_none(), "{ty}");
    let workflow = api.get(&path("workflows", &workflow)).await;
    assert_eq!(workflow["input_type_id"], in_email["id"]);
    let schema = api.get(&format!("{}/schema", path("types", &holder))).await;
    assert_eq!(
        schema["properties"]["r"]["properties"]["x"]["type"],
        "string"
    );
}

#[tokio::test]
async fn workflow_local_types_and_promotion() {
    let api = Api::new().await;
    let workflow = async |name: &str| {
        let body = Some(json!({ "name": name }));
        let wf = api
            .expect(Method::POST, "/api/v1/workflows", body, StatusCode::CREATED)
            .await;
        wf["id"].as_str().unwrap().to_owned()
    };
    let (a, b) = (workflow("a").await, workflow("b").await);
    let result = |workflow: Option<&str>| json!({ "name": "Result", "workflow_id": workflow, "fields": [string("x")] });
    let global = api.create(result(None)).await;
    let in_a = api.create(result(Some(&a))).await;
    let in_b = api.create(result(Some(&b))).await;
    assert!(global.get("workflow_id").is_none(), "{global}");
    assert_eq!(in_a["workflow_id"], a.as_str());

    for (query, expected) in [
        (String::new(), vec![&global]),
        (format!("?workflow_id={a}"), vec![&global, &in_a]),
        (format!("?workflow_id={a}&local_only=true"), vec![&in_a]),
        (
            format!("?workflow_id={b}&local_only=false"),
            vec![&global, &in_b],
        ),
    ] {
        let list = api.get(&format!("/api/v1/types{query}")).await;
        assert_eq!(list, json!(expected), "{query}");
    }

    let folder = async |name: &str| {
        let body = Some(json!({ "name": name }));
        let folder = api
            .expect(Method::POST, FOLDERS, body, StatusCode::CREATED)
            .await;
        folder["id"].as_str().unwrap().to_owned()
    };
    let (email, full) = (folder("email").await, folder("full").await);
    let path =
        |ty: &Value, action: &str| format!("/api/v1/types/{}{action}", ty["id"].as_str().unwrap());
    let to = |folder: &str| Some(json!({ "folder_id": folder }));
    let filed =
        json!({ "name": "F", "workflow_id": a, "folder_id": email, "fields": [string("x")] });
    for (method, uri, body) in [
        (Method::POST, "/api/v1/types".into(), Some(filed)),
        (Method::PATCH, path(&in_a, "/folder"), to(&email)),
        // Leaving the owner out must not make the type global.
        (Method::PUT, path(&in_a, ""), Some(result(None))),
        (Method::POST, path(&global, "/promote"), to(&email)),
    ] {
        api.expect(method, &uri, body, StatusCode::UNPROCESSABLE_ENTITY)
            .await;
    }

    let nest = |name: &str, inner: &Value| {
        json!({ "name": name, "workflow_id": a, "fields": [
            { "name": "r", "field_type": { "kind": "struct", "type_id": inner["id"] } },
        ] })
    };
    let outer = api.create(nest("Outer", &in_a)).await;
    api.create(json!({ "name": "RESULT", "folder_id": full, "fields": [string("x")] }))
        .await;
    let uri = path(&outer, "/promote");
    let err = api
        .expect(Method::POST, &uri, to(&full), StatusCode::CONFLICT)
        .await;
    assert!(err["error"].as_str().unwrap().contains("RESULT"), "{err}");
    assert_eq!(api.get(&path(&outer, "")).await, outer);
    assert_eq!(api.get(&path(&in_a, "")).await, in_a);

    let promoted = api
        .expect(Method::POST, &uri, to(&email), StatusCode::OK)
        .await;
    for (ty, original) in promoted.as_array().unwrap().iter().zip([&outer, &in_a]) {
        assert_eq!(ty["id"], original["id"]);
        assert_eq!(ty["folder_id"], email.as_str());
        assert!(ty.get("workflow_id").is_none(), "{ty}");
    }
    let left = api
        .get(&format!("/api/v1/types?workflow_id={a}&local_only=true"))
        .await;
    assert_eq!(left, json!([]));
    api.expect(
        Method::POST,
        "/api/v1/types/nope/promote",
        to(&email),
        StatusCode::NOT_FOUND,
    )
    .await;
}
