//! The [`Store`] trait over HTTP.
//!
//! [`HttpStore`] is how the `tramed` binary reaches a project kept on the
//! server (decision 0006), and [`Server`] how it signs in and finds the
//! projects a person can reach. It implements the same trait as the local SQLite
//! store, so the CLI, the MCP server and the hooks work against it without
//! change.
//!
//! What comes back is checked twice. The server already enforces every
//! rule; what it sends is then replayed through the domain types here
//! (`tramed-api`), so this process never holds an object the rules would
//! refuse, whatever answered. A refusal comes back as the same
//! [`StoreError`] the local store would have given.
//!
//! The server decides who acts from the credential given to
//! [`HttpStore::signed_in`]. No TLS yet: the server only listens on the
//! machine it runs on until it has it.

use std::fmt;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use tramed_api::{InvalidData, Problem, Refusal, account, organisation, request};
use tramed_core::{
    Actor, Archive, CriterionId, Decision, Evidence, Intent, IntentId, IntentKind, Plan, PlanId,
    Proof, ProofId, ProofProposal, Run, RunId, Signal, StepDraft, StepId, Store, StoreError,
};

/// How long a request may take before the store gives up.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// One project on a Tramed server.
pub struct HttpStore {
    agent: ureq::Agent,
    /// `http://host:port/v1/projects/{project}`.
    base: String,
    /// What is sent as `Authorization`, once signed in.
    authorization: Option<String>,
}

impl HttpStore {
    /// Names project `project` of the server at `server`, for example
    /// `http://127.0.0.1:4002`. Nothing is contacted yet.
    pub fn new(server: &str, project: u64) -> Self {
        Self::with_timeout(server, project, DEFAULT_TIMEOUT)
    }

    /// Like [`HttpStore::new`], giving up on a request after `timeout`.
    pub fn with_timeout(server: &str, project: u64, timeout: Duration) -> Self {
        Self {
            agent: agent(timeout),
            base: format!("{}/v1/projects/{project}", server.trim_end_matches('/')),
            authorization: None,
        }
    }

    /// Sends `secret` with every request: a token, or a session. The server
    /// decides from it who acts; the actor given to a write only says
    /// whether the work is an agent's, and which, or done by hand.
    pub fn signed_in(mut self, secret: &str) -> Self {
        self.authorization = Some(bearer(secret));
        self
    }

    /// Asks the server at `server` for a new, empty project named `name`
    /// in an organisation the caller is a member of, and returns the
    /// project's number. `secret` is the caller's token or session.
    pub fn create_project(
        server: &str,
        secret: &str,
        organisation: u64,
        name: &str,
    ) -> Result<u64, StoreError> {
        Ok(Server::at(server)
            .create_project(secret, organisation, name)?
            .id)
    }

    fn get<W: DeserializeOwned>(&self, path: &str) -> Result<W, StoreError> {
        answer(self.getting(path).call())
    }

    fn post<W: DeserializeOwned>(&self, path: &str, body: impl Serialize) -> Result<W, StoreError> {
        answer(self.posting(path).send_json(body))
    }

    fn post_empty<W: DeserializeOwned>(&self, path: &str) -> Result<W, StoreError> {
        answer(self.posting(path).send_empty())
    }

    fn getting(&self, path: &str) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
        let request = self.agent.get(format!("{}{path}", self.base));
        match &self.authorization {
            Some(authorization) => request.header("authorization", authorization),
            None => request,
        }
    }

    fn posting(&self, path: &str) -> ureq::RequestBuilder<ureq::typestate::WithBody> {
        let request = self.agent.post(format!("{}{path}", self.base));
        match &self.authorization {
            Some(authorization) => request.header("authorization", authorization),
            None => request,
        }
    }
}

fn bearer(secret: &str) -> String {
    format!("Bearer {secret}")
}

fn agent(timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        // A refusal is an answer to read, not a transport failure.
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .build();
    ureq::Agent::new_with_config(config)
}

/// Reads the server's answer for the store: the expected data, or the
/// error the local store would have given.
fn answer<W: DeserializeOwned>(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<W, StoreError> {
    read(response).map_err(StoreError::from)
}

/// Reads the server's answer: the expected data, or why there is none.
fn read<W: DeserializeOwned>(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<W, Failure> {
    let mut response = response
        .map_err(|e| Failure::Unreachable(format!("the server could not be reached: {e}")))?;
    let status = response.status();
    if status.is_success() {
        return response.body_mut().read_json::<W>().map_err(|e| {
            Failure::Unreadable(format!("the server's answer could not be read: {e}"))
        });
    }
    match response.body_mut().read_json::<Refusal>() {
        Ok(refusal) => Err(Failure::Refused(refusal)),
        Err(_) => Err(Failure::Unreachable(format!(
            "the server answered {status} without saying why"
        ))),
    }
}

/// Why the server gave no answer to use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Nothing answered, or what answered is not a Tramed server.
    Unreachable(String),
    /// The server refused, and said why.
    Refused(Refusal),
    /// The server answered something this version cannot read.
    Unreadable(String),
}

impl Failure {
    /// The failure behind a store error, when it came from the server and
    /// is not a rule of the domain: the server could not be reached, or it
    /// did not accept who is calling.
    pub fn behind(error: &StoreError) -> Option<&Self> {
        match error {
            StoreError::Backend(source) => source.downcast_ref(),
            _ => None,
        }
    }

    /// Whether the server did not accept the credential, or got none.
    pub fn is_not_signed_in(&self) -> bool {
        matches!(self, Self::Refused(refusal) if refusal.error == Problem::NotSignedIn)
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(detail) | Self::Unreadable(detail) => write!(f, "{detail}"),
            Self::Refused(refusal) => write!(f, "the server refused: {}", refusal.message),
        }
    }
}

impl std::error::Error for Failure {}

impl From<Failure> for StoreError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Unreadable(detail) => Self::Corrupt(detail),
            Failure::Refused(refusal) => match refusal.error {
                // About the caller, not about the data: the store's errors
                // have no word for it, so the failure travels as it is.
                Problem::NotSignedIn
                | Problem::NeedsSession { .. }
                | Problem::NotAllowed
                | Problem::SignInCodeRefused
                | Problem::TooManySignInCodes
                | Problem::TooManyRequests
                | Problem::LastOwner => Self::Backend(Box::new(Failure::Refused(refusal))),
                _ => refusal.into(),
            },
            unreachable @ Failure::Unreachable(_) => Self::Backend(Box::new(unreachable)),
        }
    }
}

/// A Tramed server, for what is not about one project: signing in, and
/// finding the projects a person can reach.
pub struct Server {
    agent: ureq::Agent,
    /// `http://host:port`.
    base: String,
}

impl Server {
    /// Names the server at `address`, for example `http://127.0.0.1:4002`.
    /// Nothing is contacted yet.
    pub fn at(address: &str) -> Self {
        Self {
            agent: agent(DEFAULT_TIMEOUT),
            base: address.trim_end_matches('/').to_owned(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    fn get<W: DeserializeOwned>(&self, secret: &str, path: &str) -> Result<W, Failure> {
        read(
            self.agent
                .get(self.url(path))
                .header("authorization", bearer(secret))
                .call(),
        )
    }

    fn post<W: DeserializeOwned>(
        &self,
        secret: Option<&str>,
        path: &str,
        body: impl Serialize,
    ) -> Result<W, Failure> {
        let mut request = self.agent.post(self.url(path));
        if let Some(secret) = secret {
            request = request.header("authorization", bearer(secret));
        }
        read(request.send_json(body))
    }

    /// Asks for a sign-in code to be sent to `email`.
    pub fn start_sign_in(&self, email: &str) -> Result<(), Failure> {
        let body = account::StartSignIn {
            email: email.to_owned(),
        };
        self.post::<Nothing>(None, "/v1/sign-in", body).map(drop)
    }

    /// Exchanges the code that was sent for a session.
    pub fn finish_sign_in(&self, code: &str) -> Result<account::SignedIn, Failure> {
        let body = account::FinishSignIn {
            code: code.to_owned(),
            cookie: false,
        };
        self.post(None, "/v1/sign-in/confirm", body)
    }

    /// Creates a token from a session. Returns the token's secret.
    pub fn issue_token(&self, session: &str, label: &str) -> Result<String, Failure> {
        let body = account::NewToken {
            label: label.to_owned(),
        };
        let issued: account::IssuedToken = self.post(Some(session), "/v1/tokens", body)?;
        Ok(issued.secret)
    }

    /// Makes `secret` useless from now on.
    pub fn sign_out(&self, secret: &str) -> Result<(), Failure> {
        read::<Nothing>(
            self.agent
                .post(self.url("/v1/sign-out"))
                .header("authorization", bearer(secret))
                .send_empty(),
        )
        .map(drop)
    }

    /// Who the server takes the holder of `secret` for.
    pub fn me(&self, secret: &str) -> Result<account::Me, Failure> {
        self.get(secret, "/v1/me")
    }

    /// The organisations the holder of `secret` belongs to.
    pub fn organisations(&self, secret: &str) -> Result<Vec<organisation::Membership>, Failure> {
        self.get(secret, "/v1/organisations")
    }

    /// Creates an organisation owned by the person of `session`.
    pub fn create_organisation(
        &self,
        session: &str,
        name: &str,
    ) -> Result<organisation::Organisation, Failure> {
        let body = organisation::NewOrganisation {
            name: name.to_owned(),
        };
        self.post(Some(session), "/v1/organisations", body)
    }

    /// The projects of an organisation.
    pub fn projects(
        &self,
        secret: &str,
        organisation: u64,
    ) -> Result<Vec<organisation::Project>, Failure> {
        self.get(
            secret,
            &format!("/v1/organisations/{organisation}/projects"),
        )
    }

    /// Adds an empty project to an organisation.
    pub fn create_project(
        &self,
        secret: &str,
        organisation: u64,
        name: &str,
    ) -> Result<organisation::Project, Failure> {
        let body = organisation::NewProject {
            name: name.to_owned(),
        };
        self.post(
            Some(secret),
            &format!("/v1/organisations/{organisation}/projects"),
            body,
        )
    }

    /// Reports a test run of the project's CI. The server plays again the
    /// proofs that name its tests and says what it did.
    pub fn report_test_run(
        &self,
        secret: &str,
        project: u64,
        run: &tramed_api::ci::TestRun,
    ) -> Result<tramed_api::ci::Replayed, Failure> {
        self.post(
            Some(secret),
            &format!("/v1/projects/{project}/test-runs"),
            run,
        )
    }

    /// Adds a project that holds what `archive` holds: everything a local
    /// database recorded, with its numbers, authors and dates. Approvals
    /// are not part of an archive.
    pub fn import_project(
        &self,
        secret: &str,
        organisation: u64,
        name: &str,
        archive: Archive,
    ) -> Result<organisation::Project, Failure> {
        let body = tramed_api::archive::ImportProject {
            name: name.to_owned(),
            archive: archive.into(),
        };
        self.post(
            Some(secret),
            &format!("/v1/organisations/{organisation}/projects/import"),
            body,
        )
    }
}

/// An answer with nothing in it.
#[derive(serde::Deserialize)]
struct Nothing {}

/// Makes the domain object from what the server sent.
fn received<W, D>(wire: W) -> Result<D, StoreError>
where
    D: TryFrom<W, Error = InvalidData>,
{
    D::try_from(wire).map_err(|e| StoreError::Corrupt(format!("the server sent data that {e}")))
}

fn received_all<W, D>(wire: Vec<W>) -> Result<Vec<D>, StoreError>
where
    D: TryFrom<W, Error = InvalidData>,
{
    wire.into_iter().map(received).collect()
}

fn actor(actor: &Actor) -> tramed_api::Actor {
    actor.into()
}

impl Store for HttpStore {
    fn file_signal(&mut self, summary: &str, source: &Actor) -> Result<Signal, StoreError> {
        let body = request::FileSignal {
            summary: summary.to_owned(),
            source: actor(source),
        };
        received(self.post::<tramed_api::Signal>("/signals", body)?)
    }

    fn signals(&self) -> Result<Vec<Signal>, StoreError> {
        received_all(self.get::<Vec<tramed_api::Signal>>("/signals")?)
    }

    fn propose_intent(
        &mut self,
        kind: IntentKind,
        title: &str,
        reason: &str,
        by: &Actor,
    ) -> Result<Intent, StoreError> {
        let body = request::ProposeIntent {
            kind: kind.into(),
            title: title.to_owned(),
            reason: reason.to_owned(),
            by: actor(by),
        };
        received(self.post::<tramed_api::Intent>("/intents", body)?)
    }

    fn propose_criterion(
        &mut self,
        intent: IntentId,
        statement: &str,
        by: &Actor,
    ) -> Result<Intent, StoreError> {
        let body = request::ProposeCriterion {
            statement: statement.to_owned(),
            by: actor(by),
        };
        let path = format!("/intents/{}/criteria", intent.get());
        received(self.post::<tramed_api::Intent>(&path, body)?)
    }

    fn approve_intent(&mut self, intent: IntentId, by: &Actor) -> Result<Intent, StoreError> {
        let body = request::ApproveIntent { by: actor(by) };
        let path = format!("/intents/{}/approval", intent.get());
        received(self.post::<tramed_api::Intent>(&path, body)?)
    }

    fn intent(&self, id: IntentId) -> Result<Intent, StoreError> {
        received(self.get::<tramed_api::Intent>(&format!("/intents/{}", id.get()))?)
    }

    fn intents(&self) -> Result<Vec<Intent>, StoreError> {
        received_all(self.get::<Vec<tramed_api::Intent>>("/intents")?)
    }

    fn record_decision(
        &mut self,
        title: &str,
        choice: &str,
        reason: &str,
        by: &Actor,
    ) -> Result<Decision, StoreError> {
        let body = request::RecordDecision {
            title: title.to_owned(),
            choice: choice.to_owned(),
            reason: reason.to_owned(),
            by: actor(by),
        };
        received(self.post::<tramed_api::Decision>("/decisions", body)?)
    }

    fn decisions(&self) -> Result<Vec<Decision>, StoreError> {
        received_all(self.get::<Vec<tramed_api::Decision>>("/decisions")?)
    }

    fn write_plan(
        &mut self,
        intent: IntentId,
        author: &Actor,
        steps: &[StepDraft],
    ) -> Result<Plan, StoreError> {
        let body = request::WritePlan {
            author: actor(author),
            steps: steps.iter().map(Into::into).collect(),
        };
        let path = format!("/intents/{}/plans", intent.get());
        received(self.post::<tramed_api::Plan>(&path, body)?)
    }

    fn plan(&self, id: PlanId) -> Result<Plan, StoreError> {
        received(self.get::<tramed_api::Plan>(&format!("/plans/{}", id.get()))?)
    }

    fn plans_for(&self, intent: IntentId) -> Result<Vec<Plan>, StoreError> {
        let path = format!("/intents/{}/plans", intent.get());
        received_all(self.get::<Vec<tramed_api::Plan>>(&path)?)
    }

    fn start_run(
        &mut self,
        author: &Actor,
        branch: Option<&str>,
        session: Option<&str>,
    ) -> Result<Run, StoreError> {
        let body = request::StartRun {
            author: actor(author),
            branch: branch.map(str::to_owned),
            session: session.map(str::to_owned),
        };
        received(self.post::<tramed_api::Run>("/runs", body)?)
    }

    fn assign_run(
        &mut self,
        run: RunId,
        intent: IntentId,
        step: Option<StepId>,
    ) -> Result<Run, StoreError> {
        let body = request::AssignRun {
            intent: intent.get(),
            step: step.map(StepId::get),
        };
        let path = format!("/runs/{}/assignment", run.get());
        received(self.post::<tramed_api::Run>(&path, body)?)
    }

    fn end_run(&mut self, run: RunId, reason: &str) -> Result<Run, StoreError> {
        let body = request::EndRun {
            reason: reason.to_owned(),
        };
        received(self.post::<tramed_api::Run>(&format!("/runs/{}/end", run.get()), body)?)
    }

    fn resume_run(&mut self, run: RunId) -> Result<Run, StoreError> {
        received(self.post_empty::<tramed_api::Run>(&format!("/runs/{}/resume", run.get()))?)
    }

    fn run_for_session(&self, session: &str) -> Result<Option<Run>, StoreError> {
        let response = self
            .getting("/session-run")
            .query("session", session)
            .call();
        answer::<Option<tramed_api::Run>>(response)?
            .map(received)
            .transpose()
    }

    fn run(&self, id: RunId) -> Result<Run, StoreError> {
        received(self.get::<tramed_api::Run>(&format!("/runs/{}", id.get()))?)
    }

    fn runs(&self) -> Result<Vec<Run>, StoreError> {
        received_all(self.get::<Vec<tramed_api::Run>>("/runs")?)
    }

    fn attach_proof(&mut self, proposal: ProofProposal) -> Result<Proof, StoreError> {
        let body = tramed_api::ProofProposal::from(&proposal);
        received(self.post::<tramed_api::Proof>("/proofs", body)?)
    }

    fn raise_proof(
        &mut self,
        proof: ProofId,
        evidence: Evidence,
        by: &Actor,
    ) -> Result<Proof, StoreError> {
        let body = request::RaiseProof {
            evidence: (&evidence).into(),
            by: actor(by),
        };
        let path = format!("/proofs/{}/evidence", proof.get());
        received(self.post::<tramed_api::Proof>(&path, body)?)
    }

    fn proof(&self, id: ProofId) -> Result<Proof, StoreError> {
        received(self.get::<tramed_api::Proof>(&format!("/proofs/{}", id.get()))?)
    }

    fn proofs_for(&self, criterion: CriterionId) -> Result<Vec<Proof>, StoreError> {
        let path = format!("/criteria/{}/proofs", criterion.get());
        received_all(self.get::<Vec<tramed_api::Proof>>(&path)?)
    }
}
