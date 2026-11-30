//! What each tool does. Independent of the transport: a tool takes JSON
//! arguments and a store, and returns text for the agent.
//!
//! A tool never approves an intent and never grants a proof level; those
//! rules live in `trame-core` and hold here like anywhere else.

use std::fmt::Write as _;

use serde_json::{Value, json};
use trame_core::{Actor, ActorKind, Approval, IntentId, IntentKind, Store};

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
                    "kind": { "type": "string", "enum": ["feature", "fix"], "description": "\"fix\" for a bug fix. Defaults to \"feature\"." },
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
        "It needs a person's approval. Ask them to review it and run `trame intent approve {}` in a terminal.",
        id.get()
    )
}

/// Runs a tool. `Err` carries the reason in plain words, for the agent.
pub fn call(
    name: &str,
    arguments: &Value,
    agent: &Actor,
    store: &mut dyn Store,
) -> Result<String, String> {
    match name {
        "read_memory" => read_memory(store),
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
        Some(_) => return Err("`kind` must be \"feature\" or \"fix\".".to_owned()),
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
            let _ = writeln!(
                out,
                "- Criterion {}: {}",
                criterion.id().get(),
                criterion.statement()
            );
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
