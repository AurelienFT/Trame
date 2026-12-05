//! The app: fonts and styles, the routes, and the shell around every screen.

use std::rc::Rc;

use dioxus::prelude::*;

use tramed_core::Moment;

use crate::data::server::{self, Trouble};
use crate::data::{ProjectClient, Snapshot, sample::SampleClient};
use crate::screens::home::{Home, Login};
use crate::screens::intent::Intent;
use crate::screens::organisation::Organisation;
use crate::screens::overview::Overview;
use crate::screens::runs::Runs;
use crate::screens::settings::Settings;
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

    /// Every screen of the app (decision 0010). A project's screens live
    /// under `/<organisation>/<project>`, by the names the two have in an
    /// address, so a link reads like what it leads to and can be shared.
    /// The sample project is `/sample/project`: no organisation can be
    /// called `sample`.
    ///
    /// The pages with a fixed address come first: `login` is a page, not
    /// an organisation, and no organisation can take that name.
    #[derive(Debug, Clone, PartialEq, Routable)]
    #[rustfmt::skip]
    pub enum Route {
        // Where the app starts when it is the whole site. Once the landing
        // page is at `/`, the app's own first page is `/login`.
        #[route("/")]
        Home {},
        #[route("/login")]
        Login {},
        #[redirect("/sample", || Route::Overview {
            organisation: SAMPLE.to_owned(),
            project: SAMPLE_PROJECT.to_owned(),
        })]
        #[route("/:organisation")]
        Organisation { organisation: String },
        #[nest("/:organisation/:project")]
            #[layout(Shell)]
                #[route("/")]
                Overview { organisation: String, project: String },
                #[route("/intents/:id")]
                Intent { organisation: String, project: String, id: u64 },
                #[route("/new-intent")]
                NewIntent { organisation: String, project: String },
                #[route("/runs")]
                Runs { organisation: String, project: String },
                #[route("/triage")]
                Triage { organisation: String, project: String },
                #[route("/settings")]
                Settings { organisation: String, project: String },
            #[end_layout]
        #[end_nest]
        #[route("/:..segments")]
        NotFound { segments: Vec<String> },
    }
}

pub use routes::Route;

/// Where the sample project is: `/sample/project`. `sample` is a name no
/// organisation can take.
pub const SAMPLE: &str = "sample";
/// The sample project's own name in its address.
pub const SAMPLE_PROJECT: &str = "project";

/// The route a target leads to, in the project at
/// `/<organisation>/<project>`.
pub fn route_to(target: Target, organisation: &str, project: &str) -> Route {
    let (organisation, project) = (organisation.to_owned(), project.to_owned());
    match target {
        Target::Overview => Route::Overview {
            organisation,
            project,
        },
        Target::Intent(id) => Route::Intent {
            organisation,
            project,
            id: id.get(),
        },
        Target::NewIntent => Route::NewIntent {
            organisation,
            project,
        },
        Target::Runs => Route::Runs {
            organisation,
            project,
        },
        Target::Triage => Route::Triage {
            organisation,
            project,
        },
        Target::Settings => Route::Settings {
            organisation,
            project,
        },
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
    /// Its organisation's name in the address.
    organisation: Rc<str>,
    /// Its own name in the address.
    project: Rc<str>,
    /// Its number on the server. `None` for the sample project.
    number: Option<u64>,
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
        number: shown.number?,
        loaded: shown.loaded,
    })
}

/// Where the project being shown is: its organisation's name and its own,
/// as they are in its address.
pub fn use_address() -> (String, String) {
    let shown = use_context::<Shown>();
    (shown.organisation.to_string(), shown.project.to_string())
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

/// The sign-in code the page was opened with, when the person came by the
/// link in their sign-in email. Read from the address once, when the app
/// starts, and emptied when it is used or given up.
#[derive(Clone, Copy)]
pub struct SignInLink(pub Signal<Option<String>>);

/// The root component.
#[component]
pub fn App() -> Element {
    // Before the router starts: it writes the address again, and a page
    // may be built more than once.
    use_context_provider(|| SignInLink(Signal::new(server::take_sign_in_code())));
    rsx! {
        document::Title { "Tramed" }
        Fonts {}
        document::Stylesheet { href: MAIN_CSS }
        Router::<Route> {}
    }
}

/// Where a project's data comes from. The one place that chooses. Returns
/// the project and its number on the server, which the sample has not.
async fn load(organisation: &str, project: &str) -> Result<(Snapshot, Option<u64>), Trouble> {
    if organisation == SAMPLE {
        if project != SAMPLE_PROJECT {
            return Err(Trouble::Refused(
                "there is no project at this address".to_owned(),
            ));
        }
        // The sample dataset is built in; it only fails if it breaks a
        // rule of the domain, which its own tests rule out.
        let snapshot = SampleClient.snapshot().map_err(|_| Trouble::Unreadable)?;
        return Ok((snapshot, None));
    }
    // The address names the project; the rest of the API wants its number.
    let place = server::place(organisation, Some(project)).await?;
    let number = place.project.ok_or(Trouble::Unreadable)?.id;
    Ok((server::snapshot(number).await?, Some(number)))
}

/// The frame around a project's screens. It loads the project first: the
/// screens are only shown once there is something true to show.
#[component]
fn Shell(organisation: String, project: String) -> Element {
    rsx! {
        // Another project is another load, not the same one with new props.
        Opening { key: "{organisation}/{project}", organisation, project }
    }
}

#[component]
fn Opening(organisation: String, project: String) -> Element {
    let address = (organisation.clone(), project.clone());
    let loaded = use_resource(move || {
        let (organisation, project) = address.clone();
        async move {
            load(&organisation, &project)
                .await
                .map(|(snapshot, number)| (Rc::new(snapshot), number, server::now()))
        }
    });
    let state = loaded.read();
    match &*state {
        None => rsx! {
            main { class: "main fallback",
                p { class: "page-lead", "Opening the project…" }
            }
        },
        Some(Ok((snapshot, number, at))) => rsx! {
            Frame {
                organisation,
                project,
                number: *number,
                first: snapshot.clone(),
                at: at.unix_seconds(),
            }
        },
        Some(Err(Trouble::SignedOut)) => rsx! {
            main { class: "main fallback",
                h1 { class: "page-title", "Sign in to open this project" }
                p { class: "page-lead", "You are not signed in, or your session has ended." }
                Link { to: Route::Login {}, "Sign in" }
            }
        },
        Some(Err(trouble)) => rsx! {
            main { class: "main fallback",
                h1 { class: "page-title", "The project could not be opened" }
                p { class: "page-lead", "{trouble}" }
                Link { to: Route::Login {}, "Back to your projects" }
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
    let shown = use_context::<Shown>();
    rsx! {
        Link { to: route_to(to, &shown.organisation, &shown.project), class, {children} }
    }
}

/// The frame around every screen of a loaded project: side navigation on
/// wide windows, a tab bar on phones.
#[component]
fn Frame(
    organisation: String,
    project: String,
    number: Option<u64>,
    first: Rc<Snapshot>,
    at: u64,
) -> Element {
    let sample = number.is_none();
    // `first` is what opening the project loaded. From then on the signal
    // holds what is shown, and a refresh writes to it.
    use_context_provider(|| Shown {
        organisation: Rc::from(organisation.as_str()),
        project: Rc::from(project.as_str()),
        number,
        loaded: Signal::new(Loaded {
            snapshot: first,
            at: Moment::from_unix_seconds(at),
        }),
    });
    keep_up_to_date(number);
    let snapshot = use_snapshot();
    let counts = nav_counts(&snapshot);
    let route = use_route::<Route>();
    let first_intent = snapshot.intents.first().map(|entry| entry.intent.id());
    let on_overview = matches!(route, Route::Overview { .. });
    let on_intent = matches!(route, Route::Intent { .. });
    let on_runs = matches!(route, Route::Runs { .. });
    let on_triage = matches!(route, Route::Triage { .. });
    let on_settings = matches!(route, Route::Settings { .. });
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
                    Link { to: Route::Login {}, class: "project-line", "All projects" }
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
                    Go { to: Target::Settings, class: "nav-link", current: on_settings, "Proofs" }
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

/// Keeps the project on screen up to date: when anyone writes to it, the
/// server says so and the project is loaded again, so every screen shows
/// what the server now holds without being reloaded.
fn keep_up_to_date(number: Option<u64>) {
    let loaded = use_context::<Shown>().loaded;
    // The sample project has no number and nothing to listen to.
    use_changes(number.map(server::project_changes), move || async move {
        if let Some(number) = number {
            Project { number, loaded }.refresh().await;
        }
    });
}

/// Runs `reload` each time the server says, on `stream`, that something
/// changed, for as long as the component that calls this is on screen.
///
/// Changes that come in a burst (a CI report attaches many proofs) are
/// answered by one reload, then one more for what came in meanwhile.
pub fn use_changes<F>(stream: Option<String>, reload: impl FnMut() -> F + 'static)
where
    F: Future<Output = ()> + 'static,
{
    use futures_util::StreamExt;

    let reload = Rc::new(std::cell::RefCell::new(reload));
    let asked = use_coroutine(move |mut asked: UnboundedReceiver<()>| {
        let reload = reload.clone();
        async move {
            while asked.next().await.is_some() {
                // Everything asked so far is answered by the reload that
                // follows.
                while asked.try_recv().is_ok() {}
                let reloading = (reload.borrow_mut())();
                reloading.await;
            }
        }
    });
    // Kept for as long as the component is; dropping it stops the listening.
    use_hook(|| {
        let ask = asked.tx();
        Rc::new(stream.and_then(|stream| {
            server::listen(&stream, move || {
                let _ = ask.unbounded_send(());
            })
        }))
    });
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
            Link { to: Route::Login {}, "Back to your projects" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tramed_core::IntentId;

    fn at(organisation: &str, project: &str) -> (String, String) {
        (organisation.to_owned(), project.to_owned())
    }

    #[test]
    fn every_target_has_a_route_in_its_project() {
        let (organisation, project) = at("acme", "web-app");
        assert_eq!(
            route_to(Target::Overview, "acme", "web-app"),
            Route::Overview {
                organisation: organisation.clone(),
                project: project.clone()
            }
        );
        assert_eq!(
            route_to(Target::Intent(IntentId::new(3)), "acme", "web-app"),
            Route::Intent {
                organisation: organisation.clone(),
                project: project.clone(),
                id: 3
            }
        );
        assert_eq!(
            route_to(Target::Runs, "acme", "web-app").to_string(),
            "/acme/web-app/runs"
        );
        assert_eq!(
            route_to(Target::Triage, SAMPLE, SAMPLE_PROJECT).to_string(),
            "/sample/project/triage"
        );
        assert_eq!(
            route_to(Target::NewIntent, "acme", "web-app").to_string(),
            "/acme/web-app/new-intent"
        );
        assert_eq!(
            route_to(Target::Settings, "acme", "web-app").to_string(),
            "/acme/web-app/settings"
        );
        assert_eq!(
            "/acme/web-app/settings".parse::<Route>().ok(),
            Some(route_to(Target::Settings, "acme", "web-app"))
        );
    }

    #[test]
    fn a_projects_pages_are_under_its_organisation_and_its_name() {
        let (organisation, project) = at("acme", "web-app");
        assert_eq!(
            "/acme/web-app".parse::<Route>().ok(),
            Some(Route::Overview {
                organisation: organisation.clone(),
                project: project.clone()
            })
        );
        assert_eq!(
            "/acme/web-app/intents/3".parse::<Route>().ok(),
            Some(Route::Intent {
                organisation: organisation.clone(),
                project: project.clone(),
                id: 3
            })
        );
        assert_eq!(
            Route::Intent {
                organisation: organisation.clone(),
                project: project.clone(),
                id: 3
            }
            .to_string(),
            "/acme/web-app/intents/3"
        );
        // "new-intent" is its own page, not an intent whose number is unread.
        assert_eq!(
            "/acme/web-app/new-intent".parse::<Route>().ok(),
            Some(Route::NewIntent {
                organisation: organisation.clone(),
                project: project.clone()
            })
        );
        assert_eq!(
            "/acme/web-app/triage".parse::<Route>().ok(),
            Some(Route::Triage {
                organisation: organisation.clone(),
                project: project.clone()
            })
        );
        assert_eq!(
            "/acme".parse::<Route>().ok(),
            Some(Route::Organisation { organisation })
        );
        assert!(matches!(
            "/acme/web-app/intents/three".parse::<Route>(),
            Ok(Route::NotFound { .. })
        ));
        assert!(matches!(
            "/acme/web-app/nowhere".parse::<Route>(),
            Ok(Route::NotFound { .. })
        ));
    }

    #[test]
    fn the_apps_own_pages_are_not_taken_for_an_organisation() {
        assert_eq!("/".parse::<Route>().ok(), Some(Route::Home {}));
        assert_eq!("/login".parse::<Route>().ok(), Some(Route::Login {}));
        assert_eq!(Route::Login {}.to_string(), "/login");
        // The sample project, by its short address and by its own.
        let sample = Route::Overview {
            organisation: SAMPLE.to_owned(),
            project: SAMPLE_PROJECT.to_owned(),
        };
        assert_eq!("/sample".parse::<Route>().ok(), Some(sample.clone()));
        assert_eq!("/sample/project".parse::<Route>().ok(), Some(sample));
        assert_eq!(
            "/sample/project/runs".parse::<Route>().ok(),
            Some(Route::Runs {
                organisation: SAMPLE.to_owned(),
                project: SAMPLE_PROJECT.to_owned()
            })
        );
        // And no organisation can take these names, so nothing is hidden.
        for page in ["login", SAMPLE] {
            assert!(
                tramed_api::address::of_organisation(page).is_err(),
                "{page}"
            );
        }
    }
}
