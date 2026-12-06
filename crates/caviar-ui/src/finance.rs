//! Personal Finance (Expense Ledger) dashboard tab:
//! - Monthly EUR overview & Essential vs. Non-Essential budget progress bars
//! - Bank CSV upload with optional OpenRouter AI column auto-detection & classification
//! - Transactions ledger with inline category/essentiality editing, AI classify, and "+ Rule"
//! - Budgets, deterministic rules, bank accounts, and archived invoices/documents

use std::str::FromStr;

use caviar_protocol::{
    CreateAccountRequest, CreateRuleRequest, CsvProfile, DocumentMatchStatus, EntryKind,
    Essentiality, FinanceAccount, FinanceBudget, FinanceCategory, FinanceDocument,
    FinanceLedgerEntry, FinanceMonthlySummary, FinanceRule, LedgerEntryStatus,
    UpdateLedgerEntryRequest, UpsertBudgetRequest,
};
use dioxus::prelude::*;

use crate::api;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FinanceSubTab {
    Transactions,
    ImportCsv,
    BudgetsRules,
    AccountsDocs,
}

fn format_eur(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    format!("{sign}{}.{:02} €", abs / 100, abs % 100)
}

fn parse_eur_input_to_cents(raw: &str) -> Option<i64> {
    let normalized = raw.trim().replace(['€', ' '], "").replace(',', ".");
    if normalized.is_empty() {
        return None;
    }
    let val: f64 = normalized.parse().ok()?;
    Some((val * 100.0).round() as i64)
}

fn step_month(ym: &str, delta: i32) -> String {
    let mut parts = ym.split('-');
    let y: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(2026);
    let m: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(12);
    let total = y * 12 + (m - 1) + delta;
    let ny = total.div_euclid(12);
    let nm = total.rem_euclid(12) + 1;
    format!("{ny:04}-{nm:02}")
}

#[component]
pub fn FinancePanel(refresh_nonce: u64) -> Element {
    let mut sub_tab = use_signal(|| FinanceSubTab::Transactions);
    let mut month = use_signal(|| "2026-12".to_string());
    let mut needs_review_only = use_signal(|| false);

    let mut summary = use_signal(|| None::<FinanceMonthlySummary>);
    let mut entries = use_signal(Vec::<FinanceLedgerEntry>::new);
    let mut categories = use_signal(Vec::<FinanceCategory>::new);
    let mut accounts = use_signal(Vec::<FinanceAccount>::new);
    let mut rules = use_signal(Vec::<FinanceRule>::new);
    let mut budgets = use_signal(Vec::<FinanceBudget>::new);
    let mut documents = use_signal(Vec::<FinanceDocument>::new);

    let mut notice = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<String>);
    let mut local_reload = use_signal(|| 0u64);

    use_effect(move || {
        let _ = refresh_nonce;
        let _ = local_reload();
        let cur_month = month();
        let review_only = needs_review_only();
        spawn(async move {
            match api::finance_summary(&cur_month).await {
                Ok(s) => {
                    summary.set(Some(s));
                    error.set(None);
                }
                Err(err) => error.set(Some(err)),
            }
            if let Ok(list) = api::finance_list_entries(&cur_month, review_only).await {
                entries.set(list);
            }
            if let Ok(list) = api::finance_list_categories().await {
                categories.set(list);
            }
            if let Ok(list) = api::finance_list_accounts().await {
                accounts.set(list);
            }
            if let Ok(list) = api::finance_list_rules().await {
                rules.set(list);
            }
            if let Ok(list) = api::finance_list_budgets().await {
                budgets.set(list);
            }
            if let Ok(list) = api::finance_list_documents().await {
                documents.set(list);
            }
        });
    });

    rsx! {
        // Monthly Overview & Budget Progress Bars
        div { class: "card",
            div { class: "row", style: "justify-content: space-between; margin-bottom: 0.75rem;",
                div { class: "row",
                    h3 { style: "margin: 0;", "Personal Finance" }
                    button {
                        class: "btn",
                        onclick: move |_| month.set(step_month(&month(), -1)),
                        "◀"
                    }
                    input {
                        class: "input mono",
                        style: "width: 115px; text-align: center;",
                        value: "{month}",
                        oninput: move |e| month.set(e.value()),
                    }
                    button {
                        class: "btn",
                        onclick: move |_| month.set(step_month(&month(), 1)),
                        "▶"
                    }
                }
                div { class: "row",
                    button {
                        class: if sub_tab() == FinanceSubTab::Transactions { "btn btn-active" } else { "btn" },
                        onclick: move |_| sub_tab.set(FinanceSubTab::Transactions),
                        "Transactions"
                    }
                    button {
                        class: if sub_tab() == FinanceSubTab::ImportCsv { "btn btn-active" } else { "btn" },
                        onclick: move |_| sub_tab.set(FinanceSubTab::ImportCsv),
                        "Import CSV"
                    }
                    button {
                        class: if sub_tab() == FinanceSubTab::BudgetsRules { "btn btn-active" } else { "btn" },
                        onclick: move |_| sub_tab.set(FinanceSubTab::BudgetsRules),
                        "Budgets & Rules"
                    }
                    button {
                        class: if sub_tab() == FinanceSubTab::AccountsDocs { "btn btn-active" } else { "btn" },
                        onclick: move |_| sub_tab.set(FinanceSubTab::AccountsDocs),
                        "Accounts & Docs"
                    }
                }
            }

            if let Some(msg) = notice() {
                div { class: "banner banner-ok", "{msg}" }
            }
            if let Some(err) = error() {
                div { class: "banner banner-err", "{err}" }
            }

            if let Some(s) = summary() {
                div { class: "kpi-grid",
                    div { class: "kpi-card",
                        div { class: "kpi-label", "Total Spent" }
                        div { class: "kpi-value", "{format_eur(s.total_expense_cents)}" }
                    }
                    div { class: "kpi-card",
                        div { class: "kpi-label", "Essential" }
                        div { class: "kpi-value", style: "color: var(--ok);", "{format_eur(s.essential_cents)}" }
                    }
                    div { class: "kpi-card",
                        div { class: "kpi-label", "Non-Essential" }
                        div { class: "kpi-value", style: "color: var(--warn);", "{format_eur(s.non_essential_cents)}" }
                    }
                    div { class: "kpi-card",
                        div { class: "kpi-label", "Income" }
                        div { class: "kpi-value", "{format_eur(s.total_income_cents)}" }
                    }
                    div { class: "kpi-card",
                        div { class: "kpi-label", "Needs Review" }
                        div { class: "kpi-value", "{s.needs_review_count}" }
                    }
                }

                if !s.budgets.is_empty() {
                    div { style: "margin-top: 1rem;",
                        for bp in &s.budgets {
                            {
                                let pct_clamped = bp.percent_used.clamp(0.0, 100.0);
                                let bar_color = if bp.percent_used >= 100.0 {
                                    "var(--err)"
                                } else if bp.percent_used >= f64::from(bp.budget.warn_threshold_pct) {
                                    "var(--warn)"
                                } else {
                                    "var(--ok)"
                                };
                                rsx! {
                                    div { key: "{bp.budget.id}", style: "margin-bottom: 0.65rem;",
                                        div { class: "row", style: "justify-content: space-between; font-size: 0.85rem;",
                                            strong { "{bp.budget.name}" }
                                            span { class: "mono",
                                                "{format_eur(bp.spent_cents)} / {format_eur(bp.budget.monthly_limit_cents)} ({bp.percent_used:.0}%)"
                                            }
                                        }
                                        div { class: "progress-track",
                                            div {
                                                class: "progress-fill",
                                                style: "width: {pct_clamped:.1}%; background: {bar_color};",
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

        // Active Sub-Panel
        match sub_tab() {
            FinanceSubTab::Transactions => rsx! {
                TransactionsSection {
                    entries: entries(),
                    categories: categories(),
                    needs_review_only: needs_review_only(),
                    on_toggle_review: move |v| needs_review_only.set(v),
                    on_notice: move |msg| {
                        notice.set(Some(msg));
                        error.set(None);
                        local_reload.set(local_reload() + 1);
                    },
                    on_error: move |err| error.set(Some(err)),
                }
            },
            FinanceSubTab::ImportCsv => rsx! {
                CsvImportSection {
                    accounts: accounts(),
                    on_imported: move |msg| {
                        notice.set(Some(msg));
                        error.set(None);
                        local_reload.set(local_reload() + 1);
                    },
                    on_error: move |err| error.set(Some(err)),
                }
            },
            FinanceSubTab::BudgetsRules => rsx! {
                BudgetsAndRulesSection {
                    budgets: budgets(),
                    rules: rules(),
                    categories: categories(),
                    on_changed: move |msg| {
                        notice.set(Some(msg));
                        error.set(None);
                        local_reload.set(local_reload() + 1);
                    },
                    on_error: move |err| error.set(Some(err)),
                }
            },
            FinanceSubTab::AccountsDocs => rsx! {
                AccountsAndDocsSection {
                    accounts: accounts(),
                    documents: documents(),
                    entries: entries(),
                    on_changed: move |msg| {
                        notice.set(Some(msg));
                        error.set(None);
                        local_reload.set(local_reload() + 1);
                    },
                    on_error: move |err| error.set(Some(err)),
                }
            },
        }
    }
}

#[component]
fn TransactionsSection(
    entries: Vec<FinanceLedgerEntry>,
    categories: Vec<FinanceCategory>,
    needs_review_only: bool,
    on_toggle_review: EventHandler<bool>,
    on_notice: EventHandler<String>,
    on_error: EventHandler<String>,
) -> Element {
    rsx! {
        div { class: "card",
            div { class: "row", style: "justify-content: space-between; margin-bottom: 0.75rem;",
                h3 { style: "margin: 0;", "Ledger Transactions ({entries.len()})" }
                label { class: "row", style: "cursor: pointer; font-size: 0.9rem;",
                    input {
                        r#type: "checkbox",
                        checked: needs_review_only,
                        onchange: move |e| on_toggle_review.call(e.checked()),
                    }
                    span { "Needs review only" }
                }
            }

            if entries.is_empty() {
                p { class: "muted", "No transactions for this filter yet. Import a bank CSV or run an invoice workflow." }
            } else {
                div { style: "overflow-x: auto;",
                    table {
                        thead {
                            tr {
                                th { "Date" }
                                th { "Merchant" }
                                th { "Amount" }
                                th { "Category" }
                                th { "Bucket" }
                                th { "Status" }
                                th { "Actions" }
                            }
                        }
                        tbody {
                            for entry in entries {
                                {
                                    let id_cat = entry.id.clone();
                                    let id_ess = entry.id.clone();
                                    let id_ai = entry.id.clone();
                                    let id_del = entry.id.clone();
                                    let merch_rule = entry.merchant_name.clone();
                                    let cat_rule = entry.category_id.clone();
                                    let ess_rule = entry.essentiality;
                                    let cur_cat = entry.category_id.clone().unwrap_or_default();
                                    let status_cls = match entry.status {
                                        LedgerEntryStatus::Reconciled => "badge badge-ok",
                                        LedgerEntryStatus::Posted => "badge badge-muted",
                                        LedgerEntryStatus::Provisional => "badge badge-warn",
                                    };
                                    let amt_color = if entry.kind == EntryKind::Income {
                                        "color: var(--ok);"
                                    } else {
                                        ""
                                    };
                                    rsx! {
                                        tr { key: "{entry.id}",
                                            td { class: "mono", "{entry.entry_date}" }
                                            td {
                                                div {
                                                    strong { "{entry.merchant_name}" }
                                                    if entry.needs_review {
                                                        span { class: "badge badge-warn", style: "margin-left: 0.4rem;", "review" }
                                                    }
                                                }
                                                if !entry.description.is_empty() && entry.description != entry.merchant_name {
                                                    div { class: "muted", style: "font-size: 0.8rem;", "{entry.description}" }
                                                }
                                                if let Some(reason) = &entry.classification_reason {
                                                    div { class: "muted", style: "font-size: 0.75rem;", "{entry.classification_source}: {reason}" }
                                                }
                                            }
                                            td { class: "mono", style: "{amt_color} white-space: nowrap;",
                                                "{format_eur(entry.amount_cents)}"
                                            }
                                            td {
                                                select {
                                                    class: "input",
                                                    style: "min-width: 150px; padding: 0.3rem;",
                                                    value: "{cur_cat}",
                                                    onchange: move |e: Event<FormData>| {
                                                        let id = id_cat.clone();
                                                        let new_cat = e.value();
                                                        spawn(async move {
                                                            let req = UpdateLedgerEntryRequest {
                                                                category_id: if new_cat.is_empty() { None } else { Some(new_cat) },
                                                                needs_review: Some(false),
                                                                ..Default::default()
                                                            };
                                                            match api::finance_update_entry(&id, &req).await {
                                                                Ok(_) => on_notice.call("Updated category.".to_string()),
                                                                Err(err) => on_error.call(err),
                                                            }
                                                        });
                                                    },
                                                    option { value: "", "— Uncategorized —" }
                                                    for c in &categories {
                                                        option { value: "{c.id}", "{c.name}" }
                                                    }
                                                }
                                            }
                                            td {
                                                select {
                                                    class: "input",
                                                    style: "min-width: 125px; padding: 0.3rem;",
                                                    value: "{entry.essentiality}",
                                                    onchange: move |e: Event<FormData>| {
                                                        let id = id_ess.clone();
                                                        if let Ok(ess) = Essentiality::from_str(&e.value()) {
                                                            spawn(async move {
                                                                let req = UpdateLedgerEntryRequest {
                                                                    essentiality: Some(ess),
                                                                    needs_review: Some(false),
                                                                    ..Default::default()
                                                                };
                                                                match api::finance_update_entry(&id, &req).await {
                                                                    Ok(_) => on_notice.call("Updated essentiality.".to_string()),
                                                                    Err(err) => on_error.call(err),
                                                                }
                                                            });
                                                        }
                                                    },
                                                    option { value: "essential", "essential" }
                                                    option { value: "non_essential", "non_essential" }
                                                    option { value: "excluded", "excluded" }
                                                }
                                            }
                                            td {
                                                span { class: "{status_cls}", "{entry.status}" }
                                                if entry.document_count > 0 {
                                                    span { class: "muted", style: "margin-left: 0.35rem; font-size: 0.8rem;", "📎{entry.document_count}" }
                                                }
                                            }
                                            td {
                                                div { class: "row", style: "gap: 0.35rem;",
                                                    button {
                                                        class: "btn",
                                                        style: "padding: 0.25rem 0.5rem; font-size: 0.8rem;",
                                                        onclick: move |_| {
                                                            let id = id_ai.clone();
                                                            spawn(async move {
                                                                match api::finance_classify_entry(&id).await {
                                                                    Ok(e) => on_notice.call(format!(
                                                                        "Classified '{}' ({}).",
                                                                        e.merchant_name, e.essentiality
                                                                    )),
                                                                    Err(err) => on_error.call(err),
                                                                }
                                                            });
                                                        },
                                                        "AI"
                                                    }
                                                    button {
                                                        class: "btn",
                                                        style: "padding: 0.25rem 0.5rem; font-size: 0.8rem;",
                                                        onclick: move |_| {
                                                            let pattern = merch_rule.clone();
                                                            let cat = cat_rule.clone();
                                                            spawn(async move {
                                                                let req = CreateRuleRequest {
                                                                    priority: 50,
                                                                    match_field: "raw_description".to_string(),
                                                                    match_type: "contains".to_string(),
                                                                    pattern: pattern.clone(),
                                                                    merchant_override: Some(pattern.clone()),
                                                                    category_id: cat,
                                                                    essentiality: Some(ess_rule),
                                                                    kind_override: None,
                                                                };
                                                                match api::finance_create_rule(&req).await {
                                                                    Ok(_) => on_notice.call(format!("Saved rule for '{pattern}'.")),
                                                                    Err(err) => on_error.call(err),
                                                                }
                                                            });
                                                        },
                                                        "+Rule"
                                                    }
                                                    button {
                                                        class: "btn btn-danger",
                                                        style: "padding: 0.25rem 0.5rem; font-size: 0.8rem;",
                                                        onclick: move |_| {
                                                            let id = id_del.clone();
                                                            spawn(async move {
                                                                match api::finance_delete_entry(&id).await {
                                                                    Ok(()) => on_notice.call("Deleted entry.".to_string()),
                                                                    Err(err) => on_error.call(err),
                                                                }
                                                            });
                                                        },
                                                        "×"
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
}

#[component]
fn CsvImportSection(
    accounts: Vec<FinanceAccount>,
    on_imported: EventHandler<String>,
    on_error: EventHandler<String>,
) -> Element {
    let mut selected_account =
        use_signal(|| accounts.first().map(|a| a.id.clone()).unwrap_or_default());
    let mut csv_file = use_signal(|| None::<(String, Vec<u8>)>);
    let mut profile_json = use_signal(String::new);
    let mut classify_ai = use_signal(|| true);
    let mut busy = use_signal(|| false);

    rsx! {
        div { class: "card",
            h3 { style: "margin-top: 0;", "Import Bank Statement CSV" }
            if accounts.is_empty() {
                p { class: "muted", "Create a bank account in 'Accounts & Docs' first before importing a CSV." }
            } else {
                div { class: "field-grid", style: "margin-bottom: 0.75rem;",
                    div {
                        label { class: "field-label", "Bank Account" }
                        select {
                            class: "input",
                            value: "{selected_account}",
                            onchange: move |e: Event<FormData>| selected_account.set(e.value()),
                            for acct in &accounts {
                                option { value: "{acct.id}", "{acct.name} ({acct.institution})" }
                            }
                        }
                    }
                    div {
                        label { class: "field-label", "CSV File" }
                        input {
                            class: "input",
                            r#type: "file",
                            accept: ".csv,text/csv",
                            onchange: move |evt: FormEvent| {
                                let files = evt.files();
                                spawn(async move {
                                    if let Some(f) = files.into_iter().next()
                                        && let Ok(bytes) = f.read_bytes().await
                                    {
                                        csv_file.set(Some((f.name(), bytes.to_vec())));
                                    }
                                });
                            },
                        }
                    }
                }

                div { style: "margin-bottom: 0.75rem;",
                    label { class: "row", style: "cursor: pointer;",
                        input {
                            r#type: "checkbox",
                            checked: classify_ai(),
                            onchange: move |e| classify_ai.set(e.checked()),
                        }
                        span { "Classify unseen expenses with OpenRouter AI" }
                    }
                }

                div { style: "margin-bottom: 0.75rem;",
                    label { class: "field-label", "CSV Column Profile JSON (optional — saved automatically once detected or supplied)" }
                    textarea {
                        class: "input mono",
                        rows: "5",
                        placeholder: "Leave blank to use saved account profile or auto-detect with AI",
                        value: "{profile_json}",
                        oninput: move |e| profile_json.set(e.value()),
                    }
                }

                div { class: "row",
                    button {
                        class: "btn",
                        disabled: busy() || csv_file().is_none(),
                        onclick: move |_| {
                            let Some((fname, bytes)) = csv_file() else {
                                return;
                            };
                            busy.set(true);
                            spawn(async move {
                                match api::finance_detect_csv(&fname, bytes).await {
                                    Ok(det) => {
                                        if let Ok(pretty) = serde_json::to_string_pretty(&det.profile) {
                                            profile_json.set(pretty);
                                        }
                                        on_imported.call(format!(
                                            "AI detected CSV layout ({} sample rows parsed). Review or click Import CSV.",
                                            det.sample_rows_parsed
                                        ));
                                    }
                                    Err(err) => on_error.call(err),
                                }
                                busy.set(false);
                            });
                        },
                        "Auto-Detect Columns (AI)"
                    }
                    button {
                        class: "btn btn-primary",
                        disabled: busy() || csv_file().is_none(),
                        onclick: move |_| {
                            let Some((fname, bytes)) = csv_file() else {
                                return;
                            };
                            let acct_id = if selected_account().is_empty() {
                                accounts.first().map(|a| a.id.clone()).unwrap_or_default()
                            } else {
                                selected_account()
                            };
                            let profile_opt = if profile_json().trim().is_empty() {
                                None
                            } else {
                                match serde_json::from_str::<CsvProfile>(&profile_json()) {
                                    Ok(p) => Some(p),
                                    Err(err) => {
                                        on_error.call(format!("Invalid CSV profile JSON: {err}"));
                                        return;
                                    }
                                }
                            };
                            let use_ai = classify_ai();
                            busy.set(true);
                            spawn(async move {
                                match api::finance_import_csv(
                                    &acct_id,
                                    &fname,
                                    bytes,
                                    profile_opt.as_ref(),
                                    use_ai,
                                )
                                .await
                                {
                                    Ok(resp) => {
                                        on_imported.call(format!(
                                            "Imported {} row(s), skipped {} duplicate(s), reconciled {}, classified {}, {} budget alert(s).",
                                            resp.import_summary.imported_count,
                                            resp.import_summary.duplicate_count,
                                            resp.reconciled_count,
                                            resp.classified_count,
                                            resp.alerts.len()
                                        ));
                                    }
                                    Err(err) => on_error.call(err),
                                }
                                busy.set(false);
                            });
                        },
                        if busy() { "Working..." } else { "Import CSV" }
                    }
                }
            }
        }
    }
}

#[component]
fn BudgetsAndRulesSection(
    budgets: Vec<FinanceBudget>,
    rules: Vec<FinanceRule>,
    categories: Vec<FinanceCategory>,
    on_changed: EventHandler<String>,
    on_error: EventHandler<String>,
) -> Element {
    let mut b_name = use_signal(|| "Monthly Non-Essentials".to_string());
    let mut b_scope = use_signal(|| "essentiality:non_essential".to_string());
    let mut b_limit = use_signal(|| "400.00".to_string());

    let mut r_pattern = use_signal(String::new);
    let mut r_merchant = use_signal(String::new);
    let mut r_category = use_signal(|| "groceries".to_string());
    let mut r_ess = use_signal(|| "essential".to_string());

    rsx! {
        div { class: "card",
            h3 { style: "margin-top: 0;", "Monthly EUR Budgets" }
            div { class: "field-grid", style: "margin-bottom: 0.75rem;",
                div {
                    label { class: "field-label", "Budget Name" }
                    input { class: "input", value: "{b_name}", oninput: move |e| b_name.set(e.value()) }
                }
                div {
                    label { class: "field-label", "Scope" }
                    select {
                        class: "input",
                        value: "{b_scope}",
                        onchange: move |e: Event<FormData>| b_scope.set(e.value()),
                        option { value: "essentiality:non_essential", "All Non-Essential Expenses" }
                        option { value: "essentiality:essential", "All Essential Expenses" }
                        for c in &categories {
                            option { value: "category:{c.id}", "Category: {c.name}" }
                        }
                    }
                }
                div {
                    label { class: "field-label", "Monthly Limit (EUR)" }
                    input { class: "input mono", value: "{b_limit}", oninput: move |e| b_limit.set(e.value()) }
                }
            }
            button {
                class: "btn btn-primary",
                style: "margin-bottom: 1rem;",
                onclick: move |_| {
                    let Some(cents) = parse_eur_input_to_cents(&b_limit()) else {
                        on_error.call("Enter a valid EUR limit (e.g. 400.00)".to_string());
                        return;
                    };
                    let scope = b_scope();
                    let (scope_type, scope_value) = scope
                        .split_once(':')
                        .unwrap_or(("essentiality", "non_essential"));
                    let req = UpsertBudgetRequest {
                        id: None,
                        name: b_name(),
                        scope_type: scope_type.to_string(),
                        scope_value: scope_value.to_string(),
                        monthly_limit_cents: cents,
                        warn_threshold_pct: 80,
                        alert_threshold_pct: 100,
                        enabled: true,
                    };
                    spawn(async move {
                        match api::finance_upsert_budget(&req).await {
                            Ok(b) => on_changed.call(format!("Saved budget '{}'.", b.name)),
                            Err(err) => on_error.call(err),
                        }
                    });
                },
                "Save Budget"
            }

            if !budgets.is_empty() {
                table {
                    thead {
                        tr {
                            th { "Name" }
                            th { "Scope" }
                            th { "Limit" }
                            th { "Thresholds" }
                            th { "" }
                        }
                    }
                    tbody {
                        for b in budgets {
                            {
                                let id = b.id.clone();
                                rsx! {
                                    tr { key: "{b.id}",
                                        td { strong { "{b.name}" } }
                                        td { class: "mono muted", "{b.scope_type}:{b.scope_value}" }
                                        td { class: "mono", "{format_eur(b.monthly_limit_cents)}" }
                                        td { class: "mono", "{b.warn_threshold_pct}% / {b.alert_threshold_pct}%" }
                                        td {
                                            button {
                                                class: "btn btn-danger",
                                                onclick: move |_| {
                                                    let id = id.clone();
                                                    spawn(async move {
                                                        match api::finance_delete_budget(&id).await {
                                                            Ok(()) => on_changed.call("Deleted budget.".to_string()),
                                                            Err(err) => on_error.call(err),
                                                        }
                                                    });
                                                },
                                                "Delete"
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

        div { class: "card",
            h3 { style: "margin-top: 0;", "Deterministic Classification Rules" }
            div { class: "field-grid", style: "margin-bottom: 0.75rem;",
                div {
                    label { class: "field-label", "Match Contains (case-insensitive)" }
                    input {
                        class: "input",
                        placeholder: "e.g. CONTINENTE",
                        value: "{r_pattern}",
                        oninput: move |e| r_pattern.set(e.value()),
                    }
                }
                div {
                    label { class: "field-label", "Normalized Merchant (optional)" }
                    input {
                        class: "input",
                        placeholder: "e.g. Continente",
                        value: "{r_merchant}",
                        oninput: move |e| r_merchant.set(e.value()),
                    }
                }
                div {
                    label { class: "field-label", "Category" }
                    select {
                        class: "input",
                        value: "{r_category}",
                        onchange: move |e: Event<FormData>| r_category.set(e.value()),
                        for c in &categories {
                            option { value: "{c.id}", "{c.name}" }
                        }
                    }
                }
                div {
                    label { class: "field-label", "Essentiality" }
                    select {
                        class: "input",
                        value: "{r_ess}",
                        onchange: move |e: Event<FormData>| r_ess.set(e.value()),
                        option { value: "essential", "essential" }
                        option { value: "non_essential", "non_essential" }
                        option { value: "excluded", "excluded" }
                    }
                }
            }
            button {
                class: "btn btn-primary",
                style: "margin-bottom: 1rem;",
                onclick: move |_| {
                    let req = CreateRuleRequest {
                        priority: 50,
                        match_field: "raw_description".to_string(),
                        match_type: "contains".to_string(),
                        pattern: r_pattern(),
                        merchant_override: Some(r_merchant().trim().to_string()).filter(|s| !s.is_empty()),
                        category_id: Some(r_category()),
                        essentiality: Essentiality::from_str(&r_ess()).ok(),
                        kind_override: None,
                    };
                    spawn(async move {
                        match api::finance_create_rule(&req).await {
                            Ok(r) => {
                                r_pattern.set(String::new());
                                r_merchant.set(String::new());
                                on_changed.call(format!("Created rule '{}'.", r.pattern));
                            }
                            Err(err) => on_error.call(err),
                        }
                    });
                },
                "Add Rule"
            }

            if !rules.is_empty() {
                table {
                    thead {
                        tr {
                            th { "Pattern" }
                            th { "Merchant" }
                            th { "Category / Bucket" }
                            th { "" }
                        }
                    }
                    tbody {
                        for r in rules {
                            {
                                let id = r.id.clone();
                                rsx! {
                                    tr { key: "{r.id}",
                                        td { class: "mono", "{r.pattern}" }
                                        td { "{r.merchant_override.clone().unwrap_or_default()}" }
                                        td { class: "mono muted",
                                            "{r.category_id.clone().unwrap_or_default()} · {r.essentiality.map(|e| e.as_str()).unwrap_or(\"-\")}"
                                        }
                                        td {
                                            button {
                                                class: "btn btn-danger",
                                                onclick: move |_| {
                                                    let id = id.clone();
                                                    spawn(async move {
                                                        match api::finance_delete_rule(&id).await {
                                                            Ok(()) => on_changed.call("Deleted rule.".to_string()),
                                                            Err(err) => on_error.call(err),
                                                        }
                                                    });
                                                },
                                                "Delete"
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

#[component]
fn AccountsAndDocsSection(
    accounts: Vec<FinanceAccount>,
    documents: Vec<FinanceDocument>,
    entries: Vec<FinanceLedgerEntry>,
    on_changed: EventHandler<String>,
    on_error: EventHandler<String>,
) -> Element {
    let mut acct_name = use_signal(String::new);
    let mut acct_inst = use_signal(String::new);
    let mut acct_type = use_signal(|| "checking".to_string());

    rsx! {
        div { class: "card",
            h3 { style: "margin-top: 0;", "Bank Accounts & Cards" }
            div { class: "field-grid", style: "margin-bottom: 0.75rem;",
                div {
                    label { class: "field-label", "Account Name" }
                    input {
                        class: "input",
                        placeholder: "e.g. Millennium Checking",
                        value: "{acct_name}",
                        oninput: move |e| acct_name.set(e.value()),
                    }
                }
                div {
                    label { class: "field-label", "Institution" }
                    input {
                        class: "input",
                        placeholder: "e.g. Millennium BCP",
                        value: "{acct_inst}",
                        oninput: move |e| acct_inst.set(e.value()),
                    }
                }
                div {
                    label { class: "field-label", "Type" }
                    select {
                        class: "input",
                        value: "{acct_type}",
                        onchange: move |e: Event<FormData>| acct_type.set(e.value()),
                        option { value: "checking", "Checking" }
                        option { value: "debit_card", "Debit Card" }
                        option { value: "credit_card", "Credit Card" }
                        option { value: "wallet", "Wallet / Revolut" }
                    }
                }
            }
            button {
                class: "btn btn-primary",
                style: "margin-bottom: 1rem;",
                onclick: move |_| {
                    let req = CreateAccountRequest {
                        id: None,
                        name: acct_name(),
                        account_type: acct_type(),
                        institution: acct_inst(),
                        currency: "EUR".to_string(),
                        csv_profile: None,
                    };
                    spawn(async move {
                        match api::finance_create_account(&req).await {
                            Ok(a) => {
                                acct_name.set(String::new());
                                acct_inst.set(String::new());
                                on_changed.call(format!("Created account '{}'.", a.name));
                            }
                            Err(err) => on_error.call(err),
                        }
                    });
                },
                "Add Account"
            }

            for acct in accounts {
                {
                    let id = acct.id.clone();
                    rsx! {
                        div { key: "{acct.id}", class: "row", style: "justify-content: space-between; padding: 0.5rem 0; border-top: 1px solid var(--border);",
                            div {
                                strong { "{acct.name}" }
                                span { class: "muted mono", style: "margin-left: 0.5rem;", "{acct.id} · {acct.institution} · {acct.account_type}" }
                                if acct.csv_profile.is_some() {
                                    span { class: "badge badge-ok", style: "margin-left: 0.5rem;", "csv mapped" }
                                }
                            }
                            button {
                                class: "btn btn-danger",
                                onclick: move |_| {
                                    let id = id.clone();
                                    spawn(async move {
                                        match api::finance_delete_account(&id).await {
                                            Ok(()) => on_changed.call("Deleted account.".to_string()),
                                            Err(err) => on_error.call(err),
                                        }
                                    });
                                },
                                "Delete"
                            }
                        }
                    }
                }
            }
        }

        div { class: "card",
            h3 { style: "margin-top: 0;", "Invoices & Documents ({documents.len()})" }
            if documents.is_empty() {
                p { class: "muted", "No invoices recorded yet." }
            } else {
                for doc in documents {
                    {
                        let doc_id = doc.id.clone();
                        let badge = match doc.match_status {
                            DocumentMatchStatus::AutoMatched | DocumentMatchStatus::ManualMatched => "badge badge-ok",
                            DocumentMatchStatus::Provisional => "badge badge-warn",
                            DocumentMatchStatus::Unmatched => "badge badge-muted",
                        };
                        rsx! {
                            div { key: "{doc.id}", class: "row", style: "justify-content: space-between; padding: 0.6rem 0; border-top: 1px solid var(--border);",
                                div {
                                    strong { "{doc.vendor}" }
                                    span { class: "mono", style: "margin-left: 0.6rem;", "{doc.invoice_date} · {format_eur(doc.amount_cents)}" }
                                    span { class: "{badge}", style: "margin-left: 0.5rem;", "{doc.match_status}" }
                                }
                                div { class: "row",
                                    if doc.artifact_path.is_some() {
                                        a {
                                            class: "btn",
                                            style: "text-decoration: none;",
                                            href: "/api/v1/finance/documents/{doc.id}/artifact",
                                            target: "_blank",
                                            "View PDF"
                                        }
                                    }
                                    if doc.match_status == DocumentMatchStatus::Unmatched && !entries.is_empty() {
                                        select {
                                            class: "input",
                                            style: "max-width: 220px; padding: 0.3rem;",
                                            onchange: move |e: Event<FormData>| {
                                                let target_entry = e.value();
                                                if target_entry.is_empty() {
                                                    return;
                                                }
                                                let did = doc_id.clone();
                                                spawn(async move {
                                                    match api::finance_link_document(&did, &target_entry).await {
                                                        Ok(_) => on_changed.call("Linked document to ledger entry.".to_string()),
                                                        Err(err) => on_error.call(err),
                                                    }
                                                });
                                            },
                                            option { value: "", "Link to bank entry…" }
                                            for e in &entries {
                                                option { value: "{e.id}", "{e.entry_date} · {e.merchant_name} ({format_eur(e.amount_cents)})" }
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
