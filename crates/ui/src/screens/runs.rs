//! Runs: every open attempt, by an agent or a person, and one in detail.

use dioxus::prelude::*;
use tramed_core::RunId;

use crate::app::{Go, use_notice, use_snapshot};
use crate::components::{Handoff, Rich};
use crate::view::Target;
use crate::view::runs::{Collision, Row, RunDetail, default_run, run_detail, runs_view};

const COLUMNS: [&str; 6] = ["Step", "Agent", "Branch", "Time", "Cost", "State"];

/// The Runs screen.
#[component]
pub fn Runs(organisation: String, project: String) -> Element {
    // The project is already loaded by the frame around this screen.
    let _ = (organisation, project);
    let snapshot = use_snapshot();
    let view = runs_view(&snapshot);
    let mut picked = use_signal(|| None::<RunId>);
    // The prompt being shown, if any: starting a queued run or handing one off.
    let mut prompt = use_signal(|| None::<(&'static str, String)>);

    let selected = picked().or_else(|| default_run(&view));
    let detail = selected.and_then(|id| run_detail(&snapshot, id));

    rsx! {
        div { class: "page page-22",
            header {
                h1 { class: "page-title", "Runs" }
                p { class: "page-lead",
                    "Every attempt by any agent or person, attached to the intent it serves. {view.summary}"
                }
            }

            for Collision { text , prompt: start } in view.collisions.clone() {
                div { class: "collision",
                    span { class: "collision-title", "Collision avoided" }
                    span { class: "collision-text",
                        Rich { text }
                    }
                    button {
                        r#type: "button",
                        class: "button collision-button",
                        onclick: move |_| prompt.set(Some(("Start it in your own Claude Code", start.clone()))),
                        "Run them in parallel anyway"
                    }
                }
            }

            if let Some((title, text)) = prompt() {
                Handoff {
                    title,
                    prompt: text,
                    note: "",
                    on_close: move |_| prompt.set(None),
                }
            }

            div { class: "columns columns-24",
                section { class: "card runs-table", aria_label: "Runs by intent",
                    div { class: "runs-table-inner",
                        div { class: "runs-row runs-head",
                            for column in COLUMNS {
                                span { "{column}" }
                            }
                        }
                        if view.groups.is_empty() {
                            p { class: "empty", "No run is open." }
                        }
                        for group in view.groups.clone() {
                            div { class: "runs-group",
                                span { "{group.title}" }
                                if let Some(note) = group.note {
                                    span { class: "runs-group-note", "{note}" }
                                }
                            }
                            for row in group.rows {
                                RunRow {
                                    key: "{row.id.get()}",
                                    selected: selected == Some(row.id),
                                    on_pick: move |id| picked.set(Some(id)),
                                    row,
                                }
                            }
                        }
                    }
                }

                if let Some(detail) = detail {
                    Detail {
                        detail: detail.clone(),
                        on_handoff: move |_| {
                            prompt
                                .set(
                                    Some((
                                        "Hand it off in your own Claude Code",
                                        detail.handoff_prompt.clone(),
                                    )),
                                )
                        },
                    }
                }
            }
        }
    }
}

#[component]
fn RunRow(row: Row, selected: bool, on_pick: EventHandler<RunId>) -> Element {
    let cost = row.cost.unwrap_or_default();
    rsx! {
        button {
            r#type: "button",
            class: "runs-row",
            aria_pressed: if selected { "true" } else { "false" },
            onclick: move |_| on_pick.call(row.id),
            span { class: "runs-step", "{row.step}" }
            span { "{row.author}" }
            span { class: "mono small tone-soft", "{row.branch}" }
            match row.time {
                Some(time) => rsx! {
                    span { class: "mono small", "{time}" }
                },
                None => rsx! {
                    span { class: "mono small tone-muted", "{row.no_time}" }
                },
            }
            span { class: "mono small", "{cost}" }
            span { class: "run-state {row.kind.class()}",
                span { class: "marker", aria_hidden: "true" }
                "{row.state}"
            }
        }
    }
}

#[component]
fn Detail(detail: RunDetail, on_handoff: EventHandler<()>) -> Element {
    let notice = use_notice();
    let mut note = use_signal(String::new);

    rsx! {
        aside { class: "card run-detail", aria_label: "Selected run",
            div { class: "run-detail-head",
                span { class: "label", "{detail.label}" }
                h2 { class: "certificate-title", "{detail.title}" }
                if let Some((id, title)) = detail.intent {
                    Go { to: Target::Intent(id), "{title}" }
                }
            }

            div { class: "evidence run-now",
                div { class: "small tone-muted", "{detail.now_label}" }
                div { class: "run-now-text {detail.tone.class()}", "{detail.now}" }
            }

            div { class: "certificate-part run-activity",
                h3 { class: "part-title", "What it did" }
                if detail.activity.is_empty() {
                    p { class: "tone-muted", "No activity was recorded for this run." }
                } else {
                    ol {
                        for step in detail.activity {
                            li {
                                span { class: "mono small tone-muted run-time", "{step.at}" }
                                span {
                                    Rich { text: step.text }
                                }
                            }
                        }
                    }
                }
            }

            if let Some(criterion) = detail.criterion {
                div { class: "certificate-part",
                    h3 { class: "part-title", "Criterion it serves" }
                    div { "{criterion}" }
                    if let Some(proof) = detail.proof_so_far {
                        div { class: "small tone-muted",
                            Rich { text: proof }
                        }
                    }
                }
            }

            if detail.live {
                form {
                    class: "steer",
                    onsubmit: move |event| {
                        event.prevent_default();
                        if !note.read().trim().is_empty() {
                            notice.nothing_changed();
                        }
                    },
                    label { class: "part-title",
                        "Steer this run"
                        input {
                            class: "field steer-field",
                            r#type: "text",
                            placeholder: "Send a note the agent reads before its next action",
                            value: "{note}",
                            oninput: move |event| note.set(event.value()),
                        }
                    }
                    div { class: "actions",
                        button {
                            r#type: "button",
                            class: "button",
                            onclick: move |_| notice.nothing_changed(),
                            "Pause"
                        }
                        button {
                            r#type: "button",
                            class: "button",
                            onclick: move |_| on_handoff.call(()),
                            "Hand off to another agent"
                        }
                        button {
                            r#type: "button",
                            class: "button danger",
                            onclick: move |_| notice.nothing_changed(),
                            "Stop"
                        }
                    }
                }
            }
        }
    }
}
