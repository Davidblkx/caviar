//! Complex Types (structs and enums): validation, cycle detection, the JSON Schema compiler
//! and conversion to `await_input` form fields.
//!
//! Types are global (shared by every workflow) or local to one workflow. Global types only
//! refer to global types; a workflow's local types may refer to both. Structs may nest other structs through
//! `struct` fields and use enums through `enum_ref` fields, directly or as array items.
//! References must exist and must never form
//! a cycle, so every type compiles to a finite, self-contained JSON Schema (usable as an
//! LLM structured-output schema such as Gemini's `responseJsonSchema`).

use std::collections::{HashMap, HashSet};

use caviar_protocol::sse::SseEvent;
use caviar_protocol::types::{
    BatchCreateTypesRequest, CustomTypeDto, CustomTypeInput, CustomTypeKind, EnumOptionSpec,
    TypeFieldKind, TypeFieldSpec, TypeListQuery,
};
use caviar_storage::custom_types as db;
use caviar_storage::{SqlitePool, StorageError, begin_write, time, type_folders, workflows};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::domain::DomainError;
use crate::node::{PromptFieldType, PromptInputField};
use crate::sse::SseHub;

/// `domain.changed` name broadcast when types change.
pub const DOMAIN: &str = "types";
/// Longest type name.
pub const MAX_NAME_LEN: usize = type_folders::MAX_TYPE_NAME_LEN;
/// Deepest nesting the schema compiler follows (cycles are rejected before that).
pub const MAX_SCHEMA_DEPTH: usize = 16;
/// Most types one batch may create.
pub const MAX_BATCH_LEN: usize = 64;

type Res<T> = Result<T, DomainError>;

fn invalid(message: impl Into<String>) -> DomainError {
    DomainError::Invalid(message.into())
}

/// How type names are compared.
fn type_name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Type names are unique within their folder or workflow, ignoring case.
fn check_name_is_free(
    id: Uuid,
    name: &str,
    workflow_id: Option<Uuid>,
    folder_id: Option<Uuid>,
    types: &[CustomTypeDto],
) -> Res<()> {
    let wanted = type_name_key(name);
    match types.iter().find(|t| {
        t.id != id
            && (t.workflow_id, t.folder_id) == (workflow_id, folder_id)
            && type_name_key(&t.name) == wanted
    }) {
        Some(other) => Err(DomainError::Conflict(format!(
            "a type named `{}` already exists in this {}",
            other.name,
            if workflow_id.is_some() {
                "workflow"
            } else {
                "folder"
            }
        ))),
        None => Ok(()),
    }
}

async fn check_folder_exists(
    conn: &mut sqlx::SqliteConnection,
    folder_id: Option<Uuid>,
) -> Res<()> {
    if let Some(id) = folder_id
        && !type_folders::exists_in(conn, id).await?
    {
        return Err(invalid(format!(
            "`folder_id` refers to unknown folder {id}"
        )));
    }
    Ok(())
}

async fn check_workflow_exists(
    conn: &mut sqlx::SqliteConnection,
    workflow_id: Option<Uuid>,
) -> Res<()> {
    if let Some(id) = workflow_id
        && workflows::get_in(conn, id).await?.is_none()
    {
        return Err(invalid(format!(
            "`workflow_id` refers to unknown workflow {id}"
        )));
    }
    Ok(())
}

fn is_type_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_NAME_LEN
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn is_field_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The type a field kind refers to (through arrays, too) and the kind that type must have.
fn referenced_type(kind: &TypeFieldKind) -> Option<(Uuid, CustomTypeKind)> {
    match kind {
        TypeFieldKind::Struct { type_id } => Some((*type_id, CustomTypeKind::Struct)),
        TypeFieldKind::EnumRef { type_id } => Some((*type_id, CustomTypeKind::Enum)),
        TypeFieldKind::Array { items } => referenced_type(items),
        _ => None,
    }
}

fn references(fields: &[TypeFieldSpec]) -> impl Iterator<Item = Uuid> + '_ {
    fields
        .iter()
        .filter_map(|f| referenced_type(&f.field_type))
        .map(|(id, _)| id)
}

/// `a struct type` / `an enum type`.
fn kind_name(kind: CustomTypeKind) -> &'static str {
    match kind {
        CustomTypeKind::Struct => "a struct type",
        CustomTypeKind::Enum => "an enum type",
    }
}

fn expect_kind(what: &str, ty: &CustomTypeDto, expected: CustomTypeKind) -> Res<()> {
    if ty.kind == expected {
        return Ok(());
    }
    Err(invalid(format!(
        "{what} expects {}, but `{}` is {}",
        kind_name(expected),
        ty.name,
        kind_name(ty.kind)
    )))
}

/// A workflow (`None` = no workflow) only sees global types and its own.
fn check_visible(what: &str, ty: &CustomTypeDto, workflow_id: Option<Uuid>) -> Res<()> {
    match (ty.workflow_id, workflow_id) {
        (None, _) => Ok(()),
        (Some(owner), Some(id)) if owner == id => Ok(()),
        (Some(_), Some(_)) => Err(invalid(format!(
            "{what} refers to type `{}`, which is local to a different workflow",
            ty.name
        ))),
        (Some(_), None) => Err(invalid(format!(
            "{what} refers to type `{}`, which is local to a workflow, from a global type",
            ty.name
        ))),
    }
}

/// A field may only refer to an existing type of the right kind that `owner` (the workflow
/// of the type the field belongs to) can see. `label` names the field.
fn check_reference(
    owner: Option<Uuid>,
    label: &str,
    kind: &TypeFieldKind,
    by_id: &HashMap<Uuid, &CustomTypeDto>,
) -> Res<()> {
    let Some((type_id, expected)) = referenced_type(kind) else {
        return Ok(());
    };
    let target = by_id
        .get(&type_id)
        .ok_or_else(|| invalid(format!("field `{label}` refers to unknown type {type_id}")))?;
    let what = format!("field `{label}`");
    expect_kind(&what, target, expected)?;
    check_visible(&what, target, owner)
}

/// Trims names and descriptions; checks names, fields and options. References and cycles
/// need the other types: see [`validate_custom_type`].
fn clean(input: CustomTypeInput) -> Res<CustomTypeInput> {
    let name = input.name.trim().to_owned();
    if !is_type_name(&name) {
        return Err(invalid(format!(
            "type name `{name}` must be 1–{MAX_NAME_LEN} letters, digits, `_` or `-`"
        )));
    }
    if input.workflow_id.is_some() && input.folder_id.is_some() {
        return Err(invalid("workflow-local types cannot belong to a folder"));
    }
    // Only what belongs to the kind is kept.
    let (fields, enum_values) = match input.kind {
        CustomTypeKind::Struct => (clean_fields(input.fields)?, Vec::new()),
        CustomTypeKind::Enum => (Vec::new(), clean_options(input.enum_values)?),
    };
    Ok(CustomTypeInput {
        name,
        description: input.description.trim().to_owned(),
        kind: input.kind,
        fields,
        enum_values,
        folder_id: input.folder_id,
        workflow_id: input.workflow_id,
    })
}

fn clean_options(options: Vec<EnumOptionSpec>) -> Res<Vec<EnumOptionSpec>> {
    if options.is_empty() {
        return Err(invalid("an enum type needs at least one option"));
    }
    let mut seen = HashSet::new();
    let mut cleaned = Vec::with_capacity(options.len());
    for option in options {
        let value = option.value.trim().to_owned();
        if value.is_empty() {
            return Err(invalid("an enum option has an empty value"));
        }
        if !seen.insert(value.clone()) {
            return Err(invalid(format!("option `{value}` is listed twice")));
        }
        cleaned.push(EnumOptionSpec {
            value,
            description: option.description.trim().to_owned(),
        });
    }
    Ok(cleaned)
}

fn clean_fields(input: Vec<TypeFieldSpec>) -> Res<Vec<TypeFieldSpec>> {
    if input.is_empty() {
        return Err(invalid("a struct type needs at least one field"));
    }
    let mut seen = HashSet::new();
    let mut fields = Vec::with_capacity(input.len());
    for field in input {
        let field_name = field.name.trim().to_owned();
        if !is_field_name(&field_name) {
            return Err(invalid(format!(
                "field name `{field_name}` must match [a-zA-Z_][a-zA-Z0-9_]*"
            )));
        }
        if !seen.insert(field_name.clone()) {
            return Err(invalid(format!("field `{field_name}` is defined twice")));
        }
        check_kind(&field_name, &field.field_type)?;
        fields.push(TypeFieldSpec {
            name: field_name,
            description: field.description.trim().to_owned(),
            ..field
        });
    }
    Ok(fields)
}

fn check_kind(field: &str, kind: &TypeFieldKind) -> Res<()> {
    match kind {
        TypeFieldKind::Enum { values } => {
            if values.is_empty() {
                return Err(invalid(format!(
                    "enum field `{field}` needs at least one value"
                )));
            }
            let mut seen = HashSet::new();
            for value in values {
                if value.trim().is_empty() {
                    return Err(invalid(format!("enum field `{field}` has an empty value")));
                }
                if !seen.insert(value) {
                    return Err(invalid(format!(
                        "enum field `{field}` lists `{value}` twice"
                    )));
                }
            }
            Ok(())
        }
        TypeFieldKind::Array { items } => check_kind(field, items),
        _ => Ok(()),
    }
}

/// Checks a type against all the others: unique name in its folder or workflow, references to
/// existing types of the right kind and scope, and no reference cycle. `types` holds every stored type; `candidate` replaces the stored one
/// with the same id (or is new).
pub fn validate_custom_type(candidate: &CustomTypeDto, types: &[CustomTypeDto]) -> Res<()> {
    check_name_is_free(
        candidate.id,
        &candidate.name,
        candidate.workflow_id,
        candidate.folder_id,
        types,
    )?;
    let mut by_id: HashMap<Uuid, &CustomTypeDto> = types.iter().map(|t| (t.id, t)).collect();
    by_id.insert(candidate.id, candidate);
    for field in &candidate.fields {
        check_reference(
            candidate.workflow_id,
            &field.name,
            &field.field_type,
            &by_id,
        )?;
    }
    // Stored types are acyclic, so any new cycle goes through the candidate.
    if let Some(path) = find_cycle(candidate.id, &by_id) {
        return Err(invalid(format!(
            "types cannot contain themselves: {}",
            path.join(" → ")
        )));
    }
    Ok(())
}

/// Checks a batch of new types against the stored ones and each other: names unique
/// in their folder or workflow (within the batch and against stored types), every reference known and no cycle.
pub fn validate_batch(batch: &[CustomTypeDto], existing: &[CustomTypeDto]) -> Res<()> {
    let mut names = HashSet::new();
    for ty in batch {
        if !names.insert((ty.workflow_id, ty.folder_id, type_name_key(&ty.name))) {
            return Err(DomainError::Conflict(format!(
                "duplicate type name `{}` in batch",
                ty.name
            )));
        }
        check_name_is_free(ty.id, &ty.name, ty.workflow_id, ty.folder_id, existing)?;
    }
    let by_id: HashMap<Uuid, &CustomTypeDto> =
        existing.iter().chain(batch).map(|t| (t.id, t)).collect();
    for ty in batch {
        for field in &ty.fields {
            let label = format!("{}.{}", ty.name, field.name);
            check_reference(ty.workflow_id, &label, &field.field_type, &by_id)?;
        }
    }
    // Stored types are acyclic, so any new cycle goes through a batch type.
    for ty in batch {
        if let Some(path) = find_cycle(ty.id, &by_id) {
            return Err(invalid(format!(
                "types cannot contain themselves: {}",
                path.join(" → ")
            )));
        }
    }
    Ok(())
}

/// Replaces type references found in `ids` (through arrays, too).
fn remap_kind(kind: &mut TypeFieldKind, ids: &HashMap<Uuid, Uuid>) {
    match kind {
        TypeFieldKind::Struct { type_id } | TypeFieldKind::EnumRef { type_id } => {
            if let Some(new_id) = ids.get(type_id) {
                *type_id = *new_id;
            }
        }
        TypeFieldKind::Array { items } => remap_kind(items, ids),
        _ => {}
    }
}

/// Copies the local types of workflow `from` to workflow `to`, usable inside a caller's
/// transaction. References between them point to the copies; global types stay shared.
/// Returns old id → new id. The caller calls [`CustomTypeService::notify_changed`].
pub async fn copy_local_types(
    conn: &mut sqlx::SqliteConnection,
    from: Uuid,
    to: Uuid,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<HashMap<Uuid, Uuid>, StorageError> {
    let types = db::list_for_workflow(conn, from, true).await?;
    let ids: HashMap<Uuid, Uuid> = types.iter().map(|t| (t.id, Uuid::now_v7())).collect();
    for ty in types {
        let mut input = CustomTypeInput {
            name: ty.name,
            description: ty.description,
            kind: ty.kind,
            fields: ty.fields,
            enum_values: ty.enum_values,
            folder_id: None,
            workflow_id: Some(to),
        };
        for field in &mut input.fields {
            remap_kind(&mut field.field_type, &ids);
        }
        db::create(conn, ids[&ty.id], &input, now).await?;
    }
    Ok(ids)
}

/// Names along a reference cycle reachable from `start` (e.g. `A → B → A`), if any.
fn find_cycle(start: Uuid, by_id: &HashMap<Uuid, &CustomTypeDto>) -> Option<Vec<String>> {
    fn visit(
        id: Uuid,
        by_id: &HashMap<Uuid, &CustomTypeDto>,
        path: &mut Vec<Uuid>,
        done: &mut HashSet<Uuid>,
    ) -> Option<Vec<Uuid>> {
        if let Some(pos) = path.iter().position(|p| *p == id) {
            let mut cycle = path[pos..].to_vec();
            cycle.push(id);
            return Some(cycle);
        }
        if !done.insert(id) {
            return None;
        }
        let ty = by_id.get(&id)?;
        path.push(id);
        for next in references(&ty.fields) {
            if let Some(cycle) = visit(next, by_id, path, done) {
                return Some(cycle);
            }
        }
        path.pop();
        None
    }
    let cycle = visit(start, by_id, &mut Vec::new(), &mut HashSet::new())?;
    Some(
        cycle
            .into_iter()
            .map(|id| {
                by_id
                    .get(&id)
                    .map_or_else(|| id.to_string(), |t| t.name.clone())
            })
            .collect(),
    )
}

/// Compiles a type into a self-contained JSON Schema: nested types are inlined, objects
/// list `required` fields and forbid other properties, enums are strings restricted to
/// their option values, and descriptions are kept.
pub fn compile_type_to_json_schema(
    root_id: Uuid,
    types_by_id: &HashMap<Uuid, CustomTypeDto>,
) -> Res<Value> {
    compile_type(root_id, types_by_id, 0)
}

fn compile_type(id: Uuid, types: &HashMap<Uuid, CustomTypeDto>, depth: usize) -> Res<Value> {
    if depth > MAX_SCHEMA_DEPTH {
        return Err(invalid(format!(
            "types are nested more than {MAX_SCHEMA_DEPTH} levels deep"
        )));
    }
    let ty = types
        .get(&id)
        .ok_or_else(|| invalid(format!("unknown type {id}")))?;
    let mut schema = match ty.kind {
        CustomTypeKind::Struct => compile_fields(ty, types, depth)?,
        CustomTypeKind::Enum => json!({ "type": "string", "enum": option_values(ty) }),
    };
    if !ty.description.is_empty() {
        schema["description"] = json!(ty.description);
    }
    Ok(schema)
}

fn option_values(ty: &CustomTypeDto) -> Vec<String> {
    ty.enum_values.iter().map(|o| o.value.clone()).collect()
}

fn compile_fields(
    ty: &CustomTypeDto,
    types: &HashMap<Uuid, CustomTypeDto>,
    depth: usize,
) -> Res<Value> {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for field in &ty.fields {
        let mut schema = compile_kind(&field.field_type, types, depth)?;
        if !field.description.is_empty() {
            schema["description"] = json!(field.description);
        }
        properties.insert(field.name.clone(), schema);
        if field.required {
            required.push(json!(field.name));
        }
    }
    Ok(json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    }))
}

fn compile_kind(
    kind: &TypeFieldKind,
    types: &HashMap<Uuid, CustomTypeDto>,
    depth: usize,
) -> Res<Value> {
    Ok(match kind {
        TypeFieldKind::String => json!({ "type": "string" }),
        TypeFieldKind::Integer => json!({ "type": "integer" }),
        TypeFieldKind::Number => json!({ "type": "number" }),
        TypeFieldKind::Boolean => json!({ "type": "boolean" }),
        TypeFieldKind::Enum { values } => json!({ "type": "string", "enum": values }),
        TypeFieldKind::Array { items } => {
            json!({ "type": "array", "items": compile_kind(items, types, depth)? })
        }
        TypeFieldKind::Struct { type_id } | TypeFieldKind::EnumRef { type_id } => {
            compile_type(*type_id, types, depth + 1)?
        }
    })
}

/// `"due_date"` → `"Due date"`.
fn label_of(name: &str) -> String {
    let spaced = name.replace('_', " ");
    let spaced = spaced.trim();
    let mut chars = spaced.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => name.to_owned(),
    }
}

/// `await_input` form fields for a type's top-level scalar and enum fields (arrays and
/// nested structs have no form control and are skipped).
pub fn to_prompt_input_fields(
    ty: &CustomTypeDto,
    types_by_id: &HashMap<Uuid, CustomTypeDto>,
) -> Vec<PromptInputField> {
    ty.fields
        .iter()
        .filter_map(|field| {
            let (field_type, options) = match &field.field_type {
                TypeFieldKind::String => (PromptFieldType::Text, Vec::new()),
                TypeFieldKind::Integer | TypeFieldKind::Number => {
                    (PromptFieldType::Number, Vec::new())
                }
                TypeFieldKind::Boolean => (PromptFieldType::Bool, Vec::new()),
                TypeFieldKind::Enum { values } => (PromptFieldType::Select, values.clone()),
                TypeFieldKind::EnumRef { type_id } => (
                    PromptFieldType::Select,
                    option_values(types_by_id.get(type_id)?),
                ),
                TypeFieldKind::Array { .. } | TypeFieldKind::Struct { .. } => return None,
            };
            Some(PromptInputField {
                name: field.name.clone(),
                label: label_of(&field.name),
                field_type,
                required: field.required,
                options,
                default: None,
            })
        })
        .collect()
}

/// CRUD for Complex Types, shared by the REST API and workflow nodes.
pub struct CustomTypeService {
    pool: SqlitePool,
    sse: SseHub,
}

impl std::fmt::Debug for CustomTypeService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CustomTypeService").finish_non_exhaustive()
    }
}

impl CustomTypeService {
    pub fn new(pool: SqlitePool, sse: SseHub) -> Self {
        Self { pool, sse }
    }

    /// Tells clients that types or their folders changed.
    pub fn notify_changed(&self) {
        self.sse.send(SseEvent::DomainChanged {
            domain: DOMAIN.into(),
        });
    }

    pub async fn list(&self) -> Res<Vec<CustomTypeDto>> {
        Ok(db::list(&mut *self.pool.acquire().await?).await?)
    }

    /// Global types, and/or the local types of one workflow.
    pub async fn list_filtered(&self, query: &TypeListQuery) -> Res<Vec<CustomTypeDto>> {
        let mut conn = self.pool.acquire().await?;
        Ok(match query.workflow_id {
            None => db::list_global(&mut conn).await?,
            Some(id) => db::list_for_workflow(&mut conn, id, query.local_only).await?,
        })
    }

    pub async fn get(&self, id: Uuid) -> Res<CustomTypeDto> {
        db::get(&mut *self.pool.acquire().await?, id)
            .await?
            .ok_or(DomainError::NotFound("type"))
    }

    /// A type that must be a struct. `what` names the setting that uses it in the error.
    pub async fn get_struct(&self, what: &str, id: Uuid) -> Res<CustomTypeDto> {
        self.get_of_kind(what, id, CustomTypeKind::Struct).await
    }

    /// The options of an enum type. `what` names the setting that uses it in the error.
    pub async fn get_enum_options(&self, what: &str, id: Uuid) -> Res<Vec<EnumOptionSpec>> {
        let ty = self.get_of_kind(what, id, CustomTypeKind::Enum).await?;
        Ok(ty.enum_values)
    }

    /// Like [`Self::get_enum_options`], for a type that `workflow_id` must be able to see.
    pub async fn get_enum_options_for_workflow(
        &self,
        what: &str,
        id: Uuid,
        workflow_id: Uuid,
    ) -> Res<Vec<EnumOptionSpec>> {
        let ty = self.get_of_kind(what, id, CustomTypeKind::Enum).await?;
        check_visible(what, &ty, Some(workflow_id))?;
        Ok(ty.enum_values)
    }

    async fn get_of_kind(&self, what: &str, id: Uuid, kind: CustomTypeKind) -> Res<CustomTypeDto> {
        let ty = match self.get(id).await {
            Err(DomainError::NotFound(_)) => {
                return Err(invalid(format!("{what} refers to unknown type {id}")));
            }
            other => other?,
        };
        expect_kind(what, &ty, kind)?;
        Ok(ty)
    }

    /// Every type by id, as [`compile_type_to_json_schema`] needs them.
    pub async fn types_by_id(&self) -> Res<HashMap<Uuid, CustomTypeDto>> {
        Ok(self.list().await?.into_iter().map(|t| (t.id, t)).collect())
    }

    /// The compiled JSON Schema of a type.
    pub async fn json_schema(&self, id: Uuid) -> Res<Value> {
        let types = self.types_by_id().await?;
        if !types.contains_key(&id) {
            return Err(DomainError::NotFound("type"));
        }
        compile_type_to_json_schema(id, &types)
    }

    /// Loads all types once, verifies `id` exists, is a struct and is global or local to
    /// `workflow_id`, and compiles its JSON Schema.
    pub async fn compile_struct_schema_for_workflow(
        &self,
        what: &str,
        id: Uuid,
        workflow_id: Uuid,
    ) -> Res<Value> {
        let types = self.types_by_id().await?;
        let Some(ty) = types.get(&id) else {
            return Err(invalid(format!("{what} refers to unknown type {id}")));
        };
        expect_kind(what, ty, CustomTypeKind::Struct)?;
        check_visible(what, ty, Some(workflow_id))?;
        compile_type_to_json_schema(id, &types)
    }

    pub async fn create(&self, input: CustomTypeInput) -> Res<CustomTypeDto> {
        let input = clean(input)?;
        let now = time::now();
        let id = Uuid::now_v7();
        let mut tx = begin_write(&self.pool).await?;
        check_folder_exists(&mut tx, input.folder_id).await?;
        check_workflow_exists(&mut tx, input.workflow_id).await?;
        let all = db::list(&mut tx).await?;
        validate_custom_type(&candidate(id, &input, now), &all)?;
        let dto = db::create(&mut tx, id, &input, now).await?;
        tx.commit().await?;
        self.notify_changed();
        Ok(dto)
    }

    /// Creates several types at once, in one transaction: items may nest each other by
    /// `client_id`, which is replaced by a fresh server id. Returns the created types in
    /// request order; nothing is stored when any item is rejected.
    pub async fn create_batch(&self, req: BatchCreateTypesRequest) -> Res<Vec<CustomTypeDto>> {
        if req.items.is_empty() {
            return Err(invalid("batch must contain at least one type"));
        }
        if req.items.len() > MAX_BATCH_LEN {
            return Err(invalid(format!(
                "batch may contain at most {MAX_BATCH_LEN} types"
            )));
        }
        let mut ids = HashMap::with_capacity(req.items.len());
        for item in &req.items {
            if ids.insert(item.client_id, Uuid::now_v7()).is_some() {
                return Err(invalid("duplicate client_id in batch"));
            }
        }
        let now = time::now();
        let mut batch = Vec::with_capacity(req.items.len());
        for item in req.items {
            let mut input = clean(item.input)?;
            for field in &mut input.fields {
                remap_kind(&mut field.field_type, &ids);
            }
            batch.push(candidate(ids[&item.client_id], &input, now));
        }
        let mut tx = begin_write(&self.pool).await?;
        let folders: HashSet<_> = batch.iter().map(|t| t.folder_id).collect();
        for folder_id in folders {
            check_folder_exists(&mut tx, folder_id).await?;
        }
        let owners: HashSet<_> = batch.iter().map(|t| t.workflow_id).collect();
        for workflow_id in owners {
            check_workflow_exists(&mut tx, workflow_id).await?;
        }
        let all = db::list(&mut tx).await?;
        validate_batch(&batch, &all)?;
        let mut created = Vec::with_capacity(batch.len());
        for ty in batch {
            let input = CustomTypeInput {
                name: ty.name,
                description: ty.description,
                kind: ty.kind,
                fields: ty.fields,
                enum_values: ty.enum_values,
                folder_id: ty.folder_id,
                workflow_id: ty.workflow_id,
            };
            created.push(db::create(&mut tx, ty.id, &input, now).await?);
        }
        tx.commit().await?;
        self.notify_changed();
        Ok(created)
    }

    /// Replaces a type. Workflows and other types keep referring to it by id, so its kind
    /// cannot change. Neither can its owner: a body that leaves `workflow_id` out is refused
    /// for a local type rather than making it global (see [`Self::promote_to_global`]).
    pub async fn update(&self, id: Uuid, input: CustomTypeInput) -> Res<CustomTypeDto> {
        let input = clean(input)?;
        let now = time::now();
        let mut tx = begin_write(&self.pool).await?;
        let all = db::list(&mut tx).await?;
        let current = all
            .iter()
            .find(|t| t.id == id)
            .ok_or(DomainError::NotFound("type"))?;
        if current.kind != input.kind {
            return Err(invalid(format!(
                "`{}` is {}; the kind of a type cannot change",
                current.name,
                kind_name(current.kind)
            )));
        }
        if current.workflow_id != input.workflow_id {
            return Err(invalid(
                "`workflow_id` of a type cannot change; promote a workflow-local type to make it global",
            ));
        }
        check_folder_exists(&mut tx, input.folder_id).await?;
        validate_custom_type(&candidate(id, &input, now), &all)?;
        let dto = db::update(&mut tx, id, &input, now)
            .await?
            .ok_or(DomainError::NotFound("type"))?;
        tx.commit().await?;
        self.notify_changed();
        Ok(dto)
    }

    /// Moves a type to a folder (`None` = root) without touching its contents.
    pub async fn move_folder(&self, id: Uuid, folder_id: Option<Uuid>) -> Res<CustomTypeDto> {
        let mut tx = begin_write(&self.pool).await?;
        let all = db::list(&mut tx).await?;
        let current = all
            .iter()
            .find(|t| t.id == id)
            .ok_or(DomainError::NotFound("type"))?;
        if current.workflow_id.is_some() {
            return Err(invalid(
                "workflow-local types cannot be moved into folders; promote the type to global first",
            ));
        }
        check_folder_exists(&mut tx, folder_id).await?;
        check_name_is_free(id, &current.name, None, folder_id, &all)?;
        db::set_folder(&mut tx, id, folder_id, time::now()).await?;
        let dto = db::get(&mut tx, id)
            .await?
            .ok_or(DomainError::NotFound("type"))?;
        tx.commit().await?;
        self.notify_changed();
        Ok(dto)
    }

    /// Makes a workflow-local type global, along with every local type it refers to (directly
    /// or not). Returns the promoted types, `id` first; nothing changes if any of their names
    /// is taken in the target folder.
    pub async fn promote_to_global(
        &self,
        id: Uuid,
        folder_id: Option<Uuid>,
    ) -> Res<Vec<CustomTypeDto>> {
        let mut tx = begin_write(&self.pool).await?;
        let all = db::list(&mut tx).await?;
        let by_id: HashMap<Uuid, &CustomTypeDto> = all.iter().map(|t| (t.id, t)).collect();
        let root = by_id.get(&id).ok_or(DomainError::NotFound("type"))?;
        if root.workflow_id.is_none() {
            return Err(invalid("type is already global"));
        }
        check_folder_exists(&mut tx, folder_id).await?;

        let mut promoted = vec![id];
        let mut next = 0;
        while let Some(ty) = promoted.get(next).and_then(|id| by_id.get(id)) {
            for target in references(&ty.fields) {
                let is_local = by_id.get(&target).is_some_and(|t| t.workflow_id.is_some());
                if is_local && !promoted.contains(&target) {
                    promoted.push(target);
                }
            }
            next += 1;
        }
        // They come from one workflow, so their names already differ from each other.
        for id in &promoted {
            check_name_is_free(*id, &by_id[id].name, None, folder_id, &all)?;
        }
        let now = time::now();
        let mut types = Vec::with_capacity(promoted.len());
        for id in promoted {
            db::set_scope(&mut tx, id, None, folder_id, now).await?;
            types.push(
                db::get(&mut tx, id)
                    .await?
                    .ok_or(DomainError::NotFound("type"))?,
            );
        }
        tx.commit().await?;
        self.notify_changed();
        Ok(types)
    }

    /// Deletes a type unless another type refers to it. Workflows using it as their input type
    /// lose that type.
    pub async fn delete(&self, id: Uuid) -> Res<()> {
        let mut tx = begin_write(&self.pool).await?;
        let all = db::list(&mut tx).await?;
        let users: Vec<&str> = all
            .iter()
            .filter(|t| t.id != id && references(&t.fields).any(|r| r == id))
            .map(|t| t.name.as_str())
            .collect();
        if !users.is_empty() {
            return Err(DomainError::Conflict(format!(
                "type is referenced by another type: {}",
                users.join(", ")
            )));
        }
        if !db::delete(&mut tx, id).await? {
            return Err(DomainError::NotFound("type"));
        }
        tx.commit().await?;
        self.notify_changed();
        Ok(())
    }
}

fn candidate(
    id: Uuid,
    input: &CustomTypeInput,
    now: chrono::DateTime<chrono::Utc>,
) -> CustomTypeDto {
    CustomTypeDto {
        id,
        name: input.name.clone(),
        description: input.description.clone(),
        kind: input.kind,
        fields: input.fields.clone(),
        enum_values: input.enum_values.clone(),
        folder_id: input.folder_id,
        workflow_id: input.workflow_id,
        created_at: now,
        updated_at: now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(name: &str, required: bool, field_type: TypeFieldKind) -> TypeFieldSpec {
        TypeFieldSpec {
            name: name.into(),
            description: String::new(),
            required,
            field_type,
        }
    }

    fn ty(name: &str, fields: Vec<TypeFieldSpec>) -> CustomTypeDto {
        candidate(
            Uuid::now_v7(),
            &CustomTypeInput {
                name: name.into(),
                description: String::new(),
                fields,
                ..Default::default()
            },
            time::now(),
        )
    }

    fn nest(type_id: Uuid) -> TypeFieldKind {
        TypeFieldKind::Struct { type_id }
    }

    fn input(name: &str, fields: Vec<TypeFieldSpec>) -> CustomTypeInput {
        CustomTypeInput {
            name: name.into(),
            description: String::new(),
            fields,
            ..Default::default()
        }
    }

    fn option(value: &str) -> EnumOptionSpec {
        EnumOptionSpec {
            value: value.into(),
            description: String::new(),
        }
    }

    fn enum_input(name: &str, values: &[&str]) -> CustomTypeInput {
        CustomTypeInput {
            name: name.into(),
            kind: CustomTypeKind::Enum,
            enum_values: values.iter().map(|v| option(v)).collect(),
            ..Default::default()
        }
    }

    fn enum_ty(name: &str, values: &[&str]) -> CustomTypeDto {
        candidate(Uuid::now_v7(), &enum_input(name, values), time::now())
    }

    fn pick(type_id: Uuid) -> TypeFieldKind {
        TypeFieldKind::EnumRef { type_id }
    }

    #[test]
    fn clean_checks_names_fields_and_enums() {
        let ok = clean(input(
            " Invoice-v2 ",
            vec![field(" total ", true, TypeFieldKind::Integer)],
        ))
        .unwrap();
        assert_eq!(
            (ok.name.as_str(), ok.fields[0].name.as_str()),
            ("Invoice-v2", "total")
        );

        let one = || vec![field("a", false, TypeFieldKind::String)];
        let bad = [
            input("", one()),
            input("has space", one()),
            input(&"x".repeat(MAX_NAME_LEN + 1), one()),
            input("NoFields", vec![]),
            input("T", vec![field("1st", false, TypeFieldKind::String)]),
            input("T", vec![field("a-b", false, TypeFieldKind::String)]),
            input(
                "T",
                vec![
                    field("a", false, TypeFieldKind::String),
                    field("a", false, TypeFieldKind::Integer),
                ],
            ),
            input(
                "T",
                vec![field("e", false, TypeFieldKind::Enum { values: vec![] })],
            ),
            input(
                "T",
                vec![field(
                    "e",
                    false,
                    TypeFieldKind::Enum {
                        values: vec!["x".into(), " ".into()],
                    },
                )],
            ),
            input(
                "T",
                vec![field(
                    "e",
                    false,
                    TypeFieldKind::Array {
                        items: Box::new(TypeFieldKind::Enum {
                            values: vec!["x".into(), "x".into()],
                        }),
                    },
                )],
            ),
        ];
        for case in bad {
            assert!(
                matches!(clean(case.clone()), Err(DomainError::Invalid(_))),
                "{case:?}"
            );
        }
    }

    #[test]
    fn references_must_exist_and_never_cycle() {
        let leaf = ty("Leaf", vec![field("x", false, TypeFieldKind::String)]);
        let mid = ty("Mid", vec![field("leaf", false, nest(leaf.id))]);
        let all = vec![leaf.clone(), mid.clone()];

        let unknown = ty("Bad", vec![field("x", false, nest(Uuid::now_v7()))]);
        assert!(matches!(
            validate_custom_type(&unknown, &all),
            Err(DomainError::Invalid(m)) if m.contains("unknown type")
        ));
        let dup = ty("Leaf", vec![field("x", false, TypeFieldKind::String)]);
        assert!(matches!(
            validate_custom_type(&dup, &all),
            Err(DomainError::Conflict(_))
        ));

        // A → A, directly and through an array.
        let mut selfish = leaf.clone();
        selfish.fields = vec![field(
            "kids",
            false,
            TypeFieldKind::Array {
                items: Box::new(nest(leaf.id)),
            },
        )];
        assert!(matches!(
            validate_custom_type(&selfish, &all),
            Err(DomainError::Invalid(m)) if m.contains("Leaf → Leaf")
        ));
        // Leaf → Mid → Leaf.
        let mut transitive = leaf.clone();
        transitive.fields = vec![field("mid", false, nest(mid.id))];
        assert!(matches!(
            validate_custom_type(&transitive, &all),
            Err(DomainError::Invalid(m)) if m.contains("Leaf → Mid → Leaf")
        ));
        // Two fields pointing at the same type is not a cycle.
        let diamond = ty(
            "Top",
            vec![
                field("a", false, nest(mid.id)),
                field("b", false, nest(leaf.id)),
            ],
        );
        validate_custom_type(&diamond, &all).unwrap();
    }

    #[test]
    fn batches_check_names_references_and_cycles() {
        let stored = ty("Stored", vec![field("x", false, TypeFieldKind::String)]);
        let existing = vec![stored.clone()];
        let leaf = ty("Leaf", vec![field("x", false, TypeFieldKind::String)]);
        let root = ty(
            "Root",
            vec![
                field(
                    "leaves",
                    false,
                    TypeFieldKind::Array {
                        items: Box::new(nest(leaf.id)),
                    },
                ),
                field("stored", false, nest(stored.id)),
            ],
        );
        validate_batch(&[root.clone(), leaf.clone()], &existing).unwrap();

        let dup = ty("Leaf", vec![field("y", false, TypeFieldKind::String)]);
        assert!(matches!(
            validate_batch(&[leaf.clone(), dup], &existing),
            Err(DomainError::Conflict(m)) if m.contains("in batch")
        ));
        let taken = ty("Stored", vec![field("y", false, TypeFieldKind::String)]);
        assert!(matches!(
            validate_batch(&[taken], &existing),
            Err(DomainError::Conflict(m)) if m.contains("already exists")
        ));
        let unknown = ty("Bad", vec![field("x", false, nest(Uuid::now_v7()))]);
        assert!(matches!(
            validate_batch(&[unknown], &existing),
            Err(DomainError::Invalid(m)) if m.contains("unknown type")
        ));

        // A → B → A and A → A inside the batch.
        let mut a = ty("A", vec![]);
        let b = ty("B", vec![field("a", false, nest(a.id))]);
        a.fields = vec![field("b", false, nest(b.id))];
        assert!(matches!(
            validate_batch(&[a.clone(), b], &existing),
            Err(DomainError::Invalid(m)) if m.contains("themselves")
        ));
        a.fields = vec![field("me", false, nest(a.id))];
        assert!(matches!(
            validate_batch(&[a], &existing),
            Err(DomainError::Invalid(m)) if m.contains("A → A")
        ));
    }

    #[test]
    fn names_are_unique_within_a_folder() {
        let (email, finance) = (Some(Uuid::now_v7()), Some(Uuid::now_v7()));
        let filed = |name: &str, folder_id| CustomTypeDto {
            folder_id,
            ..ty(name, vec![field("x", false, TypeFieldKind::String)])
        };
        let stored = [filed("result", email)];
        for folder_id in [finance, None] {
            let other = filed("result", folder_id);
            validate_custom_type(&other, &stored).unwrap();
            validate_batch(&[other], &stored).unwrap();
        }
        validate_batch(&[filed("a", finance), filed("a", None)], &stored).unwrap();

        let same = filed("Result", email);
        for result in [
            validate_custom_type(&same, &stored),
            validate_batch(std::slice::from_ref(&same), &stored),
            validate_batch(&[filed("a", finance), filed("A", finance)], &stored),
        ] {
            assert!(
                matches!(result, Err(DomainError::Conflict(_))),
                "{result:?}"
            );
        }
        // Changing only the case of its own name is fine.
        let renamed = CustomTypeDto {
            id: stored[0].id,
            ..same
        };
        validate_custom_type(&renamed, &stored).unwrap();
    }

    #[test]
    fn remaps_nested_references() {
        let (from, to, other) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        let ids = HashMap::from([(from, to)]);
        let mut kind = TypeFieldKind::Array {
            items: Box::new(TypeFieldKind::Array {
                items: Box::new(nest(from)),
            }),
        };
        remap_kind(&mut kind, &ids);
        assert_eq!(referenced_type(&kind), Some((to, CustomTypeKind::Struct)));
        let mut choice = pick(from);
        remap_kind(&mut choice, &ids);
        assert_eq!(choice, pick(to));
        let mut kept = nest(other);
        remap_kind(&mut kept, &ids);
        assert_eq!(kept, nest(other));
    }

    #[test]
    fn compiles_to_json_schema() {
        let mut line = ty(
            "Line",
            vec![
                field("label", true, TypeFieldKind::String),
                field("cents", true, TypeFieldKind::Integer),
            ],
        );
        line.description = "One invoice line".into();
        let mut provider = field("provider", true, TypeFieldKind::String);
        provider.description = "Who issued it".into();
        let invoice = ty(
            "Invoice",
            vec![
                provider,
                field("vat", false, TypeFieldKind::Number),
                field("paid", false, TypeFieldKind::Boolean),
                field(
                    "kind",
                    true,
                    TypeFieldKind::Enum {
                        values: vec!["energy".into(), "water".into()],
                    },
                ),
                field(
                    "tags",
                    false,
                    TypeFieldKind::Array {
                        items: Box::new(TypeFieldKind::String),
                    },
                ),
                field(
                    "lines",
                    false,
                    TypeFieldKind::Array {
                        items: Box::new(nest(line.id)),
                    },
                ),
                field("main_line", false, nest(line.id)),
            ],
        );
        let types: HashMap<_, _> = [line.clone(), invoice.clone()]
            .into_iter()
            .map(|t| (t.id, t))
            .collect();
        let line_schema = json!({
            "type": "object",
            "description": "One invoice line",
            "properties": { "label": { "type": "string" }, "cents": { "type": "integer" } },
            "required": ["label", "cents"],
            "additionalProperties": false,
        });
        assert_eq!(
            compile_type_to_json_schema(invoice.id, &types).unwrap(),
            json!({
                "type": "object",
                "properties": {
                    "provider": { "type": "string", "description": "Who issued it" },
                    "vat": { "type": "number" },
                    "paid": { "type": "boolean" },
                    "kind": { "type": "string", "enum": ["energy", "water"] },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "lines": { "type": "array", "items": line_schema },
                    "main_line": line_schema,
                },
                "required": ["provider", "kind"],
                "additionalProperties": false,
            })
        );
        assert!(compile_type_to_json_schema(Uuid::now_v7(), &types).is_err());

        // A stored cycle (never accepted, but possible in a corrupt database) stops at the
        // depth guard instead of recursing forever.
        let mut looped = ty("Loop", vec![]);
        looped.fields = vec![field("again", false, nest(looped.id))];
        let types = HashMap::from([(looped.id, looped.clone())]);
        assert!(matches!(
            compile_type_to_json_schema(looped.id, &types),
            Err(DomainError::Invalid(m)) if m.contains("levels deep")
        ));
    }

    #[test]
    fn enum_types_need_distinct_options() {
        let mut ok = enum_input("Status", &[" open ", "Open"]);
        ok.enum_values[0].description = " Not paid ".into();
        // Contents of the other kind are dropped.
        ok.fields = vec![field("x", false, TypeFieldKind::String)];
        let ok = clean(ok).unwrap();
        assert!(ok.fields.is_empty());
        assert_eq!(
            ok.enum_values,
            [
                EnumOptionSpec {
                    value: "open".into(),
                    description: "Not paid".into()
                },
                option("Open"),
            ]
        );
        for bad in [&[][..], &["a", " "], &["a", "a "]] {
            assert!(
                matches!(clean(enum_input("E", bad)), Err(DomainError::Invalid(_))),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn references_must_match_the_kind() {
        let status = enum_ty("Status", &["open", "paid"]);
        let line = ty("Line", vec![field("x", false, TypeFieldKind::String)]);
        let all = vec![status.clone(), line.clone()];
        let list = |items| TypeFieldKind::Array {
            items: Box::new(items),
        };
        let good = ty(
            "Good",
            vec![
                field("status", false, pick(status.id)),
                field("history", false, list(pick(status.id))),
                field("line", false, nest(line.id)),
            ],
        );
        validate_custom_type(&good, &all).unwrap();
        validate_batch(&[good], &all).unwrap();
        for (kind, expected) in [
            (nest(status.id), "expects a struct type"),
            (list(pick(line.id)), "expects an enum type"),
            (pick(Uuid::now_v7()), "unknown type"),
        ] {
            let bad = ty("Bad", vec![field("x", false, kind)]);
            for result in [
                validate_custom_type(&bad, &all),
                validate_batch(std::slice::from_ref(&bad), &all),
            ] {
                assert!(
                    matches!(&result, Err(DomainError::Invalid(m)) if m.contains(expected)),
                    "{result:?}"
                );
            }
        }
    }

    #[test]
    fn enums_compile_to_restricted_strings() {
        let mut status = enum_ty("Status", &["open", "paid"]);
        status.description = "Payment state".into();
        let mut described = field("now", true, pick(status.id));
        described.description = "Current state".into();
        let t = ty(
            "Invoice",
            vec![described, field("before", false, pick(status.id))],
        );
        let types: HashMap<_, _> = [status.clone(), t.clone()]
            .into_iter()
            .map(|t| (t.id, t))
            .collect();
        let schema = compile_type_to_json_schema(t.id, &types).unwrap();
        assert_eq!(
            schema["properties"],
            json!({
                "now": { "type": "string", "enum": ["open", "paid"], "description": "Current state" },
                "before": { "type": "string", "enum": ["open", "paid"], "description": "Payment state" },
            })
        );
        assert_eq!(
            compile_type_to_json_schema(status.id, &types).unwrap(),
            schema["properties"]["before"]
        );
        let fields = to_prompt_input_fields(&t, &types);
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].field_type, PromptFieldType::Select);
        assert_eq!(fields[0].options, ["open", "paid"]);
    }

    #[tokio::test]
    async fn service_guards_kinds_and_references() {
        let pool = caviar_storage::connect_in_memory().await.unwrap();
        let service = CustomTypeService::new(pool, SseHub::new());
        let status = service
            .create(enum_input("Status", &["open", "paid"]))
            .await
            .unwrap();
        let invoice = service
            .create(input(
                "Invoice",
                vec![field("status", false, pick(status.id))],
            ))
            .await
            .unwrap();

        let options = service.get_enum_options("`x`", status.id).await.unwrap();
        assert_eq!(options, [option("open"), option("paid")]);
        assert!(service.get_struct("`x`", invoice.id).await.is_ok());
        for result in [
            service
                .get_enum_options("`x`", invoice.id)
                .await
                .map(|_| ()),
            service.get_struct("`x`", status.id).await.map(|_| ()),
            service.get_struct("`x`", Uuid::now_v7()).await.map(|_| ()),
            service
                .update(status.id, input("Status", invoice.fields.clone()))
                .await
                .map(|_| ()),
        ] {
            assert!(matches!(result, Err(DomainError::Invalid(_))), "{result:?}");
        }
        assert!(matches!(
            service.delete(status.id).await,
            Err(DomainError::Conflict(m)) if m.contains("Invoice")
        ));
        service.delete(invoice.id).await.unwrap();
        service.delete(status.id).await.unwrap();
    }

    async fn workflow(pool: &SqlitePool, name: &str) -> Uuid {
        let now = time::now();
        let row = workflows::WorkflowRow {
            id: Uuid::now_v7(),
            name: name.into(),
            description: String::new(),
            status: caviar_protocol::workflows::WorkflowStatus::Inactive,
            validation_errors: Vec::new(),
            cron: None,
            subscribed_events: Vec::new(),
            input_type_id: None,
            folder_id: None,
            definition_json: r#"{"nodes":{}}"#.into(),
            created_at: now,
            updated_at: now,
        };
        let repo = workflows::WorkflowRepo::new(pool.clone());
        repo.create(&row).await.unwrap();
        row.id
    }

    fn local(input: CustomTypeInput, workflow_id: Uuid) -> CustomTypeInput {
        CustomTypeInput {
            workflow_id: Some(workflow_id),
            ..input
        }
    }

    fn assert_invalid<T: std::fmt::Debug>(result: Res<T>, text: &str) {
        assert!(
            matches!(&result, Err(DomainError::Invalid(m)) if m.contains(text)),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn local_types_are_isolated() {
        let pool = caviar_storage::connect_in_memory().await.unwrap();
        let service = CustomTypeService::new(pool.clone(), SseHub::new());
        let (a, b) = (workflow(&pool, "a").await, workflow(&pool, "b").await);
        let text = || vec![field("x", false, TypeFieldKind::String)];

        // The same name may be used globally and in every workflow.
        let global = service.create(input("Result", text())).await.unwrap();
        let in_a = service.create(local(input("Result", text()), a)).await;
        let in_a = in_a.unwrap();
        let in_b = service.create(local(input("Result", text()), b)).await;
        let in_b = in_b.unwrap();
        let taken = service.create(local(input("RESULT", text()), a)).await;
        assert!(
            matches!(&taken, Err(DomainError::Conflict(m)) if m.contains("in this workflow")),
            "{taken:?}"
        );

        let folder = type_folders::TypeFolderRepo::new(pool.clone())
            .create_checked("F".into(), None, time::now())
            .await
            .unwrap();
        let filed = CustomTypeInput {
            folder_id: Some(folder.id),
            ..local(input("Filed", text()), a)
        };
        assert_invalid(service.create(filed).await, "cannot belong to a folder");
        assert_invalid(
            service.move_folder(in_a.id, Some(folder.id)).await,
            "promote",
        );
        let orphan = local(input("X", text()), Uuid::now_v7());
        assert_invalid(service.create(orphan).await, "unknown workflow");

        // References: anyone → global, local → its own workflow, nothing else.
        let to = |id| vec![field("r", false, nest(id))];
        let uses_both = vec![
            field("g", false, nest(global.id)),
            field("l", false, nest(in_a.id)),
        ];
        let user = service.create(local(input("User", uses_both), a)).await;
        user.unwrap();
        assert_invalid(
            service.create(input("Bad", to(in_a.id))).await,
            "from a global type",
        );
        assert_invalid(
            service.create(local(input("Bad", to(in_b.id)), a)).await,
            "different workflow",
        );
        assert_invalid(
            service
                .create_batch(BatchCreateTypesRequest {
                    items: vec![caviar_protocol::types::BatchCreateTypeItem {
                        client_id: Uuid::now_v7(),
                        input: local(input("Bad", to(in_b.id)), a),
                    }],
                })
                .await,
            "different workflow",
        );

        // An update never changes the owner, not even by leaving it out.
        for owner in [None, Some(b)] {
            let moved = CustomTypeInput {
                workflow_id: owner,
                ..input("Result", text())
            };
            assert_invalid(service.update(in_a.id, moved).await, "cannot change");
        }
        let renamed = service.update(in_a.id, local(input("Renamed", text()), a));
        assert_eq!(renamed.await.unwrap().workflow_id, Some(a));

        let compile = |id, wf| service.compile_struct_schema_for_workflow("`x`", id, wf);
        compile(global.id, a).await.unwrap();
        compile(in_a.id, a).await.unwrap();
        assert_invalid(compile(in_b.id, a).await, "different workflow");
        let choice = service.create(local(enum_input("E", &["y"]), a)).await;
        let choice = choice.unwrap().id;
        let options = |wf| service.get_enum_options_for_workflow("`x`", choice, wf);
        assert_eq!(options(a).await.unwrap(), [option("y")]);
        assert_invalid(options(b).await, "different workflow");
    }

    #[tokio::test]
    async fn promoting_takes_nested_local_types_along() {
        let pool = caviar_storage::connect_in_memory().await.unwrap();
        let service = CustomTypeService::new(pool.clone(), SseHub::new());
        let wf = workflow(&pool, "a").await;
        let folder = type_folders::TypeFolderRepo::new(pool.clone())
            .create_checked("F".into(), None, time::now())
            .await
            .unwrap()
            .id;
        let shared = service.create(enum_input("Shared", &["y"])).await.unwrap();
        let text = vec![field("x", false, TypeFieldKind::String)];
        let deep = service.create(local(input("Deep", text.clone()), wf)).await;
        let deep = deep.unwrap();
        let items = Box::new(nest(deep.id));
        let inner = vec![
            field("shared", false, pick(shared.id)),
            field("deep", false, TypeFieldKind::Array { items }),
        ];
        let inner = service.create(local(input("Inner", inner), wf)).await;
        let inner = inner.unwrap();
        let outer = vec![
            field("inner", false, nest(inner.id)),
            field("deep", false, nest(deep.id)),
        ];
        let outer = service.create(local(input("Outer", outer), wf)).await;
        let outer = outer.unwrap();
        let other = service
            .create(local(input("Other", text.clone()), wf))
            .await;
        let other = other.unwrap();

        // A nested type's name is taken: nothing moves.
        let clash = CustomTypeInput {
            folder_id: Some(folder),
            ..input("inner", text)
        };
        let clash = service.create(clash).await.unwrap();
        assert!(matches!(
            service.promote_to_global(outer.id, Some(folder)).await,
            Err(DomainError::Conflict(m)) if m.contains("inner")
        ));
        assert_eq!(service.get(outer.id).await.unwrap(), outer);
        service.delete(clash.id).await.unwrap();

        let promoted = service.promote_to_global(outer.id, Some(folder)).await;
        let promoted = promoted.unwrap();
        let ids: Vec<_> = promoted.iter().map(|t| t.id).collect();
        assert_eq!(ids, [outer.id, inner.id, deep.id]);
        for ty in &promoted {
            assert_eq!((ty.workflow_id, ty.folder_id), (None, Some(folder)));
        }
        assert_eq!(service.get(shared.id).await.unwrap(), shared);
        assert_eq!(service.get(other.id).await.unwrap(), other);

        assert_invalid(
            service.promote_to_global(outer.id, None).await,
            "already global",
        );
        assert_invalid(
            service
                .promote_to_global(other.id, Some(Uuid::now_v7()))
                .await,
            "unknown folder",
        );
        assert!(matches!(
            service.promote_to_global(Uuid::now_v7(), None).await,
            Err(DomainError::NotFound(_))
        ));
    }

    #[test]
    fn prompt_fields_cover_top_level_scalars() {
        let t = ty(
            "Form",
            vec![
                field("provider_name", true, TypeFieldKind::String),
                field("amount", false, TypeFieldKind::Number),
                field("count", false, TypeFieldKind::Integer),
                field("paid", false, TypeFieldKind::Boolean),
                field(
                    "kind",
                    true,
                    TypeFieldKind::Enum {
                        values: vec!["a".into(), "b".into()],
                    },
                ),
                field(
                    "tags",
                    false,
                    TypeFieldKind::Array {
                        items: Box::new(TypeFieldKind::String),
                    },
                ),
                field("nested", false, nest(Uuid::now_v7())),
            ],
        );
        let fields = to_prompt_input_fields(&t, &HashMap::new());
        let summary: Vec<_> = fields
            .iter()
            .map(|f| (f.name.as_str(), f.label.as_str(), f.field_type, f.required))
            .collect();
        assert_eq!(
            summary,
            [
                (
                    "provider_name",
                    "Provider name",
                    PromptFieldType::Text,
                    true
                ),
                ("amount", "Amount", PromptFieldType::Number, false),
                ("count", "Count", PromptFieldType::Number, false),
                ("paid", "Paid", PromptFieldType::Bool, false),
                ("kind", "Kind", PromptFieldType::Select, true),
            ]
        );
        assert_eq!(fields[4].options, ["a", "b"]);
    }
}
