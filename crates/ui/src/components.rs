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

/// The Tramed mark and name.
#[component]
pub fn Brand() -> Element {
    rsx! {
        div { class: "brand",
            span { class: "brand-mark", aria_hidden: "true" }
            span { class: "brand-name", "tramed" }
        }
    }
}

/// A page that stands alone, outside a project: signing in, and the pages
/// that say why there is nothing to show. One narrow column in the middle
/// of the window, under the Tramed mark.
#[component]
pub fn FrontPage(
    /// A line under the column, for what is beside the point of the page.
    #[props(default)]
    aside: Option<Element>,
    children: Element,
) -> Element {
    rsx! {
        main { class: "front",
            div { class: "front-column",
                Brand {}
                {children}
                if let Some(aside) = aside {
                    div { class: "front-aside", {aside} }
                }
            }
        }
    }
}

/// A card with a title, a line that explains, and what the person does
/// next.
#[component]
pub fn Panel(title: String, #[props(default)] lead: String, children: Element) -> Element {
    rsx! {
        section { class: "card panel", aria_label: "{title}",
            div { class: "panel-head",
                h1 { class: "panel-title", "{title}" }
                if !lead.is_empty() {
                    p { class: "panel-lead", "{lead}" }
                }
            }
            {children}
        }
    }
}

/// A front page that only says something, with what to do about it: not
/// signed in, nothing at this address, the server cannot be reached.
#[component]
pub fn FrontMessage(title: String, #[props(default)] lead: String, children: Element) -> Element {
    rsx! {
        FrontPage {
            Panel { title, lead, {children} }
        }
    }
}

/// A line that stands out: something went wrong, or something was done.
/// Trouble is announced at once to a screen reader; the rest waits its
/// turn. The two differ by their marker's shape, not by colour alone.
#[component]
pub fn Callout(text: String, #[props(default)] good: bool) -> Element {
    rsx! {
        p {
            class: if good { "callout good" } else { "callout trouble" },
            role: if good { "status" } else { "alert" },
            span { class: "callout-marker", aria_hidden: "true" }
            span { "{text}" }
        }
    }
}

/// A labelled field of one line.
#[component]
pub fn TextField(
    /// Ties the label to the field. Unique in the page.
    id: String,
    label: String,
    value: String,
    oninput: EventHandler<String>,
    /// The `type` of the input: `text` unless said otherwise.
    #[props(default = "text".to_owned())]
    kind: String,
    /// What the browser may fill in, in the words of HTML's `autocomplete`.
    #[props(default)]
    autocomplete: String,
    #[props(default)] placeholder: String,
    /// Set in the monospace face: a code, an address.
    #[props(default)]
    mono: bool,
    /// The cursor starts here when the field appears.
    #[props(default)]
    focus: bool,
) -> Element {
    rsx! {
        div { class: "text-field",
            label { class: "label", r#for: "{id}", "{label}" }
            input {
                id: "{id}",
                class: if mono { "field mono" } else { "field" },
                r#type: "{kind}",
                autocomplete: "{autocomplete}",
                placeholder: "{placeholder}",
                required: true,
                value: "{value}",
                oninput: move |event| oninput.call(event.value()),
                onmounted: move |mounted| async move {
                    if focus {
                        // A field that cannot take the cursor is still a
                        // field: the person clicks in it.
                        let _ = mounted.set_focus(true).await;
                    }
                },
            }
        }
    }
}

/// Who is signed in, and the way out.
#[component]
pub fn AccountBar(name: String, email: String, on_sign_out: EventHandler<()>) -> Element {
    let initial = crate::view::home::initial(&name);
    rsx! {
        div { class: "account",
            span { class: "account-initial", aria_hidden: "true", "{initial}" }
            span { class: "account-who",
                span { class: "account-name", "{name}" }
                span { class: "account-email", "{email}" }
            }
            button {
                r#type: "button",
                class: "button small-button",
                onclick: move |_| on_sign_out.call(()),
                "Sign out"
            }
        }
    }
}
