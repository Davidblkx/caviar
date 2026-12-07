//! Human-in-the-loop nodes: `await_validation`, `await_input`, `file_upload`.
//!
//! Each pauses the job with a [`UserPromptSpec`] on its first run and continues when the
//! person responds (the engine reruns the node with `ctx.resume_payload`). An invalid
//! response asks again, showing the problem in the prompt's `details.error`.
//!
//! Resume payloads:
//! - `await_validation`: `{ "approved": bool, "note"?: string }`
//! - `await_input`: `{ "values": { field: value } }` or `{ "cancelled": true }`
//! - `file_upload`: `{ "files": [{ "filename", "rel_path", "size_bytes" }] }` (files already
//!   saved in the job workspace) or `{ "cancelled": true }`

use std::collections::HashSet;

use async_trait::async_trait;
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType as T, NodeOutcome,
    PromptFieldType, PromptInputField, PromptLink, UserPromptKind, UserPromptSpec,
};
use rr_value::RRValue;
use serde::Deserialize;

use crate::util::{decode, map, opt, opt_bool, req_str, try_node};

fn out(name: &str, value_type: T, description: &str) -> NodeField {
    NodeField::required(name, value_type, description)
}

fn links(input: &RRValue) -> Result<Vec<PromptLink>, String> {
    opt(input, "links").map_or(Ok(Vec::new()), |v| decode("links", v))
}

fn base_prompt(kind: UserPromptKind, input: &RRValue) -> Result<UserPromptSpec, String> {
    Ok(UserPromptSpec {
        kind,
        title: req_str(input, "title")?.to_owned(),
        message: req_str(input, "message")?.to_owned(),
        links: links(input)?,
        fields: Vec::new(),
        accepted_extensions: Vec::new(),
        allow_multiple_files: false,
        details: opt(input, "details").cloned(),
    })
}

/// Asks again, explaining why the previous response was rejected.
fn ask_again(mut prompt: UserPromptSpec, error: String) -> NodeOutcome {
    let mut details = match prompt.details.take() {
        Some(d) if d.is_map() => d,
        Some(other) => map([("previous_details", other)]),
        None => RRValue::empty_map(),
    };
    if let Some(m) = details.as_map_mut() {
        m.insert("error".into(), RRValue::from(error));
    }
    prompt.details = Some(details);
    NodeOutcome::WaitUser { prompt }
}

fn is_cancelled(payload: &RRValue) -> bool {
    matches!(payload.get("cancelled"), Some(RRValue::Bool(true)))
}

fn common_inputs() -> Vec<NodeField> {
    vec![
        NodeField::required("title", T::String, "Prompt title"),
        NodeField::required("message", T::String, "What the person should do"),
        NodeField::optional("links", T::Array, "Helpful links: [{ label, url }]"),
    ]
}

// ======================================================================= await_validation

/// Approve / reject decision.
pub struct AwaitValidation;

#[async_trait]
impl Node for AwaitValidation {
    fn key(&self) -> &'static str {
        "await_validation"
    }
    fn name(&self) -> &'static str {
        "Await validation"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Human
    }
    fn description(&self) -> &'static str {
        "Pauses until a person approves or rejects, with an optional note."
    }
    fn inputs(&self) -> Vec<NodeField> {
        let mut inputs = common_inputs();
        inputs.push(NodeField::optional(
            "details",
            T::Any,
            "Data shown to the person",
        ));
        inputs
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let output = || {
            vec![
                out("approved", T::Bool, "The decision"),
                out("note", T::String, "Optional note"),
            ]
        };
        vec![
            NodeBranch::new("approved", "Approved", "The person approved").with_output(output()),
            NodeBranch::new("rejected", "Rejected", "The person rejected").with_output(output()),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let prompt = try_node!(base_prompt(UserPromptKind::Validation, &input));
        let Some(payload) = &ctx.resume_payload else {
            return NodeOutcome::WaitUser { prompt };
        };
        let approved = match payload.get("approved") {
            Some(RRValue::Bool(b)) => *b,
            _ => return ask_again(prompt, "`approved` must be true or false".into()),
        };
        let note = payload
            .get("note")
            .and_then(RRValue::as_str)
            .unwrap_or_default()
            .to_owned();
        let branch = if approved { "approved" } else { "rejected" };
        NodeOutcome::next(
            branch,
            map([
                ("approved", RRValue::Bool(approved)),
                ("note", RRValue::from(note)),
            ]),
        )
    }
}

// ======================================================================= await_input

fn input_fields(input: &RRValue) -> Result<Vec<PromptInputField>, String> {
    let fields: Vec<PromptInputField> = decode(
        "fields",
        opt(input, "fields").ok_or_else(|| "`fields` is required".to_owned())?,
    )?;
    if fields.is_empty() {
        return Err("`fields` must not be empty".into());
    }
    let mut names = HashSet::new();
    for field in &fields {
        if field.name.trim().is_empty() || !names.insert(field.name.as_str()) {
            return Err(format!(
                "field names must be unique and non-empty (`{}`)",
                field.name
            ));
        }
        if field.field_type == PromptFieldType::Select && field.options.is_empty() {
            return Err(format!("select field `{}` needs options", field.name));
        }
    }
    Ok(fields)
}

/// Coerces a submitted value to the field's type.
fn coerce(field: &PromptInputField, value: &RRValue) -> Result<RRValue, String> {
    let bad = || format!("`{}` must be a {:?} value", field.name, field.field_type).to_lowercase();
    match field.field_type {
        PromptFieldType::Text => match value {
            RRValue::String(_) => Ok(value.clone()),
            RRValue::Int(_) | RRValue::Float(_) | RRValue::Bool(_) => {
                Ok(RRValue::from(value.to_text().to_string()))
            }
            _ => Err(bad()),
        },
        PromptFieldType::Number => match value {
            RRValue::Int(_) | RRValue::Float(_) => Ok(value.clone()),
            RRValue::String(s) => {
                let s = s.trim();
                if let Ok(i) = s.parse::<i64>() {
                    Ok(RRValue::from(i))
                } else {
                    s.parse::<f64>()
                        .ok()
                        .and_then(|f| RRValue::try_from(f).ok())
                        .ok_or_else(bad)
                }
            }
            _ => Err(bad()),
        },
        PromptFieldType::Bool => match value {
            RRValue::Bool(_) => Ok(value.clone()),
            RRValue::String(s) if s.as_ref() == "true" => Ok(RRValue::Bool(true)),
            RRValue::String(s) if s.as_ref() == "false" => Ok(RRValue::Bool(false)),
            _ => Err(bad()),
        },
        PromptFieldType::Select => match value.as_str() {
            Some(choice) if field.options.iter().any(|o| o == choice) => Ok(value.clone()),
            _ => Err(format!(
                "`{}` must be one of: {}",
                field.name,
                field.options.join(", ")
            )),
        },
    }
}

fn collect_values(fields: &[PromptInputField], payload: &RRValue) -> Result<RRValue, String> {
    let submitted = payload.get("values").unwrap_or(payload);
    let mut values = RRValue::empty_map();
    for field in fields {
        let raw = submitted
            .get(&field.name)
            .filter(|v| !v.is_none() && !matches!(v, RRValue::String(s) if s.trim().is_empty()))
            .or(field.default.as_ref());
        let value = match raw {
            Some(raw) => coerce(field, raw)?,
            None if field.required => return Err(format!("`{}` is required", field.name)),
            None => RRValue::None,
        };
        if let Some(m) = values.as_map_mut() {
            m.insert(field.name.clone(), value);
        }
    }
    Ok(values)
}

/// A small form.
pub struct AwaitInput;

#[async_trait]
impl Node for AwaitInput {
    fn key(&self) -> &'static str {
        "await_input"
    }
    fn name(&self) -> &'static str {
        "Await input"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Human
    }
    fn description(&self) -> &'static str {
        "Pauses until a person fills in a form (text, number, bool or select fields). Outputs \
         the typed values by field name."
    }
    fn inputs(&self) -> Vec<NodeField> {
        let mut inputs = common_inputs();
        inputs.push(NodeField::required(
            "fields",
            T::Array,
            "Form fields: [{ name, label, field_type, required, options? }]",
        ));
        inputs
    }
    fn branches(&self, configured_input: &RRValue) -> Vec<NodeBranch> {
        let output = input_fields(configured_input)
            .unwrap_or_default()
            .into_iter()
            .map(|f| {
                let value_type = match f.field_type {
                    PromptFieldType::Number => T::Float,
                    PromptFieldType::Bool => T::Bool,
                    PromptFieldType::Text | PromptFieldType::Select => T::String,
                };
                NodeField {
                    required: f.required,
                    ..NodeField::optional(&f.name, value_type, &f.label)
                }
            })
            .collect();
        vec![
            NodeBranch::new("submitted", "Submitted", "The form was submitted").with_output(output),
            NodeBranch::new("cancelled", "Cancelled", "The person cancelled"),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let fields = try_node!(input_fields(&input));
        let mut prompt = try_node!(base_prompt(UserPromptKind::Input, &input));
        prompt.fields = fields.clone();
        let Some(payload) = &ctx.resume_payload else {
            return NodeOutcome::WaitUser { prompt };
        };
        if is_cancelled(payload) {
            return NodeOutcome::next("cancelled", RRValue::empty_map());
        }
        match collect_values(&fields, payload) {
            Ok(values) => NodeOutcome::next("submitted", values),
            Err(error) => ask_again(prompt, error),
        }
    }
}

// ======================================================================= file_upload

#[derive(Debug, Deserialize)]
struct UploadedFile {
    filename: String,
    rel_path: String,
    size_bytes: u64,
}

fn normalize_extensions(input: &RRValue) -> Result<Vec<String>, String> {
    let raw: Vec<String> = opt(input, "accepted_extensions")
        .map_or(Ok(Vec::new()), |v| decode("accepted_extensions", v))?;
    Ok(raw
        .into_iter()
        .map(|e| {
            let e = e.trim().to_lowercase();
            if e.starts_with('.') {
                e
            } else {
                format!(".{e}")
            }
        })
        .collect())
}

/// Asks a person to upload files into the job workspace.
pub struct FileUpload;

#[async_trait]
impl Node for FileUpload {
    fn key(&self) -> &'static str {
        "file_upload"
    }
    fn name(&self) -> &'static str {
        "File upload"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Human
    }
    fn description(&self) -> &'static str {
        "Pauses until a person uploads files (e.g. a PDF invoice or bank CSV) into the job \
         workspace. Outputs the uploaded files."
    }
    fn inputs(&self) -> Vec<NodeField> {
        let mut inputs = common_inputs();
        inputs.push(NodeField::optional(
            "accepted_extensions",
            T::Array,
            "Allowed extensions, e.g. [\".pdf\", \".csv\"] (any if empty)",
        ));
        inputs.push(
            NodeField::optional("allow_multiple", T::Bool, "Accept more than one file")
                .with_default(false),
        );
        inputs
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("uploaded", "Uploaded", "Files were uploaded").with_output(vec![out(
                "files",
                T::Array,
                "[{ filename, rel_path, size_bytes }]",
            )]),
            NodeBranch::new("cancelled", "Cancelled", "The person cancelled"),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let extensions = try_node!(normalize_extensions(&input));
        let allow_multiple = try_node!(opt_bool(&input, "allow_multiple", false));
        let mut prompt = try_node!(base_prompt(UserPromptKind::FileUpload, &input));
        prompt.accepted_extensions = extensions.clone();
        prompt.allow_multiple_files = allow_multiple;
        let Some(payload) = &ctx.resume_payload else {
            return NodeOutcome::WaitUser { prompt };
        };
        if is_cancelled(payload) {
            return NodeOutcome::next("cancelled", RRValue::empty_map());
        }
        let files: Vec<UploadedFile> = match payload.get("files").map(|f| decode("files", f)) {
            Some(Ok(files)) => files,
            Some(Err(e)) => return ask_again(prompt, e),
            None => return ask_again(prompt, "no files were uploaded".into()),
        };
        if files.is_empty() {
            return ask_again(prompt, "no files were uploaded".into());
        }
        if files.len() > 1 && !allow_multiple {
            return ask_again(prompt, "only one file may be uploaded".into());
        }
        let mut out_files = Vec::new();
        for file in &files {
            let lower = file.filename.to_lowercase();
            if !extensions.is_empty() && !extensions.iter().any(|e| lower.ends_with(e)) {
                return ask_again(
                    prompt,
                    format!(
                        "`{}` is not an accepted file type ({})",
                        file.filename,
                        extensions.join(", ")
                    ),
                );
            }
            match ctx.workspace.resolve_safe(&file.rel_path) {
                Ok(path) if path.is_file() => {}
                _ => {
                    return ask_again(
                        prompt,
                        format!("`{}` is not in the job workspace", file.rel_path),
                    );
                }
            }
            out_files.push(map([
                ("filename", RRValue::from(file.filename.as_str())),
                ("rel_path", RRValue::from(file.rel_path.as_str())),
                ("size_bytes", RRValue::from(file.size_bytes as i64)),
            ]));
        }
        NodeOutcome::next("uploaded", map([("files", RRValue::Array(out_files))]))
    }
}
