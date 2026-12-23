//! `/api/v1/finance/*`: users, categories, provider mappings, accounts, credit cards,
//! budgets, invoices (with payment and reconciliation), ledger and summary.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use caviar_core::finance::{CreateLedgerOutcome, MutationCtx};
use caviar_protocol::finance::*;

use caviar_protocol::ApiErrorResponse;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AppState;
use crate::auth::{RequireFull, RequireRead};
use crate::error::{ApiError, ApiJson, ApiQuery, parse_id};

type ApiResult<T> = Result<T, ApiError>;

fn created<T: serde::Serialize>(dto: T) -> (StatusCode, Json<T>) {
    (StatusCode::CREATED, Json(dto))
}

/// List / create / update / delete handlers for an entity without domain events.
macro_rules! simple_crud {
    ($base:tt, $item:tt, $list:ident, $create:ident, $update:ident, $delete:ident, $dto:ty, $input:ty,
     $svc_list:ident, $svc_create:ident, $svc_update:ident, $svc_delete:ident) => {
        #[utoipa::path(get, path = $base, tag = "finance", responses((status = 200, body = Vec<$dto>)))]
        async fn $list(
            State(state): State<AppState>,
            _: RequireRead,
        ) -> ApiResult<Json<Vec<$dto>>> {
            Ok(Json(state.finance.$svc_list().await?))
        }

        #[utoipa::path(post, path = $base, tag = "finance", request_body = $input,
            responses((status = 201, body = $dto), (status = 422, body = ApiErrorResponse)))]
        async fn $create(
            State(state): State<AppState>,
            _: RequireFull,
            ApiJson(input): ApiJson<$input>,
        ) -> ApiResult<impl IntoResponse> {
            Ok(created(state.finance.$svc_create(input).await?))
        }

        #[utoipa::path(put, path = $item, tag = "finance", request_body = $input,
            params(("id" = Uuid, Path)),
            responses((status = 200, body = $dto), (status = 404, body = ApiErrorResponse),
                (status = 422, body = ApiErrorResponse)))]
        async fn $update(
            State(state): State<AppState>,
            _: RequireFull,
            Path(id): Path<String>,
            ApiJson(input): ApiJson<$input>,
        ) -> ApiResult<Json<$dto>> {
            Ok(Json(
                state.finance.$svc_update(parse_id(&id)?, input).await?,
            ))
        }

        #[utoipa::path(delete, path = $item, tag = "finance", params(("id" = Uuid, Path)),
            responses((status = 204), (status = 404, body = ApiErrorResponse),
                (status = 409, description = "Still referenced", body = ApiErrorResponse)))]
        async fn $delete(
            State(state): State<AppState>,
            _: RequireFull,
            Path(id): Path<String>,
        ) -> ApiResult<StatusCode> {
            state.finance.$svc_delete(parse_id(&id)?).await?;
            Ok(StatusCode::NO_CONTENT)
        }
    };
}

simple_crud!(
    "/finance/users",
    "/finance/users/{id}",
    list_users,
    create_user,
    update_user,
    delete_user,
    FinanceUserDto,
    FinanceUserInput,
    list_users,
    create_user,
    update_user,
    delete_user
);
simple_crud!(
    "/finance/categories",
    "/finance/categories/{id}",
    list_categories,
    create_category,
    update_category,
    delete_category,
    CategoryDto,
    CategoryInput,
    list_categories,
    create_category,
    update_category,
    delete_category
);
simple_crud!(
    "/finance/provider-mappings",
    "/finance/provider-mappings/{id}",
    list_mappings,
    create_mapping,
    update_mapping,
    delete_mapping,
    ProviderMappingDto,
    ProviderMappingInput,
    list_mappings,
    create_mapping,
    update_mapping,
    delete_mapping
);
simple_crud!(
    "/finance/accounts",
    "/finance/accounts/{id}",
    list_accounts,
    create_account,
    update_account,
    delete_account,
    AccountDto,
    AccountInput,
    list_accounts,
    create_account,
    update_account,
    delete_account
);
simple_crud!(
    "/finance/credit-cards",
    "/finance/credit-cards/{id}",
    list_cards,
    create_card,
    update_card,
    delete_card,
    CreditCardDto,
    CreditCardInput,
    list_cards,
    create_card,
    update_card,
    delete_card
);

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_users, create_user))
        .routes(routes!(update_user, delete_user))
        .routes(routes!(list_categories, create_category))
        .routes(routes!(update_category, delete_category))
        .routes(routes!(list_mappings, create_mapping))
        .routes(routes!(apply_mappings))
        .routes(routes!(update_mapping, delete_mapping))
        .routes(routes!(list_accounts, create_account))
        .routes(routes!(update_account, delete_account))
        .routes(routes!(list_cards, create_card))
        .routes(routes!(update_card, delete_card))
        .routes(routes!(list_budgets, create_budget))
        .routes(routes!(budget_statuses))
        .routes(routes!(update_budget, delete_budget))
        .routes(routes!(list_invoices, create_invoice))
        .routes(routes!(reconcile))
        .routes(routes!(bulk_update_invoices))
        .routes(routes!(bulk_delete_invoices))
        .routes(routes!(get_invoice, update_invoice, delete_invoice))
        .routes(routes!(pay_invoice))
        .routes(routes!(unlink_reconciliation))
        .routes(routes!(list_ledger, create_ledger_row))
        .routes(routes!(bulk_update_ledger))
        .routes(routes!(bulk_delete_ledger))
        .routes(routes!(
            get_ledger_row,
            update_ledger_row,
            delete_ledger_row
        ))
        .routes(routes!(summary))
}

// ----------------------------------------------------------------- provider mappings

/// Re-applies every provider rule to stored invoices and/or ledger rows.
#[utoipa::path(post, path = "/finance/provider-mappings/apply", request_body = ApplyProviderMappingsRequest, responses((status = 200, body = ApplyProviderMappingsResponse), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn apply_mappings(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<ApplyProviderMappingsRequest>,
) -> ApiResult<Json<ApplyProviderMappingsResponse>> {
    Ok(Json(state.finance.apply_provider_mappings(req).await?))
}

// ----------------------------------------------------------------- budgets

#[utoipa::path(get, path = "/finance/budgets", responses((status = 200, body = Vec<BudgetDto>)), tag = "finance")]
async fn list_budgets(
    State(state): State<AppState>,
    _: RequireRead,
) -> ApiResult<Json<Vec<BudgetDto>>> {
    Ok(Json(state.finance.list_budgets().await?))
}

#[utoipa::path(get, path = "/finance/budgets/status", responses((status = 200, body = Vec<BudgetStatusDto>)), tag = "finance")]
async fn budget_statuses(
    State(state): State<AppState>,
    _: RequireRead,
) -> ApiResult<Json<Vec<BudgetStatusDto>>> {
    Ok(Json(state.finance.budget_statuses().await?))
}

#[utoipa::path(post, path = "/finance/budgets", request_body = BudgetInput, responses((status = 201, body = BudgetDto), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn create_budget(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(input): ApiJson<BudgetInput>,
) -> ApiResult<impl IntoResponse> {
    Ok(created(
        state
            .finance
            .create_budget(input, &MutationCtx::api())
            .await?,
    ))
}

#[utoipa::path(put, path = "/finance/budgets/{id}", params(("id" = Uuid, Path)), request_body = BudgetInput, responses((status = 200, body = BudgetDto), (status = 404, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn update_budget(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(input): ApiJson<BudgetInput>,
) -> ApiResult<Json<BudgetDto>> {
    Ok(Json(
        state
            .finance
            .update_budget(parse_id(&id)?, input, &MutationCtx::api())
            .await?,
    ))
}

#[utoipa::path(delete, path = "/finance/budgets/{id}", params(("id" = Uuid, Path)), responses((status = 204), (status = 404, body = ApiErrorResponse)), tag = "finance")]
async fn delete_budget(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    state.finance.delete_budget(parse_id(&id)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----------------------------------------------------------------- invoices

#[utoipa::path(get, path = "/finance/invoices", params(InvoiceQuery), responses((status = 200, body = Vec<InvoiceDto>)), tag = "finance")]
async fn list_invoices(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<InvoiceQuery>,
) -> ApiResult<Json<Vec<InvoiceDto>>> {
    Ok(Json(state.finance.list_invoices(&q).await?))
}

#[utoipa::path(get, path = "/finance/invoices/{id}", params(("id" = Uuid, Path)), responses((status = 200, body = InvoiceDto), (status = 404, body = ApiErrorResponse)), tag = "finance")]
async fn get_invoice(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> ApiResult<Json<InvoiceDto>> {
    Ok(Json(state.finance.get_invoice(parse_id(&id)?).await?))
}

#[utoipa::path(post, path = "/finance/invoices", request_body = InvoiceInput, responses((status = 201, body = InvoiceDto), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn create_invoice(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(input): ApiJson<InvoiceInput>,
) -> ApiResult<impl IntoResponse> {
    Ok(created(
        state
            .finance
            .create_invoice(input, &MutationCtx::api())
            .await?,
    ))
}

#[utoipa::path(put, path = "/finance/invoices/{id}", params(("id" = Uuid, Path)), request_body = InvoiceInput, responses((status = 200, body = InvoiceDto), (status = 404, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn update_invoice(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(input): ApiJson<InvoiceInput>,
) -> ApiResult<Json<InvoiceDto>> {
    Ok(Json(
        state
            .finance
            .update_invoice(parse_id(&id)?, input, &MutationCtx::api())
            .await?,
    ))
}

#[utoipa::path(delete, path = "/finance/invoices/{id}", params(("id" = Uuid, Path)), responses((status = 204), (status = 404, body = ApiErrorResponse)), tag = "finance")]
async fn delete_invoice(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    state
        .finance
        .delete_invoice(parse_id(&id)?, &MutationCtx::api())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post, path = "/finance/invoices/{id}/pay", params(("id" = Uuid, Path)), request_body = PayInvoiceRequest, responses((status = 201, body = PayInvoiceResponse), (status = 404, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn pay_invoice(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<PayInvoiceRequest>,
) -> ApiResult<impl IntoResponse> {
    Ok(created(
        state
            .finance
            .pay_invoice(parse_id(&id)?, req, &MutationCtx::api())
            .await?,
    ))
}

#[utoipa::path(post, path = "/finance/invoices/reconcile", request_body = ReconcileRequest, responses((status = 200, body = Vec<InvoiceDto>), (status = 409, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn reconcile(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<ReconcileRequest>,
) -> ApiResult<Json<Vec<InvoiceDto>>> {
    Ok(Json(
        state.finance.reconcile(req, &MutationCtx::api()).await?,
    ))
}

/// Changes several invoices at once (all or none).
#[utoipa::path(post, path = "/finance/invoices/bulk-update", request_body = BulkUpdateInvoicesRequest, responses((status = 200, body = BulkInvoicesResponse), (status = 404, body = ApiErrorResponse), (status = 409, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn bulk_update_invoices(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<BulkUpdateInvoicesRequest>,
) -> ApiResult<Json<BulkInvoicesResponse>> {
    Ok(Json(state.finance.bulk_update_invoices(req).await?))
}

/// Deletes several invoices at once (all or none).
#[utoipa::path(post, path = "/finance/invoices/bulk-delete", request_body = BulkDeleteInvoicesRequest, responses((status = 200, body = BulkInvoicesResponse), (status = 404, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn bulk_delete_invoices(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<BulkDeleteInvoicesRequest>,
) -> ApiResult<Json<BulkInvoicesResponse>> {
    Ok(Json(state.finance.bulk_delete_invoices(req).await?))
}

#[utoipa::path(delete, path = "/finance/reconciliations/{invoice_id}/{ledger_row_id}", params(("invoice_id" = Uuid, Path), ("ledger_row_id" = Uuid, Path)), responses((status = 200, body = InvoiceDto), (status = 404, body = ApiErrorResponse)), tag = "finance")]
async fn unlink_reconciliation(
    State(state): State<AppState>,
    _: RequireFull,
    Path((invoice_id, ledger_row_id)): Path<(String, String)>,
) -> ApiResult<Json<InvoiceDto>> {
    Ok(Json(
        state
            .finance
            .unlink_reconciliation(
                parse_id(&invoice_id)?,
                parse_id(&ledger_row_id)?,
                &MutationCtx::api(),
            )
            .await?,
    ))
}

// ----------------------------------------------------------------- ledger

#[utoipa::path(get, path = "/finance/ledger", params(LedgerQuery), responses((status = 200, body = Vec<LedgerRowDto>)), tag = "finance")]
async fn list_ledger(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<LedgerQuery>,
) -> ApiResult<Json<Vec<LedgerRowDto>>> {
    Ok(Json(state.finance.list_ledger(&q).await?))
}

#[utoipa::path(get, path = "/finance/ledger/{id}", params(("id" = Uuid, Path)), responses((status = 200, body = LedgerRowDto), (status = 404, body = ApiErrorResponse)), tag = "finance")]
async fn get_ledger_row(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> ApiResult<Json<LedgerRowDto>> {
    Ok(Json(state.finance.get_ledger_row(parse_id(&id)?).await?))
}

/// `409 duplicate_ledger_row` (with the existing row in `details.existing`) when the
/// account already has a row with the same fingerprint.
#[utoipa::path(post, path = "/finance/ledger", request_body = LedgerRowInput, responses((status = 201, body = LedgerRowDto), (status = 409, description = "duplicate_ledger_row: `details.existing` is the row already imported", body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn create_ledger_row(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(input): ApiJson<LedgerRowInput>,
) -> ApiResult<impl IntoResponse> {
    match state
        .finance
        .create_ledger_row(input, &MutationCtx::api())
        .await?
    {
        CreateLedgerOutcome::Created(row) => Ok(created(row)),
        CreateLedgerOutcome::Duplicate(existing) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "duplicate_ledger_row",
            "a ledger row with this external_fingerprint already exists on the account",
        )
        .with_details(serde_json::json!({ "existing": existing }))),
    }
}

#[utoipa::path(put, path = "/finance/ledger/{id}", params(("id" = Uuid, Path)), request_body = LedgerRowInput, responses((status = 200, body = LedgerRowDto), (status = 404, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn update_ledger_row(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(input): ApiJson<LedgerRowInput>,
) -> ApiResult<Json<LedgerRowDto>> {
    Ok(Json(
        state
            .finance
            .update_ledger_row(parse_id(&id)?, input, &MutationCtx::api())
            .await?,
    ))
}

#[utoipa::path(delete, path = "/finance/ledger/{id}", params(("id" = Uuid, Path)), responses((status = 204), (status = 404, body = ApiErrorResponse)), tag = "finance")]
async fn delete_ledger_row(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    state
        .finance
        .delete_ledger_row(parse_id(&id)?, &MutationCtx::api())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Changes several ledger rows at once (all or none).
#[utoipa::path(post, path = "/finance/ledger/bulk-update", request_body = BulkUpdateLedgerRequest, responses((status = 200, body = BulkLedgerResponse), (status = 404, body = ApiErrorResponse), (status = 409, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn bulk_update_ledger(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<BulkUpdateLedgerRequest>,
) -> ApiResult<Json<BulkLedgerResponse>> {
    Ok(Json(state.finance.bulk_update_ledger(req).await?))
}

/// Deletes several ledger rows at once (all or none). Invoices they paid are open again.
#[utoipa::path(post, path = "/finance/ledger/bulk-delete", request_body = BulkDeleteLedgerRequest, responses((status = 200, body = BulkLedgerResponse), (status = 404, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn bulk_delete_ledger(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<BulkDeleteLedgerRequest>,
) -> ApiResult<Json<BulkLedgerResponse>> {
    Ok(Json(state.finance.bulk_delete_ledger(req).await?))
}

// ----------------------------------------------------------------- summary

#[utoipa::path(get, path = "/finance/summary", params(SummaryQuery), responses((status = 200, body = FinanceSummaryDto), (status = 422, body = ApiErrorResponse)), tag = "finance")]
async fn summary(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<SummaryQuery>,
) -> ApiResult<Json<FinanceSummaryDto>> {
    Ok(Json(
        state
            .finance
            .summary(
                q.month.as_deref(),
                caviar_storage::finance::Owner {
                    user_id: q.user_id,
                    shared_only: q.shared_only,
                },
            )
            .await?,
    ))
}
