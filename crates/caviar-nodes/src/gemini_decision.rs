//! `gemini_decision`: typed questions answered by the Gemini Decisions API
//! (`POST /v1beta/decisions`), which returns probabilities instead of text.

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use caviar_core::custom_types::CustomTypeService;
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType as T, NodeOutcome,
    RetryPolicy,
};
use futures_util::{StreamExt, TryStreamExt, stream};
use rr_value::RRValue;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::gemini::{GEMINI_API, api_key, model_id, post_json};
use crate::util::{
    domain_failure, from_json, map, opt, opt_i64, opt_nonempty, opt_unit, opt_uuid, req_str,
    truncate_chars, try_node,
};

const DECISION_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_QUESTIONS: usize = 1_000;
const MAX_KEY_LEN: usize = 64;
/// Options of a `choice` question and levels of a `score` question.
const OPTIONS: std::ops::RangeInclusive<usize> = 2..=255;
/// Requests in flight in batch mode.
const BATCH_CONCURRENCY: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QuestionKind {
    /// Yes or no; yes from this probability up.
    Noul {
        threshold: f64,
    },
    Choice,
    Score,
}

/// A checked question, with its options resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedQuestion {
    pub kind: QuestionKind,
    /// As sent to the API.
    pub wire: Value,
}

fn failed(reason: impl Into<String>) -> Box<NodeOutcome> {
    Box::new(NodeOutcome::fail(reason))
}

async fn resolve_questions(
    input: &RRValue,
    types: &CustomTypeService,
    workflow_id: Uuid,
) -> Result<BTreeMap<String, ResolvedQuestion>, Box<NodeOutcome>> {
    let Some(RRValue::Map(questions)) = opt(input, "questions") else {
        return Err(failed(
            "`questions` must be a map of question ids to questions",
        ));
    };
    if questions.is_empty() || questions.len() > MAX_QUESTIONS {
        return Err(failed(format!(
            "`questions` must have between 1 and {MAX_QUESTIONS} questions, got {}",
            questions.len()
        )));
    }
    let mut resolved = BTreeMap::new();
    for (id, spec) in questions.iter() {
        let id = id.trim().to_owned();
        let label = |e: String| failed(format!("question `{id}`: {e}"));
        if id.is_empty()
            || id.len() > MAX_KEY_LEN
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(label(format!(
                "ids are 1–{MAX_KEY_LEN} letters, digits, `_` or `-`"
            )));
        }
        let enum_options = match opt_uuid(spec, "enum_type_id").map_err(label)? {
            Some(type_id) if opt_nonempty(spec, "type").as_deref() == Some("choice") => {
                let what = format!("question `{id}`: `enum_type_id`");
                let options = types
                    .get_enum_options_for_workflow(&what, type_id, workflow_id)
                    .await
                    .map_err(|e| Box::new(domain_failure(e)))?;
                Some(
                    options
                        .into_iter()
                        .map(|o| (o.value, o.description))
                        .collect(),
                )
            }
            _ => None,
        };
        let question = resolve_question(spec, enum_options).map_err(label)?;
        if resolved.insert(id.clone(), question).is_some() {
            return Err(failed(format!("question `{id}` is defined twice")));
        }
    }
    Ok(resolved)
}

/// Checks one question. `enum_options` are the options of its `enum_type_id`, if it has one.
fn resolve_question(
    spec: &RRValue,
    enum_options: Option<Vec<(String, String)>>,
) -> Result<ResolvedQuestion, String> {
    if !matches!(spec, RRValue::Map(_)) {
        return Err(format!("expected an object, got {}", spec.type_name()));
    }
    let kind = req_str(spec, "type")?.trim();
    let instructions = req_str(spec, "instructions")?.trim();
    let mut wire = json!({ "type": kind, "instructions": instructions });
    let kind = match kind {
        "noul" => {
            let mut criteria = serde_json::Map::new();
            for key in ["true_description", "false_description"] {
                let text = opt(spec, "criteria")
                    .and_then(|c| opt_nonempty(c, key))
                    .or_else(|| opt_nonempty(spec, key));
                if let Some(text) = text {
                    criteria.insert(key.into(), json!(text));
                }
            }
            if !criteria.is_empty() {
                wire["criteria"] = Value::Object(criteria);
            }
            QuestionKind::Noul {
                threshold: opt_unit(spec, "threshold")?.unwrap_or(0.5),
            }
        }
        "choice" => {
            let options = match enum_options {
                Some(options) => options,
                None => choice_options(opt(spec, "criteria"))?,
            };
            // An option without a description describes itself.
            let criteria: BTreeMap<String, String> = options
                .into_iter()
                .map(|(key, text)| (key.trim().to_owned(), text.trim().to_owned()))
                .filter(|(key, _)| !key.is_empty())
                .map(|(key, text)| {
                    let text = if text.is_empty() { key.clone() } else { text };
                    (key, text)
                })
                .collect();
            check_count("options", criteria.len())?;
            wire["criteria"] = json!(criteria);
            QuestionKind::Choice
        }
        "score" => {
            let levels = match opt(spec, "criteria") {
                Some(RRValue::Array(levels)) => levels
                    .iter()
                    .map(|l| l.as_str().map(str::trim).filter(|l| !l.is_empty()))
                    .collect::<Option<Vec<_>>>(),
                _ => None,
            }
            .ok_or("`criteria` must be a list of level descriptions, lowest first")?;
            check_count("levels", levels.len())?;
            wire["criteria"] = json!(levels);
            QuestionKind::Score
        }
        other => {
            return Err(format!(
                "unknown type `{other}` (expected noul, choice or score)"
            ));
        }
    };
    Ok(ResolvedQuestion { kind, wire })
}

fn check_count(what: &str, n: usize) -> Result<(), String> {
    if OPTIONS.contains(&n) {
        return Ok(());
    }
    Err(format!(
        "requires between {} and {} {what}, got {n}",
        OPTIONS.start(),
        OPTIONS.end()
    ))
}

/// Options as (key, description): from a map, a list of names or a list of objects.
fn choice_options(criteria: Option<&RRValue>) -> Result<Vec<(String, String)>, String> {
    match criteria {
        None => Err("a choice needs `criteria` or `enum_type_id`".into()),
        Some(RRValue::Map(options)) => options
            .iter()
            .map(|(key, text)| match text {
                RRValue::None => Ok((key.to_string(), String::new())),
                RRValue::String(text) => Ok((key.to_string(), text.to_string())),
                other => Err(format!(
                    "the description of option `{key}` must be text, got {}",
                    other.type_name()
                )),
            })
            .collect(),
        Some(RRValue::Array(options)) => options
            .iter()
            .map(|option| match option {
                RRValue::String(name) => Ok((name.to_string(), String::new())),
                RRValue::Map(_) => ["value", "name", "id"]
                    .iter()
                    .find_map(|key| opt_nonempty(option, key))
                    .map(|key| (key, opt_nonempty(option, "description").unwrap_or_default()))
                    .ok_or_else(|| "option objects need a `value`, `name` or `id`".to_owned()),
                other => Err(format!(
                    "options must be strings or objects, got {}",
                    other.type_name()
                )),
            })
            .collect(),
        Some(other) => Err(format!(
            "`criteria` must be a map or a list of options, got {}",
            other.type_name()
        )),
    }
}

/// What is sent as the request's `input`: text as it is, anything else as JSON.
fn format_input(value: &RRValue, max_chars: Option<usize>) -> Result<String, String> {
    let text = match value {
        RRValue::None => return Err("the input must not be null".into()),
        RRValue::String(s) => s.to_string(),
        other => serde_json::to_string(other).map_err(|e| e.to_string())?,
    };
    if text.trim().is_empty() {
        return Err("the input must not be empty".into());
    }
    Ok(match max_chars {
        Some(max) => truncate_chars(&text, max).to_owned(),
        None => text,
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenUsage {
    pub input_tokens: i64,
    pub output_tokens: i64,
}

impl TokenUsage {
    fn parse(json: &Value) -> Option<Self> {
        let usage = ["usage", "usageMetadata"]
            .iter()
            .map(|key| &json[*key])
            .find(|u| u.is_object())?;
        let count = |keys: [&str; 3]| keys.iter().find_map(|key| usage[*key].as_i64());
        Some(Self {
            input_tokens: count(["total_input_tokens", "input_tokens", "inputTokenCount"])?,
            output_tokens: count(["total_output_tokens", "output_tokens", "outputTokenCount"])
                .unwrap_or(0),
        })
    }

    fn to_rr(self) -> RRValue {
        map([
            ("input_tokens", RRValue::from(self.input_tokens)),
            ("output_tokens", RRValue::from(self.output_tokens)),
        ])
    }
}

/// The answers for one input.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedDecision {
    /// The node output (single-item mode), or one of its `results` (batch mode).
    pub output: RRValue,
    pub lowest_confidence: f64,
    pub min_confidence_met: bool,
    pub usage: Option<TokenUsage>,
}

/// Why the API did not evaluate the questions, if it blocked the input.
fn block_reason(json: &Value) -> Option<String> {
    let feedback = json
        .get("prompt_feedback")
        .or_else(|| json.get("promptFeedback"))?;
    let reason = feedback
        .get("block_reason")
        .or_else(|| feedback.get("blockReason"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|r| !r.is_empty() && *r != "BLOCK_REASON_UNSPECIFIED" && *r != "NONE")?;
    let detail = feedback
        .get("block_reason_message")
        .or_else(|| feedback.get("blockReasonMessage"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(reason);
    Some(format!("Gemini blocked the input ({detail})"))
}

/// Turns a successful (HTTP 2xx) response into normalized answers.
pub fn parse_decision_response(
    json: &Value,
    questions: &BTreeMap<String, ResolvedQuestion>,
    model: &str,
    min_confidence: Option<f64>,
) -> Result<ParsedDecision, String> {
    let raw_answers = ["answers", "results"]
        .iter()
        .find_map(|key| json[*key].as_object())
        .ok_or("Gemini returned no answers")?;
    let mut answers = serde_json::Map::new();
    let mut lowest_confidence = 1.0_f64;
    for (id, question) in questions {
        let raw = raw_answers
            .get(id)
            .ok_or_else(|| format!("Gemini did not answer question `{id}`"))?;
        let (answer, confidence) =
            parse_answer(raw, question.kind).map_err(|e| format!("question `{id}`: {e}"))?;
        lowest_confidence = lowest_confidence.min(confidence);
        answers.insert(id.clone(), answer);
    }

    let min_confidence_met = min_confidence.is_none_or(|min| lowest_confidence >= min);
    let usage = TokenUsage::parse(json);
    let mut output = serde_json::Map::new();
    // With a single question its answer is also available directly.
    if answers.len() == 1
        && let Some(Value::Object(answer)) = answers.values().next()
    {
        output.extend(answer.clone());
        output.remove("type");
    }
    output.insert("answers".into(), Value::Object(answers));
    output.insert("lowest_confidence".into(), json!(lowest_confidence));
    output.insert("min_confidence_met".into(), json!(min_confidence_met));
    output.insert("model".into(), json!(model));
    let mut output = from_json(Value::Object(output));
    if let (Some(usage), Some(m)) = (usage, output.as_map_mut()) {
        m.insert("usage".into(), usage.to_rr());
    }
    Ok(ParsedDecision {
        output,
        lowest_confidence,
        min_confidence_met,
        usage,
    })
}

/// One normalized answer and its confidence.
fn parse_answer(raw: &Value, kind: QuestionKind) -> Result<(Value, f64), String> {
    let number = |key: &str| raw[key].as_f64();
    let probabilities = match &raw["probabilities"] {
        Value::Object(p) => p.clone(),
        _ => serde_json::Map::new(),
    };
    let highest = || {
        probabilities
            .values()
            .filter_map(Value::as_f64)
            .fold(0.0, f64::max)
    };
    Ok(match kind {
        QuestionKind::Noul { threshold } => {
            let probability = number("noul")
                .or_else(|| number("probability"))
                .ok_or("the answer has no probability")?;
            let confidence = number("confidence").unwrap_or(probability.max(1.0 - probability));
            let answer = json!({
                "type": "noul",
                "answer": probability >= threshold,
                "probability": probability,
                "confidence": confidence,
            });
            (answer, confidence)
        }
        QuestionKind::Choice => {
            let choice = raw["choice"]
                .as_str()
                .or_else(|| raw["selectedOption"].as_str())
                .ok_or("the answer has no choice")?;
            let confidence = number("confidence").unwrap_or_else(highest);
            let answer = json!({
                "type": "choice",
                "choice": choice,
                "probabilities": probabilities,
                "confidence": confidence,
            });
            (answer, confidence)
        }
        QuestionKind::Score => {
            let score = number("score").ok_or("the answer has no score")?;
            let confidence = number("confidence").unwrap_or_else(highest);
            let answer = json!({
                "type": "score",
                "score": score,
                "probabilities": probabilities,
                "confidence": confidence,
            });
            (answer, confidence)
        }
    })
}

/// Combines the answers of batch mode, in item order.
fn combine(decisions: Vec<ParsedDecision>, model: &str) -> RRValue {
    let low = decisions.iter().filter(|d| !d.min_confidence_met).count();
    let lowest = decisions
        .iter()
        .fold(1.0_f64, |lowest, d| lowest.min(d.lowest_confidence));
    let usage = decisions
        .iter()
        .filter_map(|d| d.usage)
        .reduce(|a, b| TokenUsage {
            input_tokens: a.input_tokens + b.input_tokens,
            output_tokens: a.output_tokens + b.output_tokens,
        });
    let total = decisions.len() as i64;
    let results = decisions
        .into_iter()
        .zip(0_i64..)
        .map(|(decision, index)| {
            let mut output = decision.output;
            if let Some(m) = output.as_map_mut() {
                m.insert("index".into(), RRValue::from(index));
            }
            output
        })
        .collect();
    let mut output = map([
        ("results", RRValue::Array(results)),
        ("total", RRValue::from(total)),
        ("low_confidence_count", RRValue::from(low as i64)),
        ("lowest_confidence", RRValue::Float(lowest)),
        ("min_confidence_met", RRValue::from(low == 0)),
        ("model", RRValue::from(model)),
    ]);
    if let (Some(usage), Some(m)) = (usage, output.as_map_mut()) {
        m.insert("usage".into(), usage.to_rr());
    }
    output
}

/// Names the failing item of a batch in the reason.
fn at_item(index: usize, mut outcome: Box<NodeOutcome>) -> Box<NodeOutcome> {
    if let NodeOutcome::Retry { reason, .. } | NodeOutcome::Fail { reason, .. } = outcome.as_mut() {
        *reason = format!("item {index}: {reason}");
    }
    outcome
}

/// Everything but the input, which is the same for each item of a batch.
struct Request<'a> {
    http: &'a reqwest::Client,
    url: String,
    api_key: String,
    model: String,
    questions: BTreeMap<String, ResolvedQuestion>,
    min_confidence: Option<f64>,
    max_input_chars: Option<usize>,
}

impl Request<'_> {
    async fn send(&self, input: &RRValue) -> Result<ParsedDecision, Box<NodeOutcome>> {
        let formatted = format_input(input, self.max_input_chars).map_err(failed)?;
        self.send_formatted(formatted).await
    }

    async fn send_formatted(&self, input: String) -> Result<ParsedDecision, Box<NodeOutcome>> {
        let questions: BTreeMap<&str, &Value> = self
            .questions
            .iter()
            .map(|(id, q)| (id.as_str(), &q.wire))
            .collect();
        let body = json!({ "model": self.model, "input": input, "questions": questions });
        let json = post_json(self.http, &self.url, &self.api_key, DECISION_TIMEOUT, &body).await?;
        if let Some(reason) = block_reason(&json) {
            return Err(failed(reason));
        }
        parse_decision_response(&json, &self.questions, &self.model, self.min_confidence)
            .map_err(|e| Box::new(NodeOutcome::retry(e)))
    }
}

/// Google Gemini Decisions API.
pub struct GeminiDecision {
    http: reqwest::Client,
    base_url: String,
}

impl GeminiDecision {
    pub fn new(http: reqwest::Client) -> Self {
        Self::with_base_url(http, GEMINI_API)
    }

    /// For tests against a mock server.
    pub fn with_base_url(http: reqwest::Client, base_url: impl Into<String>) -> Self {
        Self {
            http,
            base_url: base_url.into().trim_end_matches('/').to_owned(),
        }
    }
}

#[async_trait]
impl Node for GeminiDecision {
    fn key(&self) -> &'static str {
        "gemini_decision"
    }
    fn name(&self) -> &'static str {
        "Gemini Decision"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::IoExternal
    }
    fn description(&self) -> &'static str {
        "Fast, zero-output-token classification and scoring via Google Gemini Decisions API \
         (gemini-decision-2). Supports Yes/No (noul), Pick-from-list (choice), and Rubric \
         rating (score)."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::optional(
                "input",
                T::Any,
                "Content to evaluate (text or JSON; required unless `items` is set)",
            ),
            NodeField::optional(
                "items",
                T::Array,
                "Batch mode: evaluate each item in its own call and return ordered `results`",
            ),
            NodeField::required(
                "questions",
                T::Map,
                "Map of question_id -> { type: noul|choice|score, instructions, criteria?, \
                 enum_type_id?, threshold? }",
            ),
            NodeField::optional(
                "min_confidence",
                T::Float,
                "0.0–1.0: take `low_confidence` when any answer is less certain than this",
            ),
            NodeField::optional(
                "model",
                T::String,
                "Decision model (default: nodes.gemini.default_decision_model)",
            ),
            NodeField::optional(
                "max_input_chars",
                T::Int,
                "Truncate each input to at most this many characters",
            ),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let output = || {
            let field = NodeField::optional;
            vec![
                field(
                    "answers",
                    T::Map,
                    "question_id -> { type, answer/choice/score, probability(ies), confidence }",
                ),
                field(
                    "results",
                    T::Array,
                    "One output per item, in order (`items`)",
                ),
                field("total", T::Int, "Number of items (`items`)"),
                field(
                    "low_confidence_count",
                    T::Int,
                    "Items below min_confidence (`items`)",
                ),
                field("answer", T::Bool, "The answer, with a single noul question"),
                field(
                    "choice",
                    T::String,
                    "The option, with a single choice question",
                ),
                field(
                    "probability",
                    T::Float,
                    "Probability of yes, with a single noul question",
                ),
                field("score", T::Float, "The score, with a single score question"),
                field(
                    "confidence",
                    T::Float,
                    "The confidence, with a single question",
                ),
                field(
                    "probabilities",
                    T::Map,
                    "Probability of each option or level, with a single choice or score question",
                ),
                NodeField::required(
                    "lowest_confidence",
                    T::Float,
                    "Lowest confidence of all answers",
                ),
                NodeField::required(
                    "min_confidence_met",
                    T::Bool,
                    "Whether every answer reached min_confidence (true without one)",
                ),
                NodeField::required("model", T::String, "Decision model used"),
                field("usage", T::Map, "{ input_tokens, output_tokens }"),
            ]
        };
        vec![
            NodeBranch::new(
                "ok",
                "Decided",
                "All questions answered (above min_confidence, if set)",
            )
            .with_output(output()),
            NodeBranch::new(
                "low_confidence",
                "Low confidence",
                "Answered, but at least one answer was below min_confidence",
            )
            .with_output(output()),
        ]
    }
    fn default_retry_policy(&self) -> RetryPolicy {
        RetryPolicy::default_network()
    }

    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let api_key = try_node!(api_key(ctx).await);
        let model = try_node!(model_id(ctx, &input, "nodes.gemini.default_decision_model").await);
        let max_input_chars = match try_node!(opt_i64(&input, "max_input_chars")) {
            None => None,
            Some(max) => match usize::try_from(max) {
                Ok(max) if max > 0 => Some(max),
                _ => return NodeOutcome::fail("`max_input_chars` must be positive"),
            },
        };
        let min_confidence = try_node!(opt_unit(&input, "min_confidence"));
        let questions = match resolve_questions(&input, &ctx.domain.types, ctx.workflow_id).await {
            Ok(questions) => questions,
            Err(outcome) => return *outcome,
        };
        let request = Request {
            http: &self.http,
            url: format!("{}/decisions", self.base_url),
            api_key,
            model,
            questions,
            min_confidence,
            max_input_chars,
        };

        // Blank text counts as unset, as an emptied field in Studio leaves it.
        let set = |key| {
            opt(&input, key).filter(|v| v.as_str().is_none_or(|text| !text.trim().is_empty()))
        };
        let (output, confident) = match (set("input"), set("items")) {
            (Some(_), Some(_)) => {
                return NodeOutcome::fail("set either `input` or `items`, not both");
            }
            (None, None) => return NodeOutcome::fail("`input` or `items` is required"),
            (Some(content), None) => match request.send(content).await {
                Ok(decision) => (decision.output, decision.min_confidence_met),
                Err(outcome) => return *outcome,
            },
            (None, Some(RRValue::Array(items))) => {
                // Validate and format all items up front so an invalid trailing item fails
                // fast without firing unnecessary API calls.
                let mut formatted = Vec::with_capacity(items.len());
                for (i, item) in items.iter().enumerate() {
                    match format_input(item, request.max_input_chars) {
                        Ok(text) => formatted.push(text),
                        Err(e) => return *at_item(i, failed(e)),
                    }
                }
                let request = &request;
                let decisions: Result<Vec<_>, _> = stream::iter(formatted.into_iter().enumerate())
                    .map(|(i, text)| async move {
                        request
                            .send_formatted(text)
                            .await
                            .map_err(|outcome| at_item(i, outcome))
                    })
                    .buffered(BATCH_CONCURRENCY)
                    .try_collect()
                    .await;
                match decisions {
                    Ok(decisions) => {
                        let confident = decisions.iter().all(|d| d.min_confidence_met);
                        (combine(decisions, &request.model), confident)
                    }
                    Err(outcome) => return *outcome,
                }
            }
            (None, Some(other)) => {
                return NodeOutcome::fail(format!(
                    "`items` must be a list, got {}",
                    other.type_name()
                ));
            }
        };
        NodeOutcome::next(if confident { "ok" } else { "low_confidence" }, output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(spec: Value) -> Result<ResolvedQuestion, String> {
        resolve_question(&from_json(spec), None)
    }

    fn criteria(spec: Value) -> Value {
        let question = json!({ "type": "choice", "instructions": "Which?", "criteria": spec });
        resolve(question).unwrap().wire["criteria"].clone()
    }

    #[test]
    fn questions_are_sent_as_documented() {
        let plain = resolve(json!({ "type": "noul", "instructions": " Paid? " })).unwrap();
        assert_eq!(plain.kind, QuestionKind::Noul { threshold: 0.5 });
        assert_eq!(
            plain.wire,
            json!({ "type": "noul", "instructions": "Paid?" })
        );
        let described = resolve(json!({
            "type": "noul", "instructions": "Paid?", "threshold": 0.8,
            "criteria": { "true_description": "Has a receipt", "false_description": "" },
        }))
        .unwrap();
        assert_eq!(described.kind, QuestionKind::Noul { threshold: 0.8 });
        assert_eq!(
            described.wire["criteria"],
            json!({ "true_description": "Has a receipt" })
        );
        let score =
            json!({ "type": "score", "instructions": "How bad?", "criteria": ["low", "high"] });
        assert_eq!(resolve(score.clone()).unwrap().wire, score);
    }

    #[test]
    fn choice_options_come_in_many_shapes() {
        assert_eq!(
            criteria(json!({ "a": "First", "b": "", " c ": null })),
            json!({ "a": "First", "b": "b", "c": "c" })
        );
        assert_eq!(
            criteria(json!(["Groceries", "Utilities", "Groceries ", ""])),
            json!({ "Groceries": "Groceries", "Utilities": "Utilities" })
        );
        assert_eq!(
            criteria(
                json!([{ "name": "Utilities", "description": "Power & water" }, { "value": "Rent" }])
            ),
            json!({ "Utilities": "Power & water", "Rent": "Rent" })
        );
        let many: Vec<_> = (0..256).map(|i| i.to_string()).collect();
        for bad in [
            json!(null),
            json!("a, b"),
            json!(["only"]),
            json!(["a", 1]),
            json!([{ "label": "a" }, "b"]),
            json!({ "a": 1, "b": 2 }),
            json!(many),
        ] {
            let spec = json!({ "type": "choice", "instructions": "Which?", "criteria": bad });
            assert!(resolve(spec).is_err(), "{bad}");
        }
    }

    #[test]
    fn bad_questions_are_refused() {
        for bad in [
            json!("text"),
            json!({ "instructions": "x" }),
            json!({ "type": "noul" }),
            json!({ "type": "noul", "instructions": " " }),
            json!({ "type": "noul", "instructions": "x", "threshold": 2 }),
            json!({ "type": "yesno", "instructions": "x" }),
            json!({ "type": "score", "instructions": "x", "criteria": ["one"] }),
            json!({ "type": "score", "instructions": "x", "criteria": ["one", ""] }),
            json!({ "type": "score", "instructions": "x", "criteria": { "a": "b" } }),
        ] {
            assert!(resolve(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn inputs_are_formatted() {
        let format = |v: Value, max| format_input(&from_json(v), max);
        assert_eq!(format(json!("olá mundo"), Some(3)).unwrap(), "olá");
        assert_eq!(
            format(json!({ "a": [1, true] }), None).unwrap(),
            r#"{"a":[1,true]}"#
        );
        assert!(format(json!(null), None).is_err());
        assert!(format(json!("  "), None).is_err());
    }

    #[test]
    fn answers_are_normalized() {
        let questions: BTreeMap<_, _> = [
            (
                "paid",
                json!({ "type": "noul", "instructions": "x", "threshold": 0.9 }),
            ),
            (
                "kind",
                json!({ "type": "choice", "instructions": "x", "criteria": ["a", "b"] }),
            ),
            (
                "risk",
                json!({ "type": "score", "instructions": "x", "criteria": ["low", "high"] }),
            ),
        ]
        .into_iter()
        .map(|(id, spec)| (id.to_owned(), resolve(spec).unwrap()))
        .collect();
        // Confidences left out are derived from the probabilities.
        let response = json!({
            "answers": {
                "paid": { "type": "noul", "noul": 0.25 },
                "kind": { "type": "choice", "choice": "b", "probabilities": { "a": 0.4, "b": 0.6 } },
                "risk": { "type": "score", "score": 0.1, "probabilities": { "0": 0.9, "1": 0.1 },
                          "confidence": 0.95, "legend": { "0": "low", "1": "high" } },
            },
            "usage": { "total_input_tokens": 100, "total_output_tokens": 0, "total_tokens": 100 },
        });
        let parsed = parse_decision_response(&response, &questions, "m", Some(0.6)).unwrap();
        assert!(parsed.min_confidence_met);
        assert_eq!(
            serde_json::to_value(&parsed.output).unwrap(),
            json!({
                "answers": {
                    "paid": { "type": "noul", "answer": false, "probability": 0.25, "confidence": 0.75 },
                    "kind": { "type": "choice", "choice": "b", "probabilities": { "a": 0.4, "b": 0.6 }, "confidence": 0.6 },
                    "risk": { "type": "score", "score": 0.1, "probabilities": { "0": 0.9, "1": 0.1 }, "confidence": 0.95 },
                },
                "lowest_confidence": 0.6,
                "min_confidence_met": true,
                "model": "m",
                "usage": { "input_tokens": 100, "output_tokens": 0 },
            })
        );
        for bad in [
            json!({}),
            json!({ "answers": { "paid": { "noul": 0.5 } } }),
            json!({ "answers": { "paid": {}, "kind": {}, "risk": {} } }),
        ] {
            assert!(parse_decision_response(&bad, &questions, "m", None).is_err());
        }
        let blocked = json!({ "answers": {}, "prompt_feedback": { "block_reason": "safety" } });
        assert!(block_reason(&blocked).unwrap().contains("safety"));
        let blocked_camel = json!({ "promptFeedback": { "blockReason": "SAFETY", "blockReasonMessage": "blocked" } });
        assert!(block_reason(&blocked_camel).unwrap().contains("blocked"));
        for not_blocked in [
            json!({ "prompt_feedback": { "block_reason": "" } }),
            json!({ "prompt_feedback": { "block_reason": "BLOCK_REASON_UNSPECIFIED" } }),
            json!({ "promptFeedback": { "blockReason": "NONE" } }),
        ] {
            assert!(block_reason(&not_blocked).is_none(), "{not_blocked}");
        }
        assert!(block_reason(&response).is_none());
    }
}
