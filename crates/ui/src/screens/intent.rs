//! An intent's page: criteria and their proof, the plan, the decisions.

use dioxus::prelude::*;
use tramed_core::{CriterionId, IntentId, Verdict};

use crate::app::{Go, use_loaded_at, use_notice, use_snapshot};
use crate::components::{Handoff, ItemList, Rich, VerdictTag};
use crate::screens::phone::Validate;
use crate::screens::write::Editing;
use crate::view::Target;
use crate::view::intent::{
    Certificate, CriterionRow, IntentView, certificate, default_criterion, intent_view, played,
};

/// What each verdict means, in the order of the legend.
const LEGEND: [(Verdict, &str); 4] = [
    (Verdict::Established, "held up when challenged"),
    (Verdict::Owed, "work remains"),
    (Verdict::Invalid, "the reasoning misses a case"),
    (Verdict::Broken, "a failing case is confirmed"),
];

/// The page of the intent with this identifier. On a phone it is the
/// validation screen.
#[component]
pub fn Intent(organisation: String, project: String, id: u64) -> Element {
    // The project is already loaded by the frame around this screen.
    let _ = (organisation, project);
    rsx! {
        div { class: "wide-only", Wide { id } }
        div { class: "phone-only", Validate { id } }
    }
}

#[component]
fn Wide(id: u64) -> Element {
    let snapshot = use_snapshot();
    let mut picked = use_signal(|| None::<CriterionId>);
    let mut challenge = use_signal(|| false);
    let notice = use_notice();
    let loaded_at = use_loaded_at();

    let Some(view) = intent_view(&snapshot, IntentId::new(id)) else {
        return rsx! {
            div { class: "fallback",
                h1 { class: "page-title", "No such intent" }
                p { class: "page-lead", "This project has no intent at this address." }
                Go { to: Target::Overview, "Back to the overview" }
            }
        };
    };
    // A criterion picked on another intent's page does not carry over.
    let selected = picked()
        .filter(|id| view.criteria.iter().any(|row| row.id == *id))
        .or_else(|| default_criterion(&view));
    let cert = selected.and_then(|criterion| certificate(&snapshot, view.id, criterion));

    rsx! {
        div { class: "page",
            Header { view: view.clone() }
            Editing { id }

            div { class: "columns columns-24",
                div { class: "intent-main",
                    section { class: "section", aria_label: "Criteria",
                        div { class: "section-head",
                            h2 { class: "section-title", "Criteria" }
                            span { class: "section-note",
                                "The intent holds when every criterion under it does."
                            }
                        }
                        div { class: "card criterion-root",
                            span { class: "criterion-root-title", "{view.title}" }
                            VerdictTag { verdict: view.verdict, text: view.progress.clone() }
                        }
                        div { class: "criteria",
                            for row in view.criteria.clone() {
                                Criterion {
                                    key: "{row.id.get()}",
                                    played: played(&snapshot, row.id, loaded_at),
                                    selected: selected == Some(row.id),
                                    on_pick: move |id| {
                                        picked.set(Some(id));
                                        challenge.set(false);
                                    },
                                    row,
                                }
                            }
                        }
                        div { class: "legend",
                            for (verdict , meaning) in LEGEND {
                                VerdictTag {
                                    verdict,
                                    small: true,
                                    text: "{verdict.label()}: {meaning}",
                                }
                            }
                        }
                    }

                    section { class: "section", aria_label: "Plan",
                        div { class: "section-head",
                            h2 { class: "section-title", "Plan" }
                            Go { to: Target::Runs, class: "see-all", "See all runs" }
                        }
                        if view.steps.is_empty() {
                            p { class: "card empty", "No plan yet." }
                        } else {
                            ol { class: "card rows plan",
                                for step in view.steps.clone() {
                                    li {
                                        span { class: "plan-number mono", "{step.number}" }
                                        span { class: if step.running { "plan-title running" } else { "plan-title" },
                                            "{step.title}"
                                        }
                                        span { class: "plan-state {step.tone.class()}",
                                            if step.running {
                                                span { class: "live-dot", aria_hidden: "true" }
                                            }
                                            "{step.state}"
                                        }
                                    }
                                }
                            }
                        }
                    }

                    section { class: "section", aria_label: "Decisions",
                        h2 { class: "section-title", "Decisions recorded here" }
                        if view.decisions.is_empty() {
                            p { class: "card empty", "No decision recorded in this intent." }
                        } else {
                            ItemList { items: view.decisions.clone(), plain: true }
                        }
                    }
                }

                if let Some(cert) = cert {
                    Proof {
                        cert: cert.clone(),
                        on_diff: move |_| notice.nothing_changed(),
                        on_challenge: move |_| challenge.set(true),
                    }
                    if challenge() {
                        Handoff {
                            title: "Challenge it in your own Claude Code",
                            prompt: cert.challenge_prompt,
                            note: "The check counts when it comes from someone other than the author.",
                            on_close: move |_| challenge.set(false),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Header(view: IntentView) -> Element {
    let notice = use_notice();
    rsx! {
        header { class: "intent-head",
            div { class: "intent-head-text",
                Go { to: Target::Overview, class: "crumb", "{view.crumb}" }
                h1 { class: "intent-title", "{view.title}" }
                p { class: "intent-reason", "{view.reason}" }
                div { class: "facts",
                    for fact in view.facts {
                        span {
                            Rich { text: fact }
                        }
                    }
                }
            }
            div { class: "validate",
                button {
                    r#type: "button",
                    class: "button validate-button",
                    disabled: !view.can_validate,
                    onclick: move |_| notice.nothing_changed(),
                    "Validate and ship"
                }
                span { class: "small tone-muted", "{view.validate_note}" }
            }
        }
    }
}

#[component]
fn Criterion(
    row: CriterionRow,
    played: Option<String>,
    selected: bool,
    on_pick: EventHandler<CriterionId>,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "card criterion",
            aria_pressed: if selected { "true" } else { "false" },
            onclick: move |_| on_pick.call(row.id),
            span { class: "criterion-text",
                span { class: "criterion-statement", "{row.statement}" }
                span { class: "criterion-note",
                    Rich { text: row.note }
                }
                // How old the proof is, always: an old proof must look old.
                if let Some(played) = played {
                    span { class: "criterion-note small",
                        Rich { text: played }
                    }
                }
            }
            VerdictTag { verdict: row.verdict }
            if let Some(chip) = row.chip {
                span { class: "chip", "{chip}" }
            }
        }
    }
}

/// The proof certificate of one criterion.
#[component]
pub fn Proof(
    cert: Certificate,
    on_diff: EventHandler<()>,
    on_challenge: EventHandler<()>,
    #[props(default = true)] actions: bool,
) -> Element {
    rsx! {
        aside { class: "card certificate", aria_label: "Proof certificate",
            div { class: "certificate-head",
                span { class: "label", "Proof for this criterion" }
                h2 { class: "certificate-title", "{cert.statement}" }
                div { class: "certificate-state",
                    VerdictTag { verdict: cert.verdict }
                    if let Some(chip) = cert.chip {
                        span { class: "chip", "{chip}" }
                    }
                }
                if let Some(owed) = cert.owed {
                    p { class: "small tone-muted", "{owed}" }
                }
            }

            if let Some(reasoning) = cert.reasoning {
                div { class: "certificate-part",
                    h3 { class: "part-title", "Reasoning" }
                    p {
                        Rich { text: reasoning }
                    }
                }
            }

            if let Some(commit) = cert.commit {
                div { class: "certificate-part",
                    h3 { class: "part-title",
                        "Code cited at commit "
                        span { class: "mono tone-neutral", "{commit}" }
                    }
                    ul { class: "citations mono",
                        for location in cert.citations {
                            li { "{location}" }
                        }
                    }
                }
            }

            div { class: "certificate-part",
                h3 { class: "part-title", "Evidence" }
                if cert.evidence.is_empty() {
                    p { class: "tone-muted", "No test or run backs this yet." }
                }
                for item in cert.evidence {
                    div { class: "evidence",
                        div {
                            Rich { text: item.title }
                        }
                        div { class: "small tone-muted", "{item.meta}" }
                    }
                }
            }

            if !cert.assumptions.is_empty() {
                div { class: "certificate-part",
                    h3 { class: "part-title", "Assumptions it relies on" }
                    for item in cert.assumptions {
                        div { "{item.title}" }
                        div { class: "small tone-muted", "{item.meta}" }
                    }
                }
            }

            div { class: "certificate-part",
                h3 { class: "part-title", "Checks it passed" }
                div { "{cert.checks}" }
                div { class: "small tone-muted",
                    "{Verdict::Established.label()} means the reasoning held up when challenged. It is not a formal proof."
                }
            }

            if actions {
            div { class: "actions",
                button {
                    r#type: "button",
                    class: "button",
                    onclick: move |_| on_diff.call(()),
                    "Open the diff excerpt"
                }
                button {
                    r#type: "button",
                    class: "button",
                    onclick: move |_| on_challenge.call(()),
                    "Challenge it again"
                }
            }
            }
        }
    }
}
