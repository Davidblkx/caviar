//! `/api/v1/finance/*`: users, categories, provider mappings, accounts, credit cards,
//! budgets, invoices (with payment and reconciliation), ledger and summary.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use caviar_core::finance::{CreateLedgerOutcome, FinanceError, MutationCtx};
use caviar_protocol::finance::*;

use crate::AppState;
use crate::auth::{RequireFull, RequireRead};
use crate::error::{ApiError, ApiJson, ApiQuery, parse_id};

impl From<FinanceError> for ApiError {
    fn from(e: FinanceError) -> Self {
        match e {
            FinanceError::NotFound(what) => ApiError::not_found(format!("{what} not found")),
            FinanceError::Invalid(msg) => ApiError::unprocessable("invalid_input", msg),
            FinanceError::Conflict(msg) => ApiError::new(StatusCode::CONFLICT, "conflict", msg),
            FinanceError::Storage(e) => ApiError::internal(e),
            FinanceError::Engine(e) => ApiError::internal(e),
        }
    }
}

type ApiResult<T> = Result<T, ApiError>;

fn created<T: serde::Serialize>(dto: T) -> (StatusCode, Json<T>) {
    (StatusCode::CREATED, Json(dto))
}

/// List / create / update / delete handlers for an entity without domain events.
macro_rules! simple_crud {
    ($list:ident, $create:ident, $update:ident, $delete:ident, $dto:ty, $input:ty,
     $svc_list:ident, $svc_create:ident, $svc_update:ident, $svc_delete:ident) => {
        async fn $list(
            State(state): State<AppState>,
            _: RequireRead,
        ) -> ApiResult<Json<Vec<$dto>>> {
            Ok(Json(state.finance.$svc_list().await?))
        }

        async fn $create(
            State(state): State<AppState>,
            _: RequireFull,
            ApiJson(input): ApiJson<$input>,
        ) -> ApiResult<impl IntoResponse> {
            Ok(created(state.finance.$svc_create(input).await?))
        }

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

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/finance/users", get(list_users).post(create_user))
        .route(
            "/finance/users/{id}",
            axum::routing::put(update_user).delete(delete_user),
        )
        .route(
            "/finance/categories",
            get(list_categories).post(create_category),
        )
        .route(
            "/finance/categories/{id}",
            axum::routing::put(update_category).delete(delete_category),
        )
        .route(
            "/finance/provider-mappings",
            get(list_mappings).post(create_mapping),
        )
        .route(
            "/finance/provider-mappings/{id}",
            axum::routing::put(update_mapping).delete(delete_mapping),
        )
        .route("/finance/accounts", get(list_accounts).post(create_account))
        .route(
            "/finance/accounts/{id}",
            axum::routing::put(update_account).delete(delete_account),
        )
        .route("/finance/credit-cards", get(list_cards).post(create_card))
        .route(
            "/finance/credit-cards/{id}",
            axum::routing::put(update_card).delete(delete_card),
        )
        .route("/finance/budgets", get(list_budgets).post(create_budget))
        .route("/finance/budgets/status", get(budget_statuses))
        .route(
            "/finance/budgets/{id}",
            axum::routing::put(update_budget).delete(delete_budget),
        )
        .route("/finance/invoices", get(list_invoices).post(create_invoice))
        .route("/finance/invoices/reconcile", post(reconcile))
        .route(
            "/finance/invoices/{id}",
            get(get_invoice).put(update_invoice).delete(delete_invoice),
        )
        .route("/finance/invoices/{id}/pay", post(pay_invoice))
        .route(
            "/finance/reconciliations/{invoice_id}/{ledger_row_id}",
            delete(unlink_reconciliation),
        )
        .route("/finance/ledger", get(list_ledger).post(create_ledger_row))
        .route(
            "/finance/ledger/{id}",
            get(get_ledger_row)
                .put(update_ledger_row)
                .delete(delete_ledger_row),
        )
        .route("/finance/summary", get(summary))
}

// ----------------------------------------------------------------- budgets

async fn list_budgets(
    State(state): State<AppState>,
    _: RequireRead,
) -> ApiResult<Json<Vec<BudgetDto>>> {
    Ok(Json(state.finance.list_budgets().await?))
}

async fn budget_statuses(
    State(state): State<AppState>,
    _: RequireRead,
) -> ApiResult<Json<Vec<BudgetStatusDto>>> {
    Ok(Json(state.finance.budget_statuses().await?))
}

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

async fn delete_budget(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    state.finance.delete_budget(parse_id(&id)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----------------------------------------------------------------- invoices

async fn list_invoices(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<InvoiceQuery>,
) -> ApiResult<Json<Vec<InvoiceDto>>> {
    Ok(Json(state.finance.list_invoices(&q).await?))
}

async fn get_invoice(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> ApiResult<Json<InvoiceDto>> {
    Ok(Json(state.finance.get_invoice(parse_id(&id)?).await?))
}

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

async fn reconcile(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<ReconcileRequest>,
) -> ApiResult<Json<Vec<InvoiceDto>>> {
    Ok(Json(
        state.finance.reconcile(req, &MutationCtx::api()).await?,
    ))
}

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

async fn list_ledger(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<LedgerQuery>,
) -> ApiResult<Json<Vec<LedgerRowDto>>> {
    Ok(Json(state.finance.list_ledger(&q).await?))
}

async fn get_ledger_row(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> ApiResult<Json<LedgerRowDto>> {
    Ok(Json(state.finance.get_ledger_row(parse_id(&id)?).await?))
}

/// `409 duplicate_ledger_row` (with the existing row in `details.existing`) when the
/// account already has a row with the same fingerprint.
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

// ----------------------------------------------------------------- summary

async fn summary(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<SummaryQuery>,
) -> ApiResult<Json<FinanceSummaryDto>> {
    Ok(Json(state.finance.summary(q.month.as_deref()).await?))
}
