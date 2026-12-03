//! The MCP server, driven the way a client drives it: lines in, lines out.

use serde_json::{Value, json};
use tramed_core::{
    Actor, CommitSha, CriterionId, IntentId, Level, ProofId, RepoPath, RunId, SqliteStore,
    StepDraft, Store, Verdict,
};
use tramed_mcp::{Repository, Session, serve, tools};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A repository described by hand: its current commit, its branch, and the
/// files with changes that are not committed.
#[derive(Default)]
struct FakeRepo {
    head: Option<CommitSha>,
    branch: Option<String>,
    uncommitted: Vec<RepoPath>,
}

impl Repository for FakeRepo {
    fn head(&self) -> Result<Option<CommitSha>, String> {
        Ok(self.head.clone())
    }

    fn branch(&self) -> Option<String> {
        self.branch.clone()
    }

    fn uncommitted(&self) -> Result<Vec<RepoPath>, String> {
        Ok(self.uncommitted.clone())
    }
}

fn sha(c: char) -> CommitSha {
    match CommitSha::parse(&c.to_string().repeat(40)) {
        Ok(sha) => sha,
        Err(e) => panic!("test commit: {e}"),
    }
}

struct Client {
    session: Session,
    store: SqliteStore,
    repo: FakeRepo,
    next_id: u64,
}

impl Client {
    /// A client that has completed the handshake as "claude-code".
    fn connected() -> Result<Self, Box<dyn std::error::Error>> {
        let mut client = Self {
            session: Session::new(),
            store: SqliteStore::open_in_memory()?,
            repo: FakeRepo::default(),
            next_id: 0,
        };
        client.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "claude-code", "version": "2.1.0" }
            }),
        )?;
        let silent =
            client.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        assert_eq!(silent, None);
        Ok(client)
    }

    fn send(&mut self, message: Value) -> Option<Value> {
        self.session.handle(message, &mut self.store, &self.repo)
    }

    fn request(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<Value, Box<dyn std::error::Error>> {
        self.next_id += 1;
        let id = self.next_id;
        let reply = self
            .send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .ok_or("a request must get a reply")?;
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["id"], id);
        Ok(reply)
    }

    /// Calls a tool and returns `(text, is_error)`.
    fn call(
        &mut self,
        name: &str,
        arguments: Value,
    ) -> Result<(String, bool), Box<dyn std::error::Error>> {
        let reply = self.request(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )?;
        let result = reply
            .get("result")
            .ok_or_else(|| format!("no result in {reply}"))?;
        let text = result["content"][0]["text"]
            .as_str()
            .ok_or("no text")?
            .to_owned();
        assert_eq!(result["content"][0]["type"], "text");
        Ok((text, result["isError"] == true))
    }

    fn ok(&mut self, name: &str, arguments: Value) -> Result<String, Box<dyn std::error::Error>> {
        let (text, is_error) = self.call(name, arguments)?;
        if is_error {
            return Err(format!("{name} was refused: {text}").into());
        }
        Ok(text)
    }

    fn refused(
        &mut self,
        name: &str,
        arguments: Value,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let (text, is_error) = self.call(name, arguments)?;
        if !is_error {
            return Err(format!("{name} should have been refused, got: {text}").into());
        }
        Ok(text)
    }
}

// --- Protocol -----------------------------------------------------------------

#[test]
fn initialize_answers_with_the_asked_version_tools_and_instructions() -> TestResult {
    let mut client = Client {
        session: Session::new(),
        store: SqliteStore::open_in_memory()?,
        repo: FakeRepo::default(),
        next_id: 0,
    };
    let reply = client.request(
        "initialize",
        json!({ "protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": { "name": "x", "version": "1" } }),
    )?;
    let result = &reply["result"];
    assert_eq!(result["protocolVersion"], "2024-11-05");
    assert_eq!(result["serverInfo"]["name"], "tramed");
    assert!(result["capabilities"]["tools"].is_object());
    assert!(
        result["instructions"]
            .as_str()
            .is_some_and(|s| s.contains("Only a person approves"))
    );
    Ok(())
}

#[test]
fn an_unknown_protocol_version_gets_the_latest_supported_one() -> TestResult {
    let mut client = Client {
        session: Session::new(),
        store: SqliteStore::open_in_memory()?,
        repo: FakeRepo::default(),
        next_id: 0,
    };
    let reply = client.request("initialize", json!({ "protocolVersion": "2099-01-01" }))?;
    assert_eq!(reply["result"]["protocolVersion"], "2025-11-25");
    Ok(())
}

#[test]
fn ping_is_answered_and_notifications_are_not() -> TestResult {
    let mut client = Client::connected()?;
    assert_eq!(client.request("ping", Value::Null)?["result"], json!({}));
    assert_eq!(
        client.send(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": {} })),
        None
    );
    Ok(())
}

#[test]
fn malformed_and_unknown_messages_get_json_rpc_errors() -> TestResult {
    let mut client = Client::connected()?;
    let unknown = client.request("resources/list", json!({}))?;
    assert_eq!(unknown["error"]["code"], -32601);

    let no_tool = client.request("tools/call", json!({ "name": "delete_everything" }))?;
    assert_eq!(no_tool["error"]["code"], -32602);

    let nameless = client.request("tools/call", json!({}))?;
    assert_eq!(nameless["error"]["code"], -32602);

    let garbage = client
        .session
        .handle_line("{not json", &mut client.store, &client.repo)
        .ok_or("no reply")?;
    let garbage: Value = serde_json::from_str(&garbage)?;
    assert_eq!(garbage["error"]["code"], -32700);
    assert_eq!(garbage["id"], Value::Null);

    let batch = client
        .send(json!([{ "jsonrpc": "2.0", "id": 1, "method": "ping" }]))
        .ok_or("no reply")?;
    assert_eq!(batch["error"]["code"], -32600);

    // A stray response from the client is ignored.
    assert_eq!(
        client.send(json!({ "jsonrpc": "2.0", "id": 9, "result": {} })),
        None
    );
    Ok(())
}

#[test]
fn every_listed_tool_has_a_name_a_description_and_an_object_schema() -> TestResult {
    let mut client = Client::connected()?;
    let reply = client.request("tools/list", json!({}))?;
    let listed = reply["result"]["tools"].as_array().ok_or("no tools")?;
    let names: Vec<_> = listed.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(
        names,
        [
            "read_memory",
            "create_intent",
            "propose_criteria",
            "file_signal",
            "record_decision",
            "start_run",
            "attach_proof"
        ]
    );
    for tool in listed {
        assert!(
            tool["description"].as_str().is_some_and(|d| d.len() > 20),
            "{tool}"
        );
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        assert!(tools::exists(tool["name"].as_str().ok_or("name")?));
    }
    assert!(
        !names.iter().any(|n| n.contains("approve")),
        "no tool may approve an intent"
    );
    Ok(())
}

#[test]
fn the_stdio_loop_writes_one_json_line_per_request_and_nothing_else() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"claude-code"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"file_signal","arguments":{"summary":"flaky test"}}}"#,
        "\n",
    );
    let mut output = Vec::new();
    serve(
        input.as_bytes(),
        &mut output,
        &mut store,
        &FakeRepo::default(),
    )?;
    let text = String::from_utf8(output)?;
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    for (line, id) in lines.iter().zip([1, 2]) {
        let value: Value = serde_json::from_str(line)?;
        assert_eq!(value["id"], id);
    }
    assert_eq!(store.signals()?.len(), 1);
    Ok(())
}

// --- Tools ----------------------------------------------------------------------

#[test]
fn an_agent_creates_an_intent_that_stays_pending_and_is_recorded_as_an_agent() -> TestResult {
    let mut client = Client::connected()?;
    let text = client.ok(
        "create_intent",
        json!({
            "title": "List intents",
            "reason": "People need to see what is planned",
            "criteria": ["Lists every intent", "Shows approval state"]
        }),
    )?;
    assert!(
        text.starts_with("Proposed intent 1: List intents. It has 2 criteria."),
        "{text}"
    );
    assert!(text.contains("tramed intent approve 1"), "{text}");

    let intent = client.store.intent(IntentId::new(1))?;
    assert!(!intent.is_approved());
    assert_eq!(intent.proposed_by(), &Actor::agent("claude-code")?);
    assert_eq!(intent.criteria().len(), 2);
    assert_eq!(
        intent.criteria()[1].proposed_by(),
        &Actor::agent("claude-code")?
    );
    Ok(())
}

#[test]
fn a_fix_can_be_created_and_a_wrong_kind_is_refused() -> TestResult {
    let mut client = Client::connected()?;
    client.ok(
        "create_intent",
        json!({ "title": "Fix crash", "reason": "It crashes", "kind": "fix" }),
    )?;
    assert_eq!(
        client.store.intent(IntentId::new(1))?.kind(),
        tramed_core::IntentKind::Fix
    );

    client.ok(
        "create_intent",
        json!({ "title": "Rename helpers", "reason": "Clearer names", "kind": "chore" }),
    )?;
    assert_eq!(
        client.store.intent(IntentId::new(2))?.kind(),
        tramed_core::IntentKind::Chore
    );

    let text = client.refused(
        "create_intent",
        json!({ "title": "t", "reason": "r", "kind": "epic" }),
    )?;
    assert!(text.contains("\"feature\", \"fix\" or \"chore\""), "{text}");
    assert_eq!(client.store.intents()?.len(), 2);
    Ok(())
}

#[test]
fn a_refused_create_intent_stores_nothing() -> TestResult {
    let mut client = Client::connected()?;
    for arguments in [
        json!({ "reason": "r" }),
        json!({ "title": "  ", "reason": "r" }),
        json!({ "title": "t", "reason": 3 }),
        json!({ "title": "t", "reason": "r", "criteria": ["ok", " "] }),
        json!({ "title": "t", "reason": "r", "criteria": "not a list" }),
    ] {
        client.refused("create_intent", arguments)?;
    }
    assert!(client.store.intents()?.is_empty());
    Ok(())
}

#[test]
fn criteria_added_to_an_approved_intent_make_it_pending_and_say_so() -> TestResult {
    let mut client = Client::connected()?;
    client.ok(
        "create_intent",
        json!({ "title": "t", "reason": "r", "criteria": ["a"] }),
    )?;
    client
        .store
        .approve_intent(IntentId::new(1), &Actor::person("Ada")?)?;

    let text = client.ok(
        "propose_criteria",
        json!({ "intent": 1, "criteria": ["b", "c"] }),
    )?;
    assert!(text.starts_with("Added 2 criteria to intent 1."), "{text}");
    assert!(text.contains("pending again"), "{text}");
    let intent = client.store.intent(IntentId::new(1))?;
    assert!(!intent.is_approved());
    assert_eq!(intent.criteria().len(), 3);
    Ok(())
}

#[test]
fn propose_criteria_is_refused_for_bad_input_or_an_unknown_intent() -> TestResult {
    let mut client = Client::connected()?;
    client.ok("create_intent", json!({ "title": "t", "reason": "r" }))?;
    let unknown = client.refused(
        "propose_criteria",
        json!({ "intent": 9, "criteria": ["a"] }),
    )?;
    assert_eq!(unknown, "no intent with id 9");
    client.refused("propose_criteria", json!({ "intent": 1, "criteria": [] }))?;
    client.refused("propose_criteria", json!({ "intent": 1 }))?;
    client.refused(
        "propose_criteria",
        json!({ "intent": "1", "criteria": ["a"] }),
    )?;
    client.refused(
        "propose_criteria",
        json!({ "intent": 1, "criteria": ["a", ""] }),
    )?;
    assert!(client.store.intent(IntentId::new(1))?.criteria().is_empty());
    Ok(())
}

#[test]
fn signals_and_decisions_are_recorded_with_the_agent_as_author() -> TestResult {
    let mut client = Client::connected()?;
    assert_eq!(
        client.ok(
            "file_signal",
            json!({ "summary": "init panics without git" })
        )?,
        "Filed signal 1."
    );
    let text = client.ok(
        "record_decision",
        json!({ "title": "Storage", "choice": "SQLite", "reason": "Several writers" }),
    )?;
    assert_eq!(text, "Recorded decision 1: Storage.");
    assert_eq!(
        client.store.signals()?[0].source(),
        &Actor::agent("claude-code")?
    );
    assert_eq!(
        client.store.decisions()?[0].author(),
        &Actor::agent("claude-code")?
    );

    client.refused("file_signal", json!({}))?;
    client.refused("record_decision", json!({ "title": "t", "choice": "c" }))?;
    assert_eq!(client.store.signals()?.len(), 1);
    assert_eq!(client.store.decisions()?.len(), 1);
    Ok(())
}

#[test]
fn memory_is_empty_at_first_then_shows_everything_in_plain_words() -> TestResult {
    let mut client = Client::connected()?;
    assert!(
        client
            .ok("read_memory", json!({}))?
            .contains("memory is empty")
    );

    client.ok(
        "create_intent",
        json!({ "title": "List intents", "reason": "Visibility", "criteria": ["Lists every intent"] }),
    )?;
    client
        .store
        .approve_intent(IntentId::new(1), &Actor::person("Ada")?)?;
    client.ok(
        "create_intent",
        json!({ "title": "Fix crash", "reason": "It crashes", "kind": "fix" }),
    )?;
    client.ok(
        "record_decision",
        json!({ "title": "Storage", "choice": "SQLite.", "reason": "Several writers." }),
    )?;
    client.ok("file_signal", json!({ "summary": "flaky test" }))?;

    let memory = client.ok("read_memory", json!({}))?;
    for expected in [
        "## Intent 1: List intents (feature, approved by Ada)",
        "Why: Visibility",
        "Proposed by: claude-code (agent)",
        "- Criterion 1: Lists every intent",
        "## Intent 2: Fix crash (fix, needs a person's approval)",
        "No criteria yet.",
        "- Decision 1: Storage. Chosen: SQLite. Why: Several writers. (by claude-code (agent))",
        "- Signal 1: flaky test (from claude-code (agent))",
    ] {
        assert!(
            memory.contains(expected),
            "missing {expected:?} in:\n{memory}"
        );
    }
    Ok(())
}

#[test]
fn a_client_without_a_name_is_still_recorded_as_an_agent() -> TestResult {
    let mut client = Client {
        session: Session::new(),
        store: SqliteStore::open_in_memory()?,
        repo: FakeRepo::default(),
        next_id: 0,
    };
    client.request("initialize", json!({ "protocolVersion": "2025-06-18" }))?;
    client.ok("file_signal", json!({ "summary": "s" }))?;
    let source = client.store.signals()?[0].source().clone();
    assert!(!source.is_person());
    assert_eq!(source, Actor::agent("agent")?);
    Ok(())
}

// --- Runs and proofs --------------------------------------------------------------

/// A connected client with one approved intent that has two criteria, in a
/// repository at commit `a` on branch `feat/x`.
fn working_client() -> Result<Client, Box<dyn std::error::Error>> {
    let mut client = Client::connected()?;
    client.repo.head = Some(sha('a'));
    client.repo.branch = Some("feat/x".into());
    client.ok(
        "create_intent",
        json!({ "title": "List intents", "reason": "Visibility", "criteria": ["Lists every intent", "Shows approval"] }),
    )?;
    client
        .store
        .approve_intent(IntentId::new(1), &Actor::person("Ada")?)?;
    Ok(client)
}

fn proof_args(extra: Value) -> Value {
    let mut args = json!({
        "criterion": 1,
        "verdict": "done",
        "evidence": "test",
        "detail": "intent::tests::lists_every_intent",
        "covers": ["crates/cli"]
    });
    if let (Some(args), Some(extra)) = (args.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            args.insert(key.clone(), value.clone());
        }
    }
    args
}

#[test]
fn a_test_proof_is_told_when_it_names_no_test_ci_can_find() -> TestResult {
    let hint = "It names no test that CI can find";
    let mut client = working_client()?;
    // A command is not a name.
    let command = json!({ "detail": "cargo test -p tramed-cli list" });
    let text = client.ok("attach_proof", proof_args(command))?;
    assert!(text.contains(hint), "{text}");
    // Names, as the test tool prints them.
    let named = json!({ "detail": "store::tests::kept, store::tests::read_back" });
    let text = client.ok("attach_proof", proof_args(named))?;
    assert!(!text.contains(hint), "{text}");
    // A proof that is not a test has no test to name.
    let claim = json!({ "evidence": "claim", "detail": "I checked" });
    let text = client.ok("attach_proof", proof_args(claim))?;
    assert!(!text.contains(hint), "{text}");
    Ok(())
}

#[test]
fn start_run_records_a_run_by_the_agent_on_the_current_branch() -> TestResult {
    let mut client = working_client()?;
    let text = client.ok("start_run", json!({ "intent": 1 }))?;
    assert!(text.starts_with("Run 1 is working on intent 1."), "{text}");
    let run = client.store.run(RunId::new(1))?;
    assert_eq!(run.author(), &Actor::agent("claude-code")?);
    assert_eq!(run.intent(), Some(IntentId::new(1)));
    assert_eq!(run.branch(), Some("feat/x"));
    Ok(())
}

#[test]
fn start_run_reuses_the_run_already_recorded_for_the_session() -> TestResult {
    let mut client = working_client()?;
    // What the session-start hook will do: record the run before any tool call.
    let hooked = client.store.start_run(
        &Actor::agent("claude-code")?,
        Some("feat/x"),
        Some("session-1"),
    )?;
    let plan = client.store.write_plan(
        IntentId::new(1),
        &Actor::person("Ada")?,
        &[StepDraft {
            title: "build".into(),
            depends_on: vec![],
        }],
    )?;
    let step = plan.steps()[0].id().get();

    let text = client.ok(
        "start_run",
        json!({ "intent": 1, "run": hooked.id().get(), "step": step }),
    )?;
    assert!(
        text.starts_with(&format!("Run 1 is working on intent 1, step {step}.")),
        "{text}"
    );
    assert_eq!(client.store.runs()?.len(), 1, "no second run");
    let run = client.store.run(hooked.id())?;
    assert_eq!(run.session(), Some("session-1"));
    assert_eq!(run.step().map(|s| s.get()), Some(step));
    Ok(())
}

#[test]
fn a_refused_start_run_records_no_run() -> TestResult {
    let mut client = working_client()?;
    assert_eq!(
        client.refused("start_run", json!({ "intent": 9 }))?,
        "no intent with id 9"
    );
    client.refused("start_run", json!({}))?;
    client.refused("start_run", json!({ "intent": 1, "step": "two" }))?;
    assert_eq!(
        client.refused("start_run", json!({ "intent": 1, "run": 7 }))?,
        "no run with id 7"
    );
    assert!(client.store.runs()?.is_empty());
    Ok(())
}

#[test]
fn a_proof_is_tied_to_the_current_commit_and_tramed_sets_the_level() -> TestResult {
    let mut client = working_client()?;
    let text = client.ok("attach_proof", proof_args(json!({})))?;
    assert_eq!(
        text,
        "Attached proof 1 to criterion 1 at commit aaaaaaa: Done · Tested."
    );

    let proof = client.store.proof(ProofId::new(1))?;
    assert_eq!(proof.commit(), &sha('a'));
    assert_eq!(proof.level(), Level::T2);
    assert_eq!(proof.verdict(), Verdict::Established);
    assert_eq!(proof.author(), &Actor::agent("claude-code")?);
    assert_eq!(proof.covers(), [RepoPath::parse("crates/cli")?]);
    Ok(())
}

#[test]
fn the_agent_cannot_choose_the_level() -> TestResult {
    let mut client = working_client()?;
    // An extra "level" argument changes nothing: the evidence decides.
    let text = client.ok(
        "attach_proof",
        proof_args(json!({ "evidence": "claim", "detail": "it works", "level": "double_checked" })),
    )?;
    assert!(text.ends_with("Done · Claimed."), "{text}");
    assert_eq!(client.store.proof(ProofId::new(1))?.level(), Level::T0);

    let listed = tools::definitions();
    let schema = listed
        .as_array()
        .and_then(|tools| tools.iter().find(|t| t["name"] == "attach_proof"))
        .ok_or("attach_proof is not listed")?;
    assert!(schema["inputSchema"]["properties"].get("level").is_none());
    Ok(())
}

#[test]
fn each_kind_of_evidence_gets_its_level_and_fix_only_applies_to_a_fix() -> TestResult {
    let mut client = working_client()?;
    let code = client.ok(
        "attach_proof",
        proof_args(json!({ "evidence": "code", "detail": "the loop lists all", "location": "crates/cli/src/intent.rs:120" })),
    )?;
    assert!(code.ends_with("Done · Explained."), "{code}");
    client.refused("attach_proof", proof_args(json!({ "evidence": "code" })))?;

    let on_feature = client.refused("attach_proof", proof_args(json!({ "evidence": "fix" })))?;
    assert!(
        on_feature.contains("only applies to a bug fix"),
        "{on_feature}"
    );

    client.ok("create_intent", json!({ "title": "Fix crash", "reason": "It crashes", "kind": "fix", "criteria": ["No crash"] }))?;
    let fixed = client.ok(
        "attach_proof",
        proof_args(json!({ "criterion": 3, "evidence": "fix" })),
    )?;
    assert!(fixed.ends_with("Done · Fix confirmed."), "{fixed}");
    Ok(())
}

#[test]
fn a_proof_is_refused_without_a_commit_or_with_uncommitted_covered_files() -> TestResult {
    let mut client = working_client()?;

    client.repo.head = None;
    let no_commit = client.refused("attach_proof", proof_args(json!({})))?;
    assert!(no_commit.contains("There is no commit yet"), "{no_commit}");

    client.repo.head = Some(sha('a'));
    client.repo.uncommitted = vec![
        RepoPath::parse("crates/cli/src/main.rs")?,
        RepoPath::parse("notes.txt")?,
    ];
    let dirty = client.refused("attach_proof", proof_args(json!({})))?;
    assert!(
        dirty.contains("not committed: crates/cli/src/main.rs."),
        "{dirty}"
    );

    // Uncommitted files elsewhere do not block a proof that names its files...
    client.repo.uncommitted = vec![RepoPath::parse("notes.txt")?];
    client.ok("attach_proof", proof_args(json!({})))?;
    // ...but they block one that names none, since it depends on everything.
    let unscoped = client.refused("attach_proof", proof_args(json!({ "covers": [] })))?;
    assert!(unscoped.contains("notes.txt"), "{unscoped}");

    assert_eq!(client.store.proofs_for(CriterionId::new(1))?.len(), 1);
    Ok(())
}

#[test]
fn a_proof_without_files_is_accepted_with_a_warning() -> TestResult {
    let mut client = working_client()?;
    let text = client.ok("attach_proof", proof_args(json!({ "covers": [] })))?;
    assert!(
        text.contains("It names no files: name the ones it depends on"),
        "{text}"
    );
    Ok(())
}

#[test]
fn a_refused_proof_stores_nothing() -> TestResult {
    let mut client = working_client()?;
    for (extra, expected) in [
        (json!({ "criterion": 99 }), "no criterion with id 99"),
        (json!({ "verdict": "perfect" }), "`verdict` must be"),
        (json!({ "evidence": "vibes" }), "`evidence` must be"),
        (json!({ "detail": " " }), "must not be empty"),
        (
            json!({ "covers": ["../outside"] }),
            "not a path inside the repository",
        ),
        (
            json!({ "covers": ["/etc/passwd"] }),
            "not a path inside the repository",
        ),
    ] {
        let text = client.refused("attach_proof", proof_args(extra))?;
        assert!(text.contains(expected), "expected {expected:?} in {text:?}");
    }
    client.refused(
        "attach_proof",
        json!({ "verdict": "done", "evidence": "test", "detail": "t" }),
    )?;
    assert!(client.store.proofs_for(CriterionId::new(1))?.is_empty());
    Ok(())
}

#[test]
fn memory_shows_each_criterions_state_and_the_commit_of_its_proof() -> TestResult {
    let mut client = working_client()?;
    client.ok("attach_proof", proof_args(json!({})))?;
    client.ok(
        "attach_proof",
        proof_args(json!({ "criterion": 2, "verdict": "broken" })),
    )?;

    let memory = client.ok("read_memory", json!({}))?;
    assert!(
        memory.contains("- Criterion 1: Lists every intent [Done · Tested at aaaaaaa, just now]"),
        "{memory}"
    );
    assert!(
        memory.contains(
            "- Criterion 2: Shows approval [Broken · Tested at aaaaaaa, just now · A failing case is confirmed.]"
        ),
        "{memory}"
    );

    // The state comes from the proofs alone: it is the same from another
    // commit, and where there is no commit at all.
    client.repo.head = Some(sha('b'));
    assert_eq!(client.ok("read_memory", json!({}))?, memory);
    client.repo.head = None;
    assert_eq!(client.ok("read_memory", json!({}))?, memory);
    Ok(())
}
