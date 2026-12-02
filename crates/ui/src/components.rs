//! Pieces shared by several screens.

use dioxus::prelude::*;

use tramed_core::Verdict;

use crate::view::{Item, Segment, segments, verdict_class};

/// Text in which backticks mark code, set in the monospace face.
#[component]
pub fn Rich(text: String) -> Element {
    rsx! {
        for Segment { text , code } in segments(&text) {
            if code {
                code { class: "mono", "{text}" }
            } else {
                "{text}"
            }
        }
    }
}

/// A card listing titles, each with a line of context.
#[component]
pub fn ItemList(items: Vec<Item>, #[props(default)] plain: bool) -> Element {
    let title_class = if plain {
        "item-title plain"
    } else {
        "item-title"
    };
    rsx! {
        div { class: "card rows",
            for item in items {
                div {
                    div { class: title_class,
                        Rich { text: item.title }
                    }
                    div { class: "item-meta {item.tone.class()}",
                        Rich { text: item.meta }
                    }
                }
            }
        }
    }
}

/// A titled section of a page.
#[component]
pub fn Section(
    label: String,
    title: String,
    #[props(default)] note: String,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    rsx! {
        section { class: "section {class}", aria_label: label,
            div { class: "section-head",
                h2 { class: "section-title", "{title}" }
                if !note.is_empty() {
                    span { class: "section-note", "{note}" }
                }
            }
            {children}
        }
    }
}

/// A prompt for the person to run in their own Claude Code session.
///
/// Tramed never calls a model and never starts an agent (decision 0004), so a
/// control that needs an agent stops here: it prepares the work and shows
/// what to run.
#[component]
pub fn Handoff(title: String, prompt: String, note: String, on_close: EventHandler<()>) -> Element {
    rsx! {
        section { class: "card handoff", aria_label: "Prompt to run in Claude Code",
            div { class: "handoff-head",
                h2 { class: "handoff-title", "{title}" }
                button {
                    r#type: "button",
                    class: "link-button",
                    onclick: move |_| on_close.call(()),
                    "Close"
                }
            }
            p { class: "handoff-note",
                "Tramed does not start agents. Paste this in a Claude Code session of your own, with the Tramed plugin installed."
            }
            pre { class: "handoff-prompt", "{prompt}" }
            if !note.is_empty() {
                p { class: "handoff-note",
                    Rich { text: note }
                }
            }
        }
    }
}

/// A verdict: its marker and its plain word, or a sentence that starts with
/// it.
#[component]
pub fn VerdictTag(
    verdict: Verdict,
    #[props(default)] text: String,
    #[props(default)] small: bool,
) -> Element {
    let text = if text.is_empty() {
        verdict.label().to_owned()
    } else {
        text
    };
    let size = if small { " small" } else { "" };
    rsx! {
        span { class: "verdict {verdict_class(verdict)}{size}",
            span { class: "marker", aria_hidden: "true" }
            "{text}"
        }
    }
}
