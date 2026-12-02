//! The MCP messages Tramed answers: `initialize`, `ping`, `tools/list` and
//! `tools/call`, as JSON-RPC 2.0.

use serde_json::{Value, json};
use tramed_core::{Actor, Store};

use crate::{Repository, tools};

/// Protocol revisions this server speaks. The last one is offered when the
/// client asks for a revision that is not listed.
const SUPPORTED_VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

const INSTRUCTIONS: &str = "\
Tramed connects what was meant to what was shipped. An intent is a feature or \
fix with its reason and checkable criteria. Only a person approves an intent: \
never try to approve one yourself; ask the person to run `tramed intent approve \
<id>` in a terminal. Call read_memory at the start of a task to see intents, \
criteria and past decisions. File a signal when you notice something that \
could become work but is outside your current task. When you start work on an \
intent, call start_run. When a criterion is satisfied and the work is committed, \
call attach_proof for it, naming the files it depends on.";

/// One client connection.
#[derive(Debug)]
pub struct Session {
    /// Who the client says it is. Declared, not verified.
    agent: Option<Actor>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

impl Session {
    /// A connection that has not been initialised yet.
    pub fn new() -> Self {
        Self { agent: None }
    }

    /// The acting agent. Before `initialize`, or if the client gave no
    /// usable name, a generic one.
    fn agent(&self) -> Option<Actor> {
        self.agent.clone().or_else(|| Actor::agent("agent").ok())
    }

    /// Handles one line of input. Returns the line to send back, if any.
    pub fn handle_line(
        &mut self,
        line: &str,
        store: &mut dyn Store,
        repo: &dyn Repository,
    ) -> Option<String> {
        let reply = match serde_json::from_str::<Value>(line) {
            Ok(message) => self.handle(message, store, repo),
            Err(_) => Some(error(
                Value::Null,
                PARSE_ERROR,
                "the message is not valid JSON",
            )),
        };
        reply.map(|value| value.to_string())
    }

    /// Handles one message. Notifications get no reply.
    pub fn handle(
        &mut self,
        message: Value,
        store: &mut dyn Store,
        repo: &dyn Repository,
    ) -> Option<Value> {
        let Some(object) = message.as_object() else {
            return Some(error(
                Value::Null,
                INVALID_REQUEST,
                "expected one JSON-RPC message; batches are not supported",
            ));
        };
        let id = object.get("id").cloned();
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            // A response to something we never asked, or garbage with an id.
            return id
                .filter(|_| !object.contains_key("result") && !object.contains_key("error"))
                .map(|id| error(id, INVALID_REQUEST, "the message has no method"));
        };
        // No id: a notification. Nothing to answer, whatever it is.
        let id = id?;
        let params = object.get("params").cloned().unwrap_or(Value::Null);

        Some(match method {
            "initialize" => result(id, self.initialize(&params)),
            "ping" => result(id, json!({})),
            "tools/list" => result(id, json!({ "tools": tools::definitions() })),
            "tools/call" => self.call_tool(id, &params, store, repo),
            other => error(id, METHOD_NOT_FOUND, &format!("unknown method `{other}`")),
        })
    }

    fn initialize(&mut self, params: &Value) -> Value {
        let latest = SUPPORTED_VERSIONS[SUPPORTED_VERSIONS.len() - 1];
        let version = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .filter(|asked| SUPPORTED_VERSIONS.contains(asked))
            .unwrap_or(latest);
        self.agent = params
            .pointer("/clientInfo/name")
            .and_then(Value::as_str)
            .and_then(|name| Actor::agent(name).ok());
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "tramed", "version": env!("CARGO_PKG_VERSION") },
            "instructions": INSTRUCTIONS,
        })
    }

    fn call_tool(
        &self,
        id: Value,
        params: &Value,
        store: &mut dyn Store,
        repo: &dyn Repository,
    ) -> Value {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return error(id, INVALID_PARAMS, "tools/call needs the tool's name");
        };
        if !tools::exists(name) {
            return error(id, INVALID_PARAMS, &format!("unknown tool `{name}`"));
        }
        let Some(agent) = self.agent() else {
            return error(id, INVALID_REQUEST, "the client has no usable name");
        };
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        // A refused or failed call is a normal result marked as an error, so
        // the model reads the reason and can correct itself.
        let (text, is_error) = match tools::call(name, &arguments, &agent, store, repo) {
            Ok(text) => (text, false),
            Err(reason) => (reason, true),
        };
        result(
            id,
            json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }),
        )
    }
}
