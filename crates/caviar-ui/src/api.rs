//! Typed HTTP client for Caviar's `/api/v1/*` JSON REST API.

use caviar_protocol::{
    ApiErrorResponse, ApiTokenSummary, AuthMeResponse, CatalogResponse, CreateAccountRequest,
    CreateRuleRequest, CreateTokenRequest, CreateTokenResponse, CsvImportResponse, CsvProfile,
    CsvProfileDetectResponse, FinanceAccount, FinanceBudget, FinanceCategory, FinanceDocument,
    FinanceLedgerEntry, FinanceMonthlySummary, FinanceRule, HistoryListResponse,
    HumanInputSubmitResponse, JobId, LoginRequest, ProtonAuthRequest, ProtonBridgeStatus,
    QueueJobSummary, UpdateLedgerEntryRequest, UpsertBudgetRequest, UpsertWorkflowRequest,
    WorkflowDefinition, WorkflowRunResponse, WorkflowSummary, WorkspaceFileContentResponse,
    WorkspaceFilesResponse,
};
use gloo_net::http::{Request, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;

const API_BASE: &str = "/api/v1";

/// Checks whether the current browser session is authenticated.
pub async fn auth_me() -> Result<Option<AuthMeResponse>, String> {
    let resp = Request::get(&format!("{API_BASE}/auth/me"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == 401 {
        return Ok(None);
    }
    parse_json(resp).await.map(Some)
}

/// Logs in with the configured single-user password.
pub async fn login(password: String) -> Result<AuthMeResponse, String> {
    post_json(
        &format!("{API_BASE}/auth/login"),
        &LoginRequest { password },
    )
    .await
}

/// Logs out and clears the session cookie.
pub async fn logout() -> Result<(), String> {
    let resp = Request::post(&format!("{API_BASE}/auth/logout"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    ensure_ok(resp).await
}

/// Fetches all active and dead-letter jobs in the queue.
pub async fn list_queue() -> Result<Vec<QueueJobSummary>, String> {
    get_json(&format!("{API_BASE}/queue")).await
}

/// Retries a `dead_letter` job immediately.
pub async fn retry_job(job_id: JobId) -> Result<QueueJobSummary, String> {
    let resp = Request::post(&format!("{API_BASE}/queue/{job_id}/retry"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

/// Cancels a queued job and deletes its workspace directory.
pub async fn cancel_job(job_id: JobId) -> Result<(), String> {
    let resp = Request::delete(&format!("{API_BASE}/queue/{job_id}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    ensure_ok(resp).await
}

/// Submits human-in-the-loop files and/or form fields to resume a `waiting_input` job.
pub async fn submit_human_input(
    job_id: JobId,
    fields: &[(String, String)],
    files: &[(String, Vec<u8>)],
) -> Result<HumanInputSubmitResponse, String> {
    let boundary = "----CaviarMultipartBoundary7f9a3e";
    let body = build_multipart_body(boundary, fields, files);
    let resp = Request::post(&format!("{API_BASE}/queue/{job_id}/submit"))
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

// ---------------------------------------------------------------------------
// Personal Finance API
// ---------------------------------------------------------------------------

pub async fn finance_summary(month: &str) -> Result<FinanceMonthlySummary, String> {
    get_json(&format!("{API_BASE}/finance/summary?month={month}")).await
}

pub async fn finance_list_accounts() -> Result<Vec<FinanceAccount>, String> {
    get_json(&format!("{API_BASE}/finance/accounts")).await
}

pub async fn finance_create_account(req: &CreateAccountRequest) -> Result<FinanceAccount, String> {
    post_json(&format!("{API_BASE}/finance/accounts"), req).await
}

pub async fn finance_delete_account(id: &str) -> Result<(), String> {
    let resp = Request::delete(&format!("{API_BASE}/finance/accounts/{id}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    ensure_ok(resp).await
}

pub async fn finance_list_categories() -> Result<Vec<FinanceCategory>, String> {
    get_json(&format!("{API_BASE}/finance/categories")).await
}

pub async fn finance_list_rules() -> Result<Vec<FinanceRule>, String> {
    get_json(&format!("{API_BASE}/finance/rules")).await
}

pub async fn finance_create_rule(req: &CreateRuleRequest) -> Result<FinanceRule, String> {
    post_json(&format!("{API_BASE}/finance/rules"), req).await
}

pub async fn finance_delete_rule(id: &str) -> Result<(), String> {
    let resp = Request::delete(&format!("{API_BASE}/finance/rules/{id}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    ensure_ok(resp).await
}

pub async fn finance_list_entries(
    month: &str,
    needs_review_only: bool,
) -> Result<Vec<FinanceLedgerEntry>, String> {
    let mut url = format!("{API_BASE}/finance/entries?month={month}&limit=200");
    if needs_review_only {
        url.push_str("&needs_review=true");
    }
    get_json(&url).await
}

pub async fn finance_update_entry(
    id: &str,
    req: &UpdateLedgerEntryRequest,
) -> Result<FinanceLedgerEntry, String> {
    patch_json(&format!("{API_BASE}/finance/entries/{id}"), req).await
}

pub async fn finance_delete_entry(id: &str) -> Result<(), String> {
    let resp = Request::delete(&format!("{API_BASE}/finance/entries/{id}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    ensure_ok(resp).await
}

pub async fn finance_classify_entry(id: &str) -> Result<FinanceLedgerEntry, String> {
    let resp = Request::post(&format!("{API_BASE}/finance/entries/{id}/classify"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn finance_list_documents() -> Result<Vec<FinanceDocument>, String> {
    get_json(&format!("{API_BASE}/finance/documents")).await
}

pub async fn finance_link_document(
    doc_id: &str,
    ledger_entry_id: &str,
) -> Result<FinanceDocument, String> {
    post_json(
        &format!("{API_BASE}/finance/documents/{doc_id}/link"),
        &serde_json::json!({ "ledger_entry_id": ledger_entry_id }),
    )
    .await
}

pub async fn finance_detect_csv(
    filename: &str,
    bytes: Vec<u8>,
) -> Result<CsvProfileDetectResponse, String> {
    let boundary = "----CaviarCsvDetectBoundary9b4c";
    let body = build_multipart_body(boundary, &[], &[(filename.to_string(), bytes)]);
    let resp = Request::post(&format!("{API_BASE}/finance/imports/csv/detect"))
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn finance_import_csv(
    account_id: &str,
    filename: &str,
    bytes: Vec<u8>,
    profile_override: Option<&CsvProfile>,
    classify_with_ai: bool,
) -> Result<CsvImportResponse, String> {
    let boundary = "----CaviarCsvImportBoundary3d2e";
    let mut fields = vec![
        ("account_id".to_string(), account_id.to_string()),
        (
            "classify_with_ai".to_string(),
            if classify_with_ai { "true" } else { "false" }.to_string(),
        ),
    ];
    if let Some(p) = profile_override
        && let Ok(json_str) = serde_json::to_string(p)
    {
        fields.push(("csv_profile_json".to_string(), json_str));
    }
    let body = build_multipart_body(boundary, &fields, &[(filename.to_string(), bytes)]);
    let resp = Request::post(&format!("{API_BASE}/finance/imports/csv"))
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn finance_list_budgets() -> Result<Vec<FinanceBudget>, String> {
    get_json(&format!("{API_BASE}/finance/budgets")).await
}

pub async fn finance_upsert_budget(req: &UpsertBudgetRequest) -> Result<FinanceBudget, String> {
    post_json(&format!("{API_BASE}/finance/budgets"), req).await
}

pub async fn finance_delete_budget(id: &str) -> Result<(), String> {
    let resp = Request::delete(&format!("{API_BASE}/finance/budgets/{id}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    ensure_ok(resp).await
}

/// Lists files inside a queued/dead-letter job's workspace.
pub async fn list_job_files(job_id: JobId) -> Result<WorkspaceFilesResponse, String> {
    get_json(&format!("{API_BASE}/queue/{job_id}/files")).await
}

/// Reads a UTF-8 preview of a file inside a job's workspace.
pub async fn read_job_file(
    job_id: JobId,
    filename: &str,
) -> Result<WorkspaceFileContentResponse, String> {
    get_json(&format!("{API_BASE}/queue/{job_id}/files/{filename}")).await
}

/// Fetches recent execution history entries.
pub async fn list_history(
    topic_filter: &str,
    status_filter: &str,
) -> Result<HistoryListResponse, String> {
    let mut params = vec!["limit=50".to_string()];
    if !topic_filter.trim().is_empty() {
        params.push(format!("topic={}", topic_filter.trim()));
    }
    if !status_filter.trim().is_empty() {
        params.push(format!("status={}", status_filter.trim()));
    }
    let url = format!("{API_BASE}/history?{}", params.join("&"));
    get_json(&url).await
}

/// Fetches available trigger and node types and their configuration schemas.
pub async fn get_catalog() -> Result<CatalogResponse, String> {
    get_json(&format!("{API_BASE}/catalog")).await
}

/// Lists all DB-backed workflows with their latest trigger run status.
pub async fn list_workflows() -> Result<Vec<WorkflowSummary>, String> {
    get_json(&format!("{API_BASE}/workflows")).await
}

/// Creates a new dynamic workflow definition.
pub async fn create_workflow(req: &UpsertWorkflowRequest) -> Result<WorkflowDefinition, String> {
    post_json(&format!("{API_BASE}/workflows"), req).await
}

/// Updates an existing dynamic workflow definition.
pub async fn update_workflow(
    workflow_id: &str,
    req: &UpsertWorkflowRequest,
) -> Result<WorkflowDefinition, String> {
    put_json(&format!("{API_BASE}/workflows/{workflow_id}"), req).await
}

/// Deletes a dynamic workflow definition.
pub async fn delete_workflow(workflow_id: &str) -> Result<(), String> {
    let resp = Request::delete(&format!("{API_BASE}/workflows/{workflow_id}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    ensure_ok(resp).await
}

/// Runs a workflow's trigger immediately.
pub async fn run_workflow(workflow_id: &str) -> Result<WorkflowRunResponse, String> {
    let resp = Request::post(&format!("{API_BASE}/workflows/{workflow_id}/run"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

/// Checks Proton Mail Bridge sidecar / integration connection status.
pub async fn proton_status() -> Result<ProtonBridgeStatus, String> {
    get_json(&format!("{API_BASE}/integrations/protonmail/status")).await
}

/// Authenticates the Proton Mail Bridge sidecar with ephemeral credentials (never stored).
pub async fn proton_auth(req: &ProtonAuthRequest) -> Result<ProtonBridgeStatus, String> {
    post_json(&format!("{API_BASE}/integrations/protonmail/auth"), req).await
}

/// Logs out the Proton Mail Bridge sidecar session.
pub async fn proton_logout() -> Result<ProtonBridgeStatus, String> {
    let resp = Request::post(&format!("{API_BASE}/integrations/protonmail/logout"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

/// Lists all long-lived API tokens.
pub async fn list_tokens() -> Result<Vec<ApiTokenSummary>, String> {
    get_json(&format!("{API_BASE}/tokens")).await
}

/// Creates a new named API token (returns copy-once plaintext token).
pub async fn create_token(
    name: String,
    expires_in_days: Option<u32>,
) -> Result<CreateTokenResponse, String> {
    post_json(
        &format!("{API_BASE}/tokens"),
        &CreateTokenRequest {
            name,
            expires_in_days,
        },
    )
    .await
}

/// Revokes an active API token by ID.
pub async fn revoke_token(token_id: &str) -> Result<(), String> {
    let resp = Request::delete(&format!("{API_BASE}/tokens/{token_id}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    ensure_ok(resp).await
}

async fn get_json<T: DeserializeOwned>(url: &str) -> Result<T, String> {
    let resp = Request::get(url).send().await.map_err(|e| e.to_string())?;
    parse_json(resp).await
}

async fn post_json<B: Serialize, T: DeserializeOwned>(url: &str, body: &B) -> Result<T, String> {
    let resp = Request::post(url)
        .json(body)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

async fn put_json<B: Serialize, T: DeserializeOwned>(url: &str, body: &B) -> Result<T, String> {
    let resp = Request::put(url)
        .json(body)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

async fn patch_json<B: Serialize, T: DeserializeOwned>(url: &str, body: &B) -> Result<T, String> {
    let resp = Request::patch(url)
        .json(body)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

fn build_multipart_body(
    boundary: &str,
    fields: &[(String, String)],
    files: &[(String, Vec<u8>)],
) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, value) in fields {
        let safe_name = name.replace('"', "_");
        out.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{safe_name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    for (idx, (filename, bytes)) in files.iter().enumerate() {
        let safe_filename = filename.replace('"', "_");
        out.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file_{idx}\"; filename=\"{safe_filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        out.extend_from_slice(bytes);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    out
}

async fn parse_json<T: DeserializeOwned>(resp: Response) -> Result<T, String> {
    if !resp.ok() {
        return Err(extract_error_message(resp).await);
    }
    resp.json::<T>().await.map_err(|e| e.to_string())
}

async fn ensure_ok(resp: Response) -> Result<(), String> {
    if resp.ok() {
        Ok(())
    } else {
        Err(extract_error_message(resp).await)
    }
}

async fn extract_error_message(resp: Response) -> String {
    let status = resp.status();
    if let Ok(err_body) = resp.json::<ApiErrorResponse>().await {
        return format!("HTTP {status}: {}", err_body.error);
    }
    format!("HTTP {status}")
}
