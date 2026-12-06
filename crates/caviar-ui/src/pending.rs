//! Action Needed (Pending Workflows) panel for jobs paused in `waiting_input`
//! by a `human_input` workflow step (e.g. downloading an invoice PDF from a portal URL).

use std::collections::HashMap;

use caviar_protocol::{HumanInputRequest, JobStatus, QueueJobSummary};
use dioxus::prelude::*;

use crate::api;

#[component]
pub fn PendingActionsPanel(refresh_nonce: u64, on_count_changed: EventHandler<usize>) -> Element {
    let mut jobs = use_signal(Vec::<QueueJobSummary>::new);
    let mut notice = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<String>);
    let mut local_reload = use_signal(|| 0u64);

    use_effect(move || {
        let _ = refresh_nonce;
        let _ = local_reload();
        spawn(async move {
            match api::list_queue().await {
                Ok(all) => {
                    let waiting: Vec<QueueJobSummary> = all
                        .into_iter()
                        .filter(|j| j.status == JobStatus::WaitingInput)
                        .collect();
                    on_count_changed.call(waiting.len());
                    error.set(None);
                    jobs.set(waiting);
                }
                Err(msg) => error.set(Some(msg)),
            }
        });
    });

    rsx! {
        div { class: "card",
            h3 { style: "margin-top: 0;", "Pending Workflows (Action Needed)" }
            p { class: "muted", style: "margin-top: 0;",
                "Workflows paused by a Human Intervention step. Open any portal link, upload the requested invoice/file, and submit to resume automatically."
            }
            if let Some(msg) = notice() {
                div { class: "banner banner-ok", "{msg}" }
            }
            if let Some(err) = error() {
                div { class: "banner banner-err", "{err}" }
            }
            if jobs().is_empty() {
                p { class: "muted", "No workflows waiting for your input right now." }
            } else {
                for job in jobs() {
                    PendingActionCard {
                        key: "{job.id}",
                        job: job.clone(),
                        on_done: move |msg: String| {
                            notice.set(Some(msg));
                            error.set(None);
                            local_reload.set(local_reload() + 1);
                        },
                        on_error: move |err: String| {
                            error.set(Some(err));
                        },
                    }
                }
            }
        }
    }
}

#[component]
fn PendingActionCard(
    job: QueueJobSummary,
    on_done: EventHandler<String>,
    on_error: EventHandler<String>,
) -> Element {
    let request = job.input_request.clone().unwrap_or(HumanInputRequest {
        title: format!("Input required for {}", job.workflow_name),
        message: String::new(),
        links: vec![],
        accept_file: true,
        accepted_extensions: vec![".pdf".to_string()],
        fields: vec![],
    });

    let mut uploaded_files = use_signal(Vec::<(String, Vec<u8>)>::new);
    let mut field_values = use_signal(HashMap::<String, String>::new);
    let mut submitting = use_signal(|| false);

    let accept_attr = if request.accepted_extensions.is_empty() {
        String::new()
    } else {
        request.accepted_extensions.join(",")
    };
    let job_id = job.id;
    let wf_name = job.workflow_name.clone();

    rsx! {
        div { class: "card", style: "background: var(--bg); border-color: var(--warn);",
            div { class: "row", style: "justify-content: space-between; margin-bottom: 0.5rem;",
                div { class: "row",
                    span { class: "badge badge-warn", "action needed" }
                    strong { "{request.title}" }
                }
                span { class: "muted mono", "{wf_name} · {job_id}" }
            }

            if !request.message.is_empty() {
                p { style: "margin: 0.35rem 0 0.75rem;", "{request.message}" }
            }

            if !request.links.is_empty() {
                div { class: "row", style: "margin-bottom: 0.75rem;",
                    for link in &request.links {
                        a {
                            class: "btn btn-primary",
                            style: "text-decoration: none;",
                            href: "{link.url}",
                            target: "_blank",
                            rel: "noopener noreferrer",
                            "↗ {link.label}"
                        }
                    }
                }
            }

            if request.accept_file {
                div { style: "margin-bottom: 0.75rem;",
                    label { class: "field-label", "Upload File" }
                    input {
                        class: "input",
                        r#type: "file",
                        accept: "{accept_attr}",
                        onchange: move |evt: FormEvent| {
                            let files = evt.files();
                            spawn(async move {
                                let mut loaded = Vec::new();
                                for file in files {
                                    if let Ok(bytes) = file.read_bytes().await {
                                        loaded.push((file.name(), bytes.to_vec()));
                                    }
                                }
                                uploaded_files.set(loaded);
                            });
                        },
                    }
                    if !uploaded_files().is_empty() {
                        div { class: "muted mono", style: "margin-top: 0.3rem; font-size: 0.8rem;",
                            for (name, bytes) in uploaded_files() {
                                span { style: "margin-right: 0.75rem;", "Selected: {name} ({bytes.len()} bytes)" }
                            }
                        }
                    }
                }
            }

            for field in &request.fields {
                {
                    let key = field.key.clone();
                    let val = field_values().get(&key).cloned().unwrap_or_default();
                    let placeholder = field.placeholder.clone().unwrap_or_default();
                    rsx! {
                        div { key: "{key}", style: "margin-bottom: 0.65rem;",
                            label { class: "field-label", "{field.label}" }
                            input {
                                class: "input",
                                placeholder: "{placeholder}",
                                value: "{val}",
                                oninput: move |e| {
                                    field_values.write().insert(key.clone(), e.value());
                                },
                            }
                        }
                    }
                }
            }

            div { class: "row", style: "margin-top: 0.75rem;",
                button {
                    class: "btn btn-primary",
                    disabled: submitting(),
                    onclick: move |_| {
                        if submitting() {
                            return;
                        }
                        submitting.set(true);
                        let fields_vec: Vec<(String, String)> = field_values()
                            .into_iter()
                            .collect();
                        let files_vec = uploaded_files();
                        spawn(async move {
                            match api::submit_human_input(job_id, &fields_vec, &files_vec).await {
                                Ok(resp) => {
                                    on_done.call(format!(
                                        "Submitted input for job {job_id} ({} file(s)); workflow resumed.",
                                        resp.files.len()
                                    ));
                                }
                                Err(err) => on_error.call(err),
                            }
                            submitting.set(false);
                        });
                    },
                    if submitting() { "Submitting..." } else { "Submit & Resume" }
                }
                button {
                    class: "btn btn-danger",
                    disabled: submitting(),
                    onclick: move |_| {
                        spawn(async move {
                            match api::cancel_job(job_id).await {
                                Ok(()) => on_done.call(format!("Cancelled job {job_id}.")),
                                Err(err) => on_error.call(err),
                            }
                        });
                    },
                    "Cancel"
                }
            }
        }
    }
}
