//! The app: fonts and styles, the routes, and the shell around every screen.

use std::rc::Rc;

use dioxus::prelude::*;

use tramed_core::Moment;

use crate::data::server::{self, Trouble};
use crate::data::{ProjectClient, Snapshot, sample::SampleClient};
use crate::screens::home::Home;
use crate::screens::intent::Intent;
use crate::screens::organisation::Organisation;
use crate::screens::overview::Overview;
use crate::screens::runs::Runs;
use crate::screens::triage::Triage;
use crate::screens::write::NewIntent;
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

    /// Every screen of the app. A project's screens live under its own
    /// address, so a link to one can be shared. `project` is the project's
    /// number on the server, or `sample` for the sample project.
    #[derive(Debug, Clone, PartialEq, Routable)]
    #[rustfmt::skip]
    pub enum Route {
        #[route("/")]
        Home {},
        #[route("/organisations/:organisation")]
        Organisation { organisation: u64 },
        #[nest("/projects/:project")]
            #[layout(Shell)]
                #[route("/")]
                Overview { project: String },
                #[route("/intents/:id")]
                Intent { project: String, id: u64 },
                #[route("/new-intent")]
                NewIntent { project: String },
                #[route("/runs")]
                Runs { project: String },
                #[route("/triage")]
                Triage { project: String },
            #[end_layout]
        #[end_nest]
        #[route("/:..segments")]
        NotFound { segments: Vec<String> },
    }
}

pub use routes::Route;

/// The name of the sample project in an address.
pub const SAMPLE: &str = "sample";

/// The route a target leads to, in `project`.
pub fn route_to(target: Target, project: &str) -> Route {
    let project = project.to_owned();
    match target {
        Target::Overview => Route::Overview { project },
        Target::Intent(id) => Route::Intent {
            project,
            id: id.get(),
        },
        Target::NewIntent => Route::NewIntent { project },
        Target::Runs => Route::Runs { project },
        Target::Triage => Route::Triage { project },
    }
}

/// What was last loaded of a project.
#[derive(Clone)]
struct Loaded {
    snapshot: Rc<Snapshot>,
    /// When it was loaded: ages are counted from then.
    at: Moment,
}

/// The project every screen reads. Provided once it is loaded. What was
/// loaded is a signal: when the project is loaded again, every screen that
/// reads it is drawn again.
#[derive(Clone)]
struct Shown {
    /// Its name in the address: a number, or `sample`.
    project: Rc<str>,
    loaded: Signal<Loaded>,
}

/// A project a person can change: its number on the server, and how to
/// load it again once something was changed.
#[derive(Clone, Copy)]
pub struct Project {
    /// Its number on the server.
    pub number: u64,
    loaded: Signal<Loaded>,
}

impl Project {
    /// Loads the project again, so that the screens show what the server
    /// now holds. When that fails, what was loaded stays: the next thing
    /// the person does will say what is wrong.
    pub async fn refresh(mut self) {
        if let Ok(snapshot) = server::snapshot(self.number).await {
            self.loaded.set(Loaded {
                snapshot: Rc::new(snapshot),
                at: server::now(),
            });
        }
    }
}

/// The project being shown, as something a person can change. `None` for
/// the sample project, which nobody can change.
pub fn use_project() -> Option<Project> {
    let shown = use_context::<Shown>();
    Some(Project {
        number: shown.project.parse().ok()?,
        loaded: shown.loaded,
    })
}

/// The project being shown.
pub fn use_snapshot() -> Rc<Snapshot> {
    use_context::<Shown>().loaded.read().snapshot.clone()
}

/// The moment the project being shown was loaded. A proof's age is said as
/// of then, so the page does not contradict itself while it is open.
pub fn use_loaded_at() -> Moment {
    use_context::<Shown>().loaded.read().at
}

/// A line that tells the person what an action did, or did not do.
#[derive(Clone, Copy)]
pub struct Notice {
    text: Signal<Option<&'static str>>,
    sample: bool,
}

impl Notice {
    /// Says that the action changed nothing. The app only reads for now,
    /// and it must not pretend otherwise.
    pub fn nothing_changed(mut self) {
        self.text.set(Some(if self.sample {
            "Nothing was changed: this is the sample project, which nobody can change."
        } else {
            "Nothing was changed: this cannot be done from the app yet."
        }));
    }
}

/// The notice line of the shell.
pub fn use_notice() -> Notice {
    use_context::<Notice>()
}

/// The root component.
#[component]
pub fn App() -> Element {
    rsx! {
        document::Title { "Tramed" }
        Fonts {}
        document::Stylesheet { href: MAIN_CSS }
        Router::<Route> {}
    }
}

/// Where a project's data comes from. The one place that chooses.
async fn load(project: &str) -> Result<Snapshot, Trouble> {
    if project == SAMPLE {
        // The sample dataset is built in; it only fails if it breaks a
        // rule of the domain, which its own tests rule out.
        return SampleClient.snapshot().map_err(|_| Trouble::Unreadable);
    }
    match project.parse() {
        Ok(number) => server::snapshot(number).await,
        // Not a project's address: the same answer as a project that does
        // not exist.
        Err(_) => Err(Trouble::Refused(
            "there is no project at this address".to_owned(),
        )),
    }
}

/// The frame around a project's screens. It loads the project first: the
/// screens are only shown once there is something true to show.
#[component]
fn Shell(project: String) -> Element {
    rsx! {
        // Another project is another load, not the same one with new props.
        Opening { key: "{project}", project }
    }
}

#[component]
fn Opening(project: String) -> Element {
    let address = project.clone();
    let loaded = use_resource(move || {
        let project = address.clone();
        async move {
            load(&project)
                .await
                .map(|snapshot| (Rc::new(snapshot), server::now()))
        }
    });
    let state = loaded.read();
    match &*state {
        None => rsx! {
            main { class: "main fallback",
                p { class: "page-lead", "Opening the project…" }
            }
        },
        Some(Ok((snapshot, at))) => rsx! {
            Frame { project, first: snapshot.clone(), at: at.unix_seconds() }
        },
        Some(Err(Trouble::SignedOut)) => rsx! {
            main { class: "main fallback",
                h1 { class: "page-title", "Sign in to open this project" }
                p { class: "page-lead", "You are not signed in, or your session has ended." }
                Link { to: Route::Home {}, "Sign in" }
            }
        },
        Some(Err(trouble)) => rsx! {
            main { class: "main fallback",
                h1 { class: "page-title", "The project could not be opened" }
                p { class: "page-lead", "{trouble}" }
                Link { to: Route::Home {}, "Back to your projects" }
            }
        },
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

/// A link to a target's screen, in the project being shown.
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
    let project = use_context::<Shown>().project;
    rsx! {
        Link { to: route_to(to, &project), class, {children} }
    }
}

/// The frame around every screen of a loaded project: side navigation on
/// wide windows, a tab bar on phones.
#[component]
fn Frame(project: String, first: Rc<Snapshot>, at: u64) -> Element {
    let sample = project == SAMPLE;
    // `first` is what opening the project loaded. From then on the signal
    // holds what is shown, and a refresh writes to it.
    use_context_provider(|| Shown {
        project: Rc::from(project.as_str()),
        loaded: Signal::new(Loaded {
            snapshot: first,
            at: Moment::from_unix_seconds(at),
        }),
    });
    let snapshot = use_snapshot();
    let counts = nav_counts(&snapshot);
    let route = use_route::<Route>();
    let first_intent = snapshot.intents.first().map(|entry| entry.intent.id());
    let on_overview = matches!(route, Route::Overview { .. });
    let on_intent = matches!(route, Route::Intent { .. });
    let on_runs = matches!(route, Route::Runs { .. });
    let on_triage = matches!(route, Route::Triage { .. });
    let mut notice = use_context_provider(|| Notice {
        text: Signal::new(None),
        sample,
    });
    let triage_recorded = snapshot.proposals.is_some();

    rsx! {
        // On a phone an intent's page ends with its own action bar.
        div { class: if on_intent { "shell no-tabs" } else { "shell" },
            nav { class: "side", aria_label: "Main",
                div { class: "brand",
                    span { class: "brand-mark", aria_hidden: "true" }
                    span { class: "brand-name", "tramed" }
                }
                div { class: "project",
                    span { class: "project-name", "{snapshot.project.name}" }
                    span { class: "project-line", "{project_line(&snapshot)}" }
                    if sample {
                        span { class: "project-line", "Sample data, not a real project" }
                    }
                    Link { to: Route::Home {}, class: "project-line", "All projects" }
                }
                div { class: "nav-group",
                    Go { to: Target::Overview, class: "nav-link", current: on_overview, "Overview" }
                    Go { to: Target::Triage, class: "nav-link", current: on_triage,
                        "Triage"
                        // No count when nothing groups signals: "0" would
                        // say that triage is empty.
                        if triage_recorded {
                            span { class: "nav-count", "{counts.triage}" }
                        }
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
            if let Some(text) = (notice.text)() {
                div { class: "notice", role: "status",
                    span { "{text}" }
                    button {
                        r#type: "button",
                        class: "link-button",
                        onclick: move |_| notice.text.set(None),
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
        main { class: "main fallback",
            h1 { class: "page-title", "Nothing at this address" }
            p { class: "page-lead", "There is no page at /{path}." }
            Link { to: Route::Home {}, "Back to your projects" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tramed_core::IntentId;

    #[test]
    fn every_target_has_a_route_in_its_project() {
        let project = || "7".to_owned();
        assert_eq!(
            route_to(Target::Overview, "7"),
            Route::Overview { project: project() }
        );
        assert_eq!(
            route_to(Target::Intent(IntentId::new(3)), "7"),
            Route::Intent {
                project: project(),
                id: 3
            }
        );
        assert_eq!(
            route_to(Target::Runs, "7"),
            Route::Runs { project: project() }
        );
        assert_eq!(
            route_to(Target::Triage, SAMPLE),
            Route::Triage {
                project: "sample".to_owned()
            }
        );
    }

    #[test]
    fn routes_round_trip_through_their_address() {
        let project = || "7".to_owned();
        assert_eq!("/".parse::<Route>().ok(), Some(Route::Home {}));
        assert_eq!(Route::Home {}.to_string(), "/");
        assert_eq!(
            "/organisations/4".parse::<Route>().ok(),
            Some(Route::Organisation { organisation: 4 })
        );
        assert_eq!(
            "/projects/7".parse::<Route>().ok(),
            Some(Route::Overview { project: project() })
        );
        assert_eq!(
            "/projects/7/intents/3".parse::<Route>().ok(),
            Some(Route::Intent {
                project: project(),
                id: 3
            })
        );
        assert_eq!(
            Route::Intent {
                project: project(),
                id: 3
            }
            .to_string(),
            "/projects/7/intents/3"
        );
        // "new-intent" is its own page, not an intent whose number is unread.
        assert_eq!(
            "/projects/7/new-intent".parse::<Route>().ok(),
            Some(Route::NewIntent { project: project() })
        );
        assert_eq!(
            route_to(Target::NewIntent, "7"),
            Route::NewIntent { project: project() }
        );
        assert_eq!(
            "/projects/sample/runs".parse::<Route>().ok(),
            Some(Route::Runs {
                project: "sample".to_owned()
            })
        );
        assert_eq!(
            "/projects/7/triage".parse::<Route>().ok(),
            Some(Route::Triage { project: project() })
        );
        assert!(matches!(
            "/projects/7/intents/three".parse::<Route>(),
            Ok(Route::NotFound { .. })
        ));
        assert!(matches!(
            "/nowhere/else".parse::<Route>(),
            Ok(Route::NotFound { .. })
        ));
    }
}
