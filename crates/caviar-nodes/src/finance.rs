//! Finance nodes over [`caviar_core::finance::FinanceService`]. Mutations run in one
//! transaction with their `finance.*` events (unless `emit_events` is false), carrying
//! the job's lineage.

use std::collections::HashMap;

use async_trait::async_trait;
use caviar_core::domain::{DomainError, MutationCtx};
use caviar_core::finance::CreateLedgerOutcome;
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType as T, NodeOutcome,
};
use caviar_protocol::finance::{
    InvoiceInput, InvoiceQuery, InvoiceStatus, LedgerKind, LedgerQuery, LedgerRowInput,
    PayInvoiceRequest, ReconcileLink, ReconcileRequest,
};
use rr_value::RRValue;
use uuid::Uuid;

use crate::util::{
    default_currency, emit_events_field, map, opt, opt_bool, opt_cents, opt_date, opt_enum,
    opt_i64, opt_nonempty, opt_str, opt_uuid, opt_uuids, req_str, req_uuid, to_rr, try_domain,
    try_node,
};

fn mutation(ctx: &NodeContext, input: &RRValue) -> Result<MutationCtx, String> {
    Ok(MutationCtx::node(
        opt_bool(input, "emit_events", true)? && !ctx.suppress_events(),
        &ctx.origin,
    ))
}

fn field(name: &str, value_type: T, description: &str) -> NodeField {
    NodeField::optional(name, value_type, description)
}

fn not_found(id: Uuid) -> NodeOutcome {
    NodeOutcome::next("not_found", map([("id", RRValue::from(id.to_string()))]))
}

fn limit(input: &RRValue) -> Result<Option<u32>, String> {
    match opt_i64(input, "limit")? {
        None => Ok(None),
        Some(l) => u32::try_from(l)
            .ok()
            .filter(|l| *l > 0)
            .map(Some)
            .ok_or_else(|| "`limit` must be positive".to_owned()),
    }
}

fn list_output(key: &str, items: Vec<RRValue>) -> NodeOutcome {
    let count = items.len() as i64;
    let branch = if items.is_empty() { "empty" } else { "ok" };
    NodeOutcome::next(
        branch,
        map([
            (key, RRValue::Array(items)),
            ("count", RRValue::from(count)),
        ]),
    )
}

macro_rules! node_meta {
    ($key:literal, $name:literal, $description:literal) => {
        fn key(&self) -> &'static str {
            $key
        }
        fn name(&self) -> &'static str {
            $name
        }
        fn category(&self) -> NodeCategory {
            NodeCategory::Finance
        }
        fn description(&self) -> &'static str {
            $description
        }
    };
}

// ====================================================================== outputs

/// The fields of an [`InvoiceDto`](caviar_protocol::finance::InvoiceDto) a node outputs,
/// for the editor's variable picker. Nullable fields are optional.
fn invoice_output() -> Vec<NodeField> {
    vec![
        NodeField::required("id", T::String, "Invoice id"),
        NodeField::required("provider", T::String, "Who billed it"),
        NodeField::optional("reference", T::String, "Invoice number or reference"),
        NodeField::optional("description", T::String, "What it is for"),
        NodeField::required("amount_cents", T::Int, "Amount in cents"),
        NodeField::required("paid_cents", T::Int, "Paid so far, in cents"),
        NodeField::required("currency", T::String, "ISO currency code"),
        NodeField::required("invoice_date", T::String, "Issue date (YYYY-MM-DD)"),
        NodeField::required("due_date", T::String, "Due date (YYYY-MM-DD)"),
        NodeField::optional("paid_at", T::String, "When it was fully paid"),
        NodeField::required(
            "status",
            T::String,
            "undefined, unpaid, partially_paid, paid, overdue or cancelled",
        ),
        NodeField::optional("category_id", T::String, "Category"),
        NodeField::optional("user_id", T::String, "Finance user"),
        NodeField::required("file_ids", T::Array, "Attached file ids"),
        NodeField::required(
            "allocations",
            T::Array,
            "Ledger rows paying it: [{ ledger_row_id, allocated_cents, date, description }]",
        ),
        NodeField::required("created_at", T::String, "Created at"),
        NodeField::required("updated_at", T::String, "Last updated at"),
    ]
}

/// The fields of a [`LedgerRowDto`](caviar_protocol::finance::LedgerRowDto).
fn ledger_row_output() -> Vec<NodeField> {
    vec![
        NodeField::required("id", T::String, "Ledger row id"),
        NodeField::required(
            "kind",
            T::String,
            "expense, income, transfer_out or transfer_in",
        ),
        NodeField::required("amount_cents", T::Int, "Amount in cents"),
        NodeField::required("allocated_cents", T::Int, "Allocated to invoices, in cents"),
        NodeField::required("currency", T::String, "ISO currency code"),
        NodeField::required("date", T::String, "Date (YYYY-MM-DD)"),
        NodeField::required("description", T::String, "Description"),
        NodeField::optional("merchant", T::String, "Merchant"),
        NodeField::optional("notes", T::String, "Notes"),
        NodeField::required("account_id", T::String, "Account"),
        NodeField::optional("credit_card_id", T::String, "Credit card"),
        NodeField::optional("category_id", T::String, "Category"),
        NodeField::optional("user_id", T::String, "Finance user"),
        NodeField::optional("external_fingerprint", T::String, "Import fingerprint"),
        NodeField::required("excluded_from_budget", T::Bool, "Left out of budgets"),
        NodeField::required("linked_invoice_ids", T::Array, "Invoices it pays"),
        NodeField::required("created_at", T::String, "Created at"),
        NodeField::required("updated_at", T::String, "Last updated at"),
    ]
}

// ======================================================================= invoices

/// `status` as people may set it; `partially_paid` and `overdue` follow from payments and
/// dates.
fn opt_manual_invoice_status(input: &RRValue) -> Result<Option<InvoiceStatus>, String> {
    match opt_enum::<InvoiceStatus>(input, "status")? {
        Some(other @ (InvoiceStatus::PartiallyPaid | InvoiceStatus::Overdue)) => Err(format!(
            "status `{}` cannot be set directly: use `undefined`, `unpaid`, `paid` or `cancelled`",
            other.as_str()
        )),
        status => Ok(status),
    }
}

/// Records an invoice.
pub struct CreateInvoice;

#[async_trait]
impl Node for CreateInvoice {
    node_meta!(
        "finance_create_invoice",
        "Create invoice",
        "Records an invoice. Without `category_id`, the category is looked up from the \
         provider mappings. Dates default to today; attach stored files via `file_ids`. \
         `status` defaults to `undefined` and may be `undefined`, `unpaid` (Not Paid), \
         `paid` (already paid; the payment can be linked later) or `cancelled`."
    );
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required("provider", T::String, "Who issued the invoice"),
            NodeField::required(
                "amount_cents",
                T::Int,
                "Total in integer cents (e.g. 1199 for 11.99€ — do not call to_cents twice)",
            ),
            field("invoice_date", T::String, "YYYY-MM-DD (default today)"),
            field("due_date", T::String, "YYYY-MM-DD (default invoice_date)"),
            field(
                "status",
                T::String,
                "`undefined` (default), `unpaid`, `paid` or `cancelled`",
            ),
            field("currency", T::String, "ISO code (default from settings)"),
            field("reference", T::String, "Invoice number"),
            field("description", T::String, "Description"),
            field(
                "category_id",
                T::String,
                "Category (default: provider mapping)",
            ),
            field("user_id", T::String, "Finance user"),
            field("file_ids", T::Array, "Stored file ids (from `backup`)"),
            emit_events_field(),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![NodeBranch::new("ok", "Created", "The created invoice").with_output(invoice_output())]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let mutation = try_node!(mutation(ctx, &input));
        let Some(amount_cents) = try_node!(opt_cents(&input, "amount_cents")) else {
            return NodeOutcome::fail("`amount_cents` is required");
        };
        let invoice_date = match try_node!(opt_date(&input, "invoice_date")) {
            Some(d) => d,
            None => ctx.config.today().await,
        };
        let currency = match opt_nonempty(&input, "currency") {
            Some(c) => c,
            None => default_currency(ctx).await,
        };
        let invoice = InvoiceInput {
            provider: try_node!(req_str(&input, "provider")).to_owned(),
            reference: opt_nonempty(&input, "reference"),
            description: opt_nonempty(&input, "description"),
            amount_cents,
            currency,
            invoice_date,
            due_date: try_node!(opt_date(&input, "due_date")).unwrap_or(invoice_date),
            category_id: try_node!(opt_uuid(&input, "category_id")),
            user_id: try_node!(opt_uuid(&input, "user_id")),
            file_ids: try_node!(opt_uuids(&input, "file_ids")).unwrap_or_default(),
            status: try_node!(opt_manual_invoice_status(&input)),
        };
        let dto = try_domain!(ctx.domain.finance.create_invoice(invoice, &mutation).await);
        NodeOutcome::next("ok", to_rr(&dto))
    }
}

/// Changes some fields of an invoice.
pub struct UpdateInvoice;

#[async_trait]
impl Node for UpdateInvoice {
    node_meta!(
        "finance_update_invoice",
        "Update invoice",
        "Changes the given fields of an invoice; others are kept. `status` may be \
         `undefined`, `unpaid` (Not Paid), `paid` or `cancelled`, and only while no payment \
         is linked: payments are recorded with `finance_consolidate_invoice`."
    );
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required("id", T::String, "Invoice id"),
            field("provider", T::String, "Provider"),
            field("amount_cents", T::Int, "Total in cents"),
            field("invoice_date", T::String, "YYYY-MM-DD"),
            field("due_date", T::String, "YYYY-MM-DD"),
            field(
                "status",
                T::String,
                "`undefined`, `unpaid`, `paid` or `cancelled`",
            ),
            field("category_id", T::String, "Category (\"\" clears)"),
            field("user_id", T::String, "Finance user (\"\" clears)"),
            field("description", T::String, "Description"),
            field("reference", T::String, "Invoice number"),
            field("file_ids", T::Array, "Stored file ids (replaces the list)"),
            emit_events_field(),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("ok", "Updated", "The updated invoice").with_output(invoice_output()),
            NodeBranch::new("not_found", "Not found", "No invoice with this id")
                .with_output(vec![NodeField::required("id", T::String, "The id")]),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let mutation = try_node!(mutation(ctx, &input));
        let id = try_node!(req_uuid(&input, "id"));
        let finance = &ctx.domain.finance;
        let current = match finance.get_invoice(id).await {
            Ok(dto) => dto,
            Err(DomainError::NotFound(_)) => return not_found(id),
            Err(e) => return crate::util::domain_failure(e),
        };
        let status = try_node!(opt_manual_invoice_status(&input));
        let uuid_or = |key: &str, current: Option<Uuid>| -> Result<Option<Uuid>, String> {
            match opt(&input, key) {
                None => Ok(current),
                Some(_) => opt_uuid(&input, key),
            }
        };
        let text_or = |key: &str, current: Option<String>| match opt_str(&input, key) {
            Some(text) => Some(text.to_owned()),
            None => current,
        };
        let update = InvoiceInput {
            provider: opt_nonempty(&input, "provider").unwrap_or(current.provider),
            reference: text_or("reference", current.reference),
            description: text_or("description", current.description),
            amount_cents: try_node!(opt_cents(&input, "amount_cents"))
                .unwrap_or(current.amount_cents),
            currency: current.currency,
            invoice_date: try_node!(opt_date(&input, "invoice_date"))
                .unwrap_or(current.invoice_date),
            due_date: try_node!(opt_date(&input, "due_date")).unwrap_or(current.due_date),
            category_id: try_node!(uuid_or("category_id", current.category_id)),
            user_id: try_node!(uuid_or("user_id", current.user_id)),
            file_ids: try_node!(opt_uuids(&input, "file_ids")).unwrap_or(current.file_ids),
            status,
        };
        match finance.update_invoice(id, update, &mutation).await {
            Ok(dto) => NodeOutcome::next("ok", to_rr(&dto)),
            Err(DomainError::NotFound(_)) => not_found(id),
            Err(e) => crate::util::domain_failure(e),
        }
    }
}

/// Lists invoices matching filters.
pub struct FindInvoices;

#[async_trait]
impl Node for FindInvoices {
    node_meta!(
        "finance_find_invoices",
        "Find invoices",
        "Lists invoices by status, provider (contains), reference (exact), user, category, \
         invoice date, due date and amount. E.g. `status: overdue` for reminders, or \
         `provider` + `invoice_date` + `reference` to detect duplicates."
    );
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            field(
                "status",
                T::String,
                "undefined, unpaid, partially_paid, paid, overdue or cancelled",
            ),
            field(
                "provider",
                T::String,
                "Provider contains (case-insensitive)",
            ),
            field(
                "reference",
                T::String,
                "Exact invoice reference (case-insensitive, trimmed)",
            ),
            field("user_id", T::String, "Finance user"),
            field("category_id", T::String, "Category"),
            field("invoice_date", T::String, "Exact invoice date (YYYY-MM-DD)"),
            field(
                "invoice_date_after",
                T::String,
                "Invoice date on or after (YYYY-MM-DD)",
            ),
            field(
                "invoice_date_before",
                T::String,
                "Invoice date on or before (YYYY-MM-DD)",
            ),
            field("due_before", T::String, "Due on or before (YYYY-MM-DD)"),
            field("due_after", T::String, "Due on or after (YYYY-MM-DD)"),
            field("min_amount_cents", T::Int, "Minimum amount"),
            field("max_amount_cents", T::Int, "Maximum amount"),
            field("limit", T::Int, "Maximum results (default 100)"),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let output = || {
            vec![
                NodeField::required("invoices", T::Array, "Matching invoices"),
                NodeField::required("count", T::Int, "Number of invoices"),
            ]
        };
        vec![
            NodeBranch::new("ok", "Found", "At least one invoice").with_output(output()),
            NodeBranch::new("empty", "None", "No invoice matched").with_output(output()),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let exact_date = try_node!(opt_date(&input, "invoice_date"));
        let date_after = try_node!(opt_date(&input, "invoice_date_after"));
        let date_before = try_node!(opt_date(&input, "invoice_date_before"));
        if exact_date.is_some() && (date_after.is_some() || date_before.is_some()) {
            return NodeOutcome::fail(
                "`invoice_date` cannot be combined with `invoice_date_after` or \
                 `invoice_date_before`",
            );
        }
        let query = InvoiceQuery {
            status: try_node!(opt_enum(&input, "status")),
            user_id: try_node!(opt_uuid(&input, "user_id")),
            category_id: try_node!(opt_uuid(&input, "category_id")),
            provider: opt_nonempty(&input, "provider"),
            reference: opt_nonempty(&input, "reference"),
            from: exact_date.or(date_after),
            to: exact_date.or(date_before),
            due_from: try_node!(opt_date(&input, "due_after")),
            due_to: try_node!(opt_date(&input, "due_before")),
            min_amount_cents: try_node!(opt_cents(&input, "min_amount_cents")),
            max_amount_cents: try_node!(opt_cents(&input, "max_amount_cents")),
            limit: try_node!(limit(&input)),
            ..Default::default()
        };
        let invoices = try_domain!(ctx.domain.finance.list_invoices(&query).await);
        list_output("invoices", invoices.iter().map(to_rr).collect())
    }
}

// ======================================================================= consolidation

/// Explicit allocations: a list aligned with `invoice_ids`, or a map by invoice id.
fn explicit_allocations(
    input: &RRValue,
    invoice_ids: &[Uuid],
) -> Result<Option<HashMap<Uuid, i64>>, String> {
    let cents = |v: &RRValue| -> Result<i64, String> {
        crate::util::opt_cents(&map([("v", v.clone())]), "v")?
            .ok_or_else(|| "allocations must be amounts in cents".to_owned())
    };
    match opt(input, "allocations") {
        None => Ok(None),
        Some(RRValue::Array(items)) => {
            if items.len() != invoice_ids.len() {
                return Err("`allocations` must have one amount per invoice".into());
            }
            invoice_ids
                .iter()
                .zip(items)
                .map(|(id, v)| Ok((*id, cents(v)?)))
                .collect::<Result<_, String>>()
                .map(Some)
        }
        Some(RRValue::Map(m)) => m
            .iter()
            .map(|(k, v)| {
                let id: Uuid = k
                    .parse()
                    .map_err(|_| format!("`allocations` key `{k}` is not a UUID"))?;
                if !invoice_ids.contains(&id) {
                    return Err(format!("`allocations` names unknown invoice `{k}`"));
                }
                Ok((id, cents(v)?))
            })
            .collect::<Result<_, String>>()
            .map(Some),
        Some(_) => Err("`allocations` must be a list or a map".into()),
    }
}

/// Settles invoices: pays one (creating the ledger row) or matches an existing row.
pub struct ConsolidateInvoice;

#[async_trait]
impl Node for ConsolidateInvoice {
    node_meta!(
        "finance_consolidate_invoice",
        "Consolidate invoice",
        "Pay mode (`invoice_id` + `account_id`): records the payment as a new row, an \
         `expense` unless `kind` is `transfer_out`. Match mode (`ledger_row_id` + \
         `invoice_ids`): links an existing expense or transfer_out row to invoices, allocating \
         each invoice's remaining amount unless `allocations` is set, and fills in the row's \
         category if it has none."
    );
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            field("invoice_id", T::String, "Invoice to settle"),
            field("account_id", T::String, "Pay mode: paying account"),
            field("credit_card_id", T::String, "Pay mode: card used"),
            field("date", T::String, "Pay mode: payment date (default today)"),
            field(
                "amount_cents",
                T::Int,
                "Pay mode: amount (default remaining)",
            ),
            field("description", T::String, "Pay mode: ledger description"),
            field(
                "kind",
                T::String,
                "Pay mode: `expense` (default) or `transfer_out`",
            ),
            field("invoice_ids", T::Array, "Match mode: invoices"),
            field(
                "ledger_row_id",
                T::String,
                "Match mode: existing ledger row",
            ),
            field("allocations", T::Any, "Match mode: amounts per invoice"),
            emit_events_field(),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("ok", "Settled", "Invoices updated").with_output(vec![
                NodeField::required("invoices", T::Array, "Updated invoices"),
                NodeField::required("ledger_row_id", T::String, "Ledger row used"),
            ]),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let mutation = try_node!(mutation(ctx, &input));
        let finance = &ctx.domain.finance;

        if let Some(ledger_row_id) = try_node!(opt_uuid(&input, "ledger_row_id")) {
            let mut invoice_ids = try_node!(opt_uuids(&input, "invoice_ids")).unwrap_or_default();
            if let Some(id) = try_node!(opt_uuid(&input, "invoice_id"))
                && !invoice_ids.contains(&id)
            {
                invoice_ids.push(id);
            }
            if invoice_ids.is_empty() {
                return NodeOutcome::fail("match mode needs `invoice_ids` or `invoice_id`");
            }
            let explicit = try_node!(explicit_allocations(&input, &invoice_ids));
            let mut links = Vec::new();
            for id in &invoice_ids {
                let allocated_cents = match explicit.as_ref().and_then(|a| a.get(id)) {
                    Some(cents) => *cents,
                    None => {
                        let invoice = try_domain!(finance.get_invoice(*id).await);
                        invoice.amount_cents - invoice.paid_cents
                    }
                };
                if allocated_cents <= 0 {
                    return NodeOutcome::fail(format!("invoice {id} has nothing left to allocate"));
                }
                links.push(ReconcileLink {
                    invoice_id: *id,
                    ledger_row_id,
                    allocated_cents,
                });
            }
            let invoices = try_domain!(
                finance
                    .reconcile(ReconcileRequest { links }, &mutation)
                    .await
            );
            return NodeOutcome::next(
                "ok",
                map([
                    (
                        "invoices",
                        RRValue::Array(invoices.iter().map(to_rr).collect()),
                    ),
                    ("ledger_row_id", RRValue::from(ledger_row_id.to_string())),
                ]),
            );
        }

        let (Some(invoice_id), Some(account_id)) = (
            try_node!(opt_uuid(&input, "invoice_id")),
            try_node!(opt_uuid(&input, "account_id")),
        ) else {
            return NodeOutcome::fail(
                "set `invoice_id` and `account_id` (pay), or `ledger_row_id` (match)",
            );
        };
        let request = PayInvoiceRequest {
            account_id,
            credit_card_id: try_node!(opt_uuid(&input, "credit_card_id")),
            amount_cents: try_node!(opt_cents(&input, "amount_cents")),
            date: try_node!(opt_date(&input, "date")),
            description: opt_nonempty(&input, "description"),
            kind: try_node!(opt_enum(&input, "kind")),
        };
        let paid = try_domain!(finance.pay_invoice(invoice_id, request, &mutation).await);
        NodeOutcome::next(
            "ok",
            map([
                ("invoices", RRValue::Array(vec![to_rr(&paid.invoice)])),
                (
                    "ledger_row_id",
                    RRValue::from(paid.ledger_row.id.to_string()),
                ),
            ]),
        )
    }
}

// ======================================================================= ledger

/// Records a bank or cash movement.
pub struct CreateLedgerRow;

#[async_trait]
impl Node for CreateLedgerRow {
    node_meta!(
        "finance_create_ledger_row",
        "Create ledger row",
        "Records an expense, income, transfer_out or transfer_in. Transfers between own \
         accounts count in no budget or total. Without `category_id`, the category is looked up \
         from the merchant, then the description. With `external_fingerprint`, a row \
         already imported for the account follows `duplicate`."
    );
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required(
                "kind",
                T::String,
                "expense, income, transfer_out or transfer_in",
            ),
            NodeField::required("amount_cents", T::Int, "Amount in cents (positive)"),
            NodeField::required("account_id", T::String, "Account"),
            NodeField::required("date", T::String, "YYYY-MM-DD"),
            NodeField::required("description", T::String, "Description"),
            field("merchant", T::String, "Merchant"),
            field("notes", T::String, "Notes"),
            field("currency", T::String, "ISO code (default from settings)"),
            field("credit_card_id", T::String, "Card"),
            field(
                "category_id",
                T::String,
                "Category (default: provider mapping)",
            ),
            field("user_id", T::String, "Finance user"),
            field(
                "external_fingerprint",
                T::String,
                "Import identity, unique per account",
            ),
            field("excluded_from_budget", T::Bool, "Leave out of budgets").with_default(false),
            emit_events_field(),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("created", "Created", "The new ledger row")
                .with_output(ledger_row_output()),
            NodeBranch::new("duplicate", "Duplicate", "The row imported before")
                .with_output(ledger_row_output()),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let mutation = try_node!(mutation(ctx, &input));
        let Some(kind) = try_node!(opt_enum::<LedgerKind>(&input, "kind")) else {
            return NodeOutcome::fail(
                "`kind` is required (expense, income, transfer_out or transfer_in)",
            );
        };
        let Some(amount_cents) = try_node!(opt_cents(&input, "amount_cents")) else {
            return NodeOutcome::fail("`amount_cents` is required");
        };
        let Some(date) = try_node!(opt_date(&input, "date")) else {
            return NodeOutcome::fail("`date` is required");
        };
        let currency = match opt_nonempty(&input, "currency") {
            Some(c) => c,
            None => default_currency(ctx).await,
        };
        let row = LedgerRowInput {
            kind,
            amount_cents,
            currency,
            date,
            description: try_node!(req_str(&input, "description")).to_owned(),
            merchant: opt_nonempty(&input, "merchant"),
            notes: opt_nonempty(&input, "notes"),
            account_id: try_node!(req_uuid(&input, "account_id")),
            credit_card_id: try_node!(opt_uuid(&input, "credit_card_id")),
            category_id: try_node!(opt_uuid(&input, "category_id")),
            user_id: try_node!(opt_uuid(&input, "user_id")),
            external_fingerprint: opt_nonempty(&input, "external_fingerprint"),
            excluded_from_budget: try_node!(opt_bool(&input, "excluded_from_budget", false)),
        };
        match try_domain!(ctx.domain.finance.create_ledger_row(row, &mutation).await) {
            CreateLedgerOutcome::Created(dto) => NodeOutcome::next("created", to_rr(&dto)),
            CreateLedgerOutcome::Duplicate(dto) => NodeOutcome::next("duplicate", to_rr(&dto)),
        }
    }
}

/// Lists ledger rows matching filters.
pub struct FindLedgerRows;

#[async_trait]
impl Node for FindLedgerRows {
    node_meta!(
        "finance_find_ledger_rows",
        "Find ledger rows",
        "Lists ledger rows by account, card, category, user, kind and date range. \
         `total_cents` sums the rows returned, leaving out transfers unless `kind` is set."
    );
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            field("account_id", T::String, "Account"),
            field("credit_card_id", T::String, "Card"),
            field("category_id", T::String, "Category"),
            field("user_id", T::String, "Finance user"),
            field(
                "kind",
                T::String,
                "expense, income, transfer_out or transfer_in",
            ),
            field("date_from", T::String, "From (YYYY-MM-DD, inclusive)"),
            field("date_to", T::String, "To (YYYY-MM-DD, inclusive)"),
            field("limit", T::Int, "Maximum results (default 100)"),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let output = || {
            vec![
                NodeField::required("rows", T::Array, "Matching rows"),
                NodeField::required("count", T::Int, "Number of rows"),
                NodeField::required(
                    "total_cents",
                    T::Int,
                    "Sum of their amounts (without transfers unless `kind` is set)",
                ),
            ]
        };
        vec![
            NodeBranch::new("ok", "Found", "At least one row").with_output(output()),
            NodeBranch::new("empty", "None", "No row matched").with_output(output()),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let query = LedgerQuery {
            kind: try_node!(opt_enum(&input, "kind")),
            account_id: try_node!(opt_uuid(&input, "account_id")),
            credit_card_id: try_node!(opt_uuid(&input, "credit_card_id")),
            category_id: try_node!(opt_uuid(&input, "category_id")),
            user_id: try_node!(opt_uuid(&input, "user_id")),
            from: try_node!(opt_date(&input, "date_from")),
            to: try_node!(opt_date(&input, "date_to")),
            limit: try_node!(limit(&input)),
            ..Default::default()
        };
        let rows = try_domain!(ctx.domain.finance.list_ledger(&query).await);
        // Transfers would inflate a total of spending: count them only when asked for.
        let total: i64 = rows
            .iter()
            .filter(|r| query.kind.is_some() || !r.kind.is_transfer())
            .map(|r| r.amount_cents)
            .sum();
        let count = rows.len() as i64;
        let branch = if rows.is_empty() { "empty" } else { "ok" };
        NodeOutcome::next(
            branch,
            map([
                ("rows", RRValue::Array(rows.iter().map(to_rr).collect())),
                ("count", RRValue::from(count)),
                ("total_cents", RRValue::from(total)),
            ]),
        )
    }
}

// ======================================================================= categories & budgets

/// Finds the category mapped to a provider.
pub struct LookupCategory;

#[async_trait]
impl Node for LookupCategory {
    node_meta!(
        "finance_lookup_category",
        "Lookup category",
        "Matches a provider or merchant against the provider mappings (exact first, then \
         the longest `contains`). Use `unmatched` to ask an LLM or a person."
    );
    fn inputs(&self) -> Vec<NodeField> {
        vec![NodeField::required(
            "provider",
            T::String,
            "Provider or merchant text",
        )]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("matched", "Matched", "A mapping matched").with_output(vec![
                NodeField::required("category_id", T::String, "Category"),
                NodeField::optional("category_name", T::String, "Category name"),
                NodeField::required("provider_pattern", T::String, "Matching pattern"),
                NodeField::required("match_mode", T::String, "exact or contains"),
            ]),
            NodeBranch::new("unmatched", "Unmatched", "No mapping matched").with_output(vec![
                NodeField::required("provider", T::String, "The input"),
            ]),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let provider = try_node!(req_str(&input, "provider"));
        match try_domain!(ctx.domain.finance.match_provider(provider).await) {
            Some(m) => NodeOutcome::next(
                "matched",
                map([
                    ("category_id", RRValue::from(m.category_id.to_string())),
                    (
                        "category_name",
                        m.category_name.map(RRValue::from).unwrap_or_default(),
                    ),
                    ("provider_pattern", RRValue::from(m.provider_pattern)),
                    ("match_mode", RRValue::from(m.match_mode.as_str())),
                ]),
            ),
            None => NodeOutcome::next("unmatched", map([("provider", RRValue::from(provider))])),
        }
    }
}

/// Every category, with lookup shapes for classification nodes.
pub struct ListCategories;

#[async_trait]
impl Node for ListCategories {
    node_meta!(
        "finance_list_categories",
        "List categories",
        "Lists all finance categories, plus ready-to-use `names` and `by_name` lookup maps \
         for classification nodes."
    );
    fn inputs(&self) -> Vec<NodeField> {
        vec![field(
            "search",
            T::String,
            "Only categories whose name contains this text",
        )]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let output = || {
            vec![
                NodeField::required("categories", T::Array, "Categories"),
                NodeField::required("names", T::Array, "Category names"),
                NodeField::required(
                    "by_name",
                    T::Map,
                    "Category id by name, e.g. {{get(cats.by_name, decision.choice)}}",
                ),
                NodeField::required("count", T::Int, "Number of categories"),
            ]
        };
        vec![
            NodeBranch::new("ok", "Categories", "One or more categories").with_output(output()),
            NodeBranch::new("empty", "None", "No categories found").with_output(output()),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let mut categories = try_domain!(ctx.domain.finance.list_categories().await);
        if let Some(search) = opt_nonempty(&input, "search") {
            let search = search.to_lowercase();
            categories.retain(|c| c.name.to_lowercase().contains(&search));
        }
        let names: Vec<&str> = categories.iter().map(|c| c.name.as_str()).collect();
        let by_name: HashMap<&str, Uuid> =
            categories.iter().map(|c| (c.name.as_str(), c.id)).collect();
        NodeOutcome::next(
            if categories.is_empty() { "empty" } else { "ok" },
            map([
                ("names", to_rr(&names)),
                ("by_name", to_rr(&by_name)),
                ("count", RRValue::from(categories.len() as i64)),
                ("categories", to_rr(&categories)),
            ]),
        )
    }
}

/// Current-period spending of budgets.
pub struct BudgetStatus;

#[async_trait]
impl Node for BudgetStatus {
    node_meta!(
        "finance_budget_status",
        "Budget status",
        "Spending of each budget in its current period. Budgets at or above \
         `threshold_percent` (default 100) are listed in `over_threshold`; pair with a \
         `switch` on `$has_alerts` to notify."
    );
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            field("budget_id", T::String, "Only this budget"),
            field(
                "user_id",
                T::String,
                "Only this user's budgets (and shared ones)",
            ),
            field("threshold_percent", T::Float, "Alert threshold in percent").with_default(100),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("ok", "Status", "Budget statuses").with_output(vec![
                NodeField::required("budgets", T::Array, "Budget statuses"),
                NodeField::required(
                    "over_threshold",
                    T::Array,
                    "Budgets at or over the threshold",
                ),
                NodeField::required("has_alerts", T::Bool, "Any budget over the threshold"),
            ]),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let budget_id = try_node!(opt_uuid(&input, "budget_id"));
        let user_id = try_node!(opt_uuid(&input, "user_id"));
        let threshold = match opt(&input, "threshold_percent") {
            None => 100.0,
            Some(RRValue::Int(i)) => *i as f64,
            Some(RRValue::Float(f)) => *f,
            Some(RRValue::String(s)) => match s.trim().parse::<f64>() {
                Ok(f) if f.is_finite() => f,
                _ => return NodeOutcome::fail("`threshold_percent` must be a number"),
            },
            Some(_) => return NodeOutcome::fail("`threshold_percent` must be a number"),
        };
        let statuses: Vec<_> = try_domain!(ctx.domain.finance.budget_statuses().await)
            .into_iter()
            .filter(|s| budget_id.is_none_or(|id| s.budget.id == id))
            .filter(|s| user_id.is_none_or(|u| s.budget.user_id.is_none_or(|b| b == u)))
            .collect();
        let over: Vec<RRValue> = statuses
            .iter()
            .filter(|s| s.percent_used >= threshold)
            .map(to_rr)
            .collect();
        NodeOutcome::next(
            "ok",
            map([
                ("has_alerts", RRValue::Bool(!over.is_empty())),
                (
                    "budgets",
                    RRValue::Array(statuses.iter().map(to_rr).collect()),
                ),
                ("over_threshold", RRValue::Array(over)),
            ]),
        )
    }
}
