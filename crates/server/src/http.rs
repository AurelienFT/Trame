//! The HTTP API.
//!
//! One route per operation of the [`Store`] trait, under
//! `/v1/projects/{project}`. Bodies are JSON, in the types of `trame-api`.
//! Every write goes through the store, which goes through the domain types:
//! the server refuses what the local store refuses, with the same error.
//!
//! **There is no sign-in yet.** A request says who acts and the server
//! believes it, exactly as the local store believes its caller. Until
//! accounts exist (the next step of decision 0006) this API must only
//! listen on the machine it runs on; the `trame-server` binary does.
//!
//! Store calls are synchronous. Each request opens the project and runs its
//! operation on a blocking thread, so a slow query does not stall the others.

use std::sync::Arc;

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use trame_api::{InvalidData, Problem, Refusal, request};
use trame_core::{CriterionId, IntentId, PlanId, ProofId, RunId, StepId, Store, StoreError};

use crate::postgres::{Database, ProjectId};

/// Where the server finds its projects.
pub trait Projects: Send + Sync + 'static {
    /// Adds an empty project and returns its number.
    fn create(&self) -> Result<u64, StoreError>;

    /// Opens one project.
    fn open(&self, project: u64) -> Result<Box<dyn Store + Send>, StoreError>;
}

impl Projects for Database {
    fn create(&self) -> Result<u64, StoreError> {
        Ok(self.create_project()?.get())
    }

    fn open(&self, project: u64) -> Result<Box<dyn Store + Send>, StoreError> {
        Ok(Box::new(Database::open(self, ProjectId::new(project))?))
    }
}

type Shared = Arc<dyn Projects>;

/// The API, serving the projects of `projects`.
pub fn router(projects: Arc<dyn Projects>) -> Router {
    let project = Router::new()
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
        .route("/proofs/{proof}", get(proof))
        .route("/proofs/{proof}/evidence", post(raise_proof))
        .route("/criteria/{criterion}/proofs", get(proofs_for));
    Router::new()
        .route("/v1/projects", post(create_project))
        .nest("/v1/projects/{project}", project)
        .fallback(unknown_route)
        .with_state(projects)
}

/// Serves the API on `listener` until the process stops.
pub async fn serve(
    listener: tokio::net::TcpListener,
    projects: Arc<dyn Projects>,
) -> std::io::Result<()> {
    axum::serve(listener, router(projects)).await
}

// --- Answers ---------------------------------------------------------------

/// Why a request was not carried out.
enum Failure {
    /// The store, or a rule of the domain, refused.
    Store(StoreError),
    /// The request could not be read.
    Unreadable(String),
}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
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
        };
        let status = match refusal.error {
            Problem::NotFound { .. } => StatusCode::NOT_FOUND,
            Problem::BadRequest => StatusCode::BAD_REQUEST,
            Problem::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::UNPROCESSABLE_ENTITY,
        };
        if let (Problem::Internal, Self::Store(error)) = (&refusal.error, &self) {
            // The caller is not told why; whoever runs the server is.
            eprintln!("trame-server: {error}");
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

/// Opens the project and runs `operation` on a blocking thread. Answers with
/// what it returns, as JSON, or with the refusal.
async fn on_project<W>(
    projects: Shared,
    project: u64,
    operation: impl FnOnce(&mut dyn Store) -> Result<W, Failure> + Send + 'static,
) -> Response
where
    W: Serialize + Send + 'static,
{
    let outcome = tokio::task::spawn_blocking(move || {
        let mut store = projects.open(project)?;
        operation(store.as_mut())
    })
    .await;
    match outcome {
        Ok(Ok(answer)) => Json(answer).into_response(),
        Ok(Err(failure)) => failure.into_response(),
        Err(_) => {
            Failure::Store(StoreError::Backend("the operation panicked".into())).into_response()
        }
    }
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

// --- Projects ----------------------------------------------------------------

/// A new project.
#[derive(Debug, Serialize, Deserialize)]
pub struct Created {
    /// The project's number.
    pub id: u64,
}

async fn create_project(State(projects): State<Shared>) -> Response {
    match tokio::task::spawn_blocking(move || projects.create()).await {
        Ok(Ok(id)) => Json(Created { id }).into_response(),
        Ok(Err(error)) => Failure::Store(error).into_response(),
        Err(_) => {
            Failure::Store(StoreError::Backend("the operation panicked".into())).into_response()
        }
    }
}

// --- Signals and decisions ---------------------------------------------------

async fn signals(State(projects): State<Shared>, project: InPath<u64>) -> Response {
    on_project(projects, path!(project), |store| {
        Ok(each::<_, trame_api::Signal>(&store.signals()?))
    })
    .await
}

async fn file_signal(
    State(projects): State<Shared>,
    project: InPath<u64>,
    body: Body<request::FileSignal>,
) -> Response {
    let (project, body) = (path!(project), body!(body));
    on_project(projects, project, move |store| {
        let signal = store.file_signal(&body.summary, &body.source.try_into()?)?;
        Ok(trame_api::Signal::from(&signal))
    })
    .await
}

async fn decisions(State(projects): State<Shared>, project: InPath<u64>) -> Response {
    on_project(projects, path!(project), |store| {
        Ok(each::<_, trame_api::Decision>(&store.decisions()?))
    })
    .await
}

async fn record_decision(
    State(projects): State<Shared>,
    project: InPath<u64>,
    body: Body<request::RecordDecision>,
) -> Response {
    let (project, body) = (path!(project), body!(body));
    on_project(projects, project, move |store| {
        let decision = store.record_decision(
            &body.title,
            &body.choice,
            &body.reason,
            &body.by.try_into()?,
        )?;
        Ok(trame_api::Decision::from(&decision))
    })
    .await
}

// --- Intents -----------------------------------------------------------------

async fn intents(State(projects): State<Shared>, project: InPath<u64>) -> Response {
    on_project(projects, path!(project), |store| {
        Ok(each::<_, trame_api::Intent>(&store.intents()?))
    })
    .await
}

async fn propose_intent(
    State(projects): State<Shared>,
    project: InPath<u64>,
    body: Body<request::ProposeIntent>,
) -> Response {
    let (project, body) = (path!(project), body!(body));
    on_project(projects, project, move |store| {
        let intent = store.propose_intent(
            body.kind.into(),
            &body.title,
            &body.reason,
            &body.by.try_into()?,
        )?;
        Ok(trame_api::Intent::from(&intent))
    })
    .await
}

async fn intent(State(projects): State<Shared>, path: InPath<(u64, u64)>) -> Response {
    let (project, intent) = path!(path);
    on_project(projects, project, move |store| {
        Ok(trame_api::Intent::from(
            &store.intent(IntentId::new(intent))?,
        ))
    })
    .await
}

async fn propose_criterion(
    State(projects): State<Shared>,
    path: InPath<(u64, u64)>,
    body: Body<request::ProposeCriterion>,
) -> Response {
    let ((project, intent), body) = (path!(path), body!(body));
    on_project(projects, project, move |store| {
        let intent = store.propose_criterion(
            IntentId::new(intent),
            &body.statement,
            &body.by.try_into()?,
        )?;
        Ok(trame_api::Intent::from(&intent))
    })
    .await
}

async fn approve_intent(
    State(projects): State<Shared>,
    path: InPath<(u64, u64)>,
    body: Body<request::ApproveIntent>,
) -> Response {
    let ((project, intent), body) = (path!(path), body!(body));
    on_project(projects, project, move |store| {
        let intent = store.approve_intent(IntentId::new(intent), &body.by.try_into()?)?;
        Ok(trame_api::Intent::from(&intent))
    })
    .await
}

// --- Plans -------------------------------------------------------------------

async fn plans_for(State(projects): State<Shared>, path: InPath<(u64, u64)>) -> Response {
    let (project, intent) = path!(path);
    on_project(projects, project, move |store| {
        Ok(each::<_, trame_api::Plan>(
            &store.plans_for(IntentId::new(intent))?,
        ))
    })
    .await
}

async fn write_plan(
    State(projects): State<Shared>,
    path: InPath<(u64, u64)>,
    body: Body<request::WritePlan>,
) -> Response {
    let ((project, intent), body) = (path!(path), body!(body));
    on_project(projects, project, move |store| {
        let steps: Vec<trame_core::StepDraft> = body.steps.into_iter().map(Into::into).collect();
        let plan = store.write_plan(IntentId::new(intent), &body.author.try_into()?, &steps)?;
        Ok(trame_api::Plan::from(&plan))
    })
    .await
}

async fn plan(State(projects): State<Shared>, path: InPath<(u64, u64)>) -> Response {
    let (project, plan) = path!(path);
    on_project(projects, project, move |store| {
        Ok(trame_api::Plan::from(&store.plan(PlanId::new(plan))?))
    })
    .await
}

// --- Runs --------------------------------------------------------------------

async fn runs(State(projects): State<Shared>, project: InPath<u64>) -> Response {
    on_project(projects, path!(project), |store| {
        Ok(each::<_, trame_api::Run>(&store.runs()?))
    })
    .await
}

async fn start_run(
    State(projects): State<Shared>,
    project: InPath<u64>,
    body: Body<request::StartRun>,
) -> Response {
    let (project, body) = (path!(project), body!(body));
    on_project(projects, project, move |store| {
        let run = store.start_run(
            &body.author.try_into()?,
            body.branch.as_deref(),
            body.session.as_deref(),
        )?;
        Ok(trame_api::Run::from(&run))
    })
    .await
}

async fn run(State(projects): State<Shared>, path: InPath<(u64, u64)>) -> Response {
    let (project, run) = path!(path);
    on_project(projects, project, move |store| {
        Ok(trame_api::Run::from(&store.run(RunId::new(run))?))
    })
    .await
}

async fn assign_run(
    State(projects): State<Shared>,
    path: InPath<(u64, u64)>,
    body: Body<request::AssignRun>,
) -> Response {
    let ((project, run), body) = (path!(path), body!(body));
    on_project(projects, project, move |store| {
        let run = store.assign_run(
            RunId::new(run),
            IntentId::new(body.intent),
            body.step.map(StepId::new),
        )?;
        Ok(trame_api::Run::from(&run))
    })
    .await
}

async fn end_run(
    State(projects): State<Shared>,
    path: InPath<(u64, u64)>,
    body: Body<request::EndRun>,
) -> Response {
    let ((project, run), body) = (path!(path), body!(body));
    on_project(projects, project, move |store| {
        Ok(trame_api::Run::from(
            &store.end_run(RunId::new(run), &body.reason)?,
        ))
    })
    .await
}

async fn resume_run(State(projects): State<Shared>, path: InPath<(u64, u64)>) -> Response {
    let (project, run) = path!(path);
    on_project(projects, project, move |store| {
        Ok(trame_api::Run::from(&store.resume_run(RunId::new(run))?))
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
    State(projects): State<Shared>,
    project: InPath<u64>,
    query: Result<Query<OfSession>, QueryRejection>,
) -> Response {
    let project = path!(project);
    let Query(OfSession { session }) = match query {
        Ok(query) => query,
        Err(rejection) => return Failure::from(rejection).into_response(),
    };
    on_project(projects, project, move |store| {
        Ok(store
            .run_for_session(&session)?
            .as_ref()
            .map(trame_api::Run::from))
    })
    .await
}

// --- Proofs ------------------------------------------------------------------

async fn attach_proof(
    State(projects): State<Shared>,
    project: InPath<u64>,
    body: Body<trame_api::ProofProposal>,
) -> Response {
    let (project, body) = (path!(project), body!(body));
    on_project(projects, project, move |store| {
        Ok(trame_api::Proof::from(
            &store.attach_proof(body.try_into()?)?,
        ))
    })
    .await
}

async fn proof(State(projects): State<Shared>, path: InPath<(u64, u64)>) -> Response {
    let (project, proof) = path!(path);
    on_project(projects, project, move |store| {
        Ok(trame_api::Proof::from(&store.proof(ProofId::new(proof))?))
    })
    .await
}

async fn raise_proof(
    State(projects): State<Shared>,
    path: InPath<(u64, u64)>,
    body: Body<request::RaiseProof>,
) -> Response {
    let ((project, proof), body) = (path!(path), body!(body));
    on_project(projects, project, move |store| {
        let proof = store.raise_proof(
            ProofId::new(proof),
            body.evidence.into(),
            &body.by.try_into()?,
        )?;
        Ok(trame_api::Proof::from(&proof))
    })
    .await
}

async fn proofs_for(State(projects): State<Shared>, path: InPath<(u64, u64)>) -> Response {
    let (project, criterion) = path!(path);
    on_project(projects, project, move |store| {
        Ok(each::<_, trame_api::Proof>(
            &store.proofs_for(CriterionId::new(criterion))?,
        ))
    })
    .await
}
