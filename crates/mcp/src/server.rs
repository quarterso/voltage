//! A minimal JSON-RPC 2.0 server for MCP over stdio: one JSON message per line in,
//! one per line out. Notifications get no reply. Batches are not supported (MCP
//! dropped them); a JSON array gets an invalid-request error.

use std::io::{BufRead, Write};

use serde_json::{json, Value};

use crate::{CallError, Registry, ToolResult};

/// The MCP protocol version this server speaks.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

pub struct Server {
    pub registry: Registry,
    pub name: String,
    pub version: String,
}

fn error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

fn ok(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

impl Server {
    pub fn new(registry: Registry) -> Self {
        Server { registry, name: "quarter-mcp".into(), version: env!("CARGO_PKG_VERSION").into() }
    }

    /// Answer one line. `None` for a notification (or a blank line).
    pub fn handle_line(&self, line: &str) -> Option<Value> {
        if line.trim().is_empty() {
            return None;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(msg) => self.handle(&msg),
            Err(e) => Some(error(Value::Null, PARSE_ERROR, format!("parse error: {e}"))),
        }
    }

    /// Answer one message. `None` for a notification or a response from the client.
    pub fn handle(&self, msg: &Value) -> Option<Value> {
        let Some(obj) = msg.as_object() else {
            return Some(error(Value::Null, INVALID_REQUEST, "a message must be one JSON object"));
        };
        let id = obj.get("id").cloned();
        let method = obj.get("method").and_then(Value::as_str);
        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Some(error(id.unwrap_or(Value::Null), INVALID_REQUEST, "jsonrpc must be \"2.0\""));
        }
        let Some(method) = method else {
            // A response to something we never sent, or junk with an id.
            return if obj.contains_key("result") || obj.contains_key("error") {
                None
            } else {
                Some(error(id.unwrap_or(Value::Null), INVALID_REQUEST, "missing method"))
            };
        };
        let Some(id) = id else {
            // Notification: notifications/initialized, notifications/cancelled, ...
            return None;
        };
        if !(id.is_string() || id.is_number()) {
            return Some(error(Value::Null, INVALID_REQUEST, "id must be a string or a number"));
        }
        let params = obj.get("params").cloned().unwrap_or(Value::Null);
        Some(match method {
            "initialize" => ok(
                id,
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": self.name, "version": self.version},
                    "instructions": "Quarter read tools. They read files and never change them. \
                        Write tools only return a plan that a person approves in the app."
                }),
            ),
            "ping" => ok(id, json!({})),
            "tools/list" => ok(id, json!({"tools": self.list()})),
            "tools/call" => self.call(id, &params),
            other => error(id, METHOD_NOT_FOUND, format!("method not found: {other}")),
        })
    }

    fn list(&self) -> Vec<Value> {
        self.registry
            .listed()
            .into_iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "inputSchema": t.input_schema,
                    "annotations": {
                        "readOnlyHint": (t.access == crate::Access::Read) && !t.adds,
                        "destructiveHint": false,
                        "openWorldHint": false
                    }
                })
            })
            .collect()
    }

    fn call(&self, id: Value, params: &Value) -> Value {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return error(id, INVALID_PARAMS, "tools/call needs params.name");
        };
        let args = match params.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(a @ Value::Object(_)) => a.clone(),
            Some(_) => return error(id, INVALID_PARAMS, "params.arguments must be an object"),
        };
        match self.registry.call(name, args) {
            Ok(ToolResult::Output { value }) => ok(id, tool_content(&value, false)),
            Ok(plan @ ToolResult::Plan { .. }) => {
                let value = serde_json::to_value(&plan).unwrap_or(Value::Null);
                ok(id, tool_content(&value, false))
            }
            Err(CallError::Failed(m)) => ok(
                id,
                json!({"content": [{"type": "text", "text": m}], "isError": true}),
            ),
            Err(e @ (CallError::UnknownTool(_) | CallError::Disabled(_))) => {
                error(id, INVALID_PARAMS, e.to_string())
            }
        }
    }

    /// Read newline-delimited messages from `input` until it closes; write replies.
    pub fn serve<R: BufRead, W: Write>(&self, input: R, mut output: W) -> std::io::Result<()> {
        for line in input.lines() {
            let line = line?;
            if let Some(reply) = self.handle_line(&line) {
                serde_json::to_writer(&mut output, &reply)?;
                output.write_all(b"\n")?;
                output.flush()?;
            }
        }
        Ok(())
    }
}

/// A tool result in MCP shape: text for older clients, structured JSON for new ones.
fn tool_content(value: &Value, is_error: bool) -> Value {
    let text = serde_json::to_string_pretty(value).unwrap_or_default();
    let mut r = json!({"content": [{"type": "text", "text": text}], "isError": is_error});
    if value.is_object() {
        r["structuredContent"] = value.clone();
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine_tools, Confine};

    fn server() -> Server {
        Server::new(engine_tools(Default::default(), Confine::default()))
    }

    #[test]
    fn notifications_get_no_reply() {
        assert!(server().handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
    }

    #[test]
    fn parse_error_has_null_id() {
        let r = server().handle_line("{nope").unwrap();
        assert_eq!(r["error"]["code"], PARSE_ERROR);
        assert!(r["id"].is_null());
    }

    #[test]
    fn unknown_method() {
        let r = server().handle_line(r#"{"jsonrpc":"2.0","id":7,"method":"resources/list"}"#).unwrap();
        assert_eq!(r["id"], 7);
        assert_eq!(r["error"]["code"], METHOD_NOT_FOUND);
    }

    #[test]
    fn hidden_write_tool_is_invalid_params() {
        let r = server()
            .handle_line(r#"{"jsonrpc":"2.0","id":"x","method":"tools/call","params":{"name":"restore_checkpoint","arguments":{"id":"c1"}}}"#)
            .unwrap();
        assert_eq!(r["error"]["code"], INVALID_PARAMS);
    }

    #[test]
    fn enabled_write_tool_returns_a_plan() {
        let mut reg = engine_tools(Default::default(), Confine::default());
        reg.enable_writes();
        let r = Server::new(reg)
            .handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"restore_checkpoint","arguments":{"id":"c1"}}}"#)
            .unwrap();
        assert_eq!(r["result"]["structuredContent"]["type"], "plan");
        assert_eq!(r["result"]["structuredContent"]["needs_human_approval"], true);
        assert_eq!(r["result"]["isError"], false);
    }
}
