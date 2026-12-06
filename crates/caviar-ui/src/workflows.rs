//! Unified Workflows tab: lists DB-backed workflows with trigger health and provides
//! a mobile-friendly vertical pipeline editor with schema-driven fields, clickable
//! `{{ ... }}` output variable chips, and a raw JSON view/editor.

use caviar_protocol::{
    CatalogResponse, ConfigFieldSchema, ConfigFieldType, StepRetryPolicy, TriggerRunStatus,
    UpsertWorkflowRequest, WorkflowDefinition, WorkflowStepDef, WorkflowSummary,
    WorkflowTriggerDef,
};
use dioxus::prelude::*;
use serde_json::{Map, Value as JsonValue, json};

use crate::api;

/// Editable draft state for a single workflow inside the UI editor.
#[derive(Debug, Clone, PartialEq)]
struct WorkflowDraft {
    is_new: bool,
    id: String,
    name: String,
    enabled: bool,
    trigger_type: String,
    schedule_secs_input: String,
    trigger_config: Map<String, JsonValue>,
    steps: Vec<StepDraft>,
}

#[derive(Debug, Clone, PartialEq)]
struct StepDraft {
    id: String,
    name: String,
    node_type: String,
    config: Map<String, JsonValue>,
    when: String,
    max_attempts_input: String,
    base_delay_input: String,
    max_delay_input: String,
}

impl WorkflowDraft {
    fn new_blank(catalog: &CatalogResponse) -> Self {
        let first_trigger = catalog.trigger_types.first();
        let trigger_type = first_trigger
            .map(|t| t.type_id.clone())
            .unwrap_or_else(|| "protonmail_imap".to_string());
        let trigger_config = first_trigger
            .map(|t| default_config_map(&t.config_schema))
            .unwrap_or_default();

        let first_node = catalog.node_types.first();
        let first_step = StepDraft::new_for_type(
            "step_1",
            first_node
                .map(|n| n.type_id.as_str())
                .unwrap_or("regex_extractor"),
            catalog,
        );

        Self {
            is_new: true,
            id: String::new(),
            name: "New Workflow".to_string(),
            enabled: true,
            trigger_type,
            schedule_secs_input: "3600".to_string(),
            trigger_config,
            steps: vec![first_step],
        }
    }

    fn from_definition(wf: &WorkflowDefinition) -> Self {
        Self {
            is_new: false,
            id: wf.id.clone(),
            name: wf.name.clone(),
            enabled: wf.enabled,
            trigger_type: wf.trigger.trigger_type.clone(),
            schedule_secs_input: wf
                .trigger
                .schedule_secs
                .map(|s| s.to_string())
                .unwrap_or_default(),
            trigger_config: wf.trigger.config.as_object().cloned().unwrap_or_default(),
            steps: wf.steps.iter().map(StepDraft::from_def).collect(),
        }
    }

    fn to_upsert_request(&self) -> Result<UpsertWorkflowRequest, String> {
        let schedule_secs = if self.schedule_secs_input.trim().is_empty() {
            None
        } else {
            let secs: u64 = self
                .schedule_secs_input
                .trim()
                .parse()
                .map_err(|_| "Schedule seconds must be a non-negative integer".to_string())?;
            if secs == 0 { None } else { Some(secs) }
        };

        let mut steps = Vec::with_capacity(self.steps.len());
        for step in &self.steps {
            steps.push(step.to_def()?);
        }

        let id = self.id.trim().to_string();
        Ok(UpsertWorkflowRequest {
            id: if id.is_empty() { None } else { Some(id) },
            name: self.name.clone(),
            enabled: self.enabled,
            trigger: WorkflowTriggerDef {
                trigger_type: self.trigger_type.clone(),
                schedule_secs,
                config: JsonValue::Object(self.trigger_config.clone()),
            },
            steps,
        })
    }

    fn apply_upsert_request(&mut self, req: UpsertWorkflowRequest) {
        if self.is_new
            && let Some(id) = req.id
        {
            self.id = id;
        }
        self.name = req.name;
        self.enabled = req.enabled;
        self.trigger_type = req.trigger.trigger_type;
        self.schedule_secs_input = req
            .trigger
            .schedule_secs
            .map(|s| s.to_string())
            .unwrap_or_default();
        self.trigger_config = req.trigger.config.as_object().cloned().unwrap_or_default();
        self.steps = req.steps.iter().map(StepDraft::from_def).collect();
    }
}

impl StepDraft {
    fn new_for_type(id: &str, node_type: &str, catalog: &CatalogResponse) -> Self {
        let desc = catalog.node_types.iter().find(|n| n.type_id == node_type);
        let config = desc
            .map(|d| default_config_map(&d.config_schema))
            .unwrap_or_default();
        let name = desc
            .map(|d| d.display_name.clone())
            .unwrap_or_else(|| node_type.to_string());
        Self {
            id: id.to_string(),
            name,
            node_type: node_type.to_string(),
            config,
            when: String::new(),
            max_attempts_input: String::new(),
            base_delay_input: String::new(),
            max_delay_input: String::new(),
        }
    }

    fn from_def(step: &WorkflowStepDef) -> Self {
        let (max_attempts, base_delay, max_delay) = match step.retry_policy {
            Some(p) => (
                p.max_attempts.to_string(),
                p.base_delay_secs.to_string(),
                p.max_delay_secs.to_string(),
            ),
            None => (String::new(), String::new(), String::new()),
        };
        Self {
            id: step.id.clone(),
            name: step.name.clone(),
            node_type: step.node_type.clone(),
            config: step.config.as_object().cloned().unwrap_or_default(),
            when: step.when.clone().unwrap_or_default(),
            max_attempts_input: max_attempts,
            base_delay_input: base_delay,
            max_delay_input: max_delay,
        }
    }

    fn to_def(&self) -> Result<WorkflowStepDef, String> {
        let retry_policy = if self.max_attempts_input.trim().is_empty()
            && self.base_delay_input.trim().is_empty()
            && self.max_delay_input.trim().is_empty()
        {
            None
        } else {
            let defaults = StepRetryPolicy::default();
            let max_attempts = if self.max_attempts_input.trim().is_empty() {
                defaults.max_attempts
            } else {
                self.max_attempts_input
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| format!("Invalid max_attempts on step '{}'", self.id))?
            };
            let base_delay_secs = if self.base_delay_input.trim().is_empty() {
                defaults.base_delay_secs
            } else {
                self.base_delay_input
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| format!("Invalid base_delay_secs on step '{}'", self.id))?
            };
            let max_delay_secs = if self.max_delay_input.trim().is_empty() {
                defaults.max_delay_secs
            } else {
                self.max_delay_input
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| format!("Invalid max_delay_secs on step '{}'", self.id))?
            };
            Some(StepRetryPolicy {
                max_attempts,
                base_delay_secs,
                max_delay_secs,
            })
        };

        let when = self.when.trim().to_string();
        Ok(WorkflowStepDef {
            id: self.id.trim().to_string(),
            node_type: self.node_type.clone(),
            name: self.name.trim().to_string(),
            config: JsonValue::Object(self.config.clone()),
            retry_policy,
            when: if when.is_empty() { None } else { Some(when) },
        })
    }
}

fn default_config_map(schema: &[ConfigFieldSchema]) -> Map<String, JsonValue> {
    let mut map = Map::new();
    for field in schema {
        if let Some(def) = &field.default_value {
            map.insert(field.key.clone(), def.clone());
        }
    }
    map
}

/// Computes available `{{ ... }}` template variable chips for step at `step_index`.
fn available_chips_for_step(
    draft: &WorkflowDraft,
    step_index: usize,
    catalog: &CatalogResponse,
) -> Vec<String> {
    let mut chips = Vec::new();

    if let Some(trig) = catalog
        .trigger_types
        .iter()
        .find(|t| t.type_id == draft.trigger_type)
    {
        for out in &trig.outputs_schema {
            chips.push(format!("{{{{ trigger.{} }}}}", out.key));
        }
    }

    for prev in draft.steps.iter().take(step_index) {
        let prev_id = prev.id.trim();
        if prev_id.is_empty() {
            continue;
        }
        // For regex_extractor, emit concrete chips for each configured key in `fields`!
        if prev.node_type == "regex_extractor"
            && let Some(fields_obj) = prev.config.get("fields").and_then(JsonValue::as_object)
        {
            for field_key in fields_obj.keys() {
                chips.push(format!("{{{{ steps.{prev_id}.{field_key} }}}}"));
            }
            continue;
        }
        if let Some(node_desc) = catalog
            .node_types
            .iter()
            .find(|n| n.type_id == prev.node_type)
        {
            for out in &node_desc.outputs_schema {
                chips.push(format!("{{{{ steps.{prev_id}.{} }}}}", out.key));
            }
        }
    }

    chips.push("{{ job.id }}".to_string());
    chips
}

#[component]
pub fn WorkflowsPanel(refresh_nonce: u64) -> Element {
    let mut catalog = use_signal(|| CatalogResponse {
        trigger_types: vec![],
        node_types: vec![],
    });
    let mut workflows = use_signal(Vec::<WorkflowSummary>::new);
    let mut editing = use_signal(|| None::<WorkflowDraft>);
    let mut notice = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<String>);
    let mut running_id = use_signal(|| None::<String>);
    let mut local_reload = use_signal(|| 0u64);

    use_effect(move || {
        let _ = refresh_nonce;
        let _ = local_reload();
        spawn(async move {
            if let Ok(cat) = api::get_catalog().await {
                catalog.set(cat);
            }
            match api::list_workflows().await {
                Ok(list) => {
                    error.set(None);
                    workflows.set(list);
                }
                Err(msg) => error.set(Some(msg)),
            }
        });
    });

    if let Some(current_draft) = editing() {
        return rsx! {
            WorkflowEditorView {
                initial_draft: current_draft,
                catalog: catalog(),
                on_cancel: move |_| editing.set(None),
                on_saved: move |saved_msg: String| {
                    editing.set(None);
                    notice.set(Some(saved_msg));
                    error.set(None);
                    local_reload.set(local_reload() + 1);
                },
            }
        };
    }

    rsx! {
        div { class: "card",
            div { class: "row", style: "justify-content: space-between; margin-bottom: 0.75rem;",
                h3 { style: "margin: 0;", "Workflows" }
                button {
                    class: "btn btn-primary",
                    onclick: move |_| {
                        notice.set(None);
                        error.set(None);
                        editing.set(Some(WorkflowDraft::new_blank(&catalog())));
                    },
                    "+ New Workflow"
                }
            }

            if let Some(msg) = notice() {
                div { class: "banner banner-ok", "{msg}" }
            }
            if let Some(err) = error() {
                div { class: "banner banner-err", "{err}" }
            }

            if workflows().is_empty() {
                p { class: "muted", "No workflows yet. Click '+ New Workflow' to create one." }
            } else {
                for item in workflows() {
                    {
                        let wf = item.workflow.clone();
                        let wf_id = wf.id.clone();
                        let wf_id_run = wf_id.clone();
                        let wf_id_del = wf_id.clone();
                        let wf_for_edit = wf.clone();
                        let is_running = running_id().as_deref() == Some(wf_id.as_str());
                        let status_badge = match item.last_status {
                            TriggerRunStatus::Ok => "badge badge-ok",
                            TriggerRunStatus::Error => "badge badge-err",
                            TriggerRunStatus::Idle => "badge badge-muted",
                        };
                        let schedule_label = match wf.trigger.schedule_secs {
                            Some(secs) if secs > 0 => format!("every {secs}s"),
                            _ => "manual only".to_string(),
                        };
                        rsx! {
                            div {
                                key: "{wf.id}",
                                class: "card",
                                style: "background: var(--bg); margin-bottom: 0.75rem;",
                                div { class: "row", style: "justify-content: space-between; margin-bottom: 0.45rem;",
                                    div { class: "row",
                                        strong { "{wf.name}" }
                                        span { class: "mono muted", "{wf.id}" }
                                        span { class: "badge badge-muted", "v{wf.version}" }
                                        if wf.enabled {
                                            span { class: "badge badge-ok", "enabled" }
                                        } else {
                                            span { class: "badge badge-warn", "disabled" }
                                        }
                                        span { class: "{status_badge}", "{item.last_status}" }
                                    }
                                    div { class: "row",
                                        button {
                                            class: "btn btn-primary",
                                            disabled: is_running,
                                            onclick: move |_| {
                                                let id = wf_id_run.clone();
                                                running_id.set(Some(id.clone()));
                                                notice.set(None);
                                                error.set(None);
                                                spawn(async move {
                                                    match api::run_workflow(&id).await {
                                                        Ok(resp) => {
                                                            notice.set(Some(format!(
                                                                "Workflow '{}': enqueued {}, skipped {}.",
                                                                resp.workflow_id,
                                                                resp.jobs_enqueued,
                                                                resp.events_skipped
                                                            )));
                                                        }
                                                        Err(err) => error.set(Some(err)),
                                                    }
                                                    running_id.set(None);
                                                    local_reload.set(local_reload() + 1);
                                                });
                                            },
                                            if is_running { "Running..." } else { "Run Now" }
                                        }
                                        button {
                                            class: "btn",
                                            onclick: move |_| {
                                                notice.set(None);
                                                error.set(None);
                                                editing.set(Some(WorkflowDraft::from_definition(&wf_for_edit)));
                                            },
                                            "Edit"
                                        }
                                        button {
                                            class: "btn btn-danger",
                                            onclick: move |_| {
                                                let id = wf_id_del.clone();
                                                notice.set(None);
                                                error.set(None);
                                                spawn(async move {
                                                    match api::delete_workflow(&id).await {
                                                        Ok(()) => {
                                                            notice.set(Some(format!("Deleted workflow '{id}'.")));
                                                            local_reload.set(local_reload() + 1);
                                                        }
                                                        Err(err) => error.set(Some(err)),
                                                    }
                                                });
                                            },
                                            "Delete"
                                        }
                                    }
                                }
                                div { class: "muted", style: "font-size: 0.85rem;",
                                    "Trigger: "
                                    span { class: "mono", "{wf.trigger.trigger_type}" }
                                    " ({schedule_label}) · {wf.steps.len()} step(s)"
                                }
                                if let Some(ts) = item.last_run_at_ms {
                                    div { class: "muted mono", style: "font-size: 0.8rem;", "Last run: {ts} ms" }
                                }
                                if let Some(err) = &item.last_error {
                                    div { class: "banner banner-err", style: "margin-top: 0.5rem; margin-bottom: 0;", "{err}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn WorkflowEditorView(
    initial_draft: WorkflowDraft,
    catalog: CatalogResponse,
    on_cancel: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let mut draft = use_signal(|| initial_draft);
    let mut raw_json_mode = use_signal(|| false);
    let mut raw_json_text = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut saving = use_signal(|| false);

    let toggle_json_mode = move |_| {
        error.set(None);
        if raw_json_mode() {
            // Parse raw JSON back into the visual form.
            match serde_json::from_str::<UpsertWorkflowRequest>(&raw_json_text()) {
                Ok(parsed) => {
                    draft.write().apply_upsert_request(parsed);
                    raw_json_mode.set(false);
                }
                Err(err) => error.set(Some(format!("Invalid workflow JSON: {err}"))),
            }
        } else {
            match draft.read().to_upsert_request() {
                Ok(req) => match serde_json::to_string_pretty(&req) {
                    Ok(pretty) => {
                        raw_json_text.set(pretty);
                        raw_json_mode.set(true);
                    }
                    Err(err) => error.set(Some(err.to_string())),
                },
                Err(err) => error.set(Some(err)),
            }
        }
    };

    let on_save = move |_| {
        if saving() {
            return;
        }
        error.set(None);
        let is_new = draft.read().is_new;
        let existing_id = draft.read().id.clone();

        let req_result = if raw_json_mode() {
            serde_json::from_str::<UpsertWorkflowRequest>(&raw_json_text())
                .map_err(|e| format!("Invalid workflow JSON: {e}"))
        } else {
            draft.read().to_upsert_request()
        };

        let req = match req_result {
            Ok(req) => req,
            Err(err) => {
                error.set(Some(err));
                return;
            }
        };

        saving.set(true);
        spawn(async move {
            let res = if is_new {
                api::create_workflow(&req).await
            } else {
                api::update_workflow(&existing_id, &req).await
            };
            saving.set(false);
            match res {
                Ok(saved) => on_saved.call(format!(
                    "Saved workflow '{}' (v{}).",
                    saved.name, saved.version
                )),
                Err(err) => error.set(Some(err)),
            }
        });
    };

    let current = draft();
    let trigger_desc = catalog
        .trigger_types
        .iter()
        .find(|t| t.type_id == current.trigger_type)
        .cloned();
    let catalog_for_add = catalog.clone();

    rsx! {
        div { class: "card",
            div { class: "row", style: "justify-content: space-between; margin-bottom: 1rem;",
                div { class: "row",
                    button {
                        class: "btn",
                        onclick: move |_| on_cancel.call(()),
                        "← Back"
                    }
                    h3 { style: "margin: 0;",
                        if current.is_new { "New Workflow" } else { "Edit Workflow" }
                    }
                }
                div { class: "row",
                    button {
                        class: "btn",
                        onclick: toggle_json_mode,
                        if raw_json_mode() { "Visual Form" } else { "Raw JSON" }
                    }
                    button {
                        class: "btn btn-primary",
                        disabled: saving(),
                        onclick: on_save,
                        if saving() { "Saving..." } else { "Save Workflow" }
                    }
                }
            }

            if let Some(err) = error() {
                div { class: "banner banner-err", "{err}" }
            }

            if raw_json_mode() {
                div {
                    p { class: "muted", style: "margin-top: 0;",
                        "Edit or paste the full workflow definition JSON directly (compatible with POST/PUT /api/v1/workflows)."
                    }
                    textarea {
                        class: "input mono",
                        rows: "22",
                        value: "{raw_json_text}",
                        oninput: move |e| raw_json_text.set(e.value()),
                    }
                }
            } else {
                // Metadata section
                div { class: "card", style: "background: var(--bg);",
                    div { class: "field-grid",
                        div {
                            label { class: "field-label", "Workflow Name" }
                            input {
                                class: "input",
                                placeholder: "e.g. EV Charging Invoice Alert",
                                value: "{current.name}",
                                oninput: move |e| draft.write().name = e.value(),
                            }
                        }
                        div {
                            label { class: "field-label", "Workflow ID (slug)" }
                            input {
                                class: "input mono",
                                placeholder: "auto-generated from name if empty",
                                disabled: !current.is_new,
                                value: "{current.id}",
                                oninput: move |e| draft.write().id = e.value(),
                            }
                        }
                        div { class: "row", style: "padding-top: 1.4rem;",
                            label { class: "row", style: "cursor: pointer;",
                                input {
                                    r#type: "checkbox",
                                    checked: current.enabled,
                                    onchange: move |e| draft.write().enabled = e.checked(),
                                }
                                span { "Enabled" }
                            }
                        }
                    }
                }

                // Trigger card
                div { class: "card", style: "background: var(--bg); border-color: var(--accent);",
                    div { class: "row", style: "justify-content: space-between; margin-bottom: 0.65rem;",
                        strong { "Trigger" }
                        span { class: "badge badge-muted", "trigger.json" }
                    }

                    div { class: "field-grid", style: "margin-bottom: 0.75rem;",
                        div {
                            label { class: "field-label", "Trigger Type" }
                            select {
                                class: "input",
                                value: "{current.trigger_type}",
                                onchange: {
                                    let cat = catalog.clone();
                                    move |e: Event<FormData>| {
                                        let new_type = e.value();
                                        let mut d = draft.write();
                                        d.trigger_type = new_type.clone();
                                        if let Some(desc) = cat.trigger_types.iter().find(|t| t.type_id == new_type) {
                                            d.trigger_config = default_config_map(&desc.config_schema);
                                        }
                                    }
                                },
                                for t in &catalog.trigger_types {
                                    option { value: "{t.type_id}", "{t.display_name} ({t.type_id})" }
                                }
                            }
                        }
                        div {
                            label { class: "field-label", "Schedule Interval (seconds, empty = manual)" }
                            input {
                                class: "input",
                                r#type: "number",
                                min: "0",
                                placeholder: "3600",
                                value: "{current.schedule_secs_input}",
                                oninput: move |e| draft.write().schedule_secs_input = e.value(),
                            }
                        }
                    }

                    if let Some(desc) = &trigger_desc {
                        div { class: "muted", style: "font-size: 0.85rem; margin-bottom: 0.65rem;", "{desc.description}" }
                        for field in &desc.config_schema {
                            {
                                let field_key = field.key.clone();
                                let cur_val = current.trigger_config.get(&field_key).cloned();
                                render_schema_field(
                                    field,
                                    cur_val,
                                    &[],
                                    move |new_val| {
                                        draft.write().trigger_config.insert(field_key.clone(), new_val);
                                    },
                                )
                            }
                        }
                        if !desc.outputs_schema.is_empty() {
                            div { style: "margin-top: 0.5rem;",
                                span { class: "muted", style: "font-size: 0.8rem;", "Outputs: " }
                                for out in &desc.outputs_schema {
                                    span { class: "chip mono", "{{{{ trigger.{out.key} }}}}" }
                                }
                            }
                        }
                    }
                }

                // Steps stack
                for (idx, step) in current.steps.iter().enumerate() {
                    {
                        let step_count = current.steps.len();
                        let node_desc = catalog
                            .node_types
                            .iter()
                            .find(|n| n.type_id == step.node_type)
                            .cloned();
                        let chips = available_chips_for_step(&current, idx, &catalog);
                        let cat_for_select = catalog.clone();

                        rsx! {
                            div { key: "{idx}",
                                div { class: "pipe-arrow", "↓" }
                                div {
                                    class: "card",
                                    style: "background: var(--bg);",
                                div { class: "row", style: "justify-content: space-between; margin-bottom: 0.65rem;",
                                    div { class: "row",
                                        span { class: "badge badge-muted", "Step #{idx + 1}" }
                                        strong {
                                            if step.name.trim().is_empty() { "{step.node_type}" } else { "{step.name}" }
                                        }
                                        span { class: "mono muted", "steps/{step.id}.json" }
                                    }
                                    div { class: "row",
                                        if idx > 0 {
                                            button {
                                                class: "btn",
                                                onclick: move |_| {
                                                    draft.write().steps.swap(idx, idx - 1);
                                                },
                                                "↑"
                                            }
                                        }
                                        if idx + 1 < step_count {
                                            button {
                                                class: "btn",
                                                onclick: move |_| {
                                                    draft.write().steps.swap(idx, idx + 1);
                                                },
                                                "↓"
                                            }
                                        }
                                        if step_count > 1 {
                                            button {
                                                class: "btn btn-danger",
                                                onclick: move |_| {
                                                    draft.write().steps.remove(idx);
                                                },
                                                "Remove"
                                            }
                                        }
                                    }
                                }

                                div { class: "field-grid", style: "margin-bottom: 0.75rem;",
                                    div {
                                        label { class: "field-label", "Step ID (used in steps.<id>)" }
                                        input {
                                            class: "input mono",
                                            value: "{step.id}",
                                            oninput: move |e| {
                                                if let Some(s) = draft.write().steps.get_mut(idx) {
                                                    s.id = e.value();
                                                }
                                            },
                                        }
                                    }
                                    div {
                                        label { class: "field-label", "Display Name" }
                                        input {
                                            class: "input",
                                            value: "{step.name}",
                                            oninput: move |e| {
                                                if let Some(s) = draft.write().steps.get_mut(idx) {
                                                    s.name = e.value();
                                                }
                                            },
                                        }
                                    }
                                    div {
                                        label { class: "field-label", "Node Type" }
                                        select {
                                            class: "input",
                                            value: "{step.node_type}",
                                            onchange: move |e: Event<FormData>| {
                                                let new_type = e.value();
                                                if let Some(s) = draft.write().steps.get_mut(idx) {
                                                    s.node_type = new_type.clone();
                                                    if let Some(desc) = cat_for_select.node_types.iter().find(|n| n.type_id == new_type) {
                                                        s.config = default_config_map(&desc.config_schema);
                                                        if s.name.trim().is_empty() {
                                                            s.name = desc.display_name.clone();
                                                        }
                                                    }
                                                }
                                            },
                                            for n in &catalog.node_types {
                                                option { value: "{n.type_id}", "{n.display_name} ({n.type_id})" }
                                            }
                                        }
                                    }
                                }

                                if let Some(desc) = &node_desc {
                                    div { class: "muted", style: "font-size: 0.85rem; margin-bottom: 0.65rem;", "{desc.description}" }
                                    for field in &desc.config_schema {
                                        {
                                            let field_key = field.key.clone();
                                            let cur_val = step.config.get(&field_key).cloned();
                                            let field_chips = if field.supports_templates {
                                                chips.as_slice()
                                            } else {
                                                &[]
                                            };
                                            render_schema_field(
                                                field,
                                                cur_val,
                                                field_chips,
                                                move |new_val| {
                                                    if let Some(s) = draft.write().steps.get_mut(idx) {
                                                        s.config.insert(field_key.clone(), new_val);
                                                    }
                                                },
                                            )
                                        }
                                    }
                                }

                                details { style: "margin-top: 0.65rem;",
                                    summary { class: "muted", style: "cursor: pointer; font-size: 0.85rem;", "Advanced (when condition & retry policy)" }
                                    div { class: "field-grid", style: "margin-top: 0.5rem;",
                                        div {
                                            label { class: "field-label", "Run When (optional condition)" }
                                            input {
                                                class: "input mono",
                                                placeholder: "{{ steps.extract.amount }}",
                                                value: "{step.when}",
                                                oninput: move |e| {
                                                    if let Some(s) = draft.write().steps.get_mut(idx) {
                                                        s.when = e.value();
                                                    }
                                                },
                                            }
                                        }
                                        div {
                                            label { class: "field-label", "Max Attempts" }
                                            input {
                                                class: "input",
                                                r#type: "number",
                                                placeholder: "5",
                                                value: "{step.max_attempts_input}",
                                                oninput: move |e| {
                                                    if let Some(s) = draft.write().steps.get_mut(idx) {
                                                        s.max_attempts_input = e.value();
                                                    }
                                                },
                                            }
                                        }
                                        div {
                                            label { class: "field-label", "Base Delay (s)" }
                                            input {
                                                class: "input",
                                                r#type: "number",
                                                placeholder: "30",
                                                value: "{step.base_delay_input}",
                                                oninput: move |e| {
                                                    if let Some(s) = draft.write().steps.get_mut(idx) {
                                                        s.base_delay_input = e.value();
                                                    }
                                                },
                                            }
                                        }
                                        div {
                                            label { class: "field-label", "Max Delay (s)" }
                                            input {
                                                class: "input",
                                                r#type: "number",
                                                placeholder: "3600",
                                                value: "{step.max_delay_input}",
                                                oninput: move |e| {
                                                    if let Some(s) = draft.write().steps.get_mut(idx) {
                                                        s.max_delay_input = e.value();
                                                    }
                                                },
                                            }
                                        }
                                    }
                                }
                            }
                            }
                        }
                    }
                }

                div { class: "pipe-arrow", "↓" }
                div { class: "row", style: "justify-content: center;",
                    button {
                        class: "btn",
                        onclick: move |_| {
                            let mut d = draft.write();
                            let next_num = d.steps.len() + 1;
                            let default_node = catalog_for_add
                                .node_types
                                .first()
                                .map(|n| n.type_id.as_str())
                                .unwrap_or("telegram_sender");
                            d.steps.push(StepDraft::new_for_type(
                                &format!("step_{next_num}"),
                                default_node,
                                &catalog_for_add,
                            ));
                        },
                        "+ Add Step"
                    }
                }
            }
        }
    }
}

fn render_schema_field<F>(
    field: &ConfigFieldSchema,
    current_value: Option<JsonValue>,
    template_chips: &[String],
    mut on_change: F,
) -> Element
where
    F: FnMut(JsonValue) + 'static,
{
    let effective = current_value.or_else(|| field.default_value.clone());

    match field.field_type {
        ConfigFieldType::Boolean => {
            let checked = effective
                .as_ref()
                .and_then(JsonValue::as_bool)
                .unwrap_or(false);
            rsx! {
                div { style: "margin-bottom: 0.65rem;",
                    label { class: "row", style: "cursor: pointer;",
                        input {
                            r#type: "checkbox",
                            checked: checked,
                            onchange: move |e| on_change(JsonValue::Bool(e.checked())),
                        }
                        span { "{field.label}" }
                    }
                    div { class: "muted", style: "font-size: 0.8rem;", "{field.description}" }
                }
            }
        }
        ConfigFieldType::Integer => {
            let text = effective
                .as_ref()
                .and_then(JsonValue::as_i64)
                .map(|n| n.to_string())
                .unwrap_or_default();
            rsx! {
                div { style: "margin-bottom: 0.65rem;",
                    label { class: "field-label", "{field.label}" }
                    input {
                        class: "input",
                        r#type: "number",
                        value: "{text}",
                        oninput: move |e| {
                            if let Ok(n) = e.value().trim().parse::<i64>() {
                                on_change(json!(n));
                            }
                        },
                    }
                    div { class: "muted", style: "font-size: 0.8rem;", "{field.description}" }
                }
            }
        }
        ConfigFieldType::Json => {
            let pretty = effective
                .as_ref()
                .and_then(|v| serde_json::to_string_pretty(v).ok())
                .unwrap_or_else(|| "{}".to_string());
            let mut on_change_cb = on_change;
            let on_change_shared =
                std::rc::Rc::new(std::cell::RefCell::new(move |val: JsonValue| {
                    on_change_cb(val);
                }));
            rsx! {
                JsonFieldEditor {
                    label: field.label.clone(),
                    description: field.description.clone(),
                    initial_json: pretty,
                    template_chips: template_chips.to_vec(),
                    on_valid_json: move |val| (on_change_shared.borrow_mut())(val),
                }
            }
        }
        ConfigFieldType::Multiline => {
            let text = effective
                .as_ref()
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_string();
            let mut on_change_cb = on_change;
            let on_change_shared =
                std::rc::Rc::new(std::cell::RefCell::new(move |val: JsonValue| {
                    on_change_cb(val);
                }));
            let on_change_input = std::rc::Rc::clone(&on_change_shared);
            rsx! {
                div { style: "margin-bottom: 0.65rem;",
                    label { class: "field-label", "{field.label}" }
                    textarea {
                        class: "input mono",
                        rows: "4",
                        value: "{text}",
                        oninput: move |e| (on_change_input.borrow_mut())(JsonValue::String(e.value())),
                    }
                    div { class: "muted", style: "font-size: 0.8rem;", "{field.description}" }
                    if !template_chips.is_empty() {
                        div { class: "chip-row",
                            for chip in template_chips {
                                {
                                    let chip_str = chip.clone();
                                    let cur_text = text.clone();
                                    let on_chip = std::rc::Rc::clone(&on_change_shared);
                                    rsx! {
                                        button {
                                            r#type: "button",
                                            class: "chip chip-btn mono",
                                            onclick: move |_| {
                                                let next = if cur_text.is_empty() {
                                                    chip_str.clone()
                                                } else {
                                                    format!("{cur_text}{chip_str}")
                                                };
                                                (on_chip.borrow_mut())(JsonValue::String(next));
                                            },
                                            "+ {chip}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        ConfigFieldType::String => {
            let text = effective
                .as_ref()
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_string();
            let mut on_change_cb = on_change;
            let on_change_shared =
                std::rc::Rc::new(std::cell::RefCell::new(move |val: JsonValue| {
                    on_change_cb(val);
                }));
            let on_change_input = std::rc::Rc::clone(&on_change_shared);
            rsx! {
                div { style: "margin-bottom: 0.65rem;",
                    label { class: "field-label", "{field.label}" }
                    input {
                        class: "input",
                        value: "{text}",
                        oninput: move |e| (on_change_input.borrow_mut())(JsonValue::String(e.value())),
                    }
                    div { class: "muted", style: "font-size: 0.8rem;", "{field.description}" }
                    if !template_chips.is_empty() {
                        div { class: "chip-row",
                            for chip in template_chips {
                                {
                                    let chip_str = chip.clone();
                                    let cur_text = text.clone();
                                    let on_chip = std::rc::Rc::clone(&on_change_shared);
                                    rsx! {
                                        button {
                                            r#type: "button",
                                            class: "chip chip-btn mono",
                                            onclick: move |_| {
                                                let next = if cur_text.is_empty() {
                                                    chip_str.clone()
                                                } else {
                                                    format!("{cur_text}{chip_str}")
                                                };
                                                (on_chip.borrow_mut())(JsonValue::String(next));
                                            },
                                            "+ {chip}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn JsonFieldEditor(
    label: String,
    description: String,
    initial_json: String,
    template_chips: Vec<String>,
    on_valid_json: EventHandler<JsonValue>,
) -> Element {
    let mut raw = use_signal(|| initial_json);
    let mut parse_err = use_signal(|| None::<String>);

    rsx! {
        div { style: "margin-bottom: 0.65rem;",
            label { class: "field-label", "{label}" }
            textarea {
                class: "input mono",
                rows: "6",
                value: "{raw}",
                oninput: move |e| {
                    let val = e.value();
                    raw.set(val.clone());
                    match serde_json::from_str::<JsonValue>(&val) {
                        Ok(parsed) => {
                            parse_err.set(None);
                            on_valid_json.call(parsed);
                        }
                        Err(err) => parse_err.set(Some(err.to_string())),
                    }
                },
            }
            if let Some(err) = parse_err() {
                div { style: "color: var(--warn); font-size: 0.8rem;", "JSON syntax error (not applied yet): {err}" }
            }
            div { class: "muted", style: "font-size: 0.8rem;", "{description}" }
            if !template_chips.is_empty() {
                div { class: "chip-row",
                    for chip in template_chips {
                        span { class: "chip mono", "{chip}" }
                    }
                }
            }
        }
    }
}
