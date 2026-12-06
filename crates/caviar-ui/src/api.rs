//! Typed HTTP client for Caviar's `/api/v1/*` JSON REST API.

use caviar_protocol::{
    ApiErrorResponse, ApiTokenSummary, AuthMeResponse, CatalogResponse, CreateTokenRequest,
    CreateTokenResponse, HistoryListResponse, JobId, LoginRequest, ProtonAuthRequest,
    ProtonBridgeStatus, QueueJobSummary, UpsertWorkflowRequest, WorkflowDefinition,
    WorkflowRunResponse, WorkflowSummary, WorkspaceFileContentResponse, WorkspaceFilesResponse,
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
