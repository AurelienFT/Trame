//! What a person writes in a project: a new intent with its criteria, one
//! more criterion, an approval, a signal. Each is sent to the server, and
//! the project is loaded again to show what the server now holds.
//!
//! None of this is offered on the sample project.

use dioxus::prelude::*;
use tramed_core::IntentId;

use crate::app::{Go, Route, use_project, use_snapshot};
use crate::components::Rich;
use crate::data::server::{self, Trouble};
use crate::view::Target;
use crate::view::write::{ApprovalView, KINDS, approval, criteria_lines, filed, kind_from};

/// The page where a person writes an intent.
#[component]
pub fn NewIntent(organisation: String, project: String) -> Element {
    let Some(writable) = use_project() else {
        return rsx! {
            div { class: "fallback",
                h1 { class: "page-title", "New intent" }
                p { class: "page-lead",
                    "This is the sample project, which nobody can change. Open one of your own projects to write an intent."
                }
                Go { to: Target::Overview, "Back to the overview" }
            }
        };
    };
    let mut kind = use_signal(|| KINDS[0].1.to_owned());
    let mut title = use_signal(String::new);
    let mut reason = use_signal(String::new);
    let mut criteria = use_signal(String::new);
    let mut trouble = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);

    let write = move |event: FormEvent| {
        event.prevent_default();
        if busy() {
            return;
        }
        let (wanted, why) = (title().trim().to_owned(), reason().trim().to_owned());
        if wanted.is_empty() || why.is_empty() {
            return;
        }
        let statements = criteria_lines(&criteria());
        let chosen = kind_from(&kind());
        let (organisation, project) = (organisation.clone(), project.clone());
        busy.set(true);
        spawn(async move {
            let number = writable.number;
            match server::propose_intent(number, chosen.into(), &wanted, &why).await {
                Ok(intent) => {
                    // The intent exists from here on. A criterion that is
                    // refused does not undo it: the person lands on its
                    // page, where what is missing shows.
                    for statement in &statements {
                        if server::propose_criterion(number, intent, statement)
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    // The page it goes to must find the intent: load first.
                    writable.refresh().await;
                    navigator().push(Route::Intent {
                        organisation,
                        project,
                        id: intent,
                    });
                }
                Err(found) => trouble.set(Some(found.to_string())),
            }
            busy.set(false);
        });
    };

    rsx! {
        div { class: "page write",
            Go { to: Target::Overview, class: "crumb", "Overview" }
            h1 { class: "page-title", "New intent" }
            p { class: "page-lead",
                "An intent is something worth doing, with the reason, and the statements that will be checked to say it is done. An agent or a person can then take it."
            }
            form { class: "write-form", onsubmit: write,
                label { class: "label", r#for: "intent-kind", "Kind" }
                select {
                    id: "intent-kind",
                    class: "field",
                    onchange: move |event| kind.set(event.value()),
                    for (_ , label , meaning) in KINDS {
                        option { value: "{label}", selected: kind() == label, "{label}: {meaning}" }
                    }
                }
                label { class: "label", r#for: "intent-title", "Title" }
                input {
                    id: "intent-title",
                    class: "field",
                    r#type: "text",
                    required: true,
                    value: "{title}",
                    oninput: move |event| title.set(event.value()),
                }
                label { class: "label", r#for: "intent-reason", "Why it is worth doing" }
                textarea {
                    id: "intent-reason",
                    class: "field area",
                    required: true,
                    rows: 3,
                    value: "{reason}",
                    oninput: move |event| reason.set(event.value()),
                }
                label { class: "label", r#for: "intent-criteria", "Criteria, one per line" }
                textarea {
                    id: "intent-criteria",
                    class: "field area",
                    rows: 5,
                    placeholder: "A guest order creates no account\nThe guest gets a receipt by email",
                    value: "{criteria}",
                    oninput: move |event| criteria.set(event.value()),
                }
                p { class: "small tone-muted",
                    "Each one is a statement someone can check. You can add more later. The intent then waits for a person's approval."
                }
                button { r#type: "submit", class: "button primary", disabled: busy(),
                    if busy() { "Writing…" } else { "Write the intent" }
                }
            }
            if let Some(text) = trouble() {
                p { class: "home-trouble", role: "alert", "{text}" }
            }
        }
    }
}

/// On an intent's page: where it stands with a person's approval, the
/// button to approve it, and the box to add a criterion.
#[component]
pub fn Editing(id: u64) -> Element {
    let snapshot = use_snapshot();
    let writable = use_project();
    // Hooks first: what follows can stop early.
    let mut statement = use_signal(String::new);
    let mut trouble = use_signal(|| None::<Trouble>);
    let mut busy = use_signal(|| false);
    let (Some(writable), Some(state)) = (writable, approval(&snapshot, IntentId::new(id))) else {
        return rsx! {};
    };
    let project = writable.number;
    let approved = matches!(state, ApprovalView::Approved(_));

    let add = move |event: FormEvent| {
        event.prevent_default();
        let wanted = statement().trim().to_owned();
        if wanted.is_empty() || busy() {
            return;
        }
        busy.set(true);
        spawn(async move {
            match server::propose_criterion(project, id, &wanted).await {
                Ok(()) => {
                    statement.set(String::new());
                    trouble.set(None);
                    writable.refresh().await;
                }
                Err(found) => trouble.set(Some(found)),
            }
            busy.set(false);
        });
    };

    rsx! {
        section { class: "card write-box", aria_label: "Approval and criteria",
            match state {
                ApprovalView::Approved(by) => rsx! {
                    p { class: "tone-muted", "Approved by {by}." }
                },
                ApprovalView::NotYet(why) => rsx! {
                    p { class: "strong", "Waiting for a person's approval" }
                    p { class: "tone-muted", "{why}" }
                },
                ApprovalView::Ready { note } => rsx! {
                    p { class: "strong", "Waiting for a person's approval" }
                    p { class: "tone-muted", "{note}" }
                    button {
                        r#type: "button",
                        class: "button primary",
                        disabled: busy(),
                        onclick: move |_| {
                            busy.set(true);
                            spawn(async move {
                                match server::approve_intent(project, id).await {
                                    Ok(()) => {
                                        trouble.set(None);
                                        writable.refresh().await;
                                    }
                                    Err(found) => trouble.set(Some(found)),
                                }
                                busy.set(false);
                            });
                        },
                        "Approve this intent"
                    }
                },
            }
            form { class: "home-inline", onsubmit: add,
                label { class: "label", r#for: "add-criterion", "Add a criterion" }
                input {
                    id: "add-criterion",
                    class: "field",
                    r#type: "text",
                    placeholder: "A statement someone can check",
                    required: true,
                    value: "{statement}",
                    oninput: move |event| statement.set(event.value()),
                }
                button { r#type: "submit", class: "button", disabled: busy(), "Add" }
            }
            if approved {
                p { class: "small tone-muted",
                    "The intent was approved with the criteria it has. Adding one puts it back to waiting for approval."
                }
            }
            if let Some(found) = trouble() {
                p { class: "home-trouble", role: "alert", "{found}" }
            }
        }
    }
}

/// The signals filed on a project, and the box to file one.
#[component]
pub fn Signals() -> Element {
    let snapshot = use_snapshot();
    let writable = use_project();
    let mut summary = use_signal(String::new);
    let mut trouble = use_signal(|| None::<Trouble>);
    let mut busy = use_signal(|| false);
    let listed = filed(&snapshot);

    rsx! {
        section { class: "section", aria_label: "Signals",
            div { class: "section-head",
                h2 { class: "section-title", "Signals" }
                span { class: "section-note",
                    "Anything that could become work: a bug noticed, an idea, an error seen."
                }
            }
            if let Some(project) = writable {
                form {
                    class: "home-inline",
                    onsubmit: move |event: FormEvent| {
                        event.prevent_default();
                        let wanted = summary().trim().to_owned();
                        if wanted.is_empty() || busy() {
                            return;
                        }
                        busy.set(true);
                        spawn(async move {
                            match server::file_signal(project.number, &wanted).await {
                                Ok(()) => {
                                    summary.set(String::new());
                                    trouble.set(None);
                                    project.refresh().await;
                                }
                                Err(found) => trouble.set(Some(found)),
                            }
                            busy.set(false);
                        });
                    },
                    label { class: "label", r#for: "file-signal", "File a signal" }
                    input {
                        id: "file-signal",
                        class: "field",
                        r#type: "text",
                        placeholder: "What you noticed, in one sentence",
                        required: true,
                        value: "{summary}",
                        oninput: move |event| summary.set(event.value()),
                    }
                    button { r#type: "submit", class: "button", disabled: busy(), "File" }
                }
            }
            if let Some(found) = trouble() {
                p { class: "home-trouble", role: "alert", "{found}" }
            }
            if listed.is_empty() {
                p { class: "tone-muted", "No signal was filed on this project yet." }
            } else {
                div { class: "card rows",
                    for (n , item) in listed.into_iter().enumerate() {
                        div { key: "{n}",
                            div { class: "item-title plain", "{item.title}" }
                            div { class: "item-meta {item.tone.class()}",
                                Rich { text: item.meta }
                            }
                        }
                    }
                }
            }
        }
    }
}
