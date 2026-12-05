//! The Tramed server, as the app reaches it.
//!
//! In a browser the API is on the page's own address, under `/v1`, and the
//! session is a cookie the browser keeps and this code never sees
//! (decision 0007). Nothing here stores a secret.

use tramed_api::account::{FinishSignIn, Me, Person, SignedInBrowser, StartSignIn};
use tramed_api::organisation::{
    ByEmail, Member, Membership, NewOrganisation, NewProject, Organisation, Place, Project,
};
use tramed_api::request::{ApproveIntent, FileSignal, ProposeCriterion, ProposeIntent};
use tramed_api::{Actor, ActorKind, IntentKind, Problem, Refusal};
use tramed_core::Moment;

use super::Snapshot;

/// Why the server did not give what was asked. `Display` is what the person
/// reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// Nobody is signed in, or the session ended.
    SignedOut,
    /// The server refused, and says why in plain words.
    Refused(String),
    /// The server could not be reached.
    Unreachable,
    /// The server answered something this app does not understand.
    Unreadable,
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SignedOut => write!(f, "You are not signed in."),
            Self::Refused(why) => write!(f, "{}", sentence(why)),
            Self::Unreachable => write!(
                f,
                "The Tramed server cannot be reached. Check your connection and try again."
            ),
            Self::Unreadable => write!(
                f,
                "The server's answer could not be read. This app may be older than the server: \
                 reload the page."
            ),
        }
    }
}

/// The server's reason, as a sentence: capital first, full stop last.
fn sentence(why: &str) -> String {
    let mut chars = why.trim().chars();
    let Some(first) = chars.next() else {
        return "The server refused.".to_owned();
    };
    let mut text: String = first.to_uppercase().chain(chars).collect();
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
}

/// What a refusal means for the person.
pub fn trouble_from(status: u16, refusal: Option<Refusal>) -> Trouble {
    match refusal {
        Some(refusal) if refusal.error == Problem::NotSignedIn => Trouble::SignedOut,
        Some(refusal) => Trouble::Refused(refusal.message),
        None if status == 401 => Trouble::SignedOut,
        None => Trouble::Unreadable,
    }
}

/// An organisation the person belongs to, with its projects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    /// The organisation and the person's role in it.
    pub membership: Membership,
    /// Its projects.
    pub projects: Vec<Project>,
}

/// The sign-in code in the page's address, when the person came by the
/// link in their sign-in email. The code is taken out of the address at
/// once, so that it stays neither in the address bar nor in the browser's
/// history.
#[cfg(target_arch = "wasm32")]
pub fn take_sign_in_code() -> Option<String> {
    let window = web_sys::window()?;
    let location = window.location();
    let code = crate::view::home::code_in_fragment(&location.hash().ok()?)?;
    if let (Ok(history), Ok(path), Ok(query)) =
        (window.history(), location.pathname(), location.search())
    {
        // If the browser refuses, the code stays in the address: it still
        // works only once.
        let _ = history.replace_state_with_url(
            &wasm_bindgen::JsValue::NULL,
            "",
            Some(&format!("{path}{query}")),
        );
    }
    Some(code)
}

/// Outside a browser there is no address to come by.
#[cfg(not(target_arch = "wasm32"))]
pub fn take_sign_in_code() -> Option<String> {
    None
}

/// The address of the API: the page's own in a browser.
#[cfg(target_arch = "wasm32")]
fn origin() -> Option<String> {
    web_sys::window()?.location().origin().ok()
}

/// Outside a browser there is no page: the server on this machine.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::unnecessary_wraps)]
fn origin() -> Option<String> {
    Some("http://127.0.0.1:4002".to_owned())
}

fn url(path: &str) -> Result<String, Trouble> {
    origin()
        .map(|origin| format!("{origin}{path}"))
        .ok_or(Trouble::Unreachable)
}

/// The current moment, by the clock of the machine the app runs on.
#[cfg(target_arch = "wasm32")]
pub fn now() -> Moment {
    // Milliseconds since 1970; a clock before that reads as 1970.
    let seconds = (js_sys::Date::now() / 1000.0).max(0.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Moment::from_unix_seconds(seconds as u64)
}

/// The current moment, by the clock of the machine the app runs on.
#[cfg(not(target_arch = "wasm32"))]
pub fn now() -> Moment {
    Moment::now()
}

/// A page listening to its project's changes. Stops when dropped.
#[cfg(target_arch = "wasm32")]
pub struct Listening {
    source: web_sys::EventSource,
    // The browser calls these; they live as long as the listening does.
    _changed: wasm_bindgen::closure::Closure<dyn FnMut()>,
    _opened: wasm_bindgen::closure::Closure<dyn FnMut()>,
}

#[cfg(target_arch = "wasm32")]
impl Drop for Listening {
    fn drop(&mut self) {
        self.source.close();
    }
}

/// Where the server says that a project changed.
pub fn project_changes(project: u64) -> String {
    format!("/v1/projects/{project}/changes")
}

/// Where the server says that something changed in one of the person's
/// organisations: its projects or its people.
pub const MY_CHANGES: &str = "/v1/changes";

/// Calls `changed` each time the server says so on `stream`, whoever made
/// the change, and when the connection comes back after being lost:
/// something may have changed meanwhile. `None` when the browser cannot listen;
/// the page then shows what it loaded, as before.
#[cfg(target_arch = "wasm32")]
pub fn listen(stream: &str, changed: impl Fn() + Clone + 'static) -> Option<Listening> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;

    let address = url(stream).ok()?;
    // The session cookie goes with it: same site.
    let source = web_sys::EventSource::new(&address).ok()?;
    let on_change = changed.clone();
    let on_changed = Closure::<dyn FnMut()>::new(move || on_change());
    source
        .add_event_listener_with_callback("changed", on_changed.as_ref().unchecked_ref())
        .ok()?;
    // The first opening is the page arriving; every later one is a
    // connection that was lost and came back.
    let mut opened_before = false;
    let on_opened = Closure::<dyn FnMut()>::new(move || {
        if opened_before {
            changed();
        }
        opened_before = true;
    });
    source.set_onopen(Some(on_opened.as_ref().unchecked_ref()));
    Some(Listening {
        source,
        _changed: on_changed,
        _opened: on_opened,
    })
}

/// Outside a browser nothing listens yet.
#[cfg(not(target_arch = "wasm32"))]
pub struct Listening;

/// Outside a browser nothing listens yet: the desktop and mobile builds
/// are not shipped.
#[cfg(not(target_arch = "wasm32"))]
pub fn listen(_stream: &str, _changed: impl Fn() + Clone + 'static) -> Option<Listening> {
    None
}

async fn read<T: serde::de::DeserializeOwned>(
    sent: Result<reqwest::Response, reqwest::Error>,
) -> Result<T, Trouble> {
    let response = sent.map_err(|_| Trouble::Unreachable)?;
    let status = response.status();
    if status.is_success() {
        return response.json().await.map_err(|_| Trouble::Unreadable);
    }
    Err(trouble_from(
        status.as_u16(),
        response.json::<Refusal>().await.ok(),
    ))
}

async fn get<T: serde::de::DeserializeOwned>(path: &str) -> Result<T, Trouble> {
    read(reqwest::Client::new().get(url(path)?).send().await).await
}

async fn post<B: serde::Serialize, T: serde::de::DeserializeOwned>(
    path: &str,
    body: &B,
) -> Result<T, Trouble> {
    read(
        reqwest::Client::new()
            .post(url(path)?)
            .json(body)
            .send()
            .await,
    )
    .await
}

/// An answer with nothing in it.
#[derive(serde::Deserialize)]
struct Nothing {}

/// Who is signed in. `Ok(None)` when nobody is.
pub async fn me() -> Result<Option<Person>, Trouble> {
    match get::<Me>("/v1/me").await {
        Ok(me) => Ok(Some(me.person)),
        Err(Trouble::SignedOut) => Ok(None),
        Err(trouble) => Err(trouble),
    }
}

/// Asks the server to send a sign-in code to `email`.
pub async fn start_sign_in(email: &str) -> Result<(), Trouble> {
    let body = StartSignIn {
        email: email.to_owned(),
    };
    post::<_, Nothing>("/v1/sign-in", &body).await.map(drop)
}

/// Exchanges the code for a session, kept by the browser in a cookie.
pub async fn finish_sign_in(code: &str) -> Result<Person, Trouble> {
    let body = FinishSignIn {
        code: code.trim().to_owned(),
        cookie: true,
    };
    post::<_, SignedInBrowser>("/v1/sign-in/confirm", &body)
        .await
        .map(|signed_in| signed_in.person)
}

/// Ends the session.
pub async fn sign_out() -> Result<(), Trouble> {
    // A write without a body says it was built on purpose.
    let sent = reqwest::Client::new()
        .post(url("/v1/sign-out")?)
        .header("x-tramed-request", "1")
        .send()
        .await;
    read::<Nothing>(sent).await.map(drop)
}

/// The organisations the person belongs to, each with its projects.
pub async fn workspaces() -> Result<Vec<Workspace>, Trouble> {
    let memberships: Vec<Membership> = get("/v1/organisations").await?;
    let mut workspaces = Vec::with_capacity(memberships.len());
    for membership in memberships {
        let path = format!("/v1/organisations/{}/projects", membership.organisation.id);
        workspaces.push(Workspace {
            projects: get(&path).await?,
            membership,
        });
    }
    Ok(workspaces)
}

/// Creates an organisation. The person becomes its owner.
pub async fn create_organisation(name: &str) -> Result<Organisation, Trouble> {
    let body = NewOrganisation {
        name: name.trim().to_owned(),
    };
    post("/v1/organisations", &body).await
}

/// Creates a project in an organisation the person belongs to.
pub async fn create_project(organisation: u64, name: &str) -> Result<Project, Trouble> {
    let body = NewProject {
        name: name.trim().to_owned(),
    };
    post(&format!("/v1/organisations/{organisation}/projects"), &body).await
}

/// One organisation the person belongs to. `Ok(None)` when they do not
/// belong to it, or it does not exist: the server does not tell which.
pub async fn membership(organisation: u64) -> Result<Option<Membership>, Trouble> {
    let memberships: Vec<Membership> = get("/v1/organisations").await?;
    Ok(memberships
        .into_iter()
        .find(|membership| membership.organisation.id == organisation))
}

/// What is at `/<organisation>`, or at `/<organisation>/<project>`. Refused
/// when nothing is there or the person is not a member: the server does
/// not tell which.
pub async fn place(organisation: &str, project: Option<&str>) -> Result<Place, Trouble> {
    match project {
        Some(project) => get(&format!("/v1/addresses/{organisation}/{project}")).await,
        None => get(&format!("/v1/addresses/{organisation}")).await,
    }
}

/// Says which branch decides the state of the project's criteria.
pub async fn set_main_branch(project: u64, branch: &str) -> Result<Project, Trouble> {
    let body = tramed_api::ci::MainBranch {
        branch: branch.trim().to_owned(),
    };
    post(&format!("/v1/projects/{project}/main-branch"), &body).await
}

/// Says after how many days a proof is due to be played again. `None`: no
/// reminder.
pub async fn set_play_again_after(project: u64, days: Option<u32>) -> Result<Project, Trouble> {
    let body = tramed_api::ci::PlayAgainAfter { days };
    post(&format!("/v1/projects/{project}/play-again-after"), &body).await
}

/// The people in an organisation.
pub async fn members(organisation: u64) -> Result<Vec<Member>, Trouble> {
    get(&format!("/v1/organisations/{organisation}/members")).await
}

/// Invites the person with this address. Returns the people in the
/// organisation afterwards.
pub async fn invite(organisation: u64, email: &str) -> Result<Vec<Member>, Trouble> {
    let body = ByEmail {
        email: email.trim().to_owned(),
    };
    post(&format!("/v1/organisations/{organisation}/members"), &body).await
}

/// Removes the person with this address. Returns the people left.
pub async fn remove(organisation: u64, email: &str) -> Result<Vec<Member>, Trouble> {
    let body = ByEmail {
        email: email.to_owned(),
    };
    post(
        &format!("/v1/organisations/{organisation}/members/removal"),
        &body,
    )
    .await
}

/// Who the app says it acts as. The server does not believe it: a session
/// acts as the person signed in, whatever name is declared
/// (decision 0006). The name only has to be there.
fn myself() -> Actor {
    Actor {
        kind: ActorKind::Person,
        name: "the person signed in".to_owned(),
    }
}

/// Files a signal: something that could become work.
pub async fn file_signal(project: u64, summary: &str) -> Result<(), Trouble> {
    let body = FileSignal {
        summary: summary.trim().to_owned(),
        source: myself(),
    };
    post::<_, tramed_api::Signal>(&format!("/v1/projects/{project}/signals"), &body)
        .await
        .map(drop)
}

/// Proposes an intent. Returns its number.
pub async fn propose_intent(
    project: u64,
    kind: IntentKind,
    title: &str,
    reason: &str,
) -> Result<u64, Trouble> {
    let body = ProposeIntent {
        kind,
        title: title.trim().to_owned(),
        reason: reason.trim().to_owned(),
        by: myself(),
    };
    post::<_, tramed_api::Intent>(&format!("/v1/projects/{project}/intents"), &body)
        .await
        .map(|intent| intent.id)
}

/// Adds a criterion to an intent.
pub async fn propose_criterion(project: u64, intent: u64, statement: &str) -> Result<(), Trouble> {
    let body = ProposeCriterion {
        statement: statement.trim().to_owned(),
        by: myself(),
    };
    let path = format!("/v1/projects/{project}/intents/{intent}/criteria");
    post::<_, tramed_api::Intent>(&path, &body).await.map(drop)
}

/// Approves an intent, as the person signed in. Only a person can.
pub async fn approve_intent(project: u64, intent: u64) -> Result<(), Trouble> {
    let body = ApproveIntent { by: myself() };
    let path = format!("/v1/projects/{project}/intents/{intent}/approval");
    post::<_, tramed_api::Intent>(&path, &body).await.map(drop)
}

/// One project, as the server holds it now.
pub async fn snapshot(project: u64) -> Result<Snapshot, Trouble> {
    let wire: tramed_api::snapshot::Snapshot =
        get(&format!("/v1/projects/{project}/snapshot")).await?;
    // The states are derived again here and compared with the server's.
    Snapshot::try_from(wire).map_err(|_| Trouble::Unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(error: Problem, message: &str) -> Option<Refusal> {
        Some(Refusal::new(error, message))
    }

    #[test]
    fn a_refusal_for_lack_of_session_means_signed_out() {
        assert_eq!(
            trouble_from(401, refusal(Problem::NotSignedIn, "sign in first")),
            Trouble::SignedOut
        );
        // Also when the body could not be read.
        assert_eq!(trouble_from(401, None), Trouble::SignedOut);
    }

    #[test]
    fn another_refusal_keeps_the_servers_words_as_a_sentence() {
        let trouble = trouble_from(
            422,
            refusal(
                Problem::SignInCodeRefused,
                "this sign-in code is not valid: ask for a new one",
            ),
        );
        assert_eq!(
            trouble.to_string(),
            "This sign-in code is not valid: ask for a new one."
        );
        assert_eq!(
            trouble_from(404, refusal(Problem::NotAllowed, "No.")).to_string(),
            "No."
        );
    }

    #[test]
    fn an_answer_that_cannot_be_read_says_so_and_blames_nobody() {
        assert_eq!(trouble_from(500, None), Trouble::Unreadable);
        assert!(Trouble::Unreadable.to_string().contains("reload the page"));
        assert!(
            Trouble::Unreachable
                .to_string()
                .contains("cannot be reached")
        );
    }

    #[test]
    fn the_clock_is_after_this_code_was_written() {
        // 2026-01-01.
        assert!(now() > Moment::from_unix_seconds(1_767_225_600));
    }
}
