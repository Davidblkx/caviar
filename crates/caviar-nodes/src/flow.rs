//! Flow nodes: `start`, `end`, `switch`, `emit_event`, `deduplicate`, `delay`, `transform`,
//! `merge`, `for_each`.

use async_trait::async_trait;
use caviar_core::expr::{eval_bool, parse_expr};
use caviar_core::interpolate::resolve_value;
use caviar_core::node::{
    ChildErrorPolicy, EmittedEvent, INVOKE_WORKFLOW_KEY, Node, NodeBranch, NodeCategory,
    NodeContext, NodeField, NodeFieldType as T, NodeFieldUnit, NodeOutcome,
};
use caviar_core::transform::{ResolvedTransform, configured};
use caviar_core::workflow::{SWITCH_DEFAULT_BRANCH, switch_case_expression};
use caviar_storage::dedup::DedupRepo;
use chrono::{DateTime, Utc};
use rr_value::RRValue;
use serde::Deserialize;

use crate::util::{
    check_custom_event_name, decode, map, opt, opt_bool, opt_i64, opt_nonempty, opt_str,
    prev_or_empty, req_uuid, try_node,
};

fn out(name: &str, value_type: T, description: &str) -> NodeField {
    NodeField::required(name, value_type, description)
}

// ======================================================================= start

/// Explicit entry point: passes the job's input on.
pub struct Start;

#[async_trait]
impl Node for Start {
    fn key(&self) -> &'static str {
        "start"
    }
    fn name(&self) -> &'static str {
        "Start"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "Entry point of the workflow. Outputs the trigger input (or `passthrough`, if set)."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![NodeField::optional(
            "passthrough",
            T::Any,
            "Value to output instead of the trigger input",
        )]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![NodeBranch::new("ok", "Next", "Always")]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let value = opt(&input, "passthrough")
            .cloned()
            .unwrap_or_else(|| ctx.job_input.clone());
        NodeOutcome::next("ok", value)
    }
}

// ======================================================================= end

#[derive(Debug, Deserialize)]
struct EventSpec {
    name: String,
    #[serde(default)]
    data: Option<serde_json::Value>,
}

fn decode_events(value: Option<&RRValue>) -> Result<Vec<EmittedEvent>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let specs: Vec<EventSpec> = decode("events", value)?;
    specs
        .into_iter()
        .map(|spec| {
            check_custom_event_name(&spec.name)?;
            let data = match spec.data {
                Some(json) => serde_json::from_value(json).map_err(|e| e.to_string())?,
                None => RRValue::empty_map(),
            };
            Ok(EmittedEvent::new(spec.name, data))
        })
        .collect()
}

/// Finishes the job with an output and optional events.
pub struct End;

#[async_trait]
impl Node for End {
    fn key(&self) -> &'static str {
        "end"
    }
    fn name(&self) -> &'static str {
        "End"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "Completes the job. Its output defaults to the previous node's output."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::optional("output", T::Any, "Job output (default: previous output)"),
            NodeField::optional(
                "events",
                T::Array,
                "Custom events to emit: [{ name, data }]",
            ),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        Vec::new()
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let events = try_node!(decode_events(opt(&input, "events")));
        let value = opt(&input, "output")
            .cloned()
            .unwrap_or_else(|| prev_or_empty(ctx));
        NodeOutcome::Complete { value, events }
    }
}

// ======================================================================= switch

#[derive(Debug, Deserialize)]
struct SwitchCase {
    key: String,
    #[serde(default)]
    label: Option<String>,
    expr: String,
}

fn switch_cases(input: &RRValue) -> Vec<SwitchCase> {
    opt(input, "cases")
        .and_then(|cases| decode::<Vec<SwitchCase>>("cases", cases).ok())
        .unwrap_or_default()
}

/// Routes to the first case whose expression is true, else `default`.
pub struct Switch;

#[async_trait]
impl Node for Switch {
    fn key(&self) -> &'static str {
        "switch"
    }
    fn name(&self) -> &'static str {
        "Switch"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "Evaluates each case expression in order (e.g. `$action == \"parse_pdf\"`) and follows \
         the first that is true, or `default`. A missing field is null, and a case \
         that cannot use null is false. \
         Outputs the previous node's output unchanged."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![NodeField::required(
            "cases",
            T::Array,
            "Ordered cases: [{ key, label?, expr }]",
        )]
    }
    fn branches(&self, configured_input: &RRValue) -> Vec<NodeBranch> {
        let mut branches: Vec<NodeBranch> = switch_cases(configured_input)
            .into_iter()
            .map(|case| {
                let label = case.label.clone().unwrap_or_else(|| case.key.clone());
                NodeBranch::new(&case.key, &label, &case.expr)
            })
            .collect();
        branches.push(NodeBranch::new(
            SWITCH_DEFAULT_BRANCH,
            "Default",
            "No case matched",
        ));
        branches
    }
    fn skips_auto_interpolation(&self) -> bool {
        true
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let cases: Vec<SwitchCase> = try_node!(
            opt(&input, "cases")
                .ok_or_else(|| "`cases` is required".to_owned())
                .and_then(|c| decode("cases", c))
        );
        let scope = ctx.scope();
        for case in cases {
            let expr = try_node!(
                parse_expr(switch_case_expression(&case.expr))
                    .map_err(|e| format!("case `{}`: {e}", case.key))
            );
            match eval_bool(&expr, &scope) {
                Ok(true) => return NodeOutcome::next(&case.key, prev_or_empty(ctx)),
                Ok(false) => {}
                Err(e) if e.is_null_type() => {}
                Err(e) => return NodeOutcome::fail(format!("case `{}`: {e}", case.key)),
            }
        }
        NodeOutcome::next(SWITCH_DEFAULT_BRANCH, prev_or_empty(ctx))
    }
}

// ======================================================================= emit_event

fn event_names(value: Option<&RRValue>) -> Result<Vec<String>, String> {
    let names: Vec<String> = match value {
        Some(RRValue::String(s)) => vec![s.to_string()],
        Some(RRValue::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "`events` must contain only strings".to_owned())
            })
            .collect::<Result<_, _>>()?,
        _ => return Err("`events` must be an event name or an array of names".into()),
    };
    if names.is_empty() {
        return Err("`events` must name at least one event".into());
    }
    for name in &names {
        check_custom_event_name(name)?;
    }
    Ok(names)
}

/// Emits custom events, optionally one per array item (fan-out).
pub struct EmitEvent;

#[async_trait]
impl Node for EmitEvent {
    fn key(&self) -> &'static str {
        "emit_event"
    }
    fn name(&self) -> &'static str {
        "Emit event"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "Emits custom events that start subscribed workflows. With `split_array`, emits one \
         event per item of `data` with payload { item, index, total, context }."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required("events", T::Any, "Event name or array of names (custom.*)"),
            NodeField::optional("data", T::Any, "Event payload (default {})"),
            NodeField::optional("split_array", T::Bool, "Emit one event per item of `data`")
                .with_default(false),
            NodeField::optional("context", T::Map, "Attached to each split payload"),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let count = || vec![out("emitted_count", T::Int, "Events emitted")];
        vec![
            NodeBranch::new("ok", "Emitted", "At least one event was emitted").with_output(count()),
            NodeBranch::new("empty", "Empty", "`split_array` with an empty array")
                .with_output(count()),
        ]
    }
    async fn run(&self, _: &NodeContext, input: RRValue) -> NodeOutcome {
        let names = try_node!(event_names(opt(&input, "events")));
        let data = opt(&input, "data")
            .cloned()
            .unwrap_or_else(RRValue::empty_map);
        let split = try_node!(opt_bool(&input, "split_array", false));

        let events: Vec<EmittedEvent> = if split {
            let RRValue::Array(items) = &data else {
                return NodeOutcome::fail(format!(
                    "`split_array` needs `data` to be an array, got {}",
                    data.type_name()
                ));
            };
            let context = opt(&input, "context")
                .cloned()
                .unwrap_or_else(RRValue::empty_map);
            let total = items.len() as i64;
            names
                .iter()
                .flat_map(|name| {
                    items.iter().enumerate().map(|(i, item)| {
                        EmittedEvent::new(
                            name.clone(),
                            map([
                                ("item", item.clone()),
                                ("index", RRValue::from(i as i64)),
                                ("total", RRValue::from(total)),
                                ("context", context.clone()),
                            ]),
                        )
                    })
                })
                .collect()
        } else {
            names
                .iter()
                .map(|name| EmittedEvent::new(name.clone(), data.clone()))
                .collect()
        };

        let branch = if events.is_empty() { "empty" } else { "ok" };
        NodeOutcome::Next {
            branch: branch.into(),
            value: map([("emitted_count", RRValue::from(events.len() as i64))]),
            events,
        }
    }
}

// ======================================================================= deduplicate

fn key_text(value: &RRValue) -> Option<String> {
    match value {
        RRValue::String(s) if !s.is_empty() => Some(s.to_string()),
        RRValue::Int(_) | RRValue::Float(_) | RRValue::Bool(_) => Some(value.to_text().to_string()),
        _ => None,
    }
}

/// Remembers keys so each is processed once (e.g. email message ids, bank rows).
pub struct Deduplicate;

#[async_trait]
impl Node for Deduplicate {
    fn key(&self) -> &'static str {
        "deduplicate"
    }
    fn name(&self) -> &'static str {
        "Deduplicate"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "Checks keys against a persistent seen-list. Single mode (`key`) branches new / \
         duplicate; array mode (`items` + `key_path`) keeps only unseen items. Keys are \
         recorded as soon as this node runs."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::optional(
                "scope",
                T::String,
                "Namespace for keys (default: this workflow)",
            ),
            NodeField::optional("key", T::String, "Single-item mode: the key to check"),
            NodeField::optional("items", T::Array, "Array mode: items to filter"),
            NodeField::optional("key_path", T::String, "Array mode: path of each item's key"),
            NodeField::optional("ttl_secs", T::Int, "Forget keys after this many seconds")
                .with_unit(NodeFieldUnit::Seconds),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let key = || vec![out("key", T::String, "The checked key")];
        let items = || {
            vec![
                out("items", T::Array, "Unseen items"),
                out("count", T::Int, "Unseen item count"),
                out("skipped_count", T::Int, "Items already seen"),
            ]
        };
        vec![
            NodeBranch::new("new", "New", "Single mode: first time seen").with_output(key()),
            NodeBranch::new("duplicate", "Duplicate", "Single mode: already seen")
                .with_output(key()),
            NodeBranch::new("has_new", "Has new", "Array mode: some items are unseen")
                .with_output(items()),
            NodeBranch::new("empty", "Nothing new", "Array mode: every item was seen")
                .with_output(items()),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let scope = opt_str(&input, "scope")
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| ctx.workflow_id.to_string());
        let ttl = try_node!(opt_i64(&input, "ttl_secs"));
        if ttl.is_some_and(|t| t <= 0) {
            return NodeOutcome::fail("`ttl_secs` must be positive");
        }
        let now = caviar_storage::time::now();
        let expires_at = match ttl {
            Some(t) => {
                match chrono::TimeDelta::try_seconds(t).and_then(|d| now.checked_add_signed(d)) {
                    Some(at) => Some(at),
                    None => return NodeOutcome::fail("`ttl_secs` is too large"),
                }
            }
            None => None,
        };
        let metadata =
            serde_json::json!({ "job_id": ctx.job_id, "workflow_id": ctx.workflow_id }).to_string();
        let bypass = ctx.bypass_dedup();
        let repo = DedupRepo::new(ctx.services.db.clone());

        if let Some(key) = opt(&input, "key") {
            let Some(key) = key_text(key) else {
                return NodeOutcome::fail("`key` must be a non-empty string or number");
            };
            let is_new = if bypass {
                true
            } else {
                try_node!(
                    repo.check_and_insert(&scope, &key, Some(&metadata), expires_at, now)
                        .await
                        .map_err(|e| e.to_string())
                )
            };
            let branch = if is_new { "new" } else { "duplicate" };
            return NodeOutcome::next(branch, map([("key", RRValue::from(key))]));
        }

        let (Some(items), Some(key_path)) = (opt(&input, "items"), opt_str(&input, "key_path"))
        else {
            return NodeOutcome::fail("provide either `key`, or `items` with `key_path`");
        };
        let Some(items) = items.as_array() else {
            return NodeOutcome::fail("`items` must be an array");
        };
        let mut fresh = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let Some(key) = item.get_path(key_path).and_then(key_text) else {
                return NodeOutcome::fail(format!(
                    "item {index} has no usable key at `{key_path}`"
                ));
            };
            let is_new = if bypass {
                true
            } else {
                try_node!(
                    repo.check_and_insert(&scope, &key, Some(&metadata), expires_at, now)
                        .await
                        .map_err(|e| e.to_string())
                )
            };
            if is_new {
                fresh.push(item.clone());
            }
        }
        let skipped = (items.len() - fresh.len()) as i64;
        let branch = if fresh.is_empty() { "empty" } else { "has_new" };
        NodeOutcome::next(
            branch,
            map([
                ("count", RRValue::from(fresh.len() as i64)),
                ("skipped_count", RRValue::from(skipped)),
                ("items", RRValue::Array(fresh)),
            ]),
        )
    }
}

// ======================================================================= delay

/// Pauses the job for a duration or until a time.
pub struct Delay;

#[async_trait]
impl Node for Delay {
    fn key(&self) -> &'static str {
        "delay"
    }
    fn name(&self) -> &'static str {
        "Delay"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "Waits `duration_secs` seconds or until `until` (RFC 3339), then continues with the \
         previous node's output. The wait survives restarts."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::optional("duration_secs", T::Int, "Seconds to wait")
                .with_unit(NodeFieldUnit::Seconds),
            NodeField::optional("until", T::String, "Time to wait until (RFC 3339)"),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![NodeBranch::new("ok", "Next", "After the wait")]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let now = Utc::now();
        let wake_at = match (
            try_node!(opt_i64(&input, "duration_secs")),
            opt_str(&input, "until"),
        ) {
            (Some(secs), _) if secs < 0 => {
                return NodeOutcome::fail("`duration_secs` must not be negative");
            }
            (Some(secs), _) => {
                match chrono::TimeDelta::try_seconds(secs).and_then(|d| now.checked_add_signed(d)) {
                    Some(at) => at,
                    None => return NodeOutcome::fail("`duration_secs` is too large"),
                }
            }
            (None, Some(until)) => match DateTime::parse_from_rfc3339(until.trim()) {
                Ok(at) => at.with_timezone(&Utc),
                Err(e) => return NodeOutcome::fail(format!("`until` is not RFC 3339: {e}")),
            },
            (None, None) => return NodeOutcome::fail("set `duration_secs` or `until`"),
        };
        NodeOutcome::WaitUntil {
            wake_at,
            branch: "ok".into(),
            value: prev_or_empty(ctx),
        }
    }
}

// ======================================================================= transform

/// Builds a new map from templates or expressions.
pub struct Transform;

#[async_trait]
impl Node for Transform {
    fn key(&self) -> &'static str {
        "transform"
    }
    fn name(&self) -> &'static str {
        "Transform"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "Outputs a map of `fields`, on top of an optional `base` whose other keys pass \
         through. Values are templates (`{{$amount}}`); with `eval_expressions`, plain \
         strings are expressions (`to_cents($amount)`)."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::optional(
                "base",
                T::Any,
                "Starting value or map to pass through (e.g. `{{$}}` or `{{$parsed ?? $}}`); \
                 `fields` override or add keys on top",
            ),
            NodeField::optional(
                "fields",
                T::Map,
                "output key → template, expression or value (overrides `base` when set)",
            ),
            NodeField::optional(
                "eval_expressions",
                T::Bool,
                "Treat string values as expressions",
            )
            .with_default(false),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![NodeBranch::new("ok", "Next", "Always")]
    }
    fn skips_auto_interpolation(&self) -> bool {
        true
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let resolved = try_node!(ResolvedTransform::resolve(&input, &ctx.scope()));
        NodeOutcome::next("ok", resolved.into_output())
    }
}

// ======================================================================= merge

/// Converges several branches into one node id.
pub struct Merge;

#[async_trait]
impl Node for Merge {
    fn key(&self) -> &'static str {
        "merge"
    }
    fn name(&self) -> &'static str {
        "Merge"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "Converges multiple workflow branches into one stable node id. Passes through `value` \
         (default `{{$}}`, e.g. `{{$parsed ?? $}}`) unchanged."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![NodeField::optional(
            "value",
            T::Any,
            "Value to emit (default: previous node output `{{$}}`; e.g. `{{$parsed ?? $}}`)",
        )]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![NodeBranch::new("ok", "Next", "Always")]
    }
    /// So a missing `value` differs from an expression that resolves to `null`.
    fn skips_auto_interpolation(&self) -> bool {
        true
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let value = match configured(&input, "value") {
            Some(raw) => {
                try_node!(
                    resolve_value(raw, &ctx.scope()).map_err(|e| format!("field `value`: {e}"))
                )
            }
            None => ctx.prev_output.clone().unwrap_or(RRValue::None),
        };
        NodeOutcome::next("ok", value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_declares_branches_from_cases() {
        let input: RRValue = serde_json::from_value(serde_json::json!({
            "cases": [
                { "key": "pdf", "label": "PDF", "expr": "$action == \"parse_pdf\"" },
                { "key": "csv", "expr": "{{ $action == \"csv\" }}" }
            ]
        }))
        .unwrap();
        let branches = Switch.branches(&input);
        let keys: Vec<&str> = branches.iter().map(|b| b.key.as_str()).collect();
        assert_eq!(keys, ["pdf", "csv", "default"]);
        assert_eq!(branches[0].label, "PDF");
        assert_eq!(branches[1].label, "csv");
        assert_eq!(Switch.branches(&RRValue::empty_map()).len(), 1);
    }

    #[test]
    fn event_name_rules() {
        assert_eq!(
            event_names(Some(&RRValue::from("custom.a"))).unwrap(),
            ["custom.a"]
        );
        assert!(event_names(Some(&RRValue::from("finance.invoice.created"))).is_err());
        assert!(event_names(Some(&RRValue::Array(vec![]))).is_err());
        assert!(event_names(None).is_err());
    }
}

// ======================================================================= for_each

/// Runs a sub-workflow per array element as durable child jobs and collects the outputs.
pub struct ForEach;

/// The child job's `$input` for one element.
///
/// With `item_field`: `{ <item_field>: item, index, total, ...context }`. Without it a map
/// element gets `context` merged in (its own keys win); any other element becomes
/// `{ item, index, total, ...context }`.
pub fn child_input(
    item: &RRValue,
    index: usize,
    total: usize,
    item_field: Option<&str>,
    context: Option<&std::collections::BTreeMap<String, RRValue>>,
) -> RRValue {
    let mut out = std::collections::BTreeMap::new();
    let wrap = |out: &mut std::collections::BTreeMap<String, RRValue>, key: &str| {
        out.insert("index".to_owned(), RRValue::Int(index as i64));
        out.insert("total".to_owned(), RRValue::Int(total as i64));
        out.insert(key.to_owned(), item.clone());
    };
    match (item_field, item) {
        (Some(field), _) => wrap(&mut out, field),
        (None, RRValue::Map(fields)) => out.extend(fields.clone()),
        (None, _) => wrap(&mut out, "item"),
    }
    for (key, value) in context.into_iter().flatten() {
        out.entry(key.clone()).or_insert_with(|| value.clone());
    }
    RRValue::Map(out)
}

#[async_trait]
impl Node for ForEach {
    fn key(&self) -> &'static str {
        "for_each"
    }
    fn name(&self) -> &'static str {
        "For each"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "Runs a sub-workflow for each element of an array, waits for all child jobs to \
         finish, and collects their outputs in order."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required("items", T::Array, "Array to iterate over"),
            NodeField::required(
                "workflow_id",
                T::String,
                "Sub-workflow run once per element (its id)",
            ),
            NodeField::optional(
                "item_field",
                T::String,
                "Wrap each element as { <item_field>: element, index, total }",
            ),
            NodeField::optional(
                "context",
                T::Map,
                "Extra fields merged into every child job's $input",
            ),
            NodeField::optional(
                "on_item_error",
                T::String,
                "fail_fast (cancel the rest and fail) or collect_all (keep going)",
            )
            .with_default("fail_fast"),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("ok", "Done", "Every child job finished").with_output(vec![
                out(
                    "results",
                    T::Array,
                    "Outputs of the child jobs, in order (null if failed)",
                ),
                out(
                    "errors",
                    T::Array,
                    "{ index, job_id, error } of failed children",
                ),
                out("total", T::Int, "Number of elements"),
                out("succeeded", T::Int, "Children that completed"),
                out("failed", T::Int, "Children that failed or were cancelled"),
            ]),
        ]
    }
    async fn run(&self, _ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let Some(items) = opt(&input, "items").and_then(RRValue::as_array) else {
            return NodeOutcome::fail("`items` must be an array");
        };
        let workflow_id = try_node!(req_uuid(&input, "workflow_id"));
        let on_item_error = match opt_nonempty(&input, "on_item_error") {
            None => ChildErrorPolicy::FailFast,
            Some(p) => match ChildErrorPolicy::parse(p.trim()) {
                Some(p) => p,
                None => {
                    return NodeOutcome::fail(
                        "`on_item_error` must be `fail_fast` or `collect_all`",
                    );
                }
            },
        };
        let item_field = opt_nonempty(&input, "item_field");
        let context = match opt(&input, "context") {
            None | Some(RRValue::None) => None,
            Some(RRValue::Map(m)) => Some(m),
            Some(_) => return NodeOutcome::fail("`context` must be a map"),
        };
        let total = items.len();
        let items = items
            .iter()
            .enumerate()
            .map(|(i, item)| child_input(item, i, total, item_field.as_deref(), context))
            .collect();
        NodeOutcome::SpawnChildren {
            workflow_id,
            items,
            on_item_error,
        }
    }
}

/// Runs one sub-workflow as a durable child job and returns its output.
pub struct InvokeWorkflow;

#[async_trait]
impl Node for InvokeWorkflow {
    fn key(&self) -> &'static str {
        INVOKE_WORKFLOW_KEY
    }
    fn name(&self) -> &'static str {
        "Invoke workflow"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Flow
    }
    fn description(&self) -> &'static str {
        "Runs another workflow as a durable sub-job with the given input, waits for it to \
         finish, and returns its output."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required("workflow_id", T::String, "Sub-workflow to run (its id)"),
            NodeField::optional(
                "input",
                T::Any,
                "The sub-workflow's $input, passed as is ({} if left out)",
            ),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("ok", "Done", "The sub-workflow completed").with_output(vec![
                out("output", T::Any, "Output of the sub-workflow"),
                out("job_id", T::String, "The sub-job that ran"),
            ]),
        ]
    }
    async fn run(&self, _ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let workflow_id = try_node!(req_uuid(&input, "workflow_id"));
        let child_input = match opt(&input, "input") {
            None | Some(RRValue::None) => RRValue::empty_map(),
            Some(value) => value.clone(),
        };
        NodeOutcome::SpawnChildren {
            workflow_id,
            items: vec![child_input],
            on_item_error: ChildErrorPolicy::FailFast,
        }
    }
}

#[cfg(test)]
mod for_each_tests {
    use rr_value::rr_value;

    use super::*;

    #[test]
    fn child_inputs() {
        let ctx = rr_value!({ currency: "EUR", id: "ctx" });
        let ctx = ctx.as_map();
        assert_eq!(
            child_input(&rr_value!({ id: 1 }), 0, 2, None, ctx),
            rr_value!({ id: 1, currency: "EUR" })
        );
        assert_eq!(
            child_input(&RRValue::from("a"), 1, 2, None, ctx),
            rr_value!({ item: "a", index: 1, total: 2, currency: "EUR", id: "ctx" })
        );
        assert_eq!(
            child_input(&rr_value!({ id: 1 }), 0, 1, Some("invoice"), None),
            rr_value!({ invoice: { id: 1 }, index: 0, total: 1 })
        );
    }
}
