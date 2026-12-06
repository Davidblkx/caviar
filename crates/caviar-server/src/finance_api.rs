//! REST API handlers under `/api/v1/finance/*` for personal expense tracking,
//! bank CSV imports (with AI column auto-detection & classification), document
//! reconciliation, rules, categories, and monthly EUR budgets.

use std::str::FromStr;

use axum::extract::{Multipart, Path, Query, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use caviar_core::{
    FinanceStore, LedgerQueryFilter, NodeContext, NodeHandler, WorkspaceManager, parse_bank_csv,
};
use caviar_nodes::{
    classify_entry_waterfall, current_year_month_utc, detect_csv_profile_with_ai,
    format_budget_alerts_html,
};
use caviar_protocol::{
    CreateAccountRequest, CreateLedgerEntryRequest, CreateRuleRequest, CsvImportResponse,
    CsvProfile, CsvProfileDetectResponse, DocumentMatchStatus, Essentiality, FinanceAccount,
    FinanceBudget, FinanceCategory, FinanceDocument, FinanceLedgerEntry, FinanceMonthlySummary,
    FinanceRule, JobId, LedgerEntryStatus, UpdateLedgerEntryRequest, UpsertBudgetRequest,
    UpsertCategoryRequest,
};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;
use crate::api::ApiError;
use crate::auth::AuthenticatedCaller;

/// Maximum bank CSV upload size (10 MiB).
const MAX_CSV_BYTES: usize = 10 * 1024 * 1024;

/// Builds the `/api/v1/finance` sub-router.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/summary", get(monthly_summary))
        .route("/accounts", get(list_accounts).post(create_account))
        .route("/accounts/{id}", delete(delete_account))
        .route(
            "/accounts/{id}/csv-profile",
            put(update_account_csv_profile),
        )
        .route("/categories", get(list_categories).post(upsert_category))
        .route("/categories/{id}", delete(delete_category))
        .route("/rules", get(list_rules).post(create_rule))
        .route("/rules/{id}", delete(delete_rule))
        .route("/entries", get(list_entries).post(create_entry))
        .route("/entries/{id}", patch(update_entry).delete(delete_entry))
        .route("/entries/{id}/classify", post(classify_entry))
        .route("/documents", get(list_documents))
        .route("/documents/{id}/link", post(link_document))
        .route("/documents/{id}/artifact", get(download_document_artifact))
        .route("/imports/csv/detect", post(detect_csv_profile))
        .route("/imports/csv", post(import_csv))
        .route("/budgets", get(list_budgets).post(upsert_budget))
        .route("/budgets/{id}", delete(delete_budget))
}

#[derive(Debug, Deserialize)]
struct SummaryQuery {
    month: Option<String>,
}

async fn monthly_summary(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Query(query): Query<SummaryQuery>,
) -> Result<Json<FinanceMonthlySummary>, ApiError> {
    let month = query
        .month
        .as_deref()
        .map(str::trim)
        .filter(|m| m.len() == 7 && m.as_bytes()[4] == b'-')
        .map(ToString::to_string)
        .unwrap_or_else(current_year_month_utc);

    let summary = state
        .store
        .monthly_summary(&month)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(Json(summary))
}

async fn list_accounts(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
) -> Result<Json<Vec<FinanceAccount>>, ApiError> {
    let items = state
        .store
        .list_accounts()
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(Json(items))
}

async fn create_account(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Json(payload): Json<CreateAccountRequest>,
) -> Result<(StatusCode, Json<FinanceAccount>), ApiError> {
    if payload.name.trim().is_empty() {
        return Err(ApiError::bad_request("account name must not be empty"));
    }
    let created = state
        .store
        .create_account(&payload)
        .await
        .map_err(|err| ApiError::bad_request(err.to_string()))?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn update_account_csv_profile(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(profile): Json<CsvProfile>,
) -> Result<Json<FinanceAccount>, ApiError> {
    let updated = state
        .store
        .update_account_csv_profile(&id, &profile)
        .await
        .map_err(|err| ApiError::bad_request(err.to_string()))?;
    Ok(Json(updated))
}

async fn delete_account(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let deleted = state
        .store
        .delete_account(&id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    if deleted {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(format!("account '{id}' not found")))
    }
}

async fn list_categories(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
) -> Result<Json<Vec<FinanceCategory>>, ApiError> {
    let items = state
        .store
        .list_categories()
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(Json(items))
}

async fn upsert_category(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Json(payload): Json<UpsertCategoryRequest>,
) -> Result<Json<FinanceCategory>, ApiError> {
    if payload.id.trim().is_empty() || payload.name.trim().is_empty() {
        return Err(ApiError::bad_request("category id and name are required"));
    }
    let cat = state
        .store
        .upsert_category(&payload)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(Json(cat))
}

async fn delete_category(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let deleted = state
        .store
        .delete_category(&id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    if deleted {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(format!("category '{id}' not found")))
    }
}

async fn list_rules(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
) -> Result<Json<Vec<FinanceRule>>, ApiError> {
    let items = state
        .store
        .list_rules()
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(Json(items))
}

async fn create_rule(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Json(payload): Json<CreateRuleRequest>,
) -> Result<(StatusCode, Json<FinanceRule>), ApiError> {
    if payload.pattern.trim().is_empty() {
        return Err(ApiError::bad_request("rule pattern must not be empty"));
    }
    let rule = state
        .store
        .create_rule(&payload)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok((StatusCode::CREATED, Json(rule)))
}

async fn delete_rule(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let deleted = state
        .store
        .delete_rule(&id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    if deleted {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(format!("rule '{id}' not found")))
    }
}

#[derive(Debug, Deserialize)]
struct EntriesQuery {
    month: Option<String>,
    account_id: Option<String>,
    category_id: Option<String>,
    essentiality: Option<String>,
    status: Option<String>,
    needs_review: Option<bool>,
    limit: Option<u32>,
}

async fn list_entries(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Query(query): Query<EntriesQuery>,
) -> Result<Json<Vec<FinanceLedgerEntry>>, ApiError> {
    let essentiality = match query
        .essentiality
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(Essentiality::from_str(raw).map_err(ApiError::bad_request)?),
        None => None,
    };
    let status = match query
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(LedgerEntryStatus::from_str(raw).map_err(ApiError::bad_request)?),
        None => None,
    };

    let filter = LedgerQueryFilter {
        year_month: query
            .month
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        account_id: query
            .account_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        category_id: query
            .category_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        essentiality,
        status,
        needs_review: query.needs_review,
        limit: query.limit.unwrap_or(200),
    };

    let items = state
        .store
        .list_ledger_entries(&filter)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(Json(items))
}

async fn create_entry(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Json(payload): Json<CreateLedgerEntryRequest>,
) -> Result<(StatusCode, Json<FinanceLedgerEntry>), ApiError> {
    if payload.merchant_name.trim().is_empty() || payload.entry_date.trim().len() != 10 {
        return Err(ApiError::bad_request(
            "merchant_name and entry_date (YYYY-MM-DD) are required",
        ));
    }
    let created = state
        .store
        .create_ledger_entry(&payload)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn update_entry(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<UpdateLedgerEntryRequest>,
) -> Result<Json<FinanceLedgerEntry>, ApiError> {
    let updated = state
        .store
        .update_ledger_entry(&id, &payload)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("ledger entry '{id}' not found")))?;
    Ok(Json(updated))
}

async fn delete_entry(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let deleted = state
        .store
        .delete_ledger_entry(&id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    if deleted {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(format!(
            "ledger entry '{id}' not found"
        )))
    }
}

#[derive(Debug, Default, Deserialize)]
struct ClassifyEntryRequest {
    #[serde(default)]
    model: Option<String>,
}

async fn classify_entry(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<ClassifyEntryRequest>>,
) -> Result<Json<FinanceLedgerEntry>, ApiError> {
    let model = body.and_then(|Json(b)| b.model);
    let updated = classify_entry_waterfall(
        &state.ai_client,
        state.store.as_ref(),
        &id,
        model.as_deref(),
    )
    .await
    .map_err(ApiError::bad_request)?;
    Ok(Json(updated))
}

#[derive(Debug, Deserialize)]
struct DocumentsQuery {
    match_status: Option<String>,
}

async fn list_documents(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Query(query): Query<DocumentsQuery>,
) -> Result<Json<Vec<FinanceDocument>>, ApiError> {
    let status = match query
        .match_status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(DocumentMatchStatus::from_str(raw).map_err(ApiError::bad_request)?),
        None => None,
    };

    let docs = state
        .store
        .list_documents(status)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(Json(docs))
}

#[derive(Debug, Deserialize)]
struct LinkDocumentRequest {
    ledger_entry_id: String,
}

async fn link_document(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<LinkDocumentRequest>,
) -> Result<Json<FinanceDocument>, ApiError> {
    let doc = state
        .store
        .link_document_to_entry(&id, payload.ledger_entry_id.trim())
        .await
        .map_err(|err| ApiError::bad_request(err.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("document '{id}' not found")))?;
    Ok(Json(doc))
}

async fn download_document_artifact(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let doc = state
        .store
        .get_document(&id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("document '{id}' not found")))?;
    let Some(rel_path) = doc.artifact_path else {
        return Err(ApiError::not_found("document has no archived artifact"));
    };
    if rel_path.contains("..") || rel_path.starts_with('/') {
        return Err(ApiError::bad_request("invalid artifact path"));
    }

    let full_path = state.documents_dir.join(&rel_path);
    let bytes = tokio::fs::read(&full_path)
        .await
        .map_err(|_| ApiError::not_found("archived document file not found on disk"))?;

    let filename = rel_path.rsplit('/').next().unwrap_or("document.pdf");
    let content_type = if filename.to_ascii_lowercase().ends_with(".pdf") {
        "application/pdf"
    } else {
        "application/octet-stream"
    };

    let mut resp = (StatusCode::OK, bytes).into_response();
    if let Ok(ct) = HeaderValue::from_str(content_type) {
        resp.headers_mut().insert(CONTENT_TYPE, ct);
    }
    if let Ok(cd) = HeaderValue::from_str(&format!("inline; filename=\"{filename}\"")) {
        resp.headers_mut().insert(CONTENT_DISPOSITION, cd);
    }
    Ok(resp)
}

async fn detect_csv_profile(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<CsvProfileDetectResponse>, ApiError> {
    let mut csv_text = String::new();
    let mut model: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|err| ApiError::bad_request(format!("invalid multipart payload: {err}")))?
    {
        let name = field.name().unwrap_or("").to_string();
        if field.file_name().is_some() || name == "file" || name == "csv" {
            let bytes = field
                .bytes()
                .await
                .map_err(|err| ApiError::bad_request(err.to_string()))?;
            if bytes.len() > MAX_CSV_BYTES {
                return Err(ApiError::bad_request("CSV file exceeds 10 MiB limit"));
            }
            csv_text = String::from_utf8_lossy(&bytes).into_owned();
        } else if name == "model" {
            let val = field.text().await.unwrap_or_default();
            if !val.trim().is_empty() {
                model = Some(val.trim().to_string());
            }
        }
    }

    if csv_text.trim().is_empty() {
        return Err(ApiError::bad_request("CSV file content is required"));
    }

    let (profile, sample_rows_parsed) =
        detect_csv_profile_with_ai(&state.ai_client, &csv_text, model.as_deref())
            .await
            .map_err(ApiError::bad_request)?;

    Ok(Json(CsvProfileDetectResponse {
        profile,
        sample_rows_parsed,
    }))
}

async fn import_csv(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<CsvImportResponse>, ApiError> {
    let mut account_id = String::new();
    let mut filename = "statement.csv".to_string();
    let mut csv_text = String::new();
    let mut profile_override: Option<CsvProfile> = None;
    let mut classify_with_ai = true;
    let mut ai_model: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|err| ApiError::bad_request(format!("invalid multipart payload: {err}")))?
    {
        let name = field.name().unwrap_or("").to_string();
        if let Some(fname) = field.file_name().map(ToString::to_string) {
            let bytes = field
                .bytes()
                .await
                .map_err(|err| ApiError::bad_request(err.to_string()))?;
            if bytes.len() > MAX_CSV_BYTES {
                return Err(ApiError::bad_request("CSV file exceeds 10 MiB limit"));
            }
            filename = fname;
            csv_text = String::from_utf8_lossy(&bytes).into_owned();
        } else {
            let text = field.text().await.unwrap_or_default();
            match name.as_str() {
                "account_id" => account_id = text.trim().to_string(),
                "csv" => csv_text = text,
                "filename" if !text.trim().is_empty() => filename = text.trim().to_string(),
                "csv_profile_json" if !text.trim().is_empty() => {
                    let parsed: CsvProfile = serde_json::from_str(&text).map_err(|err| {
                        ApiError::bad_request(format!("invalid csv_profile_json: {err}"))
                    })?;
                    profile_override = Some(parsed);
                }
                "classify_with_ai" => {
                    classify_with_ai = !matches!(
                        text.trim().to_ascii_lowercase().as_str(),
                        "false" | "0" | "no"
                    );
                }
                "model" if !text.trim().is_empty() => ai_model = Some(text.trim().to_string()),
                _ => {}
            }
        }
    }

    if account_id.is_empty() {
        return Err(ApiError::bad_request("account_id is required"));
    }
    if csv_text.trim().is_empty() {
        return Err(ApiError::bad_request("CSV file content is required"));
    }

    let account = state
        .store
        .get_account(&account_id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("account '{account_id}' not found")))?;

    let profile = if let Some(p) = profile_override {
        // Persist newly confirmed CSV profile onto the account for future uploads!
        let _ = state
            .store
            .update_account_csv_profile(&account_id, &p)
            .await;
        p
    } else if let Some(saved) = account.csv_profile {
        saved
    } else if state.ai_client.is_configured() {
        let (detected, _) =
            detect_csv_profile_with_ai(&state.ai_client, &csv_text, ai_model.as_deref())
                .await
                .map_err(ApiError::bad_request)?;
        let _ = state
            .store
            .update_account_csv_profile(&account_id, &detected)
            .await;
        detected
    } else {
        return Err(ApiError::bad_request(
            "account has no saved csv_profile; supply csv_profile_json or configure CAVIAR_AI_API_KEY for auto-detection",
        ));
    };

    let parsed_rows =
        parse_bank_csv(&csv_text, &account_id, &profile).map_err(ApiError::bad_request)?;
    let mut response = state
        .store
        .import_bank_csv_rows(&account_id, &filename, &parsed_rows)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;

    // Run Tier-3 OpenRouter AI classification on newly imported unclassified expense rows (up to 40).
    if classify_with_ai && state.ai_client.is_configured() {
        let mut remaining_unclassified = Vec::new();
        for entry_id in &response.unclassified_entry_ids {
            match classify_entry_waterfall(
                &state.ai_client,
                state.store.as_ref(),
                entry_id,
                ai_model.as_deref(),
            )
            .await
            {
                Ok(_) => response.classified_count += 1,
                Err(err) => {
                    tracing::warn!(%entry_id, %err, "AI classification skipped for imported row");
                    remaining_unclassified.push(entry_id.clone());
                }
            }
        }
        response.unclassified_entry_ids = remaining_unclassified;
    }

    // Check budgets for the most recent month touched by the CSV (or current month).
    let target_month = parsed_rows
        .iter()
        .map(|r| r.tx_date.chars().take(7).collect::<String>())
        .max()
        .unwrap_or_else(current_year_month_utc);

    if let Ok(alerts) = state
        .store
        .evaluate_and_record_budget_alerts(&target_month)
        .await
    {
        if !alerts.is_empty()
            && let Some(tg) = &state.telegram_sender
            && let Ok(summary) = state.store.monthly_summary(&target_month).await
        {
            let html =
                format_budget_alerts_html(&target_month, &alerts, summary.non_essential_cents);
            let dummy_ctx = NodeContext {
                job_id: JobId::new(),
                topic: "finance_budget_alert".to_string(),
                workflow_name: "Finance Budget Alert".to_string(),
                step_index: 0,
                attempt: 0,
                metadata: json!({}),
                workspace: WorkspaceManager::new(state.workspaces.root()).handle(JobId::new()),
            };
            let _ = NodeHandler::execute(
                tg.as_ref(),
                &dummy_ctx,
                &json!({ "format": "html", "text": html }),
            )
            .await;
        }
        response.alerts = alerts;
    }

    Ok(Json(response))
}

async fn list_budgets(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
) -> Result<Json<Vec<FinanceBudget>>, ApiError> {
    let items = state
        .store
        .list_budgets()
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(Json(items))
}

async fn upsert_budget(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Json(payload): Json<UpsertBudgetRequest>,
) -> Result<Json<FinanceBudget>, ApiError> {
    if payload.name.trim().is_empty() || payload.monthly_limit_cents <= 0 {
        return Err(ApiError::bad_request(
            "budget name and positive monthly_limit_cents are required",
        ));
    }
    let budget = state
        .store
        .upsert_budget(&payload)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(Json(budget))
}

async fn delete_budget(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let deleted = state
        .store
        .delete_budget(&id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    if deleted {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(format!("budget '{id}' not found")))
    }
}
