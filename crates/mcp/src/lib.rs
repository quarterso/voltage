//! The MCP layer every Quarter app shares.
//!
//! A tool registry and a minimal JSON-RPC 2.0 server over stdio (one JSON message
//! per line), enough for MCP clients: `initialize`, `ping`, `tools/list`,
//! `tools/call`, and the `notifications/initialized` notification.
//!
//! Read tools are on by default. Write tools are off by default, and when on they
//! never act: they return a plan, and a person approves it in the app. Agents read
//! freely and propose; people decide.
//!
//! The real read tools are in [`tools`]: `compare_files` runs the `quarter` CLI
//! through [`quarter_engine::process::Found`], and `describe_file` reads a
//! CSV natively (rows, columns, guessed kinds; no values).

pub mod csv;
pub mod server;
pub mod tools;

pub use server::{Server, PROTOCOL_VERSION};
pub use tools::{engine_tools, Confine};

use quarter_engine::ExitCode;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Read,
    Write,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub access: Access,
    pub enabled: bool,
    /// It answers, and it also saves something new. It never changes a file.
    pub adds: bool,
    /// JSON Schema for the arguments (MCP `inputSchema`).
    pub input_schema: Value,
}

/// What a tool call gives back.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolResult {
    /// A read tool's answer.
    Output { value: Value },
    /// A write tool's answer: what it would do. Nothing was changed.
    /// Maps to exit code 4 (a plan is shown).
    Plan { tool: String, args: Value, needs_human_approval: bool },
}

impl ToolResult {
    /// 0 for an answer, 4 for a plan (nothing was changed).
    pub fn exit_code(&self) -> ExitCode {
        match self {
            ToolResult::Output { .. } => ExitCode::Fine,
            ToolResult::Plan { .. } => ExitCode::Plan,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    UnknownTool(String),
    Disabled(String),
    /// The tool ran and failed (bad arguments, file not readable, engine missing).
    Failed(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::UnknownTool(n) => write!(f, "unknown tool: {n}"),
            CallError::Disabled(n) => write!(f, "tool is off: {n}"),
            CallError::Failed(m) => write!(f, "{m}"),
        }
    }
}

/// A read tool's body. An `Err` is a tool error the agent sees (`isError: true`).
pub type ReadHandler = Box<dyn Fn(&Value) -> Result<Value, String> + Send + Sync>;

#[derive(Default)]
pub struct Registry {
    tools: Vec<(Tool, Option<ReadHandler>)>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// A read tool. On by default.
    pub fn add_read(
        &mut self,
        name: &str,
        description: &str,
        input_schema: Value,
        handler: impl Fn(&Value) -> Result<Value, String> + Send + Sync + 'static,
    ) {
        self.tools.push((
            Tool {
                name: name.into(),
                description: description.into(),
                access: Access::Read,
                enabled: true,
                adds: false,
                input_schema,
            },
            Some(Box::new(handler)),
        ));
    }

    /// Says that a tool with an answer also adds something, such as a checkpoint. It is then not announced as
    /// read only, so a client can ask its person first.
    pub fn mark_adds(&mut self, name: &str) {
        if let Some((t, _)) = self.tools.iter_mut().find(|(t, _)| t.name == name) {
            t.adds = true;
        }
    }

    /// A write tool. Off by default; when on, it still only returns a plan.
    pub fn add_write(&mut self, name: &str, description: &str, input_schema: Value) {
        self.tools.push((
            Tool {
                name: name.into(),
                description: description.into(),
                access: Access::Write,
                enabled: false,
                adds: false,
                input_schema,
            },
            None,
        ));
    }

    pub fn set_enabled(&mut self, name: &str, on: bool) -> bool {
        match self.tools.iter_mut().find(|(t, _)| t.name == name) {
            Some((t, _)) => {
                t.enabled = on;
                true
            }
            None => false,
        }
    }

    /// Turn on every write tool (they still only return plans).
    pub fn enable_writes(&mut self) {
        for (t, _) in self.tools.iter_mut() {
            if t.access == Access::Write {
                t.enabled = true;
            }
        }
    }

    /// The tools an agent sees in `tools/list`.
    pub fn listed(&self) -> Vec<&Tool> {
        self.tools.iter().filter(|(t, _)| t.enabled).map(|(t, _)| t).collect()
    }

    pub fn call(&self, name: &str, args: Value) -> Result<ToolResult, CallError> {
        let (tool, handler) = self
            .tools
            .iter()
            .find(|(t, _)| t.name == name)
            .ok_or_else(|| CallError::UnknownTool(name.into()))?;
        if !tool.enabled {
            return Err(CallError::Disabled(name.into()));
        }
        match (tool.access, handler) {
            (Access::Read, Some(h)) => {
                h(&args).map(|value| ToolResult::Output { value }).map_err(CallError::Failed)
            }
            _ => Ok(ToolResult::Plan { tool: name.into(), args, needs_human_approval: true }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reg() -> Registry {
        engine_tools(Default::default(), Confine::default())
    }

    #[test]
    fn reads_are_listed_and_writes_are_not() {
        let r = reg();
        let names: Vec<_> = r.listed().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["compare_files", "describe_file"]);
    }

    #[test]
    fn write_tool_is_off_by_default() {
        assert_eq!(
            reg().call("restore_checkpoint", json!({})),
            Err(CallError::Disabled("restore_checkpoint".into()))
        );
    }

    #[test]
    fn write_tool_when_on_only_returns_a_plan() {
        let mut r = reg();
        r.enable_writes();
        let out = r.call("restore_checkpoint", json!({"id": "c1"})).unwrap();
        assert_eq!(
            out,
            ToolResult::Plan {
                tool: "restore_checkpoint".into(),
                args: json!({"id": "c1"}),
                needs_human_approval: true
            }
        );
        assert_eq!(out.exit_code(), ExitCode::Plan);
        assert_eq!(serde_json::to_value(&out).unwrap()["type"], "plan");
    }

    #[test]
    fn unknown_tool() {
        assert_eq!(reg().call("rm_rf", json!({})), Err(CallError::UnknownTool("rm_rf".into())));
    }

    #[test]
    fn bad_args_are_a_tool_failure() {
        assert!(matches!(reg().call("compare_files", json!({"a": 1})), Err(CallError::Failed(_))));
    }
}
