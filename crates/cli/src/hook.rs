//! What Tramed does when Claude Code tells it a session started or ended, so
//! each session becomes a run without anyone typing anything.
//!
//! Claude Code passes a JSON object on standard input. Only `session_id` and
//! `reason` are read, and both may be missing: a hook must never get in the
//! way of the session it is attached to.

use serde_json::Value;
use tramed_core::{Actor, Store};

use crate::error::CliError;

/// The name runs recorded by these hooks are filed under.
const AGENT: &str = "claude-code";

fn session_id(input: &Value) -> Option<&str> {
    input
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
}

/// A session started, resumed, or had its context cleared or compacted.
/// Returns the text to add to the session's context, if a run is recorded.
pub fn session_start(
    store: &mut dyn Store,
    branch: Option<&str>,
    input: &Value,
) -> Result<Option<String>, CliError> {
    let Some(session) = session_id(input) else {
        return Ok(None);
    };
    let (run, verb) = match store.run_for_session(session)? {
        // Same session again (resumed, cleared or compacted): same run.
        Some(run) if run.ended().is_some() => (store.resume_run(run.id())?, "continues"),
        Some(run) => (run, "continues"),
        None => {
            let agent = Actor::agent(AGENT).map_err(tramed_core::StoreError::Rule)?;
            (
                store.start_run(&agent, branch, Some(session))?,
                "is recorded",
            )
        }
    };
    let n = run.id().get();
    let mut text = format!("Tramed: this session {verb} as run {n}.");
    match run.intent() {
        Some(intent) => text.push_str(&format!(" It is working on intent {}.", intent.get())),
        None => text.push_str(&format!(
            " Call the tramed read_memory tool to see the project's intents and decisions. \
             When you start work on an intent, call start_run with run {n}."
        )),
    }
    Ok(Some(text))
}

/// A session ended. Records the end of its run, if it has one that is still
/// going.
pub fn session_end(store: &mut dyn Store, input: &Value) -> Result<(), CliError> {
    let Some(session) = session_id(input) else {
        return Ok(());
    };
    let reason = input
        .get("reason")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .unwrap_or("session ended");
    if let Some(run) = store.run_for_session(session)?
        && run.ended().is_none()
    {
        store.end_run(run.id(), reason)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tramed_core::{IntentKind, SqliteStore};

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn start(store: &mut SqliteStore, session: &str) -> Result<Option<String>, CliError> {
        session_start(
            store,
            Some("feat/x"),
            &json!({ "session_id": session, "hook_event_name": "SessionStart", "source": "startup" }),
        )
    }

    #[test]
    fn a_new_session_becomes_a_run_and_the_agent_is_told_its_number() -> TestResult {
        let mut store = SqliteStore::open_in_memory()?;
        let text = start(&mut store, "abc")?.ok_or("no context")?;
        assert!(
            text.starts_with("Tramed: this session is recorded as run 1."),
            "{text}"
        );
        assert!(text.contains("call start_run with run 1"), "{text}");

        let run = store.run_for_session("abc")?.ok_or("no run")?;
        assert_eq!(run.author(), &Actor::agent("claude-code")?);
        assert_eq!(run.branch(), Some("feat/x"));
        assert_eq!(run.session(), Some("abc"));
        assert_eq!(run.ended(), None);
        Ok(())
    }

    #[test]
    fn the_same_session_starting_again_keeps_its_run() -> TestResult {
        let mut store = SqliteStore::open_in_memory()?;
        start(&mut store, "abc")?;
        // Context cleared or compacted: SessionStart fires again.
        let text = start(&mut store, "abc")?.ok_or("no context")?;
        assert!(
            text.starts_with("Tramed: this session continues as run 1."),
            "{text}"
        );
        assert_eq!(store.runs()?.len(), 1);

        start(&mut store, "other")?;
        assert_eq!(store.runs()?.len(), 2);
        Ok(())
    }

    #[test]
    fn ending_then_resuming_a_session_ends_then_reopens_its_run() -> TestResult {
        let mut store = SqliteStore::open_in_memory()?;
        start(&mut store, "abc")?;
        session_end(
            &mut store,
            &json!({ "session_id": "abc", "reason": "prompt_input_exit" }),
        )?;
        let run = store.run_for_session("abc")?.ok_or("no run")?;
        assert_eq!(run.ended(), Some("prompt_input_exit"));

        // Ending twice is harmless.
        session_end(
            &mut store,
            &json!({ "session_id": "abc", "reason": "other" }),
        )?;
        assert_eq!(
            store.run_for_session("abc")?.ok_or("no run")?.ended(),
            Some("prompt_input_exit")
        );

        let text = start(&mut store, "abc")?.ok_or("no context")?;
        assert!(text.contains("continues as run 1"), "{text}");
        assert_eq!(store.run_for_session("abc")?.ok_or("no run")?.ended(), None);
        assert_eq!(store.runs()?.len(), 1);
        Ok(())
    }

    #[test]
    fn a_run_already_tied_to_an_intent_says_so_when_the_session_continues() -> TestResult {
        let mut store = SqliteStore::open_in_memory()?;
        start(&mut store, "abc")?;
        let intent = store.propose_intent(IntentKind::Feature, "t", "r", &Actor::person("Ada")?)?;
        let run = store.run_for_session("abc")?.ok_or("no run")?;
        store.assign_run(run.id(), intent.id(), None)?;
        let text = start(&mut store, "abc")?.ok_or("no context")?;
        assert_eq!(
            text,
            "Tramed: this session continues as run 1. It is working on intent 1."
        );
        Ok(())
    }

    #[test]
    fn input_without_a_session_id_records_nothing_and_does_not_fail() -> TestResult {
        let mut store = SqliteStore::open_in_memory()?;
        for input in [
            json!({}),
            json!({ "session_id": " " }),
            json!({ "session_id": 3 }),
            json!(null),
        ] {
            assert_eq!(session_start(&mut store, None, &input)?, None);
            session_end(&mut store, &input)?;
        }
        session_end(&mut store, &json!({ "session_id": "never-started" }))?;
        assert!(store.runs()?.is_empty());
        Ok(())
    }

    #[test]
    fn a_missing_reason_still_ends_the_run() -> TestResult {
        let mut store = SqliteStore::open_in_memory()?;
        start(&mut store, "abc")?;
        session_end(&mut store, &json!({ "session_id": "abc" }))?;
        assert_eq!(
            store.run_for_session("abc")?.ok_or("no run")?.ended(),
            Some("session ended")
        );
        Ok(())
    }
}
