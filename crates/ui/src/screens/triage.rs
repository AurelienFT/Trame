//! Triage: proposals grouped from signals. Nothing becomes work until a
//! person accepts it.

use dioxus::prelude::*;

use crate::app::{use_notice, use_snapshot};
use crate::components::Rich;
use crate::screens::phone::TriageCard;
use crate::screens::write::Signals;
use crate::view::triage::{Detail, Filter, detail, filters, rows, selected, summary};

/// The Triage screen. On a phone it shows one proposal at a time.
#[component]
pub fn Triage(organisation: String, project: String) -> Element {
    // The project is already loaded by the frame around this screen.
    let _ = (organisation, project);
    let snapshot = use_snapshot();
    // Nothing groups signals into proposals: saying "0 proposals" would be
    // saying that triage is empty, which nobody knows.
    if snapshot.proposals.is_none() {
        let waiting = snapshot.signals.len();
        return rsx! {
            div { class: "fallback",
                h1 { class: "page-title", "Triage" }
                p { class: "page-lead",
                    "Signals are not grouped into proposals yet, so there is nothing to triage here."
                }
                p { class: "page-lead",
                    if waiting == 1 {
                        "1 signal was filed on this project."
                    } else {
                        "{waiting} signals were filed on this project."
                    }
                }
                Signals {}
            }
        };
    }
    rsx! {
        div { class: "wide-only", Wide {} }
        div { class: "phone-only", TriageCard {} }
    }
}

#[component]
fn Wide() -> Element {
    let snapshot = use_snapshot();
    let mut filter = use_signal(|| Filter::All);
    let mut picked = use_signal(|| None::<usize>);

    let list = rows(&snapshot, filter());
    let current = selected(&list, picked());
    let shown = current.and_then(|index| detail(&snapshot, index));

    rsx! {
        div { class: "page page-22",
            header { class: "triage-head",
                div { class: "triage-head-title",
                    h1 { class: "page-title", "Triage" }
                    p { class: "page-lead", "{summary(&snapshot)}" }
                }
                div { class: "filters", role: "group", aria_label: "Filter by source",
                    for chip in filters(&snapshot) {
                        button {
                            r#type: "button",
                            class: "filter",
                            aria_pressed: if filter() == chip.filter { "true" } else { "false" },
                            onclick: move |_| filter.set(chip.filter),
                            "{chip.label}"
                        }
                    }
                }
            }

            div { class: "columns columns-24",
                section { class: "card proposals", aria_label: "Proposals",
                    if list.is_empty() {
                        p { class: "empty", "No proposal from this source." }
                    }
                    for row in list {
                        button {
                            key: "{row.index}",
                            r#type: "button",
                            class: "proposal",
                            aria_pressed: if current == Some(row.index) { "true" } else { "false" },
                            onclick: move |_| picked.set(Some(row.index)),
                            span { class: "proposal-title", "{row.title}" }
                            span { class: "small tone-muted", "{row.meta}" }
                        }
                    }
                }

                if let Some(detail) = shown {
                    Selected { detail }
                }
            }
        }
    }
}

#[component]
fn Selected(detail: Detail) -> Element {
    let notice = use_notice();
    rsx! {
        section { class: "card proposal-detail", aria_label: "Selected proposal",
            div { class: "certificate-part",
                span { class: "label", "{detail.label}" }
                h2 { class: "proposal-detail-title", "{detail.title}" }
                p { class: "proposal-summary", "{detail.summary}" }
            }

            div { class: "certificate-part gap-10",
                h3 { class: "part-title", "{detail.signals_title}" }
                div { class: "sources",
                    for (source , text) in detail.signals {
                        div { class: "source",
                            span { class: "source-name", "{source}" }
                            span { class: "source-text",
                                Rich { text }
                            }
                        }
                    }
                }
            }

            div { class: "certificate-part gap-10",
                div { class: "section-head",
                    h3 { class: "part-title", "Draft criteria" }
                    if !detail.criteria.is_empty() {
                        span { class: "section-note",
                            "Drafted by an agent. Edit them before you accept."
                        }
                    }
                }
                if detail.criteria.is_empty() {
                    p { class: "tone-muted", "No criteria drafted yet. An intent needs at least one to be approved." }
                } else {
                    ol { class: "drafts",
                        for (index , criterion) in detail.criteria.iter().enumerate() {
                            li { class: "evidence draft",
                                span { class: "mono tone-muted", "{index + 1}" }
                                span { "{criterion}" }
                            }
                        }
                    }
                }
            }

            if !detail.rules.is_empty() {
                div { class: "evidence rules",
                    for rule in detail.rules {
                        span {
                            Rich { text: rule }
                        }
                    }
                }
            }

            div { class: "actions gap-10",
                button {
                    r#type: "button",
                    class: "button primary accept",
                    onclick: move |_| notice.nothing_changed(),
                    "Accept as intent"
                }
                button {
                    r#type: "button",
                    class: "button wide",
                    onclick: move |_| notice.nothing_changed(),
                    "Edit criteria"
                }
                button {
                    r#type: "button",
                    class: "button wide",
                    onclick: move |_| notice.nothing_changed(),
                    "Merge into an intent"
                }
                button {
                    r#type: "button",
                    class: "button wide quiet",
                    onclick: move |_| notice.nothing_changed(),
                    "Dismiss"
                }
            }
        }
    }
}
