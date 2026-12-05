//! Caviar operational web dashboard built with Dioxus 0.7 (Web WASM).

mod api;

use caviar_protocol::{
    ApiTokenSummary, HistoryEntrySummary, HistoryStatus, JobId, JobStatus, ProtonAuthRequest,
    ProtonBridgeStatus, QueueJobSummary, TriggerRunStatus, TriggerSummary,
    WorkspaceFileContentResponse,
};
use dioxus::prelude::*;

const STYLES: &str = r#"
:root {
  --bg: #0f1117;
  --panel: #171a23;
  --border: #262b3a;
  --text: #e6e9f2;
  --muted: #939bb4;
  --accent: #5b8cff;
  --ok: #2ecc71;
  --warn: #f1c40f;
  --err: #e74c3c;
}
* { box-sizing: border-box; }
body {
  margin: 0;
  font-family: ui-sans-serif, system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
  background: var(--bg);
  color: var(--text);
  line-height: 1.5;
}
.container { max-width: 1120px; margin: 0 auto; padding: 1.5rem; }
.topbar {
  display: flex; align-items: center; justify-content: space-between;
  border-bottom: 1px solid var(--border); padding-bottom: 1rem; margin-bottom: 1.5rem;
  gap: 1rem; flex-wrap: wrap;
}
.brand { font-size: 1.25rem; font-weight: 700; letter-spacing: 0.02em; }
.nav { display: flex; gap: 0.5rem; flex-wrap: wrap; }
.btn {
  background: var(--panel); color: var(--text); border: 1px solid var(--border);
  padding: 0.45rem 0.85rem; border-radius: 6px; cursor: pointer; font-size: 0.9rem;
}
.btn:hover { border-color: var(--accent); }
.btn-primary { background: var(--accent); border-color: var(--accent); color: #fff; font-weight: 600; }
.btn-danger { border-color: var(--err); color: #ff8a80; }
.btn-active { border-color: var(--accent); background: #1e2538; color: #fff; }
.card {
  background: var(--panel); border: 1px solid var(--border); border-radius: 8px;
  padding: 1rem 1.25rem; margin-bottom: 1rem;
}
.login-box { max-width: 380px; margin: 6rem auto; }
.input {
  width: 100%; padding: 0.55rem 0.75rem; border-radius: 6px;
  border: 1px solid var(--border); background: var(--bg); color: var(--text);
  font-size: 0.95rem;
}
.row { display: flex; gap: 0.75rem; align-items: center; flex-wrap: wrap; }
table { width: 100%; border-collapse: collapse; font-size: 0.9rem; }
th, td { text-align: left; padding: 0.65rem 0.5rem; border-bottom: 1px solid var(--border); vertical-align: top; }
th { color: var(--muted); font-weight: 600; font-size: 0.8rem; text-transform: uppercase; letter-spacing: 0.04em; }
.badge {
  display: inline-block; padding: 0.15rem 0.5rem; border-radius: 999px;
  font-size: 0.75rem; font-weight: 600; text-transform: uppercase;
}
.badge-ok { background: rgba(46, 204, 113, 0.16); color: var(--ok); }
.badge-warn { background: rgba(241, 196, 15, 0.16); color: var(--warn); }
.badge-err { background: rgba(231, 76, 60, 0.18); color: #ff7b72; }
.badge-muted { background: rgba(147, 155, 180, 0.16); color: var(--muted); }
.mono { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 0.82rem; }
.muted { color: var(--muted); }
.banner {
  padding: 0.75rem 1rem; border-radius: 6px; margin-bottom: 1rem; font-size: 0.9rem;
  border: 1px solid var(--border); background: #1c2233;
}
.banner-err { border-color: var(--err); background: rgba(231, 76, 60, 0.12); color: #ffb3ad; }
.banner-ok { border-color: var(--ok); background: rgba(46, 204, 113, 0.12); color: #9cf0bd; }
pre {
  background: var(--bg); border: 1px solid var(--border); border-radius: 6px;
  padding: 0.75rem; overflow-x: auto; font-size: 0.82rem; margin: 0.5rem 0 0;
}
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Queue,
    History,
    Triggers,
    Tokens,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthState {
    Loading,
    Unauthenticated,
    Authenticated,
}

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let mut auth_state = use_signal(|| AuthState::Loading);

    use_effect(move || {
        spawn(async move {
            match api::auth_me().await {
                Ok(Some(_)) => auth_state.set(AuthState::Authenticated),
                Ok(None) | Err(_) => auth_state.set(AuthState::Unauthenticated),
            }
        });
    });

    rsx! {
        style { {STYLES} }
        match auth_state() {
            AuthState::Loading => rsx! {
                div { class: "container", p { class: "muted", "Checking session..." } }
            },
            AuthState::Unauthenticated => rsx! {
                LoginView { on_logged_in: move |_| auth_state.set(AuthState::Authenticated) }
            },
            AuthState::Authenticated => rsx! {
                DashboardView { on_logged_out: move |_| auth_state.set(AuthState::Unauthenticated) }
            },
        }
    }
}

#[component]
fn LoginView(on_logged_in: EventHandler<()>) -> Element {
    let mut password = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut submitting = use_signal(|| false);

    let on_submit = move |evt: FormEvent| {
        evt.prevent_default();
        if submitting() {
            return;
        }
        let pw = password();
        submitting.set(true);
        error.set(None);
        spawn(async move {
            match api::login(pw).await {
                Ok(_) => {
                    password.set(String::new());
                    on_logged_in.call(());
                }
                Err(msg) => error.set(Some(msg)),
            }
            submitting.set(false);
        });
    };

    rsx! {
        div { class: "container",
            div { class: "card login-box",
                h2 { style: "margin-top: 0;", "Caviar" }
                p { class: "muted", "Sign in with your configured password." }
                if let Some(err) = error() {
                    div { class: "banner banner-err", "{err}" }
                }
                form { onsubmit: on_submit,
                    div { style: "margin-bottom: 0.75rem;",
                        input {
                            class: "input",
                            r#type: "password",
                            placeholder: "Password",
                            value: "{password}",
                            oninput: move |e| password.set(e.value()),
                        }
                    }
                    button {
                        class: "btn btn-primary",
                        r#type: "submit",
                        disabled: submitting(),
                        style: "width: 100%;",
                        if submitting() { "Signing in..." } else { "Sign In" }
                    }
                }
            }
        }
    }
}

#[component]
fn DashboardView(on_logged_out: EventHandler<()>) -> Element {
    let mut active_tab = use_signal(|| Tab::Queue);
    let mut refresh_nonce = use_signal(|| 0u64);

    let on_logout = move |_| {
        spawn(async move {
            let _ = api::logout().await;
            on_logged_out.call(());
        });
    };

    rsx! {
        div { class: "container",
            header { class: "topbar",
                div { class: "brand", "Caviar" }
                nav { class: "nav",
                    button {
                        class: if active_tab() == Tab::Queue { "btn btn-active" } else { "btn" },
                        onclick: move |_| active_tab.set(Tab::Queue),
                        "Queue"
                    }
                    button {
                        class: if active_tab() == Tab::History { "btn btn-active" } else { "btn" },
                        onclick: move |_| active_tab.set(Tab::History),
                        "History"
                    }
                    button {
                        class: if active_tab() == Tab::Triggers { "btn btn-active" } else { "btn" },
                        onclick: move |_| active_tab.set(Tab::Triggers),
                        "Triggers"
                    }
                    button {
                        class: if active_tab() == Tab::Tokens { "btn btn-active" } else { "btn" },
                        onclick: move |_| active_tab.set(Tab::Tokens),
                        "API Tokens"
                    }
                }
                div { class: "row",
                    button {
                        class: "btn",
                        onclick: move |_| refresh_nonce.set(refresh_nonce() + 1),
                        "Refresh"
                    }
                    button {
                        class: "btn btn-danger",
                        onclick: on_logout,
                        "Logout"
                    }
                }
            }

            match active_tab() {
                Tab::Queue => rsx! { QueuePanel { refresh_nonce: refresh_nonce() } },
                Tab::History => rsx! { HistoryPanel { refresh_nonce: refresh_nonce() } },
                Tab::Triggers => rsx! { TriggersPanel { refresh_nonce: refresh_nonce() } },
                Tab::Tokens => rsx! { TokensPanel { refresh_nonce: refresh_nonce() } },
            }
        }
    }
}

#[component]
fn QueuePanel(refresh_nonce: u64) -> Element {
    let mut jobs = use_signal(Vec::<QueueJobSummary>::new);
    let mut notice = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<String>);
    let mut inspected_job = use_signal(|| None::<(JobId, Vec<String>)>);
    let mut preview = use_signal(|| None::<WorkspaceFileContentResponse>);
    let mut local_reload = use_signal(|| 0u64);

    use_effect(move || {
        let _ = refresh_nonce;
        let _ = local_reload();
        spawn(async move {
            match api::list_queue().await {
                Ok(list) => {
                    error.set(None);
                    jobs.set(list);
                }
                Err(msg) => error.set(Some(msg)),
            }
        });
    });

    rsx! {
        div { class: "card",
            h3 { style: "margin-top: 0;", "Active & Dead-Letter Queue" }
            if let Some(msg) = notice() {
                div { class: "banner banner-ok", "{msg}" }
            }
            if let Some(err) = error() {
                div { class: "banner banner-err", "{err}" }
            }
            if jobs().is_empty() {
                p { class: "muted", "Queue is empty." }
            } else {
                table {
                    thead {
                        tr {
                            th { "Job ID" }
                            th { "Topic / Node" }
                            th { "Status" }
                            th { "Attempts" }
                            th { "Last Error" }
                            th { "Actions" }
                        }
                    }
                    tbody {
                        for job in jobs() {
                            {
                                let job_id = job.id;
                                let status = job.status;
                                let badge_class = match status {
                                    JobStatus::Pending => "badge badge-muted",
                                    JobStatus::Running => "badge badge-ok",
                                    JobStatus::WaitingRetry => "badge badge-warn",
                                    JobStatus::DeadLetter => "badge badge-err",
                                };
                                rsx! {
                                    tr { key: "{job_id}",
                                        td { class: "mono", "{job_id}" }
                                        td {
                                            div { "{job.topic}" }
                                            div { class: "muted mono", "step {job.step_index}: {job.current_node_id}" }
                                        }
                                        td { span { class: "{badge_class}", "{status}" } }
                                        td { "{job.attempt} / {job.max_attempts}" }
                                        td { class: "muted", "{job.last_error.clone().unwrap_or_default()}" }
                                        td {
                                            div { class: "row",
                                                if status == JobStatus::DeadLetter {
                                                    button {
                                                        class: "btn btn-primary",
                                                        onclick: move |_| {
                                                            spawn(async move {
                                                                match api::retry_job(job_id).await {
                                                                    Ok(_) => {
                                                                        notice.set(Some(format!("Re-queued {job_id}")));
                                                                        local_reload.set(local_reload() + 1);
                                                                    }
                                                                    Err(e) => error.set(Some(e)),
                                                                }
                                                            });
                                                        },
                                                        "Retry"
                                                    }
                                                }
                                                button {
                                                    class: "btn",
                                                    onclick: move |_| {
                                                        preview.set(None);
                                                        spawn(async move {
                                                            match api::list_job_files(job_id).await {
                                                                Ok(resp) => inspected_job.set(Some((resp.job_id, resp.files))),
                                                                Err(e) => error.set(Some(e)),
                                                            }
                                                        });
                                                    },
                                                    "Files"
                                                }
                                                button {
                                                    class: "btn btn-danger",
                                                    onclick: move |_| {
                                                        spawn(async move {
                                                            match api::cancel_job(job_id).await {
                                                                Ok(()) => {
                                                                    notice.set(Some(format!("Cancelled & cleaned up {job_id}")));
                                                                    inspected_job.set(None);
                                                                    preview.set(None);
                                                                    local_reload.set(local_reload() + 1);
                                                                }
                                                                Err(e) => error.set(Some(e)),
                                                            }
                                                        });
                                                    },
                                                    "Cancel"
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

        if let Some((job_id, files)) = inspected_job() {
            div { class: "card",
                div { class: "row", style: "justify-content: space-between;",
                    h4 { style: "margin: 0;", "Workspace Files — {job_id}" }
                    button {
                        class: "btn",
                        onclick: move |_| {
                            inspected_job.set(None);
                            preview.set(None);
                        },
                        "Close"
                    }
                }
                if files.is_empty() {
                    p { class: "muted", "No files found in workspace." }
                } else {
                    div { class: "row", style: "margin-top: 0.75rem;",
                        for filename in files {
                            {
                                let name_clone = filename.clone();
                                rsx! {
                                    button {
                                        class: "btn mono",
                                        onclick: move |_| {
                                            let f = name_clone.clone();
                                            spawn(async move {
                                                match api::read_job_file(job_id, &f).await {
                                                    Ok(content) => preview.set(Some(content)),
                                                    Err(e) => error.set(Some(e)),
                                                }
                                            });
                                        },
                                        "{filename}"
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(file_preview) = preview() {
                    div { style: "margin-top: 0.75rem;",
                        div { class: "muted mono",
                            "{file_preview.filename}"
                            if file_preview.truncated { " (truncated to 64 KB)" }
                        }
                        pre { "{file_preview.content}" }
                    }
                }
            }
        }
    }
}

#[component]
fn HistoryPanel(refresh_nonce: u64) -> Element {
    let mut items = use_signal(Vec::<HistoryEntrySummary>::new);
    let mut topic_filter = use_signal(String::new);
    let mut status_filter = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);

    use_effect(move || {
        let _ = refresh_nonce;
        let topic = topic_filter();
        let status = status_filter();
        spawn(async move {
            match api::list_history(&topic, &status).await {
                Ok(resp) => {
                    error.set(None);
                    items.set(resp.items);
                }
                Err(msg) => error.set(Some(msg)),
            }
        });
    });

    rsx! {
        div { class: "card",
            div { class: "row", style: "justify-content: space-between; margin-bottom: 1rem;",
                h3 { style: "margin: 0;", "Execution History" }
                div { class: "row",
                    input {
                        class: "input",
                        style: "width: 200px;",
                        placeholder: "Filter topic...",
                        value: "{topic_filter}",
                        oninput: move |e| topic_filter.set(e.value()),
                    }
                    select {
                        class: "input",
                        style: "width: 150px;",
                        value: "{status_filter}",
                        onchange: move |e| status_filter.set(e.value()),
                        option { value: "", "All statuses" }
                        option { value: "completed", "Completed" }
                        option { value: "failed", "Failed" }
                        option { value: "cancelled", "Cancelled" }
                    }
                }
            }

            if let Some(err) = error() {
                div { class: "banner banner-err", "{err}" }
            }

            if items().is_empty() {
                p { class: "muted", "No history entries yet." }
            } else {
                table {
                    thead {
                        tr {
                            th { "Job ID" }
                            th { "Topic" }
                            th { "Status" }
                            th { "Duration" }
                            th { "Summary" }
                            th { "Steps" }
                        }
                    }
                    tbody {
                        for entry in items() {
                            {
                                let badge = match entry.status {
                                    HistoryStatus::Completed => "badge badge-ok",
                                    HistoryStatus::Failed => "badge badge-err",
                                    HistoryStatus::Cancelled => "badge badge-muted",
                                };
                                let duration_ms = entry.finished_at_ms.saturating_sub(entry.started_at_ms);
                                let summary_text = serde_json::to_string(&entry.summary).unwrap_or_default();
                                rsx! {
                                    tr { key: "{entry.id}",
                                        td { class: "mono", "{entry.id}" }
                                        td { "{entry.topic}" }
                                        td { span { class: "{badge}", "{entry.status}" } }
                                        td { class: "mono", "{duration_ms} ms" }
                                        td { class: "mono", "{summary_text}" }
                                        td { "{entry.node_trace.len()}" }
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
fn ProtonBridgeCard(refresh_nonce: u64) -> Element {
    let mut status = use_signal(|| None::<ProtonBridgeStatus>);
    let mut loading = use_signal(|| false);
    let mut submitting = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);

    let mut email = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut totp = use_signal(String::new);
    let mut mailbox_password = use_signal(String::new);

    let mut local_reload = use_signal(|| 0u64);

    use_effect(move || {
        let _ = refresh_nonce;
        let _ = local_reload();
        loading.set(true);
        spawn(async move {
            match api::proton_status().await {
                Ok(st) => {
                    error.set(None);
                    status.set(Some(st));
                }
                Err(err) => error.set(Some(err)),
            }
            loading.set(false);
        });
    });

    let on_auth_submit = move |evt: FormEvent| {
        evt.prevent_default();
        if submitting() {
            return;
        }
        let req = ProtonAuthRequest {
            email: email().trim().to_string(),
            password: password(),
            totp: Some(totp().trim().to_string()).filter(|s| !s.is_empty()),
            mailbox_password: Some(mailbox_password()).filter(|s| !s.is_empty()),
        };
        // Clear secrets from UI state immediately
        password.set(String::new());
        totp.set(String::new());
        mailbox_password.set(String::new());

        submitting.set(true);
        error.set(None);
        notice.set(None);

        spawn(async move {
            match api::proton_auth(&req).await {
                Ok(st) => {
                    notice.set(Some("Proton Mail Bridge authenticated.".to_string()));
                    status.set(Some(st));
                }
                Err(err) => error.set(Some(err)),
            }
            submitting.set(false);
        });
    };

    rsx! {
        div { class: "card",
            div { class: "row", style: "justify-content: space-between; margin-bottom: 0.75rem;",
                div { class: "row",
                    h3 { style: "margin: 0;", "Proton Mail Bridge" }
                    if let Some(st) = status() {
                        if st.mode == "imap" {
                            span { class: "badge badge-muted", "direct imap" }
                        } else if !st.reachable {
                            span { class: "badge badge-err", "unreachable" }
                        } else if st.authenticated && st.imap_ready {
                            span { class: "badge badge-ok", "connected" }
                        } else if st.authenticated {
                            span { class: "badge badge-warn", "starting imap" }
                        } else {
                            span { class: "badge badge-warn", "not authenticated" }
                        }
                    }
                }
                div { class: "row",
                    button {
                        class: "btn",
                        disabled: loading(),
                        onclick: move |_| {
                            notice.set(None);
                            local_reload.set(local_reload() + 1);
                        },
                        if loading() { "Testing..." } else { "Test Connection" }
                    }
                    if let Some(st) = status() {
                        if st.mode == "sidecar" && st.authenticated {
                            button {
                                class: "btn btn-danger",
                                onclick: move |_| {
                                    notice.set(None);
                                    error.set(None);
                                    spawn(async move {
                                        match api::proton_logout().await {
                                            Ok(st) => {
                                                notice.set(Some("Bridge disconnected.".to_string()));
                                                status.set(Some(st));
                                            }
                                            Err(err) => error.set(Some(err)),
                                        }
                                    });
                                },
                                "Disconnect"
                            }
                        }
                    }
                }
            }

            if let Some(msg) = notice() {
                div { class: "banner banner-ok", "{msg}" }
            }
            if let Some(err) = error() {
                div { class: "banner banner-err", "{err}" }
            }

            if let Some(st) = status() {
                if let Some(account) = &st.account {
                    div { class: "muted mono", "Account: {account}" }
                }
                if let Some(st_err) = &st.error {
                    div { class: "banner banner-err", style: "margin-top: 0.5rem;", "{st_err}" }
                }

                if st.mode == "sidecar" && st.reachable && !st.authenticated {
                    p { class: "muted", style: "margin-top: 0.5rem;",
                        "Sign in once to connect Proton Mail Bridge. Credentials are passed directly to your local sidecar in memory and are never stored by Caviar."
                    }
                    form { onsubmit: on_auth_submit,
                        div { class: "row", style: "margin-bottom: 0.65rem;",
                            input {
                                class: "input",
                                style: "max-width: 260px;",
                                r#type: "email",
                                placeholder: "Proton email",
                                value: "{email}",
                                oninput: move |e| email.set(e.value()),
                            }
                            input {
                                class: "input",
                                style: "max-width: 220px;",
                                r#type: "password",
                                placeholder: "Proton password",
                                value: "{password}",
                                oninput: move |e| password.set(e.value()),
                            }
                            input {
                                class: "input",
                                style: "max-width: 150px;",
                                placeholder: "2FA code (optional)",
                                value: "{totp}",
                                oninput: move |e| totp.set(e.value()),
                            }
                            input {
                                class: "input",
                                style: "max-width: 220px;",
                                r#type: "password",
                                placeholder: "Mailbox password (optional)",
                                value: "{mailbox_password}",
                                oninput: move |e| mailbox_password.set(e.value()),
                            }
                        }
                        button {
                            class: "btn btn-primary",
                            r#type: "submit",
                            disabled: submitting(),
                            if submitting() { "Connecting..." } else { "Authenticate Bridge" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn TriggersPanel(refresh_nonce: u64) -> Element {
    let mut triggers = use_signal(Vec::<TriggerSummary>::new);
    let mut notice = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<String>);
    let mut running_id = use_signal(|| None::<String>);
    let mut local_reload = use_signal(|| 0u64);

    use_effect(move || {
        let _ = refresh_nonce;
        let _ = local_reload();
        spawn(async move {
            match api::list_triggers().await {
                Ok(list) => {
                    error.set(None);
                    triggers.set(list);
                }
                Err(msg) => error.set(Some(msg)),
            }
        });
    });

    rsx! {
        ProtonBridgeCard { refresh_nonce }
        div { class: "card",
            h3 { style: "margin-top: 0;", "Triggers" }
            if let Some(msg) = notice() {
                div { class: "banner banner-ok", "{msg}" }
            }
            if let Some(err) = error() {
                div { class: "banner banner-err", "{err}" }
            }
            if triggers().is_empty() {
                p { class: "muted", "No triggers registered." }
            } else {
                for trig in triggers() {
                    {
                        let id = trig.id.clone();
                        let is_running = running_id().as_deref() == Some(id.as_str());
                        let badge = match trig.last_status {
                            TriggerRunStatus::Ok => "badge badge-ok",
                            TriggerRunStatus::Error => "badge badge-err",
                            TriggerRunStatus::Idle => "badge badge-muted",
                        };
                        let cursor_str = serde_json::to_string(&trig.cursor).unwrap_or_default();
                        rsx! {
                            div { key: "{id}", class: "card",
                                div { class: "row", style: "justify-content: space-between;",
                                    div {
                                        strong { class: "mono", "{id}" }
                                        span { style: "margin-left: 0.75rem;", class: "{badge}", "{trig.last_status}" }
                                        span { style: "margin-left: 0.75rem;", class: "muted mono", "{trig.schedule}" }
                                    }
                                    button {
                                        class: "btn btn-primary",
                                        disabled: is_running,
                                        onclick: move |_| {
                                            let target = id.clone();
                                            running_id.set(Some(target.clone()));
                                            notice.set(None);
                                            error.set(None);
                                            spawn(async move {
                                                match api::run_trigger(&target).await {
                                                    Ok(res) => {
                                                        notice.set(Some(format!(
                                                            "Trigger '{}' completed: {} enqueued, {} skipped",
                                                            res.trigger_id, res.jobs_enqueued, res.events_skipped
                                                        )));
                                                    }
                                                    Err(e) => error.set(Some(e)),
                                                }
                                                running_id.set(None);
                                                local_reload.set(local_reload() + 1);
                                            });
                                        },
                                        if is_running { "Running..." } else { "Run Now" }
                                    }
                                }
                                if let Some(err_msg) = &trig.last_error {
                                    div { class: "banner banner-err", style: "margin-top: 0.75rem; margin-bottom: 0;", "{err_msg}" }
                                }
                                div { class: "muted mono", style: "margin-top: 0.5rem;", "cursor: {cursor_str}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn TokensPanel(refresh_nonce: u64) -> Element {
    let mut tokens = use_signal(Vec::<ApiTokenSummary>::new);
    let mut name = use_signal(String::new);
    let mut created_secret = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<String>);
    let mut local_reload = use_signal(|| 0u64);

    use_effect(move || {
        let _ = refresh_nonce;
        let _ = local_reload();
        spawn(async move {
            match api::list_tokens().await {
                Ok(list) => {
                    error.set(None);
                    tokens.set(list);
                }
                Err(msg) => error.set(Some(msg)),
            }
        });
    });

    let on_create = move |evt: FormEvent| {
        evt.prevent_default();
        let token_name = name().trim().to_string();
        if token_name.is_empty() {
            return;
        }
        error.set(None);
        spawn(async move {
            match api::create_token(token_name, None).await {
                Ok(resp) => {
                    name.set(String::new());
                    created_secret.set(Some(resp.plaintext_token));
                    local_reload.set(local_reload() + 1);
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };

    rsx! {
        div { class: "card",
            h3 { style: "margin-top: 0;", "Long-Lived API Tokens" }
            if let Some(err) = error() {
                div { class: "banner banner-err", "{err}" }
            }
            if let Some(secret) = created_secret() {
                div { class: "banner banner-ok",
                    div { strong { "Token created — copy it now (it will not be shown again):" } }
                    pre { "{secret}" }
                }
            }

            form { onsubmit: on_create, class: "row", style: "margin-bottom: 1rem;",
                input {
                    class: "input",
                    style: "max-width: 280px;",
                    placeholder: "Token name (e.g. mobile-app)",
                    value: "{name}",
                    oninput: move |e| name.set(e.value()),
                }
                button { class: "btn btn-primary", r#type: "submit", "Create Token" }
            }

            if tokens().is_empty() {
                p { class: "muted", "No API tokens created yet." }
            } else {
                table {
                    thead {
                        tr {
                            th { "Name" }
                            th { "Prefix" }
                            th { "Status" }
                            th { "Actions" }
                        }
                    }
                    tbody {
                        for tok in tokens() {
                            {
                                let id = tok.id.clone();
                                let revoked = tok.revoked_at_ms.is_some();
                                rsx! {
                                    tr { key: "{id}",
                                        td { "{tok.name}" }
                                        td { class: "mono", "{tok.token_prefix}..." }
                                        td {
                                            if revoked {
                                                span { class: "badge badge-err", "revoked" }
                                            } else {
                                                span { class: "badge badge-ok", "active" }
                                            }
                                        }
                                        td {
                                            if !revoked {
                                                button {
                                                    class: "btn btn-danger",
                                                    onclick: move |_| {
                                                        let target = id.clone();
                                                        spawn(async move {
                                                            match api::revoke_token(&target).await {
                                                                Ok(()) => local_reload.set(local_reload() + 1),
                                                                Err(e) => error.set(Some(e)),
                                                            }
                                                        });
                                                    },
                                                    "Revoke"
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
    }
}
