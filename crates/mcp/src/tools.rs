//! What each tool does. Independent of the transport: a tool takes JSON
//! arguments and a store, and returns text for the agent.
//!
//! A tool never approves an intent and never grants a proof level; those
//! rules live in `tramed-core` and hold here like anywhere else.

use std::fmt::Write as _;

use serde_json::{Value, json};
use tramed_core::{
    Actor, ActorKind, Approval, CriterionId, Evidence, IntentId, IntentKind, Moment, ProofProposal,
    RepoPath, RunId, StepId, Store, Verdict, criterion_status,
};

use crate::Repository;

/// The tools, as MCP describes them to the client.
pub fn definitions() -> Value {
    json!([
        {
            "name": "read_memory",
            "description": "Read the project's memory: intents with their criteria and approval, recorded decisions, and open signals. Call this at the start of a task.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "create_intent",
            "description": "Propose an intent: a feature or fix, why it matters, and optionally its checkable criteria. It stays pending until a person approves it; you cannot approve it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Short title." },
                    "reason": { "type": "string", "description": "Why this is worth doing." },
                    "kind": { "type": "string", "enum": ["feature", "fix", "chore"], "description": "\"fix\" for a bug fix, \"chore\" for upkeep with no change in behaviour. Defaults to \"feature\"." },
                    "criteria": { "type": "array", "items": { "type": "string" }, "description": "Checkable statements the work must satisfy." }
                },
                "required": ["title", "reason"],
                "additionalProperties": false
            }
        },
        {
            "name": "propose_criteria",
            "description": "Add checkable criteria to an existing intent. If the intent was already approved, it needs a person's approval again.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "intent": { "type": "integer", "minimum": 1, "description": "The intent's number." },
                    "criteria": { "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "Checkable statements." }
                },
                "required": ["intent", "criteria"],
                "additionalProperties": false
            }
        },
        {
            "name": "file_signal",
            "description": "Record something that could become work: a bug noticed along the way, an idea, a risk. Use it instead of fixing things outside your current task.",
            "inputSchema": {
                "type": "object",
                "properties": { "summary": { "type": "string", "description": "What you noticed, with enough detail to act on later." } },
                "required": ["summary"],
                "additionalProperties": false
            }
        },
        {
            "name": "record_decision",
            "description": "Record a design choice worth remembering, with its reason, so later sessions do not reopen it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "What the decision is about." },
                    "choice": { "type": "string", "description": "What was chosen." },
                    "reason": { "type": "string", "description": "Why." }
                },
                "required": ["title", "choice", "reason"],
                "additionalProperties": false
            }
        },
        {
            "name": "start_run",
            "description": "Say which intent you are starting to work on. If this session was already given a run number, pass it as `run`; otherwise a new run is recorded.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "intent": { "type": "integer", "minimum": 1, "description": "The intent's number." },
                    "step": { "type": "integer", "minimum": 1, "description": "The plan step you are attempting, if the intent has a plan." },
                    "run": { "type": "integer", "minimum": 1, "description": "The run already recorded for this session, if you were told one." }
                },
                "required": ["intent"],
                "additionalProperties": false
            }
        },
        {
            "name": "attach_proof",
            "description": "Attach a proof to one criterion, tied to the current commit. Commit the work first. Tramed decides the level from the evidence; you cannot set it. A proof is a dated fact: it does not expire, it gets old. When the work changes, attach a new proof at the new commit. Give `covers`, the files the proof depends on, so that a later change to them can be pointed out.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "criterion": { "type": "integer", "minimum": 1, "description": "The criterion's number, as shown by read_memory." },
                    "verdict": { "type": "string", "enum": ["done", "to_do", "gap_found", "broken"], "description": "done: the criterion holds. to_do: work remains. gap_found: the reasoning misses a case. broken: a failing case is confirmed." },
                    "evidence": { "type": "string", "enum": ["claim", "code", "test", "fix"], "description": "claim: your word only. code: code you cite at this commit. test: a test or command kept in the repository. fix: for a bug fix, a test that failed before the fix and passes now." },
                    "detail": { "type": "string", "description": "For claim: what you claim. For code: why the cited code shows it. For test and fix: the names of the tests, exactly as the test tool prints them, separated by commas, and nothing else (`store::tests::kept, store::tests::read_back`). The project's CI plays the proof again at each commit by finding these names in its test run; a sentence or a command is not a name and cannot be played." },
                    "location": { "type": "string", "description": "Required for code evidence: where the code is, for example crates/core/src/plan.rs:42." },
                    "covers": { "type": "array", "items": { "type": "string" }, "description": "Files or directories the proof depends on, relative to the repository root." }
                },
                "required": ["criterion", "verdict", "evidence", "detail"],
                "additionalProperties": false
            }
        }
    ])
}

/// Whether a tool of this name exists.
pub fn exists(name: &str) -> bool {
    definitions()
        .as_array()
        .is_some_and(|tools| tools.iter().any(|t| t["name"] == name))
}

fn text<'a>(arguments: &'a Value, key: &str) -> Result<&'a str, String> {
    arguments
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("`{key}` is required and must be text."))
}

fn texts<'a>(arguments: &'a Value, key: &str) -> Result<Vec<&'a str>, String> {
    let Some(value) = arguments.get(key) else {
        return Ok(Vec::new());
    };
    let wrong = || format!("`{key}` must be a list of text items.");
    let items = value.as_array().ok_or_else(wrong)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let item = item.as_str().ok_or_else(wrong)?;
        if item.trim().is_empty() {
            return Err(format!("`{key}` contains an empty item."));
        }
        out.push(item);
    }
    Ok(out)
}

fn intent_id(arguments: &Value) -> Result<IntentId, String> {
    arguments
        .get("intent")
        .and_then(Value::as_u64)
        .map(IntentId::new)
        .ok_or_else(|| "`intent` is required and must be the intent's number.".to_owned())
}

fn who(actor: &Actor) -> String {
    match actor.kind() {
        ActorKind::Person => actor.name().to_owned(),
        ActorKind::Agent => format!("{} (agent)", actor.name()),
        ActorKind::Integration => format!("{} (integration)", actor.name()),
    }
}

fn approval_note(id: IntentId) -> String {
    format!(
        "It needs a person's approval. Ask them to review it and run `tramed intent approve {}` in a terminal.",
        id.get()
    )
}

/// Runs a tool. `Err` carries the reason in plain words, for the agent.
pub fn call(
    name: &str,
    arguments: &Value,
    agent: &Actor,
    store: &mut dyn Store,
    repo: &dyn Repository,
) -> Result<String, String> {
    match name {
        "read_memory" => read_memory(store),
        "start_run" => start_run(arguments, agent, store, repo),
        "attach_proof" => attach_proof(arguments, agent, store, repo),
        "create_intent" => create_intent(arguments, agent, store),
        "propose_criteria" => propose_criteria(arguments, agent, store),
        "file_signal" => {
            let signal = store
                .file_signal(text(arguments, "summary")?, agent)
                .map_err(|e| e.to_string())?;
            Ok(format!("Filed signal {}.", signal.id().get()))
        }
        "record_decision" => {
            let decision = store
                .record_decision(
                    text(arguments, "title")?,
                    text(arguments, "choice")?,
                    text(arguments, "reason")?,
                    agent,
                )
                .map_err(|e| e.to_string())?;
            Ok(format!(
                "Recorded decision {}: {}.",
                decision.id().get(),
                decision.title()
            ))
        }
        other => Err(format!("Unknown tool `{other}`.")),
    }
}

fn create_intent(
    arguments: &Value,
    agent: &Actor,
    store: &mut dyn Store,
) -> Result<String, String> {
    let title = text(arguments, "title")?;
    let reason = text(arguments, "reason")?;
    let kind = match arguments.get("kind").map(|k| k.as_str()) {
        None | Some(Some("feature")) => IntentKind::Feature,
        Some(Some("fix")) => IntentKind::Fix,
        Some(Some("chore")) => IntentKind::Chore,
        Some(_) => return Err("`kind` must be \"feature\", \"fix\" or \"chore\".".to_owned()),
    };
    // Read every argument before writing anything.
    let criteria = texts(arguments, "criteria")?;

    let intent = store
        .propose_intent(kind, title, reason, agent)
        .map_err(|e| e.to_string())?;
    let id = intent.id();
    for statement in &criteria {
        store
            .propose_criterion(id, statement, agent)
            .map_err(|e| e.to_string())?;
    }
    let mut out = format!("Proposed intent {}: {}.", id.get(), intent.title());
    match criteria.len() {
        0 => out.push_str(" It has no criteria yet; add some with propose_criteria."),
        1 => out.push_str(" It has 1 criterion."),
        n => {
            let _ = write!(out, " It has {n} criteria.");
        }
    }
    let _ = write!(out, " {}", approval_note(id));
    Ok(out)
}

fn propose_criteria(
    arguments: &Value,
    agent: &Actor,
    store: &mut dyn Store,
) -> Result<String, String> {
    let id = intent_id(arguments)?;
    let criteria = texts(arguments, "criteria")?;
    if criteria.is_empty() {
        return Err("`criteria` needs at least one item.".to_owned());
    }
    let was_approved = store.intent(id).map_err(|e| e.to_string())?.is_approved();
    for statement in &criteria {
        store
            .propose_criterion(id, statement, agent)
            .map_err(|e| e.to_string())?;
    }
    let noun = if criteria.len() == 1 {
        "criterion"
    } else {
        "criteria"
    };
    let mut out = format!("Added {} {noun} to intent {}.", criteria.len(), id.get());
    if was_approved {
        out.push_str(" The intent was approved without them, so it is pending again.");
    }
    let _ = write!(out, " {}", approval_note(id));
    Ok(out)
}

fn read_memory(store: &dyn Store) -> Result<String, String> {
    let now = Moment::now();
    let intents = store.intents().map_err(|e| e.to_string())?;
    let decisions = store.decisions().map_err(|e| e.to_string())?;
    let signals = store.signals().map_err(|e| e.to_string())?;
    if intents.is_empty() && decisions.is_empty() && signals.is_empty() {
        return Ok(
            "The project's memory is empty: no intents, decisions or signals yet.".to_owned(),
        );
    }

    let mut out = String::new();
    let _ = writeln!(out, "# Intents");
    if intents.is_empty() {
        let _ = writeln!(out, "None yet.");
    }
    for intent in &intents {
        let kind = match intent.kind() {
            IntentKind::Feature => "feature",
            IntentKind::Fix => "fix",
            IntentKind::Chore => "chore",
        };
        let approval = match intent.approval() {
            Approval::Approved { by } => format!("approved by {}", by.name()),
            Approval::Pending => "needs a person's approval".to_owned(),
        };
        let _ = writeln!(
            out,
            "\n## Intent {}: {} ({kind}, {approval})",
            intent.id().get(),
            intent.title()
        );
        let _ = writeln!(out, "Why: {}", intent.reason());
        let _ = writeln!(out, "Proposed by: {}", who(intent.proposed_by()));
        if intent.criteria().is_empty() {
            let _ = writeln!(out, "No criteria yet.");
        }
        for criterion in intent.criteria() {
            let _ = write!(
                out,
                "- Criterion {}: {}",
                criterion.id().get(),
                criterion.statement()
            );
            let proofs = store
                .proofs_for(criterion.id())
                .map_err(|e| e.to_string())?;
            let _ = write!(out, " [{}]", criterion_status(&proofs).summary(now));
            let _ = writeln!(out);
        }
    }

    let _ = writeln!(out, "\n# Decisions");
    if decisions.is_empty() {
        let _ = writeln!(out, "None yet.");
    }
    for decision in &decisions {
        let _ = writeln!(
            out,
            "- Decision {}: {}. Chosen: {} Why: {} (by {})",
            decision.id().get(),
            decision.title(),
            decision.choice(),
            decision.reason(),
            who(decision.author())
        );
    }

    let _ = writeln!(out, "\n# Signals");
    if signals.is_empty() {
        let _ = writeln!(out, "None yet.");
    }
    for signal in &signals {
        let _ = writeln!(
            out,
            "- Signal {}: {} (from {})",
            signal.id().get(),
            signal.summary(),
            who(signal.source())
        );
    }
    Ok(out)
}

fn number(arguments: &Value, key: &str) -> Result<Option<u64>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("`{key}` must be a whole number.")),
    }
}

fn start_run(
    arguments: &Value,
    agent: &Actor,
    store: &mut dyn Store,
    repo: &dyn Repository,
) -> Result<String, String> {
    let intent = intent_id(arguments)?;
    let step = number(arguments, "step")?.map(StepId::new);
    let existing = number(arguments, "run")?.map(RunId::new);
    // Check the target before recording a run that would point nowhere.
    store.intent(intent).map_err(|e| e.to_string())?;

    let run = match existing {
        Some(run) => run,
        None => store
            .start_run(agent, repo.branch().as_deref(), None)
            .map_err(|e| e.to_string())?
            .id(),
    };
    store
        .assign_run(run, intent, step)
        .map_err(|e| e.to_string())?;
    let mut out = format!("Run {} is working on intent {}", run.get(), intent.get());
    if let Some(step) = step {
        let _ = write!(out, ", step {}", step.get());
    }
    out.push_str(
        ". When a criterion is satisfied and the work is committed, call attach_proof for it.",
    );
    Ok(out)
}

fn attach_proof(
    arguments: &Value,
    agent: &Actor,
    store: &mut dyn Store,
    repo: &dyn Repository,
) -> Result<String, String> {
    let criterion = number(arguments, "criterion")?
        .map(CriterionId::new)
        .ok_or("`criterion` is required and must be the criterion's number.")?;
    let verdict = match text(arguments, "verdict")? {
        "done" => Verdict::Established,
        "to_do" => Verdict::Owed,
        "gap_found" => Verdict::Invalid,
        "broken" => Verdict::Broken,
        _ => return Err("`verdict` must be done, to_do, gap_found or broken.".to_owned()),
    };
    let detail = text(arguments, "detail")?.to_owned();
    let evidence = match text(arguments, "evidence")? {
        "claim" => Evidence::Claim { note: detail },
        "code" => Evidence::CodeCitation {
            location: text(arguments, "location")
                .map_err(|_| "`location` is required for code evidence.".to_owned())?
                .to_owned(),
            explanation: detail,
        },
        "test" => Evidence::Test { name: detail },
        "fix" => Evidence::FixConfirmed {
            failing_test: detail,
        },
        _ => return Err("`evidence` must be claim, code, test or fix.".to_owned()),
    };
    let mut covers = Vec::new();
    for path in texts(arguments, "covers")? {
        covers.push(RepoPath::parse(path).map_err(|e| e.to_string())?);
    }

    let Some(commit) = repo.head()? else {
        return Err(
            "There is no commit yet. A proof is tied to a commit: commit the work, then attach the proof."
                .to_owned(),
        );
    };
    // A proof vouches for a commit. Edits that are not in it are not covered.
    let dirty = repo.uncommitted().map_err(|_| {
        "The repository's state could not be read, so the proof was not attached.".to_owned()
    })?;
    let uncommitted: Vec<&str> = dirty
        .iter()
        .filter(|file| covers.is_empty() || covers.iter().any(|c| c.covers(file)))
        .map(RepoPath::as_str)
        .collect();
    if !uncommitted.is_empty() {
        return Err(format!(
            "These files have changes that are not committed: {}. Commit them first, then attach the proof.",
            uncommitted.join(", ")
        ));
    }

    let named_files = !covers.is_empty();
    // Only a proof backed by a test can be played again by CI, and only if
    // it says which tests.
    let names_no_test = matches!(
        evidence,
        Evidence::Test { .. } | Evidence::FixConfirmed { .. }
    ) && evidence.test_names().is_empty();
    let proof = store
        .attach_proof(ProofProposal {
            criterion,
            commit: commit.clone(),
            verdict,
            claimed_level: evidence.supports(),
            evidence,
            covers,
            author: agent.clone(),
        })
        .map_err(|e| e.to_string())?;
    let short: String = commit.as_str().chars().take(7).collect();
    let mut out = format!(
        "Attached proof {} to criterion {} at commit {short}: {} · {}.",
        proof.id().get(),
        criterion.get(),
        proof.verdict().label(),
        proof.level().label()
    );
    if !named_files {
        out.push_str(
            " It names no files: name the ones it depends on, so that a later change to them can be pointed out.",
        );
    }
    if names_no_test {
        out.push_str(
            " It names no test that CI can find: give the tests' names as the test tool prints them, separated by commas, with no sentence around them, so that CI can play this proof again.",
        );
    }
    Ok(out)
}
