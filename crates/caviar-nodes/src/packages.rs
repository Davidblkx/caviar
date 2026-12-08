//! Package tracking nodes over [`caviar_core::packages::PackageService`].

use async_trait::async_trait;
use caviar_core::domain::{DomainError, MutationCtx};
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType as T, NodeOutcome,
};
use caviar_protocol::packages::{CreatePackageRequest, PackageListQuery, PackageStatus};
use rr_value::RRValue;

use crate::util::{
    domain_failure, emit_events_field, map, opt, opt_bool, opt_date, opt_datetime, opt_enum,
    opt_nonempty, opt_str, opt_uuid, req_str, req_uuid, to_rr, try_domain, try_node,
};

fn field(name: &str, value_type: T, description: &str) -> NodeField {
    NodeField::optional(name, value_type, description)
}

fn mutation(ctx: &NodeContext, input: &RRValue) -> Result<MutationCtx, String> {
    Ok(MutationCtx::node(
        opt_bool(input, "emit_events", true)? && !ctx.suppress_events(),
        &ctx.origin,
    ))
}

/// The fields of a [`PackageDto`](caviar_protocol::packages::PackageDto) a node outputs,
/// for the editor's variable picker. Nullable fields are optional.
fn package_output() -> Vec<NodeField> {
    vec![
        NodeField::required("id", T::String, "Package id"),
        NodeField::required("description", T::String, "What it is"),
        NodeField::required("provider", T::String, "Carrier or shop"),
        NodeField::optional("tracking_id", T::String, "Tracking number"),
        NodeField::optional("url", T::String, "Tracking page"),
        NodeField::required("status", T::String, "Package status"),
        NodeField::optional("invoice_id", T::String, "Linked invoice"),
        NodeField::optional("user_id", T::String, "Finance user"),
        NodeField::optional("expected_delivery", T::String, "Expected date (YYYY-MM-DD)"),
        NodeField::optional("delivered_at", T::String, "When it was delivered"),
        NodeField::optional("notes", T::String, "Notes"),
        NodeField::required("created_at", T::String, "Created at"),
        NodeField::required("updated_at", T::String, "Last updated at"),
    ]
}

/// Records a package to track.
pub struct PackageCreate;

#[async_trait]
impl Node for PackageCreate {
    fn key(&self) -> &'static str {
        "package_create"
    }
    fn name(&self) -> &'static str {
        "Create package"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Packages
    }
    fn description(&self) -> &'static str {
        "Starts tracking a package, optionally linked to its invoice and user."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required("description", T::String, "What was ordered"),
            NodeField::required("provider", T::String, "Shop or carrier"),
            field("tracking_id", T::String, "Tracking number"),
            field("url", T::String, "Tracking page"),
            field(
                "status",
                T::String,
                "ordered, shipped, in_transit, out_for_delivery, delivered or cancelled",
            )
            .with_default("ordered"),
            field("invoice_id", T::String, "Invoice"),
            field("user_id", T::String, "Finance user"),
            field("expected_delivery", T::String, "YYYY-MM-DD"),
            field("notes", T::String, "Notes"),
            emit_events_field(),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![NodeBranch::new("ok", "Created", "The created package").with_output(package_output())]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let mutation = try_node!(mutation(ctx, &input));
        let request = CreatePackageRequest {
            description: try_node!(req_str(&input, "description")).to_owned(),
            provider: try_node!(req_str(&input, "provider")).to_owned(),
            tracking_id: opt_nonempty(&input, "tracking_id"),
            url: opt_nonempty(&input, "url"),
            status: try_node!(opt_enum(&input, "status")).unwrap_or_default(),
            invoice_id: try_node!(opt_uuid(&input, "invoice_id")),
            user_id: try_node!(opt_uuid(&input, "user_id")),
            expected_delivery: try_node!(opt_date(&input, "expected_delivery")),
            delivered_at: None,
            notes: opt_nonempty(&input, "notes"),
        };
        let dto = try_domain!(ctx.domain.packages.create(request, &mutation).await);
        NodeOutcome::next("ok", to_rr(&dto))
    }
}

/// Changes some fields of a package.
pub struct PackageUpdate;

#[async_trait]
impl Node for PackageUpdate {
    fn key(&self) -> &'static str {
        "package_update"
    }
    fn name(&self) -> &'static str {
        "Update package"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Packages
    }
    fn description(&self) -> &'static str {
        "Changes the given fields of a package; others are kept. Becoming `delivered` sets \
         `delivered_at` (now, unless given) and emits packages.package.delivered."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required("id", T::String, "Package id"),
            field("description", T::String, "What was ordered"),
            field("provider", T::String, "Shop or carrier"),
            field("tracking_id", T::String, "Tracking number"),
            field("url", T::String, "Tracking page"),
            field("status", T::String, "New status"),
            field("expected_delivery", T::String, "YYYY-MM-DD"),
            field("delivered_at", T::String, "RFC 3339 delivery time"),
            field("notes", T::String, "Notes"),
            emit_events_field(),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("ok", "Updated", "The updated package").with_output(package_output()),
            NodeBranch::new("not_found", "Not found", "No package with this id")
                .with_output(vec![NodeField::required("id", T::String, "The id")]),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let mutation = try_node!(mutation(ctx, &input));
        let id = try_node!(req_uuid(&input, "id"));
        let not_found =
            || NodeOutcome::next("not_found", map([("id", RRValue::from(id.to_string()))]));
        let packages = &ctx.domain.packages;
        let current = match packages.get(id).await {
            Ok(dto) => dto,
            Err(DomainError::NotFound(_)) => return not_found(),
            Err(e) => return domain_failure(e),
        };
        let text_or = |key: &str, current: Option<String>| match opt_str(&input, key) {
            Some(text) => Some(text.to_owned()),
            None => current,
        };
        let request = CreatePackageRequest {
            description: opt_nonempty(&input, "description").unwrap_or(current.description),
            provider: opt_nonempty(&input, "provider").unwrap_or(current.provider),
            tracking_id: text_or("tracking_id", current.tracking_id),
            url: text_or("url", current.url),
            status: try_node!(opt_enum::<PackageStatus>(&input, "status"))
                .unwrap_or(current.status),
            invoice_id: current.invoice_id,
            user_id: current.user_id,
            expected_delivery: match opt(&input, "expected_delivery") {
                None => current.expected_delivery,
                Some(_) => try_node!(opt_date(&input, "expected_delivery")),
            },
            delivered_at: try_node!(opt_datetime(&input, "delivered_at")).or(current.delivered_at),
            notes: text_or("notes", current.notes),
        };
        match packages.update(id, request, &mutation).await {
            Ok(dto) => NodeOutcome::next("ok", to_rr(&dto)),
            Err(DomainError::NotFound(_)) => not_found(),
            Err(e) => domain_failure(e),
        }
    }
}

/// Lists packages matching filters.
pub struct PackageFind;

#[async_trait]
impl Node for PackageFind {
    fn key(&self) -> &'static str {
        "package_find"
    }
    fn name(&self) -> &'static str {
        "Find packages"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Packages
    }
    fn description(&self) -> &'static str {
        "Lists packages by status, tracking number, provider, invoice or user. \
         `active_only` keeps packages still on their way."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            field("status", T::String, "Package status"),
            field("active_only", T::Bool, "Exclude delivered and cancelled").with_default(false),
            field("tracking_id", T::String, "Tracking number"),
            field("provider", T::String, "Provider (case-insensitive)"),
            field("invoice_id", T::String, "Invoice"),
            field("user_id", T::String, "Finance user"),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let output = || {
            vec![
                NodeField::required("packages", T::Array, "Matching packages"),
                NodeField::required("count", T::Int, "Number of packages"),
            ]
        };
        vec![
            NodeBranch::new("ok", "Found", "At least one package").with_output(output()),
            NodeBranch::new("empty", "None", "No package matched").with_output(output()),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let query = PackageListQuery {
            status: try_node!(opt_enum(&input, "status")),
            active_only: try_node!(opt_bool(&input, "active_only", false)),
            user_id: try_node!(opt_uuid(&input, "user_id")),
            invoice_id: try_node!(opt_uuid(&input, "invoice_id")),
            provider: opt_nonempty(&input, "provider"),
            tracking_id: opt_nonempty(&input, "tracking_id"),
            ..Default::default()
        };
        let found = try_domain!(ctx.domain.packages.find(&query).await);
        let count = found.len() as i64;
        let branch = if found.is_empty() { "empty" } else { "ok" };
        NodeOutcome::next(
            branch,
            map([
                (
                    "packages",
                    RRValue::Array(found.iter().map(to_rr).collect()),
                ),
                ("count", RRValue::from(count)),
            ]),
        )
    }
}
