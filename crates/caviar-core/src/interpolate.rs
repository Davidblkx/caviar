//! `{{ ... }}` template resolution over a node's configured input.
//!
//! - A string that is exactly one placeholder (`"{{$items}}"`) resolves to the raw typed
//!   value: arrays, maps, numbers, booleans and null are preserved.
//! - Any other string with placeholders (`"Paid {{$amount}}€ to {{$vendor}}"`) is rendered
//!   to a string.
//! - Maps and arrays are resolved recursively; other scalars pass through unchanged.
//!
//! A placeholder holds an expression (see [`crate::expr`]); references are:
//!
//! | Syntax | Meaning |
//! | --- | --- |
//! | `$` / `$a.b.0` | output of the previous node / a path in it (`$.input` for a field named `input`) |
//! | `$input` / `$input.a` | the job's trigger payload |
//! | `$job.id`, `$job.workflow_id`, `$job.correlation_id` | job metadata |
//! | `node_id` / `node_id.a."b.c".0` | output of an earlier node |
//! | `node_id.$branch` | the branch that node took |
//!
//! Anything that does not exist (a missing field, an index out of bounds, a node that did
//! not run) is `null`, which renders as empty text. Give a fallback with `??`:
//! `{{ parse_pdf.text ?? "n/a" }}`.

use std::collections::{BTreeMap, HashMap};

use rr_value::RRValue;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::expr::{self, Expr, RefRoot, Reference};

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum InterpError {
    #[error("invalid template {template:?}: {message}")]
    Syntax { template: String, message: String },
    #[error("cannot evaluate {template:?}: {message}")]
    Eval { template: String, message: String },
}

/// The result a node produced, as kept in the job's `results`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredNodeResult {
    pub branch: String,
    pub value: RRValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobMetaRef {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub correlation_id: Uuid,
}

/// Everything a template or expression can reference.
#[derive(Debug, Clone, Copy)]
pub struct InterpolationScope<'a> {
    /// Output of the node that ran immediately before (`None` for the first node).
    pub prev_output: Option<&'a RRValue>,
    pub job_input: &'a RRValue,
    pub job_meta: JobMetaRef,
    pub node_results: &'a HashMap<String, StoredNodeResult>,
    /// `$item` / `$index` inside `map`, `filter` and `find` expressions.
    pub item: Option<&'a ItemBinding<'a>>,
    /// Current time in the configured `general.timezone`, for `now()`, `today()` and the
    /// functions that compare with today.
    pub now: chrono::DateTime<chrono_tz::Tz>,
}

/// The current element of an array helper (`map`, `filter`, `find`). Inside their
/// expression `$item` and `$index` refer to it, shadowing same-named fields of `$`.
#[derive(Debug, Clone, Copy)]
pub struct ItemBinding<'a> {
    pub item: &'a RRValue,
    pub index: usize,
    /// How many helpers enclose this one (bounded to stop runaway nesting).
    pub depth: usize,
}

impl InterpolationScope<'_> {
    /// Looks up a reference. Anything that does not exist is `null`: a missing path, a node
    /// that did not run, or the previous output of the first node.
    pub fn resolve(&self, reference: &Reference) -> RRValue {
        let lookup = |base: &RRValue, path: &str| base.get_path(path).cloned();
        if let (Some(binding), RefRoot::Prev) = (self.item, &reference.root)
            && let Some(((first, false), rest)) = reference.segments.split_first()
        {
            let index;
            let base = match first.as_str() {
                "item" => Some(binding.item),
                "index" => {
                    index = RRValue::Int(binding.index as i64);
                    Some(&index)
                }
                _ => None,
            };
            if let Some(base) = base {
                if rest.is_empty() {
                    return base.clone();
                }
                return lookup(base, &render_path(rest)).unwrap_or(RRValue::None);
            }
        }
        let job_value;
        let base: &RRValue = match &reference.root {
            RefRoot::Prev => match self.prev_output {
                Some(prev) => prev,
                None => return RRValue::None,
            },
            RefRoot::Input => self.job_input,
            RefRoot::Job => {
                let mut map = BTreeMap::new();
                map.insert("id".to_owned(), RRValue::from(self.job_meta.id.to_string()));
                map.insert(
                    "workflow_id".to_owned(),
                    RRValue::from(self.job_meta.workflow_id.to_string()),
                );
                map.insert(
                    "correlation_id".to_owned(),
                    RRValue::from(self.job_meta.correlation_id.to_string()),
                );
                job_value = RRValue::Map(map);
                &job_value
            }
            RefRoot::Node(id) => {
                let Some(result) = self.node_results.get(id) else {
                    return RRValue::None;
                };
                if let [(segment, false)] = reference.segments.as_slice()
                    && segment == "$branch"
                {
                    return RRValue::from(result.branch.as_str());
                }
                &result.value
            }
        };
        match reference.path() {
            None => base.clone(),
            Some(path) => lookup(base, &path).unwrap_or(RRValue::None),
        }
    }
}

/// Renders segments as an `rr-value` path, quoting those that need it.
pub(crate) fn render_path(segments: &[(String, bool)]) -> String {
    segments
        .iter()
        .map(|(text, quoted)| {
            if *quoted || text.contains(['.', '"', '\\']) || text.is_empty() {
                format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                text.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

enum Piece {
    Text(String),
    Placeholder { source: String, expr: Expr },
}

/// Splits a string into literal text and parsed `{{ ... }}` placeholders. Braces and
/// string literals inside a placeholder are tracked, so `{{ x ?? {} }}` and
/// `{{ "}}" }}` work.
fn parse_template(template: &str) -> Result<Vec<Piece>, InterpError> {
    let syntax = |message: String| InterpError::Syntax {
        template: template.to_owned(),
        message,
    };
    let mut pieces = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find("{{") {
        if open > 0 {
            pieces.push(Piece::Text(rest[..open].to_owned()));
        }
        let body_start = open + 2;
        let body = &rest[body_start..];
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        let mut close = None;
        let mut chars = body.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            if in_string {
                match (escaped, c) {
                    (true, _) => escaped = false,
                    (false, '\\') => escaped = true,
                    (false, '"') => in_string = false,
                    _ => {}
                }
                continue;
            }
            match c {
                '"' => in_string = true,
                '{' => depth += 1,
                '}' if depth > 0 => depth -= 1,
                '}' if chars.peek().is_some_and(|(_, n)| *n == '}') => {
                    close = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let close = close.ok_or_else(|| syntax("unclosed `{{`".into()))?;
        let source = body[..close].trim();
        if source.is_empty() {
            return Err(syntax("empty `{{ }}` placeholder".into()));
        }
        let expr = expr::parse_expr(source).map_err(|e| syntax(e.to_string()))?;
        pieces.push(Piece::Placeholder {
            source: source.to_owned(),
            expr,
        });
        rest = &body[close + 2..];
    }
    if !rest.is_empty() {
        pieces.push(Piece::Text(rest.to_owned()));
    }
    Ok(pieces)
}

/// Text form of a value inside a larger string: strings as-is, `null` as empty, arrays and
/// maps as JSON.
pub(crate) fn render(value: &RRValue) -> String {
    match value {
        RRValue::None => String::new(),
        RRValue::String(s) => s.to_string(),
        RRValue::Array(_) | RRValue::Map(_) => serde_json::to_string(value).unwrap_or_default(),
        other => other.to_string(),
    }
}

fn eval_placeholder(
    template: &str,
    expr: &Expr,
    scope: &InterpolationScope<'_>,
) -> Result<RRValue, InterpError> {
    expr::eval_expr(expr, scope).map_err(|e| InterpError::Eval {
        template: template.to_owned(),
        message: e.to_string(),
    })
}

/// Resolves a single string template.
pub fn resolve_str(template: &str, scope: &InterpolationScope<'_>) -> Result<RRValue, InterpError> {
    if !template.contains("{{") {
        return Ok(RRValue::from(template));
    }
    let pieces = parse_template(template.trim())?;
    if let [Piece::Placeholder { expr, .. }] = pieces.as_slice() {
        return eval_placeholder(template, expr, scope);
    }
    // Mixed text: keep the original surrounding whitespace.
    let pieces = parse_template(template)?;
    let mut out = String::new();
    for piece in &pieces {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Placeholder { expr, .. } => {
                out.push_str(&render(&eval_placeholder(template, expr, scope)?));
            }
        }
    }
    Ok(RRValue::from(out))
}

/// Resolves every template in a node's input.
pub fn resolve_value(
    template: &RRValue,
    scope: &InterpolationScope<'_>,
) -> Result<RRValue, InterpError> {
    match template {
        RRValue::String(s) => resolve_str(s, scope),
        RRValue::Array(items) => items
            .iter()
            .map(|v| resolve_value(v, scope))
            .collect::<Result<Vec<_>, _>>()
            .map(RRValue::Array),
        RRValue::Map(map) => map
            .iter()
            .map(|(k, v)| Ok((k.clone(), resolve_value(v, scope)?)))
            .collect::<Result<BTreeMap<_, _>, InterpError>>()
            .map(RRValue::Map),
        other => Ok(other.clone()),
    }
}

/// Checks every template in `value` for syntax errors without evaluating anything.
pub fn validate_template(value: &RRValue) -> Result<(), InterpError> {
    match value {
        RRValue::String(s) if s.contains("{{") => parse_template(s).map(|_| ()),
        RRValue::Array(items) => items.iter().try_for_each(validate_template),
        RRValue::Map(map) => map.values().try_for_each(validate_template),
        _ => Ok(()),
    }
}

/// The placeholder sources in a string (`"a {{x}} b"` → `["x"]`), for tooling.
pub fn placeholders(template: &str) -> Result<Vec<String>, InterpError> {
    Ok(parse_template(template)?
        .into_iter()
        .filter_map(|p| match p {
            Piece::Placeholder { source, .. } => Some(source),
            Piece::Text(_) => None,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rr_value::rr_value;

    struct Fixture {
        prev: RRValue,
        input: RRValue,
        results: HashMap<String, StoredNodeResult>,
        job_id: Uuid,
    }

    impl Fixture {
        fn new() -> Self {
            let mut results = HashMap::new();
            results.insert(
                "triage".to_owned(),
                StoredNodeResult {
                    branch: "invoice".into(),
                    value: rr_value!({ vendor: "EDP", "odd.key": 5 }),
                },
            );
            results.insert(
                "step1".to_owned(),
                StoredNodeResult {
                    branch: "ok".into(),
                    value: rr_value!({ items: [{ name: "first" }, { name: "second" }] }),
                },
            );
            Self {
                prev: rr_value!({
                    items: [1, 2, 3],
                    count: 3,
                    amount: 12.5,
                    nothing: RRValue::None,
                    nested: { deep: true },
                    input: "prev-field",
                }),
                input: rr_value!({ x: "from-input", file_ids: ["f1"] }),
                results,
                job_id: Uuid::now_v7(),
            }
        }

        fn scope(&self) -> InterpolationScope<'_> {
            InterpolationScope {
                prev_output: Some(&self.prev),
                job_input: &self.input,
                job_meta: JobMetaRef {
                    id: self.job_id,
                    workflow_id: Uuid::nil(),
                    correlation_id: Uuid::nil(),
                },
                node_results: &self.results,
                item: None,
                now: chrono::DateTime::UNIX_EPOCH.with_timezone(&chrono_tz::UTC),
            }
        }

        fn resolve(&self, template: &str) -> Result<RRValue, InterpError> {
            resolve_str(template, &self.scope())
        }
    }

    #[test]
    fn whole_placeholder_preserves_types() {
        let f = Fixture::new();
        assert_eq!(f.resolve("{{$items}}").unwrap(), rr_value!([1, 2, 3]));
        assert_eq!(f.resolve("{{$count}}").unwrap(), RRValue::Int(3));
        assert_eq!(f.resolve("  {{ $amount }} ").unwrap(), RRValue::Float(12.5));
        assert_eq!(f.resolve("{{$nested}}").unwrap(), rr_value!({ deep: true }));
        assert_eq!(f.resolve("{{$nothing}}").unwrap(), RRValue::None);
        assert_eq!(f.resolve("{{$}}").unwrap(), f.prev);
        assert_eq!(f.resolve("{{$count > 2}}").unwrap(), RRValue::Bool(true));
    }

    #[test]
    fn if_works_in_whole_and_mixed_templates() {
        let f = Fixture::new();
        assert_eq!(
            f.resolve("{{ if($nested.deep, 100, 0) }}").unwrap(),
            RRValue::Int(100)
        );
        assert_eq!(
            f.resolve(r#"Status: {{ if($count > 5, "paid", "due") }}"#)
                .unwrap(),
            RRValue::from("Status: due")
        );
    }

    #[test]
    fn mixed_strings_render_text() {
        let f = Fixture::new();
        assert_eq!(
            f.resolve("Total: {{$amount}}€ from {{triage.vendor}}")
                .unwrap(),
            RRValue::from("Total: 12.5€ from EDP")
        );
        assert_eq!(
            f.resolve("{{$count}}{{$count}}").unwrap(),
            RRValue::from("33")
        );
        assert_eq!(
            f.resolve("items={{$items}} none=[{{$nothing}}] ").unwrap(),
            RRValue::from("items=[1,2,3] none=[] ")
        );
        assert_eq!(
            f.resolve("no placeholders").unwrap(),
            RRValue::from("no placeholders")
        );
    }

    #[test]
    fn missing_paths_and_fallbacks() {
        let f = Fixture::new();
        for missing in [
            "{{$missing}}",
            "{{$missing.deeper.0}}",
            "{{$input.missing}}",
            "{{$job.missing}}",
            "{{$items.99}}",
            "{{unknown_node}}",
            "{{unknown_node.field}}",
            "{{unknown_node.$branch}}",
        ] {
            assert_eq!(f.resolve(missing), Ok(RRValue::None), "{missing}");
        }
        assert_eq!(
            f.resolve("Hello {{parse_pdf.full_text}}").unwrap(),
            RRValue::from("Hello ")
        );
        // `null` is still not a string for the functions that need one.
        assert!(matches!(
            f.resolve("{{ lower($missing) }}"),
            Err(InterpError::Eval { message, .. })
                if message == "type error: lower expects a string, found null"
        ));
        assert_eq!(
            f.resolve("{{$missing ?? \"fallback\"}}").unwrap(),
            RRValue::from("fallback")
        );
        assert_eq!(f.resolve("{{$nothing ?? 0}}").unwrap(), RRValue::Int(0));
        assert_eq!(
            f.resolve("{{ parse_pdf.text ?? {} }}").unwrap(),
            RRValue::empty_map()
        );
        assert_eq!(
            f.resolve("{{$missing ?? []}}").unwrap(),
            RRValue::Array(vec![])
        );
        assert_eq!(
            f.resolve("{{$missing ?? $count}}").unwrap(),
            RRValue::Int(3)
        );
        assert_eq!(f.resolve("{{x??{}}}").unwrap(), RRValue::empty_map());
    }

    #[test]
    fn namespaces_resolve() {
        let f = Fixture::new();
        assert_eq!(
            f.resolve("{{$input.x}}").unwrap(),
            RRValue::from("from-input")
        );
        assert_eq!(f.resolve("{{$input}}").unwrap(), f.input);
        assert_eq!(
            f.resolve("{{$.input}}").unwrap(),
            RRValue::from("prev-field")
        );
        assert_eq!(
            f.resolve("{{$job.id}}").unwrap(),
            RRValue::from(f.job_id.to_string())
        );
        assert_eq!(f.resolve("{{step1.$branch}}").unwrap(), RRValue::from("ok"));
        assert_eq!(
            f.resolve("{{step1.items.0.name}}").unwrap(),
            RRValue::from("first")
        );
        assert_eq!(
            f.resolve("{{step1.items.1.name}}").unwrap(),
            RRValue::from("second")
        );
        assert_eq!(
            f.resolve("{{triage.\"odd.key\"}}").unwrap(),
            RRValue::Int(5)
        );
        assert_eq!(f.resolve("{{step1.items.5.name}}"), Ok(RRValue::None));

        // First node: no previous output.
        let scope = InterpolationScope {
            prev_output: None,
            ..f.scope()
        };
        assert_eq!(resolve_str("{{$}}", &scope), Ok(RRValue::None));
        assert_eq!(resolve_str("{{$.a}}", &scope), Ok(RRValue::None));
    }

    #[test]
    fn resolves_nested_values() {
        let f = Fixture::new();
        let template = rr_value!({
            ids: "{{$input.file_ids}}",
            text: "n={{$count}}",
            literal: 42,
            list: ["{{triage.vendor}}", true],
        });
        assert_eq!(
            resolve_value(&template, &f.scope()).unwrap(),
            rr_value!({ ids: ["f1"], text: "n=3", literal: 42, list: ["EDP", true] })
        );
    }

    #[test]
    fn validate_template_checks_syntax() {
        assert!(validate_template(&rr_value!({ a: "{{$x}}", b: ["ok {{ y.z ?? 1 }}"] })).is_ok());
        assert!(validate_template(&RRValue::from("plain }} text")).is_ok());
        assert!(validate_template(&RRValue::from("{{ \"}}\" }}")).is_ok());
        for bad in [
            "{{$x",
            "a {{ }} b",
            "{{ $x == }}",
            "{{ nope(1) }}",
            "{{ \"unterminated }}",
        ] {
            assert!(
                matches!(
                    validate_template(&rr_value!({ k: [bad] })),
                    Err(InterpError::Syntax { .. })
                ),
                "{bad:?}"
            );
        }
        assert_eq!(placeholders("a {{x}} b {{ y.z }}").unwrap(), ["x", "y.z"]);
    }
}
