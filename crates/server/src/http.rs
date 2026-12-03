//! The HTTP API.
//!
//! One route per operation of the [`Store`] trait, under
//! `/v1/projects/{project}`, and the routes to sign in. Bodies are JSON, in
//! the types of `tramed-api`. Every write goes through the store, which goes
//! through the domain types: the server refuses what the local store
//! refuses, with the same error.
//!
//! **Every route but the two that sign a person in needs a credential**,
//! sent as `Authorization: Bearer <secret>`. The server decides who acts
//! from it ([`crate::accounts`]): a request still says who it acts as, and
//! that is read as a declaration, not believed.
//!
//! **A browser keeps its session in a cookie instead** (decision 0007). The
//! page asks for it when it signs in; the cookie cannot be read by the
//! page's code and is not sent with a request that comes from another
//! site. See [`session_cookie`] and [`deliberate_writes`].
//!
//! A project belongs to an organisation and only its members reach it
//! ([`crate::organisations`]). To anyone else it does not exist.
//!
//! There is no TLS yet, so the `tramed-server` binary only listens on the
//! machine it runs on.
//!
//! Store calls are synchronous. Each request runs on a blocking thread, so
//! a slow query does not stall the others.

use std::collections::HashSet;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Request};
use axum::extract::{Path, Query, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tramed_api::{
    InvalidData, Problem, Refusal, account, address, archive, ci, organisation, request,
};
use tramed_core::replay::{self, Played, TestOutcome, TestResult};
use tramed_core::{
    Archive, CommitSha, CriterionId, Evidence, IntentId, Level, PlanId, ProofId, ProofProposal,
    RunId, StepId, Store, StoreError, Verdict,
};

use crate::accounts::{
    Accounts, Caller, Digest, Mailer, Purpose, SESSION_DAYS, acting, email_address, in_session,
    new_secret,
};
use crate::changes::{Change, Changes};
use crate::organisations::{Organisations, ProjectInfo, Removal, Role};
use crate::postgres::{Database, ProjectId};
use tokio::sync::broadcast::error::RecvError;

/// Where the server finds its projects.
pub trait Projects: Send + Sync + 'static {
    /// Adds an empty project to an organisation. `None`, and nothing
    /// added, when another project of the organisation has this address.
    fn create(
        &self,
        organisation: u64,
        name: &str,
        address: &str,
    ) -> Result<Option<ProjectInfo>, StoreError>;

    /// The projects of an organisation, oldest first.
    fn in_organisation(&self, organisation: u64) -> Result<Vec<ProjectInfo>, StoreError>;

    /// The project, if it exists and belongs to an organisation.
    fn find(&self, project: u64) -> Result<Option<ProjectInfo>, StoreError>;

    /// Opens one project.
    fn open(&self, project: u64) -> Result<Box<dyn Store + Send>, StoreError>;

    /// Says which branch decides the state of the project's criteria.
    fn set_main_branch(&self, project: u64, branch: &str) -> Result<(), StoreError>;

    /// Says after how many days a proof behind a "Done" is due to be
    /// played again. `None`: no reminder.
    fn set_play_again_after(&self, project: u64, days: Option<u32>) -> Result<(), StoreError>;

    /// Checks that the storage answers, without reading anything from it.
    fn reachable(&self) -> Result<(), StoreError>;

    /// Adds a project that holds what `archive` holds, each fact with the
    /// number, the author and the date it has there. `by` names who moves
    /// it here. All or nothing: an archive that breaks a rule leaves no
    /// project behind. `None`, and nothing added, when another project of
    /// the organisation has this address.
    fn import(
        &self,
        organisation: u64,
        named: (&str, &str),
        archive: &Archive,
        by: &str,
    ) -> Result<Option<ProjectInfo>, StoreError>;
}

impl Projects for Database {
    fn create(
        &self,
        organisation: u64,
        name: &str,
        address: &str,
    ) -> Result<Option<ProjectInfo>, StoreError> {
        self.create_project_in(organisation, name, address)
    }

    fn in_organisation(&self, organisation: u64) -> Result<Vec<ProjectInfo>, StoreError> {
        self.projects_in(organisation)
    }

    fn find(&self, project: u64) -> Result<Option<ProjectInfo>, StoreError> {
        self.find_project(project)
    }

    fn open(&self, project: u64) -> Result<Box<dyn Store + Send>, StoreError> {
        Ok(Box::new(Database::open(self, ProjectId::new(project))?))
    }

    fn set_main_branch(&self, project: u64, branch: &str) -> Result<(), StoreError> {
        self.set_main_branch_of(project, branch)
    }

    fn set_play_again_after(&self, project: u64, days: Option<u32>) -> Result<(), StoreError> {
        self.set_play_again_after_of(project, days)
    }

    fn reachable(&self) -> Result<(), StoreError> {
        self.ping()
    }

    fn import(
        &self,
        organisation: u64,
        named: (&str, &str),
        archive: &Archive,
        by: &str,
    ) -> Result<Option<ProjectInfo>, StoreError> {
        self.import_project(organisation, named, archive, by)
    }
}

/// What the API is served from.
#[derive(Clone)]
pub struct App {
    /// The projects.
    pub projects: Arc<dyn Projects>,
    /// The accounts and their credentials.
    pub accounts: Arc<dyn Accounts>,
    /// The organisations and their members.
    pub organisations: Arc<dyn Organisations>,
    /// How a sign-in code reaches a person.
    pub mailer: Arc<dyn Mailer>,
    /// Whether a browser's session cookie may travel without TLS.
    pub cookies: Cookies,
    /// Where a write to a project is announced to the pages that show it.
    pub changes: Changes,
}

/// How a browser's session cookie is protected on the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cookies {
    /// The browser only sends the cookie over TLS, or to this machine.
    #[default]
    Secure,
    /// The cookie also travels over plain HTTP. For development on one
    /// machine, with a browser that does not take `127.0.0.1` for safe.
    PlainHttp,
}

impl App {
    /// Who sent the request, from its credential. Refused without one, or
    /// with one that is unknown, expired or revoked: the three are not told
    /// apart, so that a guess learns nothing.
    fn caller(&self, credential: Option<String>) -> Result<Caller, Failure> {
        let known = match credential {
            Some(secret) => self.accounts.caller(&Digest::of(&secret))?,
            None => None,
        };
        known.ok_or_else(|| {
            Failure::Refused(Refusal::new(
                Problem::NotSignedIn,
                "sign in first: this request has no valid credential",
            ))
        })
    }
}

impl App {
    /// What the caller may do in the organisation. Someone who is not a
    /// member is answered as if it did not exist.
    fn role(&self, caller: &Caller, organisation: u64) -> Result<Role, Failure> {
        let role = match caller.person() {
            Some((person, _)) => self.organisations.role(organisation, &person.email)?,
            None => Some(Role::Owner),
        };
        role.ok_or_else(|| {
            Failure::Store(StoreError::NotFound {
                what: "organisation",
                id: organisation,
            })
        })
    }

    /// Checks that the caller is an owner of the organisation and signed in
    /// themselves, which `action` needs.
    fn managing(&self, caller: &Caller, organisation: u64, action: &str) -> Result<(), Failure> {
        let role = self.role(caller, organisation)?;
        if matches!(caller, Caller::Token(_)) {
            return Err(needs_session(action).into());
        }
        if role != Role::Owner {
            return Err(Refusal::new(
                Problem::NotAllowed,
                format!("only an owner of the organisation can {action}"),
            )
            .into());
        }
        Ok(())
    }

    /// Checks that the caller may reach the project: it belongs to an
    /// organisation they are a member of. Otherwise the answer is the one
    /// for a project that does not exist, so that a stranger cannot tell
    /// which projects there are.
    fn reach(&self, caller: &Caller, project: u64) -> Result<(), Failure> {
        let Some((person, _)) = caller.person() else {
            return Ok(());
        };
        let member = match self.projects.find(project)? {
            Some(found) => self
                .organisations
                .role(found.organisation, &person.email)?
                .is_some(),
            None => false,
        };
        if member {
            Ok(())
        } else {
            Err(Failure::Store(StoreError::NotFound {
                what: "project",
                id: project,
            }))
        }
    }
}

fn needs_session(action: &str) -> Refusal {
    Refusal::new(
        Problem::NeedsSession {
            action: action.to_owned(),
        },
        format!("only a person signed in themselves can {action}; a token cannot"),
    )
}

/// The secret a request came with, if it has one: the bearer credential,
/// or else the session cookie of a browser.
fn credential(headers: &HeaderMap) -> Option<String> {
    bearer(headers).or_else(|| cookie(headers))
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, secret) = value.split_once(' ')?;
    (scheme.eq_ignore_ascii_case("bearer") && !secret.trim().is_empty())
        .then(|| secret.trim().to_owned())
}

/// The name of the cookie a browser's session is kept in.
const SESSION_COOKIE: &str = "tramed_session";

/// The header a page sets on a write that has no JSON body.
const DELIBERATE: &str = "x-tramed-request";

fn cookie(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, secret)| *name == SESSION_COOKIE && !secret.is_empty())
        .map(|(_, secret)| secret.to_owned())
}

/// The cookie that keeps a browser's session, or ends it when `secret` is
/// `None`.
///
/// - `HttpOnly`: the page's code cannot read it, so a script injected in
///   the page cannot take the session away.
/// - `SameSite=Strict`: the browser does not send it with a request that
///   another site started.
/// - `Path=/v1`: only the API receives it.
/// - `Secure`, unless told otherwise: never over plain HTTP.
/// - It lasts as long as the session does on the server.
pub fn session_cookie(secret: Option<&str>, cookies: Cookies) -> Option<HeaderValue> {
    let age = match secret {
        Some(_) => SESSION_DAYS * 24 * 60 * 60,
        None => 0,
    };
    let secure = match cookies {
        Cookies::Secure => "; Secure",
        Cookies::PlainHttp => "",
    };
    let value = format!(
        "{SESSION_COOKIE}={}; Path=/v1; Max-Age={age}; HttpOnly; SameSite=Strict{secure}",
        secret.unwrap_or_default()
    );
    HeaderValue::from_str(&value).ok()
}

/// Refuses a write that rides on a browser's cookie without having been
/// built on purpose by the page: it must carry a JSON body or the
/// `x-tramed-request` header. A form on another site can send neither.
///
/// `SameSite=Strict` already keeps the cookie out of such a request. This
/// is the second lock, for a browser that would not honour it.
pub async fn deliberate_writes(request: Request, next: Next) -> Response {
    let headers = request.headers();
    let reads = matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    let rides_on_the_cookie = bearer(headers).is_none() && cookie(headers).is_some();
    let json = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|kind| kind.trim_start().starts_with("application/json"));
    if !reads && rides_on_the_cookie && !json && !headers.contains_key(DELIBERATE) {
        return Failure::Refused(Refusal::new(
            Problem::NotAllowed,
            "a request from a browser that changes something must be sent as JSON, or carry \
             the `x-tramed-request` header",
        ))
        .into_response();
    }
    next.run(request).await
}

/// The API.
pub fn router(app: App) -> Router {
    let project = Router::new()
        .route("/snapshot", get(snapshot))
        .route("/changes", get(changes))
        .route("/signals", get(signals).post(file_signal))
        .route("/decisions", get(decisions).post(record_decision))
        .route("/intents", get(intents).post(propose_intent))
        .route("/intents/{intent}", get(intent))
        .route("/intents/{intent}/criteria", post(propose_criterion))
        .route("/intents/{intent}/approval", post(approve_intent))
        .route("/intents/{intent}/plans", get(plans_for).post(write_plan))
        .route("/plans/{plan}", get(plan))
        .route("/runs", get(runs).post(start_run))
        .route("/runs/{run}", get(run))
        .route("/runs/{run}/assignment", post(assign_run))
        .route("/runs/{run}/end", post(end_run))
        .route("/runs/{run}/resume", post(resume_run))
        .route("/session-run", get(run_for_session))
        .route("/proofs", post(attach_proof))
        .route("/test-runs", post(report_test_run))
        .route("/main-branch", post(set_main_branch))
        .route("/play-again-after", post(set_play_again_after))
        .route("/proofs/{proof}", get(proof))
        .route("/proofs/{proof}/evidence", post(raise_proof))
        .route("/criteria/{criterion}/proofs", get(proofs_for));
    Router::new()
        .route("/v1/health", get(health))
        .route("/v1/changes", get(my_changes))
        .route("/v1/addresses/{organisation}", get(organisation_at))
        .route("/v1/addresses/{organisation}/{project}", get(project_at))
        .route("/v1/sign-in", post(start_sign_in))
        .route("/v1/sign-in/confirm", post(finish_sign_in))
        .route("/v1/sign-out", post(sign_out))
        .route("/v1/me", get(me))
        .route("/v1/tokens", post(issue_token))
        .route(
            "/v1/organisations",
            get(organisations).post(create_organisation),
        )
        .route(
            "/v1/organisations/{organisation}/members",
            get(members).post(invite),
        )
        .route(
            "/v1/organisations/{organisation}/members/removal",
            post(remove_member),
        )
        .route(
            "/v1/organisations/{organisation}/projects",
            get(projects).post(create_project),
        )
        .route(
            "/v1/organisations/{organisation}/projects/import",
            post(import_project).layer(DefaultBodyLimit::max(MAX_ARCHIVE_BYTES)),
        )
        .nest("/v1/projects/{project}", project)
        .fallback(unknown_route)
        .layer(axum::middleware::from_fn_with_state(
            app.clone(),
            announce_changes,
        ))
        .layer(axum::middleware::from_fn(deliberate_writes))
        .with_state(app)
}

/// Serves the API on `listener` until `stop` completes. From then on no new
/// connection is taken, and the requests already received are answered
/// before this returns.
pub async fn serve(
    listener: tokio::net::TcpListener,
    app: App,
    stop: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let changes = app.changes.clone();
    axum::serve(listener, router(app))
        .with_graceful_shutdown(async move {
            stop.await;
            // A page that listens for changes never finishes its request
            // by itself: let them go, or the server would wait for ever.
            changes.stopping();
        })
        .await
}

// --- Answers ---------------------------------------------------------------

/// Why a request was not carried out.
enum Failure {
    /// The store, or a rule of the domain, refused.
    Store(StoreError),
    /// The request could not be read.
    Unreadable(String),
    /// The caller may not do this, or is not known.
    Refused(Refusal),
}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<InvalidData> for Failure {
    fn from(error: InvalidData) -> Self {
        match error {
            // The same refusal the store would give for the same data.
            InvalidData::Rule(rule) => Self::Store(StoreError::Rule(rule)),
            InvalidData::Inconsistent(what) => Self::Unreadable(what.to_owned()),
        }
    }
}

impl From<JsonRejection> for Failure {
    fn from(rejection: JsonRejection) -> Self {
        Self::Unreadable(rejection.body_text())
    }
}

impl From<PathRejection> for Failure {
    fn from(rejection: PathRejection) -> Self {
        Self::Unreadable(rejection.body_text())
    }
}

impl From<QueryRejection> for Failure {
    fn from(rejection: QueryRejection) -> Self {
        Self::Unreadable(rejection.body_text())
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let refusal = match &self {
            Self::Store(error) => Refusal::from(error),
            Self::Unreadable(reason) => Refusal::bad_request(reason.as_str()),
            Self::Refused(refusal) => refusal.clone(),
        };
        let status = match refusal.error {
            Problem::NotSignedIn => StatusCode::UNAUTHORIZED,
            Problem::NeedsSession { .. } | Problem::NotAllowed => StatusCode::FORBIDDEN,
            Problem::NotFound { .. } => StatusCode::NOT_FOUND,
            Problem::NameTaken => StatusCode::CONFLICT,
            Problem::TooManySignInCodes | Problem::TooManyRequests => StatusCode::TOO_MANY_REQUESTS,
            Problem::BadRequest => StatusCode::BAD_REQUEST,
            Problem::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::UNPROCESSABLE_ENTITY,
        };
        if let (Problem::Internal, Self::Store(error)) = (&refusal.error, &self) {
            // The caller is not told why; whoever runs the server is.
            eprintln!("tramed-server: {error}");
        }
        (status, Json(refusal)).into_response()
    }
}

async fn unknown_route() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(Refusal::bad_request("no such route")),
    )
        .into_response()
}

/// Runs `operation` on a blocking thread. Answers with what it returns, as
/// JSON, or with the refusal.
async fn blocking<W>(operation: impl FnOnce() -> Result<W, Failure> + Send + 'static) -> Response
where
    W: Serialize + Send + 'static,
{
    match tokio::task::spawn_blocking(operation).await {
        Ok(Ok(answer)) => Json(answer).into_response(),
        Ok(Err(failure)) => failure.into_response(),
        Err(_) => {
            Failure::Store(StoreError::Backend("the operation panicked".into())).into_response()
        }
    }
}

/// Finds who is calling, checks they may reach the project, opens it and
/// runs `operation`. The caller is checked first: without a credential, or
/// without being a member, nothing is learnt about a project, not even
/// whether it exists.
async fn on_project<W>(
    app: App,
    headers: &HeaderMap,
    project: u64,
    operation: impl FnOnce(&mut dyn Store, &Caller) -> Result<W, Failure> + Send + 'static,
) -> Response
where
    W: Serialize + Send + 'static,
{
    let credential = credential(headers);
    blocking(move || {
        let caller = app.caller(credential)?;
        app.reach(&caller, project)?;
        let mut store = app.projects.open(project)?;
        operation(store.as_mut(), &caller)
    })
    .await
}

/// Turns each domain object of a list into its wire type.
fn each<'a, D: 'a, W: From<&'a D>>(items: &'a [D]) -> Vec<W> {
    items.iter().map(W::from).collect()
}

type InPath<T> = Result<Path<T>, PathRejection>;
type Body<T> = Result<Json<T>, JsonRejection>;

/// Reads the path, or answers that the request could not be read.
macro_rules! path {
    ($path:expr) => {
        match $path {
            Ok(Path(value)) => value,
            Err(rejection) => return Failure::from(rejection).into_response(),
        }
    };
}

/// Reads the JSON body, or answers that the request could not be read.
macro_rules! body {
    ($body:expr) => {
        match $body {
            Ok(Json(value)) => value,
            Err(rejection) => return Failure::from(rejection).into_response(),
        }
    };
}

// --- Signing in --------------------------------------------------------------

/// An answer with nothing to say.
#[derive(Debug, Serialize)]
struct Nothing {}

/// Sends a sign-in code. The answer is the same whether or not the address
/// has an account: asking does not tell who uses Tramed.
async fn start_sign_in(State(app): State<App>, body: Body<account::StartSignIn>) -> Response {
    let body = body!(body);
    blocking(move || {
        let Some(email) = email_address(&body.email) else {
            return Err(Failure::Unreadable(
                "this is not an email address".to_owned(),
            ));
        };
        let code = new_secret(Purpose::SignInCode)?;
        if !app.accounts.keep_sign_in_code(&email, &Digest::of(&code))? {
            return Err(Refusal::new(
                Problem::TooManySignInCodes,
                "too many sign-in codes were asked for this address. Use one of them, or wait \
                 a few minutes and ask again",
            )
            .into());
        }
        app.mailer.send_sign_in_code(&email, &code)?;
        Ok(Nothing {})
    })
    .await
}

/// What signing in answers: the secret, or only who signed in when the
/// secret went into a cookie.
#[derive(Serialize)]
#[serde(untagged)]
enum NewSession {
    Bearer(account::SignedIn),
    Cookie(account::SignedInBrowser),
}

/// Exchanges a sign-in code for a session.
async fn finish_sign_in(State(app): State<App>, body: Body<account::FinishSignIn>) -> Response {
    let body = body!(body);
    let secret = match new_secret(Purpose::Session) {
        Ok(secret) => secret,
        Err(error) => return Failure::from(error).into_response(),
    };
    let set_cookie = body
        .cookie
        .then(|| session_cookie(Some(&secret), app.cookies))
        .flatten();
    let mut response = blocking(move || {
        let person = app
            .accounts
            .redeem_sign_in_code(&Digest::of(body.code.trim()), &Digest::of(&secret))?
            .ok_or_else(|| {
                Refusal::new(
                    Problem::SignInCodeRefused,
                    "this sign-in code is not valid: it may have been used already, or be too \
                     old. Ask for a new one",
                )
            })?;
        let person = (&person).into();
        Ok(if body.cookie {
            NewSession::Cookie(account::SignedInBrowser { person })
        } else {
            NewSession::Bearer(account::SignedIn { secret, person })
        })
    })
    .await;
    if let (true, Some(cookie)) = (response.status().is_success(), set_cookie) {
        response.headers_mut().insert(SET_COOKIE, cookie);
    }
    response
}

/// Makes the credential the request came with useless, and tells a
/// browser to forget its cookie.
async fn sign_out(State(app): State<App>, headers: HeaderMap) -> Response {
    let credential = credential(&headers);
    let forget = session_cookie(None, app.cookies);
    let mut response = blocking(move || {
        app.caller(credential.clone())?;
        if let Some(secret) = credential {
            app.accounts.revoke(&Digest::of(&secret))?;
        }
        Ok(Nothing {})
    })
    .await;
    if let Some(forget) = forget {
        response.headers_mut().insert(SET_COOKIE, forget);
    }
    response
}

/// Says whether the server can do its work: it answers, and so does its
/// storage. Open to anyone, and says nothing else: what watches the server
/// (a proxy, a monitor) has no credential.
async fn health(State(app): State<App>) -> Response {
    let reachable = tokio::task::spawn_blocking(move || app.projects.reachable()).await;
    match reachable {
        Ok(Ok(())) => Json(Health { status: "ok" }).into_response(),
        // Why the storage does not answer stays in the server's log.
        Ok(Err(error)) => {
            eprintln!("tramed-server: health: {error}");
            unavailable()
        }
        Err(_) => unavailable(),
    }
}

/// What `/v1/health` answers when all is well.
#[derive(Serialize)]
struct Health {
    status: &'static str,
}

fn unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(Health {
            status: "unavailable",
        }),
    )
        .into_response()
}

/// Tells the caller who the server takes it for.
async fn me(State(app): State<App>, headers: HeaderMap) -> Response {
    let credential = credential(&headers);
    blocking(move || {
        let caller = app.caller(credential)?;
        let Some((person, kind)) = caller.person() else {
            return Err(no_account());
        };
        Ok(account::Me {
            person: person.into(),
            signed_in_with: kind,
        })
    })
    .await
}

/// Creates a token for the `tramed` binary. Only a person signed in
/// themselves can: a token cannot make more tokens.
async fn issue_token(
    State(app): State<App>,
    headers: HeaderMap,
    body: Body<account::NewToken>,
) -> Response {
    let credential = credential(&headers);
    let body = body!(body);
    blocking(move || {
        let person = match app.caller(credential)? {
            Caller::Session(person) => person,
            Caller::Token(_) => {
                return Err(Refusal::new(
                    Problem::NeedsSession {
                        action: "create a token".to_owned(),
                    },
                    "only a person signed in themselves can create a token; a token cannot",
                )
                .into());
            }
            Caller::Trusted => return Err(no_account()),
        };
        let label = body.label.trim();
        if label.is_empty() {
            return Err(Failure::Unreadable(
                "say what the token is for, in `label`".to_owned(),
            ));
        }
        let secret = new_secret(Purpose::Token)?;
        app.accounts
            .add_token(person.id, label, &Digest::of(&secret))?;
        Ok(account::IssuedToken { secret })
    })
    .await
}

fn no_account() -> Failure {
    Refusal::new(Problem::NotAllowed, "this caller has no account").into()
}

// --- Organisations and projects ----------------------------------------------

/// The organisations the caller belongs to.
async fn organisations(State(app): State<App>, headers: HeaderMap) -> Response {
    let credential = credential(&headers);
    blocking(move || {
        let caller = app.caller(credential)?;
        let Some((person, _)) = caller.person() else {
            return Err(no_account());
        };
        let memberships: Vec<organisation::Membership> = app
            .organisations
            .of(&person.email)?
            .iter()
            .map(|(found, role)| organisation::Membership {
                organisation: found.into(),
                role: (*role).into(),
            })
            .collect();
        Ok(memberships)
    })
    .await
}

/// Creates an organisation. Whoever creates it is its first owner.
async fn create_organisation(
    State(app): State<App>,
    headers: HeaderMap,
    body: Body<organisation::NewOrganisation>,
) -> Response {
    let credential = credential(&headers);
    let body = body!(body);
    blocking(move || {
        let person = match app.caller(credential)? {
            Caller::Session(person) => person,
            Caller::Token(_) => return Err(needs_session("create an organisation").into()),
            Caller::Trusted => return Err(no_account()),
        };
        let name = named(&body.name, "the organisation")?;
        let address = address::of_organisation(name).map_err(unusable)?;
        let created = app
            .organisations
            .create(name, &address, &person.email)?
            .ok_or_else(|| taken("another organisation", &address))?;
        Ok(organisation::Organisation::from(&created))
    })
    .await
}

/// The members of an organisation, for its members.
async fn members(State(app): State<App>, headers: HeaderMap, path: InPath<u64>) -> Response {
    let (credential, id) = (credential(&headers), path!(path));
    blocking(move || {
        let caller = app.caller(credential)?;
        app.role(&caller, id)?;
        Ok(each::<_, organisation::Member>(
            &app.organisations.members(id)?,
        ))
    })
    .await
}

/// Makes someone a member, by their email address. They need no account
/// yet: they are a member once they sign in with that address. Answers
/// with the members.
async fn invite(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<u64>,
    body: Body<organisation::ByEmail>,
) -> Response {
    let (credential, id, body) = (credential(&headers), path!(path), body!(body));
    blocking(move || {
        let caller = app.caller(credential)?;
        app.managing(&caller, id, "invite someone")?;
        let email = email_address(&body.email).ok_or_else(not_an_address)?;
        app.organisations.invite(id, &email)?;
        Ok(each::<_, organisation::Member>(
            &app.organisations.members(id)?,
        ))
    })
    .await
}

/// Removes a member, or an invitation. The only owner cannot be removed.
/// Answers with the members.
async fn remove_member(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<u64>,
    body: Body<organisation::ByEmail>,
) -> Response {
    let (credential, id, body) = (credential(&headers), path!(path), body!(body));
    blocking(move || {
        let caller = app.caller(credential)?;
        app.managing(&caller, id, "remove someone")?;
        let email = email_address(&body.email).ok_or_else(not_an_address)?;
        match app.organisations.remove(id, &email)? {
            // Asking twice is not an error: they are not a member, as wanted.
            Removal::Removed | Removal::NotAMember => {}
            Removal::LastOwner => {
                return Err(Refusal::new(
                    Problem::LastOwner,
                    "an organisation keeps at least one owner; this is the only one",
                )
                .into());
            }
        }
        Ok(each::<_, organisation::Member>(
            &app.organisations.members(id)?,
        ))
    })
    .await
}

/// The projects of an organisation, for its members.
async fn projects(State(app): State<App>, headers: HeaderMap, path: InPath<u64>) -> Response {
    let (credential, id) = (credential(&headers), path!(path));
    blocking(move || {
        let caller = app.caller(credential)?;
        app.role(&caller, id)?;
        Ok(each::<_, organisation::Project>(
            &app.projects.in_organisation(id)?,
        ))
    })
    .await
}

/// Creates a project in an organisation. Any member can, with a session or
/// a token.
async fn create_project(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<u64>,
    body: Body<organisation::NewProject>,
) -> Response {
    let (credential, id, body) = (credential(&headers), path!(path), body!(body));
    blocking(move || {
        let caller = app.caller(credential)?;
        app.role(&caller, id)?;
        let name = named(&body.name, "the project")?;
        let address = address::of_project(name).map_err(unusable)?;
        let created = app
            .projects
            .create(id, name, &address)?
            .ok_or_else(|| taken("another project of this organisation", &address))?;
        Ok(organisation::Project::from(&created))
    })
    .await
}

/// The largest archive the server reads: 32 MB. A project's facts are
/// short texts; this is far above what one holds.
const MAX_ARCHIVE_BYTES: usize = 32 * 1024 * 1024;

/// Creates a project from what a local database holds (pull request 12 of
/// decision 0006). Any member can, with a session or a token, like creating
/// an empty project.
///
/// This is the one way in where the server does not date the facts and
/// does not take their author from the caller: they keep the ones they
/// have. So it only makes a new project, the project keeps who moved it
/// here and when, and approvals are not part of an archive.
async fn import_project(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<u64>,
    body: Body<archive::ImportProject>,
) -> Response {
    let (credential, id, body) = (credential(&headers), path!(path), body!(body));
    blocking(move || {
        let caller = app.caller(credential)?;
        app.role(&caller, id)?;
        let Some((person, _)) = caller.person() else {
            return Err(no_account());
        };
        let name = named(&body.name, "the project")?;
        let address = address::of_project(name).map_err(unusable)?;
        let archive = Archive::from(body.archive);
        let project = app
            .projects
            .import(id, (name, &address), &archive, &person.name)
            .map_err(refused_archive)?
            .ok_or_else(|| taken("another project of this organisation", &address))?;
        Ok(organisation::Project::from(&project))
    })
    .await
}

/// An archive the store would not take is the sender's mistake, not a
/// failure of the server. What it says is about the sender's own data.
fn refused_archive(error: StoreError) -> Failure {
    match error {
        StoreError::Corrupt(why) => Failure::Unreadable(format!("nothing was imported: {why}")),
        other => Failure::Store(other),
    }
}

/// A name that cannot go in an address.
fn unusable(why: address::Unusable) -> Failure {
    Refusal::new(Problem::NameUnusable, format!("{why}: choose another name")).into()
}

/// A name whose address is already someone else's.
fn taken(by: &str, address: &str) -> Failure {
    Refusal::new(
        Problem::NameTaken,
        format!(
            "{by} already has this name, or one that reads the same in an address \
             (`{address}`): choose another name"
        ),
    )
    .into()
}

/// Where an address leads, for a member of the organisation it names.
/// Anyone else is answered as if nothing was there.
fn place(
    app: &App,
    caller: &Caller,
    organisation: &str,
    project: Option<&str>,
) -> Result<organisation::Place, Failure> {
    let Some((person, _)) = caller.person() else {
        return Err(no_account());
    };
    let nothing_there = || {
        Failure::from(Refusal::new(
            Problem::NotFound {
                what: "address".to_owned(),
                id: 0,
            },
            "nothing is at this address, or you are not a member of its organisation",
        ))
    };
    let (found, role) = app
        .organisations
        .of(&person.email)?
        .into_iter()
        .find(|(found, _)| found.address == organisation)
        .ok_or_else(nothing_there)?;
    let project = match project {
        Some(wanted) => Some(
            app.projects
                .in_organisation(found.id)?
                .iter()
                .find(|project| project.address == wanted)
                .map(organisation::Project::from)
                .ok_or_else(nothing_there)?,
        ),
        None => None,
    };
    Ok(organisation::Place {
        membership: organisation::Membership {
            organisation: (&found).into(),
            role: role.into(),
        },
        project,
    })
}

/// The organisation at `/<organisation>`.
async fn organisation_at(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<String>,
) -> Response {
    let (credential, organisation) = (credential(&headers), path!(path));
    blocking(move || place(&app, &app.caller(credential)?, &organisation, None)).await
}

/// The project at `/<organisation>/<project>`.
async fn project_at(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<(String, String)>,
) -> Response {
    let (credential, (organisation, project)) = (credential(&headers), path!(path));
    blocking(move || {
        place(
            &app,
            &app.caller(credential)?,
            &organisation,
            Some(&project),
        )
    })
    .await
}

/// A name, trimmed. Refused when nothing is left.
fn named<'a>(given: &'a str, what: &str) -> Result<&'a str, Failure> {
    let name = given.trim();
    if name.is_empty() {
        return Err(Failure::Unreadable(format!("give {what} a name")));
    }
    Ok(name)
}

fn not_an_address() -> Failure {
    Failure::Unreadable("this is not an email address".to_owned())
}

// --- The whole project -------------------------------------------------------

/// Everything a screen shows about a project, in one answer, with the state
/// of each criterion derived here: every client shows the same state.
///
/// It reads what the project's store records and nothing else. The server
/// does not look at a repository to answer.
async fn snapshot(State(app): State<App>, headers: HeaderMap, project: InPath<u64>) -> Response {
    let project = path!(project);
    let credential = credential(&headers);
    blocking(move || {
        let caller = app.caller(credential)?;
        app.reach(&caller, project)?;
        let Some(found) = app.projects.find(project)? else {
            return Err(Failure::Store(StoreError::NotFound {
                what: "project",
                id: project,
            }));
        };
        let store = app.projects.open(project)?;
        let mut snapshot =
            tramed_core::snapshot::Snapshot::from_store(&found.name, store.as_ref())?;
        // The store holds the facts; the project's settings are kept apart.
        snapshot.project.play_again_after_days = found.play_again_after_days;
        Ok(tramed_api::snapshot::Snapshot::from(&snapshot))
    })
    .await
}

/// After a write to a project succeeded, tells the pages that show the
/// project. A read, a refused write and a write elsewhere tell nobody.
async fn announce_changes(State(app): State<App>, request: Request, next: Next) -> Response {
    let written = request.method() != Method::GET;
    let path = request.uri().path();
    let project = written.then(|| crate::changes::project_of(path)).flatten();
    let organisation = written
        .then(|| crate::changes::organisation_of(path))
        .flatten();
    let response = next.run(request).await;
    if response.status().is_success() {
        if let Some(project) = project {
            app.changes.changed(project);
        }
        // A project created or moved in, someone invited or removed.
        if let Some(organisation) = organisation {
            app.changes.organisation_changed(organisation);
        }
    }
    response
}

/// A stream that says `changed` each time something is written to the
/// project, for a page to stay up to date without being reloaded. It says
/// nothing of what changed: the page reads the project again, as it may.
///
/// Only someone who reaches the project listens. The stream ends when the
/// server stops; the page connects again by itself.
async fn changes(State(app): State<App>, headers: HeaderMap, project: InPath<u64>) -> Response {
    let project = path!(project);
    let credential = credential(&headers);
    let allowed = {
        let app = app.clone();
        tokio::task::spawn_blocking(move || {
            let caller = app.caller(credential)?;
            app.reach(&caller, project)
        })
        .await
    };
    match allowed {
        Ok(Ok(())) => {}
        Ok(Err(refused)) => return refused.into_response(),
        Err(_) => {
            return Failure::Store(StoreError::Backend("the operation panicked".into()))
                .into_response();
        }
    }
    // A browser drops an event that carries no data, so it carries some,
    // though there is nothing to say but "changed".
    let changed = || Ok::<_, Infallible>(Event::default().event("changed").data("project"));
    let stream =
        futures_util::stream::unfold(app.changes.listen(), move |mut listener| async move {
            loop {
                match listener.recv().await {
                    Ok(Change::Project(written)) if written == project => {
                        return Some((changed(), listener));
                    }
                    Ok(Change::Project(_) | Change::Organisation(_)) => {}
                    // Too far behind to know which projects changed: say this
                    // one did, which is always safe.
                    Err(RecvError::Lagged(_)) => return Some((changed(), listener)),
                    Ok(Change::Stopping) | Err(RecvError::Closed) => return None,
                }
            }
        });
    // A line every few seconds keeps the proxies in between from closing a
    // stream that has nothing to say.
    let keep_alive = KeepAlive::new().interval(Duration::from_secs(15));
    let mut response = Sse::new(stream).keep_alive(keep_alive).into_response();
    // nginx holds a response back until it is whole, unless told not to.
    response
        .headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    response
}

/// A stream that says `changed` each time something changes in one of the
/// caller's organisations: a project created, someone invited or removed.
/// For the pages that list projects and people. Like a project's stream,
/// it says nothing of what changed.
///
/// A person is told about an organisation they belong to, and about one
/// they have just been invited to or removed from.
async fn my_changes(State(app): State<App>, headers: HeaderMap) -> Response {
    let credential = credential(&headers);
    let found = {
        let app = app.clone();
        tokio::task::spawn_blocking(move || {
            let caller = app.caller(credential)?;
            let Some((person, _)) = caller.person() else {
                return Err(no_account());
            };
            let mine: HashSet<u64> = app
                .organisations
                .of(&person.email)?
                .into_iter()
                .map(|(organisation, _)| organisation.id)
                .collect();
            Ok((person.email.clone(), mine))
        })
        .await
    };
    let (email, mine) = match found {
        Ok(Ok(found)) => found,
        Ok(Err(refused)) => return refused.into_response(),
        Err(_) => {
            return Failure::Store(StoreError::Backend("the operation panicked".into()))
                .into_response();
        }
    };
    let changed = || Ok::<_, Infallible>(Event::default().event("changed").data("organisations"));
    let state = (app.changes.listen(), mine, app.organisations.clone(), email);
    let stream = futures_util::stream::unfold(state, move |state| async move {
        let (mut listener, mut mine, organisations, email) = state;
        loop {
            match listener.recv().await {
                Ok(Change::Organisation(organisation)) => {
                    // Theirs before: they are told, also when they were
                    // just removed. Not theirs before: told if they were
                    // just invited.
                    let was_mine = mine.contains(&organisation);
                    let is_mine = {
                        let (organisations, email) = (organisations.clone(), email.clone());
                        tokio::task::spawn_blocking(move || {
                            organisations.role(organisation, &email)
                        })
                        .await
                    };
                    let is_mine = matches!(is_mine, Ok(Ok(Some(_))));
                    if is_mine {
                        mine.insert(organisation);
                    } else {
                        mine.remove(&organisation);
                    }
                    if was_mine || is_mine {
                        return Some((changed(), (listener, mine, organisations, email)));
                    }
                }
                Ok(Change::Project(_)) => {}
                Err(RecvError::Lagged(_)) => {
                    return Some((changed(), (listener, mine, organisations, email)));
                }
                Ok(Change::Stopping) | Err(RecvError::Closed) => return None,
            }
        }
    });
    let keep_alive = KeepAlive::new().interval(Duration::from_secs(15));
    let mut response = Sse::new(stream).keep_alive(keep_alive).into_response();
    response
        .headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    response
}

// --- Signals and decisions ---------------------------------------------------

async fn signals(State(app): State<App>, headers: HeaderMap, project: InPath<u64>) -> Response {
    on_project(app, &headers, path!(project), |store, _| {
        Ok(each::<_, tramed_api::Signal>(&store.signals()?))
    })
    .await
}

async fn file_signal(
    State(app): State<App>,
    headers: HeaderMap,
    project: InPath<u64>,
    body: Body<request::FileSignal>,
) -> Response {
    let (project, body) = (path!(project), body!(body));
    on_project(app, &headers, project, move |store, caller| {
        let signal = store.file_signal(&body.summary, &acting(caller, body.source.try_into()?)?)?;
        Ok(tramed_api::Signal::from(&signal))
    })
    .await
}

async fn decisions(State(app): State<App>, headers: HeaderMap, project: InPath<u64>) -> Response {
    on_project(app, &headers, path!(project), |store, _| {
        Ok(each::<_, tramed_api::Decision>(&store.decisions()?))
    })
    .await
}

async fn record_decision(
    State(app): State<App>,
    headers: HeaderMap,
    project: InPath<u64>,
    body: Body<request::RecordDecision>,
) -> Response {
    let (project, body) = (path!(project), body!(body));
    on_project(app, &headers, project, move |store, caller| {
        let decision = store.record_decision(
            &body.title,
            &body.choice,
            &body.reason,
            &acting(caller, body.by.try_into()?)?,
        )?;
        Ok(tramed_api::Decision::from(&decision))
    })
    .await
}

// --- Intents -----------------------------------------------------------------

async fn intents(State(app): State<App>, headers: HeaderMap, project: InPath<u64>) -> Response {
    on_project(app, &headers, path!(project), |store, _| {
        Ok(each::<_, tramed_api::Intent>(&store.intents()?))
    })
    .await
}

async fn propose_intent(
    State(app): State<App>,
    headers: HeaderMap,
    project: InPath<u64>,
    body: Body<request::ProposeIntent>,
) -> Response {
    let (project, body) = (path!(project), body!(body));
    on_project(app, &headers, project, move |store, caller| {
        let intent = store.propose_intent(
            body.kind.into(),
            &body.title,
            &body.reason,
            &acting(caller, body.by.try_into()?)?,
        )?;
        Ok(tramed_api::Intent::from(&intent))
    })
    .await
}

async fn intent(State(app): State<App>, headers: HeaderMap, path: InPath<(u64, u64)>) -> Response {
    let (project, intent) = path!(path);
    on_project(app, &headers, project, move |store, _| {
        Ok(tramed_api::Intent::from(
            &store.intent(IntentId::new(intent))?,
        ))
    })
    .await
}

async fn propose_criterion(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<(u64, u64)>,
    body: Body<request::ProposeCriterion>,
) -> Response {
    let ((project, intent), body) = (path!(path), body!(body));
    on_project(app, &headers, project, move |store, caller| {
        let intent = store.propose_criterion(
            IntentId::new(intent),
            &body.statement,
            &acting(caller, body.by.try_into()?)?,
        )?;
        Ok(tramed_api::Intent::from(&intent))
    })
    .await
}

async fn approve_intent(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<(u64, u64)>,
    body: Body<request::ApproveIntent>,
) -> Response {
    let ((project, intent), body) = (path!(path), body!(body));
    on_project(app, &headers, project, move |store, caller| {
        let intent = store.approve_intent(
            IntentId::new(intent),
            &in_session(caller, body.by.try_into()?, "approve an intent")?,
        )?;
        Ok(tramed_api::Intent::from(&intent))
    })
    .await
}

// --- Plans -------------------------------------------------------------------

async fn plans_for(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<(u64, u64)>,
) -> Response {
    let (project, intent) = path!(path);
    on_project(app, &headers, project, move |store, _| {
        Ok(each::<_, tramed_api::Plan>(
            &store.plans_for(IntentId::new(intent))?,
        ))
    })
    .await
}

async fn write_plan(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<(u64, u64)>,
    body: Body<request::WritePlan>,
) -> Response {
    let ((project, intent), body) = (path!(path), body!(body));
    on_project(app, &headers, project, move |store, caller| {
        let steps: Vec<tramed_core::StepDraft> = body.steps.into_iter().map(Into::into).collect();
        let plan = store.write_plan(
            IntentId::new(intent),
            &acting(caller, body.author.try_into()?)?,
            &steps,
        )?;
        Ok(tramed_api::Plan::from(&plan))
    })
    .await
}

async fn plan(State(app): State<App>, headers: HeaderMap, path: InPath<(u64, u64)>) -> Response {
    let (project, plan) = path!(path);
    on_project(app, &headers, project, move |store, _| {
        Ok(tramed_api::Plan::from(&store.plan(PlanId::new(plan))?))
    })
    .await
}

// --- Runs --------------------------------------------------------------------

async fn runs(State(app): State<App>, headers: HeaderMap, project: InPath<u64>) -> Response {
    on_project(app, &headers, path!(project), |store, _| {
        Ok(each::<_, tramed_api::Run>(&store.runs()?))
    })
    .await
}

async fn start_run(
    State(app): State<App>,
    headers: HeaderMap,
    project: InPath<u64>,
    body: Body<request::StartRun>,
) -> Response {
    let (project, body) = (path!(project), body!(body));
    on_project(app, &headers, project, move |store, caller| {
        let run = store.start_run(
            &acting(caller, body.author.try_into()?)?,
            body.branch.as_deref(),
            body.session.as_deref(),
        )?;
        Ok(tramed_api::Run::from(&run))
    })
    .await
}

async fn run(State(app): State<App>, headers: HeaderMap, path: InPath<(u64, u64)>) -> Response {
    let (project, run) = path!(path);
    on_project(app, &headers, project, move |store, _| {
        Ok(tramed_api::Run::from(&store.run(RunId::new(run))?))
    })
    .await
}

async fn assign_run(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<(u64, u64)>,
    body: Body<request::AssignRun>,
) -> Response {
    let ((project, run), body) = (path!(path), body!(body));
    on_project(app, &headers, project, move |store, _| {
        let run = store.assign_run(
            RunId::new(run),
            IntentId::new(body.intent),
            body.step.map(StepId::new),
        )?;
        Ok(tramed_api::Run::from(&run))
    })
    .await
}

async fn end_run(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<(u64, u64)>,
    body: Body<request::EndRun>,
) -> Response {
    let ((project, run), body) = (path!(path), body!(body));
    on_project(app, &headers, project, move |store, _| {
        Ok(tramed_api::Run::from(
            &store.end_run(RunId::new(run), &body.reason)?,
        ))
    })
    .await
}

async fn resume_run(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<(u64, u64)>,
) -> Response {
    let (project, run) = path!(path);
    on_project(app, &headers, project, move |store, _| {
        Ok(tramed_api::Run::from(&store.resume_run(RunId::new(run))?))
    })
    .await
}

/// Which session's run is asked for.
#[derive(Debug, Deserialize)]
struct OfSession {
    session: String,
}

/// Answers with the latest run of the session, or `null` when it has none.
async fn run_for_session(
    State(app): State<App>,
    headers: HeaderMap,
    project: InPath<u64>,
    query: Result<Query<OfSession>, QueryRejection>,
) -> Response {
    let project = path!(project);
    let Query(OfSession { session }) = match query {
        Ok(query) => query,
        Err(rejection) => return Failure::from(rejection).into_response(),
    };
    on_project(app, &headers, project, move |store, _| {
        Ok(store
            .run_for_session(&session)?
            .as_ref()
            .map(tramed_api::Run::from))
    })
    .await
}

// --- Proofs ------------------------------------------------------------------

async fn attach_proof(
    State(app): State<App>,
    headers: HeaderMap,
    project: InPath<u64>,
    body: Body<tramed_api::ProofProposal>,
) -> Response {
    let (project, mut body) = (path!(project), body!(body));
    on_project(app, &headers, project, move |store, caller| {
        body.author = (&acting(caller, body.author.try_into()?)?).into();
        Ok(tramed_api::Proof::from(
            &store.attach_proof(body.try_into()?)?,
        ))
    })
    .await
}

/// Takes a test run from the project's CI and plays the proofs it can
/// (decision 0007). For each criterion whose deciding proof names tests of
/// the run, a new proof is recorded at the run's commit: the criterion
/// holds, or it is broken.
///
/// Only a run on the project's main branch records. Another branch gets
/// the same answer and nothing is kept.
///
/// The server does not run tests and does not read a repository: it
/// believes the run as it believes any proof a session attaches.
async fn report_test_run(
    State(app): State<App>,
    headers: HeaderMap,
    project: InPath<u64>,
    body: Body<ci::TestRun>,
) -> Response {
    let (project, body) = (path!(project), body!(body));
    let credential = credential(&headers);
    blocking(move || {
        let caller = app.caller(credential)?;
        app.reach(&caller, project)?;
        let info = app.projects.find(project)?.ok_or(StoreError::NotFound {
            what: "project",
            id: project,
        })?;
        let author = acting(&caller, body.by.try_into()?)?;
        let commit = CommitSha::parse(&body.commit).map_err(StoreError::Rule)?;
        let run: Vec<TestResult> = body
            .results
            .into_iter()
            .map(|result| TestResult {
                name: result.name,
                outcome: match result.outcome {
                    ci::TestOutcome::Passed => TestOutcome::Passed,
                    ci::TestOutcome::Failed => TestOutcome::Failed,
                },
            })
            .collect();
        let decides = body.branch.trim() == info.main_branch;

        let mut store = app.projects.open(project)?;
        let mut criteria = Vec::new();
        let mut without_a_test = 0;
        for intent in store.intents()? {
            for criterion in intent.criteria() {
                let proofs = store.proofs_for(criterion.id())?;
                let Some(deciding) = replay::deciding(&proofs) else {
                    continue;
                };
                let mut played = ci::CriterionPlayed {
                    intent: intent.id().get(),
                    criterion: criterion.id().get(),
                    outcome: ci::PlayedOutcome::NotRun,
                    failed: Vec::new(),
                    missing: Vec::new(),
                    proof: None,
                };
                let (verdict, tests) = match replay::replay(&proofs, &run) {
                    Played::NoTestNamed => {
                        without_a_test += 1;
                        continue;
                    }
                    Played::NotRun { missing } => {
                        played.missing = missing;
                        criteria.push(played);
                        continue;
                    }
                    Played::Passed { tests } => {
                        played.outcome = ci::PlayedOutcome::Passed;
                        (Verdict::Established, tests)
                    }
                    Played::Failed { tests, failed } => {
                        played.outcome = ci::PlayedOutcome::Failed;
                        played.failed = failed;
                        (Verdict::Broken, tests)
                    }
                };
                // The same run reported twice is recorded once.
                let already = deciding.commit() == &commit
                    && deciding.verdict() == verdict
                    && deciding.author() == &author;
                if decides && !already {
                    let proof = store.attach_proof(ProofProposal {
                        criterion: criterion.id(),
                        commit: commit.clone(),
                        verdict,
                        claimed_level: Level::T2,
                        // The new proof names the same tests, so the next
                        // run plays it in turn.
                        evidence: Evidence::Test {
                            name: tests.join(", "),
                        },
                        covers: deciding.covers().to_vec(),
                        author: author.clone(),
                    })?;
                    played.proof = Some(proof.id().get());
                }
                criteria.push(played);
            }
        }
        Ok(ci::Replayed {
            decides,
            main_branch: info.main_branch,
            criteria,
            without_a_test,
        })
    })
    .await
}

/// Says which branch decides the state of the project's criteria. A person
/// signed in themselves does: it changes what counts as proof.
async fn set_main_branch(
    State(app): State<App>,
    headers: HeaderMap,
    project: InPath<u64>,
    body: Body<ci::MainBranch>,
) -> Response {
    let (project, body) = (path!(project), body!(body));
    let credential = credential(&headers);
    blocking(move || {
        let caller = app.caller(credential)?;
        app.reach(&caller, project)?;
        if matches!(caller, Caller::Token(_)) {
            return Err(needs_session("choose the branch that decides").into());
        }
        let branch = body.branch.trim();
        if branch.is_empty() || branch.len() > 200 || branch.contains(char::is_whitespace) {
            return Err(Failure::Unreadable(
                "give the branch's name, without spaces".to_owned(),
            ));
        }
        app.projects.set_main_branch(project, branch)?;
        let info = app.projects.find(project)?.ok_or(StoreError::NotFound {
            what: "project",
            id: project,
        })?;
        Ok(organisation::Project::from(&info))
    })
    .await
}

/// Says after how many days a proof behind a "Done" is due to be played
/// again, or that the project wants no such reminder. A person signed in
/// themselves does, as for the branch that decides.
async fn set_play_again_after(
    State(app): State<App>,
    headers: HeaderMap,
    project: InPath<u64>,
    body: Body<ci::PlayAgainAfter>,
) -> Response {
    let (project, body) = (path!(project), body!(body));
    let credential = credential(&headers);
    blocking(move || {
        let caller = app.caller(credential)?;
        app.reach(&caller, project)?;
        if matches!(caller, Caller::Token(_)) {
            return Err(needs_session("choose when a proof is due to be played again").into());
        }
        if body.days.is_some_and(|days| days == 0 || days > 3650) {
            return Err(Failure::Unreadable(
                "give a number of days between 1 and 3650, or none for no reminder".to_owned(),
            ));
        }
        app.projects.set_play_again_after(project, body.days)?;
        let info = app.projects.find(project)?.ok_or(StoreError::NotFound {
            what: "project",
            id: project,
        })?;
        Ok(organisation::Project::from(&info))
    })
    .await
}

async fn proof(State(app): State<App>, headers: HeaderMap, path: InPath<(u64, u64)>) -> Response {
    let (project, proof) = path!(path);
    on_project(app, &headers, project, move |store, _| {
        Ok(tramed_api::Proof::from(&store.proof(ProofId::new(proof))?))
    })
    .await
}

async fn raise_proof(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<(u64, u64)>,
    body: Body<request::RaiseProof>,
) -> Response {
    let ((project, proof), body) = (path!(path), body!(body));
    on_project(app, &headers, project, move |store, caller| {
        let proof = store.raise_proof(
            ProofId::new(proof),
            body.evidence.into(),
            &acting(caller, body.by.try_into()?)?,
        )?;
        Ok(tramed_api::Proof::from(&proof))
    })
    .await
}

async fn proofs_for(
    State(app): State<App>,
    headers: HeaderMap,
    path: InPath<(u64, u64)>,
) -> Response {
    let (project, criterion) = path!(path);
    on_project(app, &headers, project, move |store, _| {
        Ok(each::<_, tramed_api::Proof>(
            &store.proofs_for(CriterionId::new(criterion))?,
        ))
    })
    .await
}
