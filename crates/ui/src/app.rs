//! The app: fonts and styles, the routes, and the shell around every screen.

use std::rc::Rc;

use dioxus::prelude::*;

use crate::data::{ProjectClient, Snapshot, sample::SampleClient};
use crate::screens::intent::Intent;
use crate::screens::overview::Overview;
use crate::screens::runs::Runs;
use crate::screens::triage::Triage;
use crate::view::{Target, nav_counts, project_line};

const MAIN_CSS: Asset = asset!("/assets/main.css");
const SANS_400: Asset = asset!("/assets/fonts/ibm-plex-sans-latin-400.woff2");
const SANS_500: Asset = asset!("/assets/fonts/ibm-plex-sans-latin-500.woff2");
const SANS_600: Asset = asset!("/assets/fonts/ibm-plex-sans-latin-600.woff2");
const MONO_400: Asset = asset!("/assets/fonts/ibm-plex-mono-latin-400.woff2");
const MONO_500: Asset = asset!("/assets/fonts/ibm-plex-mono-latin-500.woff2");

mod routes {
    // For a catch-all segment, whose parsing cannot fail, the `Routable`
    // derive of dioxus-router 0.7 emits an error path that is never reached.
    #![allow(unreachable_code)]

    use super::*;

    /// Every screen of the app.
    #[derive(Debug, Clone, PartialEq, Routable)]
    #[rustfmt::skip]
    pub enum Route {
        #[layout(Shell)]
            #[route("/")]
            Overview {},
            #[route("/intents/:id")]
            Intent { id: u64 },
            #[route("/runs")]
            Runs {},
            #[route("/triage")]
            Triage {},
            #[route("/:..segments")]
            NotFound { segments: Vec<String> },
    }
}

pub use routes::Route;

/// The route a target leads to.
pub fn route_to(target: Target) -> Route {
    match target {
        Target::Overview => Route::Overview {},
        Target::Intent(id) => Route::Intent { id: id.get() },
        Target::Runs => Route::Runs {},
        Target::Triage => Route::Triage {},
    }
}

/// The project every screen reads. Provided once, at the root.
#[derive(Clone)]
struct Loaded(Rc<Snapshot>);

/// The project being shown.
pub fn use_snapshot() -> Rc<Snapshot> {
    use_context::<Loaded>().0
}

/// A line that tells the person what an action did, or did not do.
#[derive(Clone, Copy)]
pub struct Notice(Signal<Option<&'static str>>);

impl Notice {
    /// Says that the action changed nothing. There is no server behind the
    /// app yet, and it must not pretend otherwise.
    pub fn not_connected(mut self) {
        self.0.set(Some(
            "Nothing was changed: this preview shows sample data and is not connected to a project yet.",
        ));
    }
}

/// The notice line of the shell.
pub fn use_notice() -> Notice {
    use_context::<Notice>()
}

/// The root component.
#[component]
pub fn App() -> Element {
    // The one place that chooses where data comes from.
    let loaded = use_hook(|| SampleClient.snapshot().map(Rc::new));
    rsx! {
        document::Title { "Trame" }
        Fonts {}
        document::Stylesheet { href: MAIN_CSS }
        match loaded {
            Ok(snapshot) => rsx! {
                Project { snapshot }
            },
            Err(error) => rsx! {
                main { class: "main fallback",
                    h1 { class: "page-title", "The project could not be loaded" }
                    p { class: "page-lead", "{error}" }
                }
            },
        }
    }
}

#[component]
fn Project(snapshot: Rc<Snapshot>) -> Element {
    use_context_provider(|| Loaded(snapshot));
    rsx! {
        Router::<Route> {}
    }
}

/// The IBM Plex faces, served with the app: no request leaves for a font
/// host.
#[component]
fn Fonts() -> Element {
    let faces = [
        ("IBM Plex Sans", 400, SANS_400),
        ("IBM Plex Sans", 500, SANS_500),
        ("IBM Plex Sans", 600, SANS_600),
        ("IBM Plex Mono", 400, MONO_400),
        ("IBM Plex Mono", 500, MONO_500),
    ];
    let css: String = faces
        .iter()
        .map(|(family, weight, file)| {
            format!(
                "@font-face{{font-family:\"{family}\";font-style:normal;font-weight:{weight};\
                 font-display:swap;src:url(\"{file}\") format(\"woff2\")}}"
            )
        })
        .collect();
    rsx! {
        document::Style { "{css}" }
    }
}

/// A link to a target's screen.
#[component]
pub fn Go(
    to: Target,
    #[props(default)] class: String,
    #[props(default)] current: bool,
    children: Element,
) -> Element {
    let class = if current {
        format!("{class} current")
    } else {
        class
    };
    rsx! {
        Link { to: route_to(to), class, {children} }
    }
}

/// The frame around every screen: side navigation on wide windows, a tab bar
/// on phones.
#[component]
fn Shell() -> Element {
    let snapshot = use_snapshot();
    let counts = nav_counts(&snapshot);
    let route = use_route::<Route>();
    let first_intent = snapshot.intents.first().map(|entry| entry.intent.id());
    let on_overview = matches!(route, Route::Overview {});
    let on_intent = matches!(route, Route::Intent { .. });
    let on_runs = matches!(route, Route::Runs {});
    let on_triage = matches!(route, Route::Triage {});
    let mut notice = use_context_provider(|| Notice(Signal::new(None)));

    rsx! {
        // On a phone an intent's page ends with its own action bar.
        div { class: if on_intent { "shell no-tabs" } else { "shell" },
            nav { class: "side", aria_label: "Main",
                div { class: "brand",
                    span { class: "brand-mark", aria_hidden: "true" }
                    span { class: "brand-name", "trame" }
                }
                div { class: "project",
                    span { class: "project-name", "{snapshot.project.name}" }
                    span { class: "project-line", "{project_line(&snapshot)}" }
                }
                div { class: "nav-group",
                    Go { to: Target::Overview, class: "nav-link", current: on_overview, "Overview" }
                    Go { to: Target::Triage, class: "nav-link", current: on_triage,
                        "Triage"
                        span { class: "nav-count", "{counts.triage}" }
                    }
                    if let Some(intent) = first_intent {
                        Go {
                            to: Target::Intent(intent),
                            class: "nav-link",
                            current: on_intent,
                            "Intents"
                            span { class: "nav-count", "{counts.intents}" }
                        }
                    }
                    Go { to: Target::Runs, class: "nav-link", current: on_runs,
                        "Runs"
                        span { class: "nav-count", "{counts.live_runs} live" }
                    }
                    Pending { label: "Memory" }
                }
                div { class: "nav-group",
                    span { class: "nav-heading", "Project rules" }
                    Pending { label: "Autonomy" }
                    Pending { label: "Agents" }
                    Pending { label: "Integrations" }
                }
            }
            main { class: "main", Outlet::<Route> {} }
            nav { class: "tabs", aria_label: "Tabs",
                Go { to: Target::Overview, class: "tab", current: on_overview, "Today" }
                Go { to: Target::Triage, class: "tab", current: on_triage, "Triage" }
                Go { to: Target::Runs, class: "tab", current: on_runs, "Runs" }
                if let Some(intent) = first_intent {
                    Go {
                        to: Target::Intent(intent),
                        class: "tab",
                        current: on_intent,
                        "Intents"
                    }
                }
            }
            if let Some(text) = (notice.0)() {
                div { class: "notice", role: "status",
                    span { "{text}" }
                    button {
                        r#type: "button",
                        class: "link-button",
                        onclick: move |_| notice.0.set(None),
                        "Close"
                    }
                }
            }
        }
    }
}

/// A navigation entry whose screen has no mockup yet.
#[component]
fn Pending(label: String) -> Element {
    rsx! {
        a {
            class: "nav-link",
            aria_disabled: "true",
            title: "This screen is not designed yet",
            "{label}"
        }
    }
}

#[component]
fn NotFound(segments: Vec<String>) -> Element {
    let path = segments.join("/");
    rsx! {
        div { class: "fallback",
            h1 { class: "page-title", "Nothing at this address" }
            p { class: "page-lead", "There is no page at /{path}." }
            Go { to: Target::Overview, "Back to the overview" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trame_core::IntentId;

    #[test]
    fn every_target_has_a_route() {
        assert_eq!(route_to(Target::Overview), Route::Overview {});
        assert_eq!(
            route_to(Target::Intent(IntentId::new(3))),
            Route::Intent { id: 3 }
        );
        assert_eq!(route_to(Target::Runs), Route::Runs {});
        assert_eq!(route_to(Target::Triage), Route::Triage {});
    }

    #[test]
    fn routes_round_trip_through_their_address() {
        assert_eq!("/".parse::<Route>().ok(), Some(Route::Overview {}));
        assert_eq!(Route::Overview {}.to_string(), "/");
        assert_eq!(
            "/intents/3".parse::<Route>().ok(),
            Some(Route::Intent { id: 3 })
        );
        assert_eq!(Route::Intent { id: 3 }.to_string(), "/intents/3");
        assert_eq!("/runs".parse::<Route>().ok(), Some(Route::Runs {}));
        assert_eq!("/triage".parse::<Route>().ok(), Some(Route::Triage {}));
        assert!(matches!(
            "/intents/three".parse::<Route>(),
            Ok(Route::NotFound { .. })
        ));
        assert!(matches!(
            "/nowhere/else".parse::<Route>(),
            Ok(Route::NotFound { .. })
        ));
    }
}
