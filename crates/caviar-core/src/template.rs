//! Lightweight `{{ ... }}` config templating and `when` condition evaluator
//! for passing outputs from `trigger.json` and `steps/<id>.json` into downstream
//! workflow step configurations.

use std::collections::HashMap;

use serde_json::{Map, Value as JsonValue};
use thiserror::Error;

/// Errors returned while validating or evaluating workflow templates.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TemplateError {
    #[error("unclosed template expression '{{{{' in '{0}'")]
    UnclosedExpression(String),

    #[error("empty template expression in '{0}'")]
    EmptyExpression(String),

    #[error("invalid template root '{root}' in '{expr}' (expected 'trigger', 'steps', or 'job')")]
    InvalidRoot { root: String, expr: String },

    #[error("invalid default(...) filter syntax in '{0}'")]
    InvalidDefaultFilter(String),

    #[error("unresolved template path '{0}'")]
    UnresolvedPath(String),
}

/// Read-only runtime context available to template expressions during step execution.
#[derive(Debug, Clone, Default)]
pub struct TemplateContext {
    pub trigger: JsonValue,
    pub steps: HashMap<String, JsonValue>,
    pub job: JsonValue,
}

impl TemplateContext {
    /// Looks up a dot-separated path (e.g. `trigger.attachments.0`, `steps.extract.amount`,
    /// `job.id`) returning `None` if any segment is missing.
    #[must_use]
    pub fn lookup(&self, path: &str) -> Option<&JsonValue> {
        let mut parts = path.split('.');
        let root = parts.next()?;

        let mut current: &JsonValue = match root {
            "trigger" => &self.trigger,
            "job" => &self.job,
            "steps" => {
                let step_id = parts.next()?;
                self.steps.get(step_id)?
            }
            _ => return None,
        };

        for segment in parts {
            match current {
                JsonValue::Object(map) => {
                    current = map.get(segment)?;
                }
                JsonValue::Array(items) => {
                    let idx: usize = segment.parse().ok()?;
                    current = items.get(idx)?;
                }
                _ => return None,
            }
        }

        Some(current)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct ParsedExpr {
    path: String,
    default: Option<JsonValue>,
}

fn parse_expression(raw: &str) -> Result<ParsedExpr, TemplateError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TemplateError::EmptyExpression(raw.to_string()));
    }

    let (path_part, default_part) = match trimmed.split_once('|') {
        Some((left, right)) => (left.trim(), Some(right.trim())),
        None => (trimmed, None),
    };

    if path_part.is_empty() {
        return Err(TemplateError::EmptyExpression(raw.to_string()));
    }

    let root = path_part.split('.').next().unwrap_or("");
    if !matches!(root, "trigger" | "steps" | "job") {
        return Err(TemplateError::InvalidRoot {
            root: root.to_string(),
            expr: raw.to_string(),
        });
    }
    if root == "steps" && path_part.split('.').nth(1).is_none_or(str::is_empty) {
        return Err(TemplateError::EmptyExpression(raw.to_string()));
    }

    let default = match default_part {
        Some(filter) => {
            let inner = filter
                .strip_prefix("default(")
                .and_then(|s| s.strip_suffix(')'))
                .ok_or_else(|| TemplateError::InvalidDefaultFilter(raw.to_string()))?
                .trim();
            let parsed_default: JsonValue = serde_json::from_str(inner)
                .map_err(|_| TemplateError::InvalidDefaultFilter(raw.to_string()))?;
            Some(parsed_default)
        }
        None => None,
    };

    Ok(ParsedExpr {
        path: path_part.to_string(),
        default,
    })
}

fn eval_expression(
    expr: &ParsedExpr,
    ctx: &TemplateContext,
    missing_as_null: bool,
) -> Result<JsonValue, TemplateError> {
    match ctx.lookup(&expr.path) {
        Some(val) if !val.is_null() => Ok(val.clone()),
        Some(_) | None => {
            if let Some(fallback) = &expr.default {
                Ok(fallback.clone())
            } else if missing_as_null {
                Ok(JsonValue::Null)
            } else {
                Err(TemplateError::UnresolvedPath(expr.path.clone()))
            }
        }
    }
}

/// Recursively resolves all `{{ ... }}` templates inside a JSON configuration value.
///
/// - A standalone expression string (`"{{ steps.notify.message_id }}"`) preserves its
///   native JSON type (`Number`, `Bool`, `Object`, `Array`, `Null`, `String`).
/// - A string containing surrounding text (`"Paid {{ steps.extract.amount }} EUR"`)
///   interpolates into a JSON `String`.
pub fn resolve_value(value: &JsonValue, ctx: &TemplateContext) -> Result<JsonValue, TemplateError> {
    resolve_value_inner(value, ctx, false)
}

fn resolve_value_inner(
    value: &JsonValue,
    ctx: &TemplateContext,
    missing_as_null: bool,
) -> Result<JsonValue, TemplateError> {
    match value {
        JsonValue::String(s) => resolve_string(s, ctx, missing_as_null),
        JsonValue::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(resolve_value_inner(item, ctx, missing_as_null)?);
            }
            Ok(JsonValue::Array(out))
        }
        JsonValue::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k.clone(), resolve_value_inner(v, ctx, missing_as_null)?);
            }
            Ok(JsonValue::Object(out))
        }
        other => Ok(other.clone()),
    }
}

fn resolve_string(
    input: &str,
    ctx: &TemplateContext,
    missing_as_null: bool,
) -> Result<JsonValue, TemplateError> {
    if !input.contains("{{") {
        return Ok(JsonValue::String(input.to_string()));
    }

    // Check if the entire trimmed string is a single standalone `{{ expr }}`.
    let trimmed = input.trim();
    if let Some(inner) = trimmed
        .strip_prefix("{{")
        .and_then(|s| s.strip_suffix("}}"))
        && !inner.contains("{{")
        && !inner.contains("}}")
    {
        let parsed = parse_expression(inner)?;
        return eval_expression(&parsed, ctx, missing_as_null);
    }

    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        let Some(end) = after_open.find("}}") else {
            return Err(TemplateError::UnclosedExpression(input.to_string()));
        };
        let raw_expr = &after_open[..end];
        let parsed = parse_expression(raw_expr)?;
        let resolved = eval_expression(&parsed, ctx, missing_as_null)?;
        out.push_str(&json_to_display_string(&resolved));
        rest = &after_open[end + 2..];
    }

    out.push_str(rest);
    Ok(JsonValue::String(out))
}

fn json_to_display_string(val: &JsonValue) -> String {
    match val {
        JsonValue::Null => String::new(),
        JsonValue::String(s) => s.clone(),
        JsonValue::Bool(b) => b.to_string(),
        JsonValue::Number(n) => n.to_string(),
        JsonValue::Array(_) | JsonValue::Object(_) => val.to_string(),
    }
}

/// Validates template syntax across a JSON value and returns all referenced `steps.<id>` IDs.
pub fn validate_and_collect_step_refs(value: &JsonValue) -> Result<Vec<String>, TemplateError> {
    let mut step_refs = Vec::new();
    collect_refs_recursive(value, &mut step_refs)?;
    Ok(step_refs)
}

fn collect_refs_recursive(
    value: &JsonValue,
    step_refs: &mut Vec<String>,
) -> Result<(), TemplateError> {
    match value {
        JsonValue::String(s) => {
            let mut rest = s.as_str();
            while let Some(start) = rest.find("{{") {
                let after_open = &rest[start + 2..];
                let Some(end) = after_open.find("}}") else {
                    return Err(TemplateError::UnclosedExpression(s.clone()));
                };
                let parsed = parse_expression(&after_open[..end])?;
                if let Some(step_id) = parsed.path.strip_prefix("steps.")
                    && let Some(id) = step_id.split('.').next()
                {
                    step_refs.push(id.to_string());
                }
                rest = &after_open[end + 2..];
            }
            Ok(())
        }
        JsonValue::Array(items) => {
            for item in items {
                collect_refs_recursive(item, step_refs)?;
            }
            Ok(())
        }
        JsonValue::Object(map) => {
            for v in map.values() {
                collect_refs_recursive(v, step_refs)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Evaluates an optional step `when` condition against [`TemplateContext`].
///
/// Supported forms:
/// - Logical OR / AND: `"expr1 || expr2"`, `"expr1 && expr2"` (`&&` binds tighter than `||`)
/// - Truthy expression: `"{{ steps.extract.amount }}"`
/// - Equality / inequality: `"{{ steps.extract.currency }} == \"EUR\""`, `"{{ ... }} != \"\""`
/// - Substring match: `"{{ trigger.subject }} contains \"EV\""`
pub fn evaluate_when(expr: &str, ctx: &TemplateContext) -> Result<bool, TemplateError> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Ok(true);
    }

    if let Some((lhs, rhs)) = split_outside_braces(trimmed, "||") {
        return Ok(evaluate_when(lhs, ctx)? || evaluate_when(rhs, ctx)?);
    }

    if let Some((lhs, rhs)) = split_outside_braces(trimmed, "&&") {
        return Ok(evaluate_when(lhs, ctx)? && evaluate_when(rhs, ctx)?);
    }

    if let Some((lhs, rhs)) = split_outside_braces(trimmed, "==") {
        let left = eval_when_operand(lhs, ctx)?;
        let right = eval_when_operand(rhs, ctx)?;
        return Ok(left == right);
    }

    if let Some((lhs, rhs)) = split_outside_braces(trimmed, "!=") {
        let left = eval_when_operand(lhs, ctx)?;
        let right = eval_when_operand(rhs, ctx)?;
        return Ok(left != right);
    }

    if let Some((lhs, rhs)) = split_outside_braces(trimmed, " contains ") {
        let left = json_to_display_string(&eval_when_operand(lhs, ctx)?);
        let right = json_to_display_string(&eval_when_operand(rhs, ctx)?);
        return Ok(left
            .to_ascii_lowercase()
            .contains(&right.to_ascii_lowercase()));
    }

    let val = resolve_string(trimmed, ctx, true)?;
    Ok(is_truthy(&val))
}

fn eval_when_operand(raw: &str, ctx: &TemplateContext) -> Result<JsonValue, TemplateError> {
    let trimmed = raw.trim();
    if trimmed.contains("{{") {
        resolve_string(trimmed, ctx, true)
    } else if let Ok(literal) = serde_json::from_str::<JsonValue>(trimmed) {
        Ok(literal)
    } else {
        Ok(JsonValue::String(trimmed.to_string()))
    }
}

fn split_outside_braces<'a>(input: &'a str, op: &str) -> Option<(&'a str, &'a str)> {
    let mut depth = 0usize;
    let mut in_quotes = false;
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' && (i == 0 || bytes[i - 1] != b'\\') {
            in_quotes = !in_quotes;
            i += 1;
            continue;
        }
        if !in_quotes {
            if bytes[i..].starts_with(b"{{") {
                depth += 1;
                i += 2;
                continue;
            }
            if bytes[i..].starts_with(b"}}") {
                depth = depth.saturating_sub(1);
                i += 2;
                continue;
            }
            if depth == 0 && input[i..].starts_with(op) {
                return Some((&input[..i], &input[i + op.len()..]));
            }
        }
        i += 1;
    }
    None
}

fn is_truthy(val: &JsonValue) -> bool {
    match val {
        JsonValue::Null => false,
        JsonValue::Bool(b) => *b,
        JsonValue::Number(n) => n.as_f64().is_some_and(|v| v != 0.0),
        JsonValue::String(s) => !s.trim().is_empty(),
        JsonValue::Array(a) => !a.is_empty(),
        JsonValue::Object(m) => !m.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_ctx() -> TemplateContext {
        let mut steps = HashMap::new();
        steps.insert(
            "extract".to_string(),
            json!({
                "amount": "9.39",
                "currency": "EUR",
                "kwh": "23.660",
                "count": 2
            }),
        );
        steps.insert("notify".to_string(), json!({ "message_id": 42 }));
        TemplateContext {
            trigger: json!({
                "subject": "EV Charging Session",
                "attachments": ["invoice.pdf", "extra.pdf"]
            }),
            steps,
            job: json!({ "id": "job-123", "workflow_name": "EV Alert" }),
        }
    }

    #[test]
    fn resolves_strings_nested_arrays_defaults_and_preserves_native_types() {
        let ctx = sample_ctx();
        let template = json!({
            "text": "Paid {{ steps.extract.amount }} {{ steps.extract.currency }} ({{ steps.extract.missing | default(\"N/A\") }})",
            "first_file": "{{ trigger.attachments.0 }}",
            "msg_id": "{{ steps.notify.message_id }}",
            "count": "{{ steps.extract.count }}",
            "null_fallback": "{{ steps.extract.nope | default(null) }}",
            "summary": {
                "job_id": "{{ job.id }}",
                "all_extracted": "{{ steps.extract }}"
            }
        });

        let resolved = resolve_value(&template, &ctx).expect("resolve");
        assert_eq!(resolved["text"], "Paid 9.39 EUR (N/A)");
        assert_eq!(resolved["first_file"], "invoice.pdf");
        assert_eq!(resolved["msg_id"], json!(42));
        assert_eq!(resolved["count"], json!(2));
        assert_eq!(resolved["null_fallback"], JsonValue::Null);
        assert_eq!(resolved["summary"]["job_id"], "job-123");
        assert_eq!(resolved["summary"]["all_extracted"]["amount"], "9.39");
    }

    #[test]
    fn errors_on_unresolved_path_without_default() {
        let ctx = sample_ctx();
        let err = resolve_value(&json!("{{ steps.extract.does_not_exist }}"), &ctx)
            .expect_err("should fail");
        assert_eq!(
            err,
            TemplateError::UnresolvedPath("steps.extract.does_not_exist".to_string())
        );
    }

    #[test]
    fn validates_templates_and_collects_step_references() {
        let cfg = json!({
            "a": "{{ trigger.subject }}",
            "b": "{{ steps.extract.amount }} / {{ steps.notify.message_id }}"
        });
        let refs = validate_and_collect_step_refs(&cfg).expect("valid");
        assert_eq!(refs, vec!["extract", "notify"]);

        assert!(matches!(
            validate_and_collect_step_refs(&json!("{{ unknown.foo }}")),
            Err(TemplateError::InvalidRoot { .. })
        ));
        assert!(matches!(
            validate_and_collect_step_refs(&json!("{{ trigger.subject")),
            Err(TemplateError::UnclosedExpression(_))
        ));
    }

    #[test]
    fn evaluates_when_conditions() {
        let ctx = sample_ctx();
        assert!(evaluate_when("{{ steps.extract.amount }}", &ctx).unwrap());
        assert!(!evaluate_when("{{ steps.extract.missing }}", &ctx).unwrap());
        assert!(evaluate_when("{{ steps.extract.currency }} == \"EUR\"", &ctx).unwrap());
        assert!(!evaluate_when("{{ steps.extract.currency }} == \"USD\"", &ctx).unwrap());
        assert!(evaluate_when("{{ steps.extract.currency }} != \"USD\"", &ctx).unwrap());
        assert!(evaluate_when("{{ trigger.subject }} contains \"charging\"", &ctx).unwrap());
        assert!(!evaluate_when("{{ trigger.subject }} contains \"receipt\"", &ctx).unwrap());
        assert!(
            evaluate_when(
                "{{ steps.extract.currency }} == \"USD\" || {{ steps.extract.currency }} == \"EUR\"",
                &ctx
            )
            .unwrap()
        );
        assert!(
            evaluate_when(
                "{{ steps.extract.amount }} && {{ steps.extract.currency }} == \"EUR\"",
                &ctx
            )
            .unwrap()
        );
        assert!(
            !evaluate_when(
                "{{ steps.extract.amount }} && {{ steps.extract.currency }} == \"USD\"",
                &ctx
            )
            .unwrap()
        );
    }
}
