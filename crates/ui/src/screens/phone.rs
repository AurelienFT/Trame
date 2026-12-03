//! The phone layouts of the mobile mockups: Today, one proposal at a time,
//! and validating an intent. On a phone people decide; they do not produce.
//!
//! Each is shown in place of its wide layout below 780 px (see `main.css`).

use dioxus::prelude::*;
use tramed_core::{CriterionId, IntentId};

use crate::app::{Go, use_loaded_at, use_notice, use_snapshot};
use crate::components::{Rich, VerdictTag};
use crate::screens::intent::Proof;
use crate::screens::overview::ToPlayAgain;
use crate::screens::write::Editing;
use crate::view::Target;
use crate::view::intent::{certificate, intent_view, played};
use crate::view::today::today;
use crate::view::triage::{Filter, detail, rows};

/// Today: what needs a person, and what is live.
#[component]
pub fn Today() -> Element {
    let snapshot = use_snapshot();
    let view = today(&snapshot);
    let notice = use_notice();

    rsx! {
        header { class: "phone-head",
            div {
                div { class: "mono small tone-muted", "{view.project}" }
                h1 { class: "phone-title", "Today" }
            }
            span { class: "phone-count", "{view.things}" }
        }
        Go { to: Target::NewIntent, class: "button phone-button", "Write a new intent" }

        for ready in view.ready {
            section { class: "card phone-card", aria_label: "Ready to validate",
                span { class: "phone-label tone-done", "Ready to validate" }
                div {
                    div { class: "strong", "{ready.title}" }
                    div { class: "phone-meta", "{ready.meta}" }
                }
                Go { to: Target::Intent(ready.id), class: "phone-primary", "Review the proofs" }
            }
        }

        for question in view.questions {
            section { class: "card phone-card", aria_label: "A run needs an answer",
                span { class: "phone-label tone-gap", "{question.label}" }
                div {
                    div { class: "strong", "{question.question}" }
                    div { class: "phone-meta", "{question.meta}" }
                }
                div { class: "phone-answers",
                    for option in question.options {
                        button {
                            r#type: "button",
                            class: "button phone-button",
                            onclick: move |_| notice.nothing_changed(),
                            "{option}"
                        }
                    }
                    Go { to: Target::Runs, class: "button phone-button quiet-text", "Reply" }
                }
            }
        }

        ToPlayAgain {}

        if let Some((title, meta)) = view.triage {
            Go { to: Target::Triage, class: "card phone-link",
                span {
                    span { class: "strong block", "{title}" }
                    span { class: "phone-meta block", "{meta}" }
                }
                span { class: "phone-open", "Open" }
            }
        }

        section { class: "phone-section", aria_label: "Live now",
            h2 { class: "part-title", "Live now" }
            if view.live.is_empty() {
                p { class: "card empty", "No run is working right now." }
            } else {
                div { class: "card rows phone-live",
                    for item in view.live {
                        div {
                            span { class: "live-dot", aria_hidden: "true" }
                            span { class: "phone-live-text",
                                span { class: "item-title block", "{item.title}" }
                                span { class: "phone-meta block", "{item.meta}" }
                            }
                            Go { to: Target::Runs, class: "button phone-steer", "Steer" }
                        }
                    }
                }
            }
        }
    }
}

/// Triage on a phone: one proposal at a time.
#[component]
pub fn TriageCard() -> Element {
    let snapshot = use_snapshot();
    let notice = use_notice();
    let mut position = use_signal(|| 0_usize);
    let list = rows(&snapshot, Filter::All);
    let total = list.len();
    let at = position().min(total.saturating_sub(1));
    let shown = list.get(at).and_then(|row| detail(&snapshot, row.index));

    rsx! {
        header { class: "phone-head",
            h1 { class: "phone-title", "Triage" }
            if total > 0 {
                span { class: "phone-pager",
                    span { class: "mono phone-count", "{at + 1} of {total}" }
                    button {
                        r#type: "button",
                        class: "link-button",
                        disabled: at + 1 >= total,
                        onclick: move |_| position.set(at + 1),
                        "Next"
                    }
                    button {
                        r#type: "button",
                        class: "link-button",
                        disabled: at == 0,
                        onclick: move |_| position.set(at.saturating_sub(1)),
                        "Back"
                    }
                }
            }
        }

        match shown {
            None => rsx! {
                p { class: "card empty", "No proposal is waiting." }
            },
            Some(detail) => rsx! {
                section { class: "card phone-proposal", aria_label: "Proposal",
                    div { class: "certificate-part",
                        span { class: "phone-label tone-muted", "{detail.short_label}" }
                        h2 { class: "phone-proposal-title", "{detail.title}" }
                        p { class: "tone-soft", "{detail.summary}" }
                    }
                    div { class: "pills",
                        for pill in detail.pills {
                            span { class: "pill", "{pill}" }
                        }
                    }
                    div { class: "certificate-part gap-8",
                        h3 { class: "part-title", "Draft criteria" }
                        if detail.criteria.is_empty() {
                            p { class: "tone-muted", "No criteria drafted yet." }
                        } else {
                            ol { class: "phone-drafts",
                                for (index , criterion) in detail.criteria.iter().enumerate() {
                                    li {
                                        span { class: "mono tone-muted", "{index + 1}" }
                                        span { "{criterion}" }
                                    }
                                }
                            }
                        }
                    }
                    if let Some(rule) = detail.rule_line {
                        div { class: "phone-rule",
                            Rich { text: rule }
                        }
                    }
                }
                div { class: "phone-actions",
                    button {
                        r#type: "button",
                        class: "button primary phone-accept",
                        onclick: move |_| notice.nothing_changed(),
                        "Accept as intent"
                    }
                    div { class: "phone-answers",
                        for (label , quiet) in [("Edit", false), ("Merge", false), ("Dismiss", true)] {
                            button {
                                r#type: "button",
                                class: if quiet { "button phone-button round quiet-text" } else { "button phone-button round" },
                                onclick: move |_| notice.nothing_changed(),
                                "{label}"
                            }
                        }
                    }
                }
            },
        }
    }
}

/// An intent on a phone: review the proofs, then validate or send back.
#[component]
pub fn Validate(id: u64) -> Element {
    let snapshot = use_snapshot();
    let notice = use_notice();
    let loaded_at = use_loaded_at();
    let mut picked = use_signal(|| None::<CriterionId>);

    let Some(view) = intent_view(&snapshot, IntentId::new(id)) else {
        return rsx! {
            div { class: "fallback",
                h1 { class: "page-title", "No such intent" }
                Go { to: Target::Overview, "Back to Today" }
            }
        };
    };
    let open = picked().filter(|id| view.criteria.iter().any(|row| row.id == *id));
    let cert = open.and_then(|criterion| certificate(&snapshot, view.id, criterion));

    rsx! {
        Go { to: Target::Overview, class: "phone-back", "Back to Today" }

        header { class: "certificate-part",
            h1 { class: "phone-intent-title", "{view.title}" }
            span { class: "phone-meta",
                Rich { text: view.phone_line }
            }
        }

        Editing { id }

        section { class: "card phone-criteria", aria_label: "Criteria",
            for row in view.criteria {
                button {
                    key: "{row.id.get()}",
                    r#type: "button",
                    class: "phone-criterion",
                    aria_expanded: if open == Some(row.id) { "true" } else { "false" },
                    onclick: move |_| picked.set((open != Some(row.id)).then_some(row.id)),
                    span { class: "item-title", "{row.statement}" }
                    span { class: "phone-criterion-state",
                        VerdictTag { verdict: row.verdict }
                        span { class: "tone-soft", "{row.chip.clone().unwrap_or_default()}" }
                    }
                    // How old the proof is, always: an old proof must look old.
                    if let Some(played) = played(&snapshot, row.id, loaded_at) {
                        span { class: "phone-meta",
                            Rich { text: played }
                        }
                    }
                }
            }
        }

        if let Some(cert) = cert {
            Proof {
                cert,
                on_diff: move |_| notice.nothing_changed(),
                on_challenge: move |_| notice.nothing_changed(),
                actions: false,
            }
        }

        for decision in view.decisions {
            section { class: "phone-premise", aria_label: "Premise",
                span { class: "phone-meta", "Relies on a decision, not a proof" }
                span { "{decision.title}" }
            }
        }

        div { class: "phone-bar",
            if !view.can_validate {
                span { class: "small tone-muted", "{view.validate_note}" }
            }
            button {
                r#type: "button",
                class: "button validate-button phone-accept",
                disabled: !view.can_validate,
                onclick: move |_| notice.nothing_changed(),
                "Validate and ship"
            }
            button {
                r#type: "button",
                class: "button phone-button round",
                onclick: move |_| notice.nothing_changed(),
                "Send back with a note"
            }
        }
    }
}
