//! The MCP server, driven the way a client drives it: lines in, lines out.

use serde_json::{Value, json};
use trame_core::{Actor, IntentId, SqliteStore, Store};
use trame_mcp::{Session, serve, tools};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Client {
    session: Session,
    store: SqliteStore,
    next_id: u64,
}

impl Client {
    /// A client that has completed the handshake as "claude-code".
    fn connected() -> Result<Self, Box<dyn std::error::Error>> {
        let mut client = Self {
            session: Session::new(),
            store: SqliteStore::open_in_memory()?,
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
        self.session.handle(message, &mut self.store)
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
        next_id: 0,
    };
    let reply = client.request(
        "initialize",
        json!({ "protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": { "name": "x", "version": "1" } }),
    )?;
    let result = &reply["result"];
    assert_eq!(result["protocolVersion"], "2024-11-05");
    assert_eq!(result["serverInfo"]["name"], "trame");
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
        .handle_line("{not json", &mut client.store)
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
            "record_decision"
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
    serve(input.as_bytes(), &mut output, &mut store)?;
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
    assert!(text.contains("trame intent approve 1"), "{text}");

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
        trame_core::IntentKind::Fix
    );

    let text = client.refused(
        "create_intent",
        json!({ "title": "t", "reason": "r", "kind": "chore" }),
    )?;
    assert!(text.contains("\"feature\" or \"fix\""), "{text}");
    assert_eq!(client.store.intents()?.len(), 1);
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
        next_id: 0,
    };
    client.request("initialize", json!({ "protocolVersion": "2025-06-18" }))?;
    client.ok("file_signal", json!({ "summary": "s" }))?;
    let source = client.store.signals()?[0].source().clone();
    assert!(!source.is_person());
    assert_eq!(source, Actor::agent("agent")?);
    Ok(())
}
