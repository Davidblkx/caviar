//! Catalog of events workflows can subscribe to: built-in system and domain events (with
//! their payload schemas) plus custom events discovered in saved workflows.

use std::collections::BTreeSet;

use rr_value::RRValue;
use serde::{Deserialize, Serialize};

use crate::node::{NodeField, NodeFieldType};
use crate::workflow::WorkflowDefinition;

/// Prefixes reserved for built-in events; custom events may not use them.
pub const RESERVED_PREFIXES: [&str; 4] = ["system.", "finance.", "packages.", "tickets."];

pub const EVENT_JOB_WAITING_USER: &str = "system.job.waiting_user";
pub const EVENT_JOB_FAILED: &str = "system.job.failed";
pub const EVENT_PROTON_AUTH_ERROR: &str = "system.proton.auth_error";

/// Node key of the flow node that emits custom events.
pub const EMIT_EVENT_NODE: &str = "emit_event";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventCatalogEntry {
    pub name: String,
    /// `system`, `finance`, `packages`, `tickets` or `custom`.
    pub category: String,
    pub description: String,
    pub payload_fields: Vec<NodeField>,
}

pub fn is_reserved(name: &str) -> bool {
    RESERVED_PREFIXES.iter().any(|p| name.starts_with(p))
}

fn f(name: &str, value_type: NodeFieldType, description: &str) -> NodeField {
    NodeField::required(name, value_type, description)
}

fn opt(name: &str, value_type: NodeFieldType, description: &str) -> NodeField {
    NodeField::optional(name, value_type, description)
}

fn invoice_fields() -> Vec<NodeField> {
    use NodeFieldType::*;
    vec![
        f("id", String, "Invoice id"),
        f("provider", String, "Who issued the invoice"),
        opt("reference", String, "Invoice number or reference"),
        opt("description", String, "Free-text description"),
        f("amount_cents", Int, "Amount in minor units (cents)"),
        f("currency", String, "ISO 4217 currency code"),
        f("invoice_date", String, "Issue date (YYYY-MM-DD)"),
        f("due_date", String, "Due date (YYYY-MM-DD)"),
        opt("paid_at", String, "When it was fully paid (RFC 3339)"),
        f(
            "status",
            String,
            "undefined, unpaid, partially_paid, paid, overdue or cancelled",
        ),
        opt("category_id", String, "Category id"),
        opt("user_id", String, "Household member id (null = shared)"),
    ]
}

fn ledger_fields() -> Vec<NodeField> {
    use NodeFieldType::*;
    vec![
        f("id", String, "Ledger row id"),
        f(
            "kind",
            String,
            "expense, income, transfer_out or transfer_in",
        ),
        f("amount_cents", Int, "Amount in minor units (cents)"),
        f("currency", String, "ISO 4217 currency code"),
        f("date", String, "Posting date (YYYY-MM-DD)"),
        f("description", String, "Bank description"),
        opt("merchant", String, "Merchant name"),
        f("account_id", String, "Account id"),
        opt("credit_card_id", String, "Credit card id"),
        opt("category_id", String, "Category id"),
        opt("user_id", String, "Household member id (null = shared)"),
        f(
            "excluded_from_budget",
            Bool,
            "Whether budgets ignore this row",
        ),
    ]
}

fn budget_fields() -> Vec<NodeField> {
    use NodeFieldType::*;
    vec![
        f("id", String, "Budget id"),
        f("name", String, "Budget name"),
        f("amount_cents", Int, "Budget amount per period (cents)"),
        f("currency", String, "ISO 4217 currency code"),
        f("frequency", String, "daily, weekly, monthly or yearly"),
        opt("user_id", String, "Household member id (null = shared)"),
        f("category_ids", Array, "Categories the budget tracks"),
    ]
}

fn package_fields() -> Vec<NodeField> {
    use NodeFieldType::*;
    vec![
        f("id", String, "Package id"),
        f("description", String, "What was ordered"),
        f("provider", String, "Shop or carrier"),
        opt("tracking_id", String, "Carrier tracking number"),
        opt("url", String, "Tracking URL"),
        f(
            "status",
            String,
            "ordered, shipped, in_transit, out_for_delivery, delivered or cancelled",
        ),
        opt("invoice_id", String, "Linked invoice id"),
        opt("user_id", String, "Recipient id (null = shared)"),
        opt(
            "expected_delivery",
            String,
            "Expected delivery date (YYYY-MM-DD)",
        ),
        opt("delivered_at", String, "Delivery time (RFC 3339)"),
    ]
}

fn ticket_event_fields() -> Vec<NodeField> {
    use NodeFieldType::*;
    vec![
        f("id", String, "Event id"),
        f("title", String, "Event title"),
        f(
            "category",
            String,
            "concert, festival, cinema, theater, sports, travel, conference or other",
        ),
        f("status", String, "upcoming, attended or cancelled"),
        f("event_date", String, "Date, or first day (YYYY-MM-DD)"),
        opt("start_time", String, "Local start time (HH:MM)"),
        opt("end_date", String, "Last day (YYYY-MM-DD)"),
        opt("end_time", String, "Local end time (HH:MM)"),
        opt("location", String, "Venue or place"),
        opt("url", String, "Event page"),
        opt("notes", String, "Notes"),
        opt("user_id", String, "Household member id (null = shared)"),
        opt("invoice_id", String, "Linked invoice id"),
        f("tickets", Array, "Attached tickets"),
    ]
}

fn ticket_added_fields() -> Vec<NodeField> {
    use NodeFieldType::*;
    vec![
        f("event_id", String, "Event id"),
        f("event_title", String, "Event title"),
        f(
            "ticket",
            Map,
            "The ticket: id, kind (file, qr or link), label, seat, file_id, file_name, \
             qr_content and url",
        ),
    ]
}

fn entry(name: &str, description: &str, payload_fields: Vec<NodeField>) -> EventCatalogEntry {
    EventCatalogEntry {
        name: name.into(),
        category: name.split('.').next().unwrap_or("custom").into(),
        description: description.into(),
        payload_fields,
    }
}

/// Every built-in event. Domain event payloads carry the entity's fields; `*.deleted`
/// events carry its last state.
pub fn builtin_events() -> Vec<EventCatalogEntry> {
    use NodeFieldType::*;
    let job_fields = |extra: Vec<NodeField>| {
        let mut fields = vec![
            f("job_id", String, "Job id"),
            f("workflow_id", String, "Workflow id"),
            f("workflow_name", String, "Workflow name"),
            f("node_id", String, "Node the job stopped at"),
        ];
        fields.extend(extra);
        fields
    };
    vec![
        entry(
            EVENT_JOB_WAITING_USER,
            "A job paused for a person to approve, fill in a form or upload files",
            job_fields(vec![
                f("title", String, "Prompt title"),
                f("message", String, "Prompt message"),
            ]),
        ),
        entry(
            EVENT_JOB_FAILED,
            "A job failed permanently and is waiting in the dead-letter queue",
            job_fields(vec![f("error", String, "Failure reason")]),
        ),
        entry(
            EVENT_PROTON_AUTH_ERROR,
            "The Proton Mail Bridge sidecar rejected Caviar or lost its login",
            vec![f("error", String, "Error reported by the sidecar")],
        ),
        entry(
            "finance.invoice.created",
            "An invoice was created",
            invoice_fields(),
        ),
        entry(
            "finance.invoice.updated",
            "An invoice changed",
            invoice_fields(),
        ),
        entry(
            "finance.invoice.paid",
            "An invoice became fully paid or was marked paid",
            invoice_fields(),
        ),
        entry(
            "finance.invoice.deleted",
            "An invoice was deleted",
            invoice_fields(),
        ),
        entry(
            "finance.ledger.created",
            "A ledger row was recorded",
            ledger_fields(),
        ),
        entry(
            "finance.ledger.updated",
            "A ledger row changed",
            ledger_fields(),
        ),
        entry(
            "finance.ledger.deleted",
            "A ledger row was deleted",
            ledger_fields(),
        ),
        entry(
            "finance.budget.created",
            "A budget was created",
            budget_fields(),
        ),
        entry(
            "finance.budget.updated",
            "A budget changed",
            budget_fields(),
        ),
        entry(
            "packages.package.created",
            "A package is being tracked",
            package_fields(),
        ),
        entry(
            "packages.package.updated",
            "A package changed",
            package_fields(),
        ),
        entry(
            "packages.package.delivered",
            "A package was delivered",
            package_fields(),
        ),
        entry(
            "packages.package.deleted",
            "A package was deleted",
            package_fields(),
        ),
        entry(
            "tickets.event.created",
            "An event (concert, trip, …) was added",
            ticket_event_fields(),
        ),
        entry(
            "tickets.event.updated",
            "An event changed",
            ticket_event_fields(),
        ),
        entry(
            "tickets.event.cancelled",
            "An event was cancelled",
            ticket_event_fields(),
        ),
        entry(
            "tickets.ticket.added",
            "A ticket was attached to an existing event",
            ticket_added_fields(),
        ),
    ]
}

/// Built-in events, looked up by name.
#[derive(Debug, Clone)]
pub struct EventCatalog {
    builtin: Vec<EventCatalogEntry>,
}

impl Default for EventCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl EventCatalog {
    pub fn new() -> Self {
        Self {
            builtin: builtin_events(),
        }
    }

    pub fn builtin(&self) -> &[EventCatalogEntry] {
        &self.builtin
    }

    pub fn get_builtin(&self, name: &str) -> Option<&EventCatalogEntry> {
        self.builtin.iter().find(|e| e.name == name)
    }

    /// Built-in events followed by custom events used across `workflows` (emitted by
    /// `emit_event` nodes or subscribed to), sorted by name.
    pub fn entries_with_custom<'a>(
        &self,
        workflows: impl IntoIterator<Item = (&'a WorkflowDefinition, &'a [String])>,
    ) -> Vec<EventCatalogEntry> {
        let mut custom = BTreeSet::new();
        for (definition, subscribed) in workflows {
            custom.extend(emitted_custom_events(definition));
            custom.extend(
                subscribed
                    .iter()
                    .filter(|name| is_custom_name(name))
                    .cloned(),
            );
        }
        let mut entries = self.builtin.clone();
        entries.extend(custom.into_iter().map(|name| EventCatalogEntry {
            name,
            category: "custom".into(),
            description: "Custom event emitted by a workflow".into(),
            payload_fields: Vec::new(),
        }));
        entries
    }
}

fn is_custom_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.contains("{{") && !is_reserved(name)
}

/// Literal custom event names emitted by a workflow's `emit_event` nodes (templated names
/// cannot be known statically and are skipped).
pub fn emitted_custom_events(definition: &WorkflowDefinition) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for node in definition.nodes.values() {
        if node.node_key != EMIT_EVENT_NODE {
            continue;
        }
        match node.input.get("events") {
            Some(RRValue::String(name)) => {
                names.insert(name.to_string());
            }
            Some(RRValue::Array(items)) => {
                names.extend(items.iter().filter_map(|v| v.as_str().map(str::to_owned)));
            }
            _ => {}
        }
    }
    names.retain(|n| is_custom_name(n));
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{NodeUiPosition, WorkflowNode};
    use rr_value::rr_value;
    use std::collections::BTreeMap;

    fn emit_node(id: &str, events: RRValue) -> WorkflowNode {
        WorkflowNode {
            id: id.into(),
            label: id.into(),
            node_key: EMIT_EVENT_NODE.into(),
            input: rr_value!({ events: events, data: {} }),
            branches: BTreeMap::new(),
            retry_override: None,
            ui: NodeUiPosition::default(),
            output_type_id: None,
        }
    }

    #[test]
    fn builtin_catalog_is_complete() {
        let catalog = EventCatalog::new();
        assert_eq!(catalog.builtin().len(), 20);
        let failed = catalog.get_builtin(EVENT_JOB_FAILED).unwrap();
        assert_eq!(failed.category, "system");
        assert!(failed.payload_fields.iter().any(|f| f.name == "error"));
        assert_eq!(
            catalog
                .get_builtin("packages.package.delivered")
                .unwrap()
                .category,
            "packages"
        );
        assert!(catalog.get_builtin("system.nonexistent").is_none());
        assert!(is_reserved("finance.anything") && !is_reserved("custom.x"));
    }

    #[test]
    fn discovers_custom_events() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "a".into(),
            emit_node("a", RRValue::from("custom.email_received")),
        );
        nodes.insert(
            "b".into(),
            emit_node(
                "b",
                rr_value!([
                    "custom.csv_row",
                    "finance.invoice.created",
                    "x.{{$input.kind}}"
                ]),
            ),
        );
        let definition = WorkflowDefinition {
            entry_node_id: None,
            nodes,
        };
        assert_eq!(
            emitted_custom_events(&definition)
                .into_iter()
                .collect::<Vec<_>>(),
            ["custom.csv_row", "custom.email_received"]
        );

        let subscribed = vec![
            "custom.from_webhook".to_owned(),
            "system.job.failed".to_owned(),
        ];
        let entries =
            EventCatalog::new().entries_with_custom([(&definition, subscribed.as_slice())]);
        let custom: Vec<_> = entries
            .iter()
            .filter(|e| e.category == "custom")
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(
            custom,
            [
                "custom.csv_row",
                "custom.email_received",
                "custom.from_webhook"
            ]
        );
    }
}
