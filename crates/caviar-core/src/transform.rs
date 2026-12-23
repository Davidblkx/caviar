//! Evaluation of the `transform` node's input, shared by the node and the debug preview so
//! both always agree.

use std::collections::BTreeMap;

use rr_value::RRValue;

use crate::expr::{eval_expr, parse_expr};
use crate::interpolate::{InterpolationScope, resolve_str, resolve_value};

/// Error when a `transform` has nothing to output.
pub const TRANSFORM_NEEDS_INPUT: &str = "`transform` requires `base` or `fields`";

/// A configured input that is not missing, `null` or a blank string.
pub fn configured<'a>(input: &'a RRValue, key: &str) -> Option<&'a RRValue> {
    input.get(key).filter(|v| match v {
        RRValue::None => false,
        RRValue::String(s) => !s.trim().is_empty(),
        _ => true,
    })
}

/// The evaluated input of a `transform`.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTransform {
    pub eval_expressions: bool,
    pub base: Option<RRValue>,
    pub fields: Option<BTreeMap<String, RRValue>>,
}

impl ResolvedTransform {
    /// Evaluates `base` and `fields`. Non-empty `fields` need a map (or no) `base`.
    pub fn resolve(input: &RRValue, scope: &InterpolationScope<'_>) -> Result<Self, String> {
        let eval_expressions = match input.get("eval_expressions") {
            None => false,
            Some(raw) => match resolve_value(raw, scope).map_err(|e| e.to_string())? {
                RRValue::None => false,
                RRValue::Bool(b) => b,
                RRValue::String(s) if s.as_ref() == "true" => true,
                RRValue::String(s) if s.as_ref() == "false" => false,
                other => {
                    return Err(format!(
                        "`eval_expressions` must be a boolean, got {}",
                        other.type_name()
                    ));
                }
            },
        };
        let raw_base = configured(input, "base");
        let raw_fields = match input.get("fields") {
            None | Some(RRValue::None) => None,
            Some(RRValue::Map(fields)) => Some(fields),
            Some(_) => return Err("`fields` must be a map".into()),
        };
        if raw_base.is_none() && raw_fields.is_none() {
            return Err(TRANSFORM_NEEDS_INPUT.into());
        }

        let value = |raw: &RRValue| resolve_one(raw, eval_expressions, scope);
        let base = raw_base
            .map(|raw| value(raw).map_err(|e| format!("base: {e}")))
            .transpose()?;
        if let Some(base) = &base
            && !base.is_map()
            && raw_fields.is_some_and(|f| !f.is_empty())
        {
            return Err(format!(
                "`base` must resolve to a map when `fields` are set, got {}",
                base.type_name()
            ));
        }
        let fields = raw_fields
            .map(|fields| {
                fields
                    .iter()
                    .map(|(key, raw)| {
                        let value = value(raw).map_err(|e| format!("field `{key}`: {e}"))?;
                        Ok((key.clone(), value))
                    })
                    .collect::<Result<_, String>>()
            })
            .transpose()?;
        Ok(Self {
            eval_expressions,
            base,
            fields,
        })
    }

    /// `base` with `fields` on top.
    pub fn into_output(self) -> RRValue {
        let fields = self.fields.unwrap_or_default();
        match self.base {
            Some(RRValue::Map(mut map)) => {
                map.extend(fields);
                RRValue::Map(map)
            }
            // `resolve` only allows another type when there are no fields.
            Some(other) => other,
            None => RRValue::Map(fields),
        }
    }
}

/// A string is an expression with `eval` (unless it has a `{{ }}` placeholder), otherwise a
/// template. Other values are resolved recursively as templates.
fn resolve_one(
    raw: &RRValue,
    eval: bool,
    scope: &InterpolationScope<'_>,
) -> Result<RRValue, String> {
    match raw {
        RRValue::String(s) if eval && !s.contains("{{") => parse_expr(s)
            .and_then(|expr| eval_expr(&expr, scope))
            .map_err(|e| e.to_string()),
        RRValue::String(s) => resolve_str(s, scope).map_err(|e| e.to_string()),
        other => resolve_value(other, scope).map_err(|e| e.to_string()),
    }
}
