//! The Overview: what needs a person, every intent's thread, and what is
//! live.

use dioxus::prelude::*;

use crate::app::{Go, use_loaded_at, use_snapshot};
use crate::components::{Handoff, ItemList, Rich, Section};
use crate::screens::phone::Today;
use crate::view::Target;
use crate::view::due::{due_note, due_rows};
use crate::view::overview::{Need, STAGES, Stage, Thread, draft_prompt, overview};

/// The Overview screen. On a phone it is the Today screen.
#[component]
pub fn Overview(organisation: String, project: String) -> Element {
    // The project is already loaded by the frame around this screen.
    let _ = (organisation, project);
    rsx! {
        div { class: "wide-only stack-28", Wide {} }
        div { class: "phone-only", Today {} }
    }
}

#[component]
fn Wide() -> Element {
    let snapshot = use_snapshot();
    let view = overview(&snapshot);
    let mut description = use_signal(String::new);
    let mut prompt = use_signal(|| None::<String>);

    rsx! {
        header { class: "overview-head",
            div { class: "overview-head-title",
                h1 { class: "page-title", "Overview" }
                p { class: "page-lead", "{view.summary}" }
            }
            form {
                class: "new-intent",
                onsubmit: move |event| {
                    event.prevent_default();
                    prompt.set(draft_prompt(&description.read()));
                },
                label {
                    "New intent"
                    input {
                        class: "field",
                        r#type: "text",
                        placeholder: "Describe what you want. An agent can take it, or you can.",
                        value: "{description}",
                        oninput: move |event| description.set(event.value()),
                    }
                }
                button { class: "button primary", r#type: "submit", "Draft criteria" }
                Go { to: Target::NewIntent, class: "small", "Or write the intent yourself" }
            }
        }

        if let Some(text) = prompt() {
            Handoff {
                title: "Draft the criteria in your own Claude Code",
                prompt: text,
                note: "By hand: `tramed intent propose`, then `tramed intent criterion`.",
                on_close: move |_| prompt.set(None),
            }
        }

        section { class: "needs", aria_label: "Needs you",
            for need in view.needs_you {
                NeedCard { need }
            }
        }

        ToPlayAgain {}

        div { class: "columns",
            Section {
                class: "threads",
                label: "Intents in flight",
                title: "Intents in flight",
                note: "Each thread runs from intent to production. State comes from branches, tests and deploys.",
                div { class: "thread-head", aria_hidden: "true",
                    span { class: "thread-what" }
                    div { class: "thread-stages",
                        for stage in STAGES {
                            span { "{stage}" }
                        }
                    }
                    span { class: "thread-where" }
                }
                for thread in view.threads {
                    ThreadRow { thread }
                }
            }

            aside { class: "overview-aside",
                Section { label: "Live runs", title: "Live runs",
                    ItemList { items: view.live_runs }
                }
                Section { label: "From production", title: "From production",
                    ItemList { items: view.production }
                }
                Section { label: "Recent decisions", title: "Recent decisions",
                    ItemList { items: view.decisions, plain: true }
                }
            }
        }
    }
}

/// The criteria whose "Done" rests on a proof that got old. Not drawn at
/// all when the project asks for no reminder.
#[component]
pub fn ToPlayAgain() -> Element {
    let snapshot = use_snapshot();
    let Some(note) = due_note(&snapshot) else {
        return rsx! {};
    };
    let rows = due_rows(&snapshot, use_loaded_at());
    rsx! {
        Section { label: "Proofs to play again", title: "Proofs to play again", note,
            if rows.is_empty() {
                p { class: "tone-muted", "None: every \"Done\" rests on a proof played recently enough." }
            } else {
                div { class: "card rows",
                    for row in rows {
                        div {
                            Go { to: row.target, class: "item-title",
                                Rich { text: row.item.title }
                            }
                            div { class: "item-meta {row.item.tone.class()}",
                                Rich { text: row.item.meta }
                            }
                        }
                    }
                }
            }
            Go { to: Target::Settings, class: "small", "Change when a proof is due" }
        }
    }
}

#[component]
fn NeedCard(need: Need) -> Element {
    rsx! {
        div { class: "card need",
            span { class: "label", "{need.label}" }
            span { class: "need-count", "{need.count}" }
            span { class: "need-text", "{need.text}" }
            if let Some((action, target)) = need.action {
                Go { to: target, class: "need-action", "{action}" }
            }
        }
    }
}

#[component]
fn ThreadRow(thread: Thread) -> Element {
    rsx! {
        div { class: "card thread",
            div { class: "thread-what",
                Go { to: Target::Intent(thread.id), class: "thread-title", "{thread.title}" }
                div { class: "small tone-muted", "{thread.origin}" }
            }
            div { class: "thread-stages", aria_hidden: "true",
                for stage in thread.stages {
                    div { class: "stage {stage_class(stage)}",
                        span { class: "stage-dot" }
                        span { class: "stage-line" }
                    }
                }
            }
            div { class: "thread-where",
                div { class: "thread-status {thread.tone.class()}", "{thread.status}" }
                div { class: "small tone-muted", "{thread.detail}" }
            }
        }
    }
}

fn stage_class(stage: Stage) -> &'static str {
    match stage {
        Stage::Past => "past",
        Stage::Current => "current",
        Stage::Ready => "ready",
        Stage::Broken => "broken",
        Stage::Future => "future",
    }
}
