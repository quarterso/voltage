//! The engine tools every app exposes over MCP.
//!
//! - `compare_files` (read): runs `quarter diff A B --key K --format json` through
//!   [`Found`] and returns the verdict, the exit code and the report.
//! - `describe_file` (read, native): rows, columns and guessed kinds for a CSV or TSV.
//! - `restore_checkpoint` (write): off by default; when on it returns a plan only.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use quarter_engine::process::{CompareOutcome, Found};
use quarter_engine::{CompareRequest, ExitCode, Report};
use serde_json::{json, Value};

use crate::{csv, Registry};

/// Where file tools may read. `None` allows any path the process can read.
#[derive(Debug, Clone, Default)]
pub struct Confine {
    pub root: Option<PathBuf>,
}

impl Confine {
    pub fn to(root: impl Into<PathBuf>) -> Result<Self, String> {
        let root = root.into();
        let root = quarter_engine::place::real(&root).map_err(|e| format!("root {}: {e}", root.display()))?;
        Ok(Confine { root: Some(root) })
    }

    /// Resolve `p` (relative paths are taken from the root) and refuse anything
    /// outside it, including through `..` or a symlink.
    pub fn resolve(&self, p: &str) -> Result<PathBuf, String> {
        if p.trim().is_empty() {
            return Err("path is empty".into());
        }
        let path = Path::new(p);
        let joined = match (&self.root, path.is_relative()) {
            (Some(root), true) => root.join(path),
            _ => path.to_path_buf(),
        };
        let real = quarter_engine::place::real(&joined).map_err(|e| format!("{p}: {e}"))?;
        if let Some(root) = &self.root {
            if !real.starts_with(root) {
                return Err(format!("{p} is outside the folder this server may read"));
            }
        }
        Ok(real)
    }
}

fn str_arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args.get(name).and_then(Value::as_str).ok_or_else(|| format!("`{name}` must be a string"))
}

/// `key` may be a string ("id" or "id,date") or a list of strings.
fn key_arg(args: &Value) -> Result<Vec<String>, String> {
    match args.get("key") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(s)) => {
            Ok(s.split(',').map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect())
        }
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| v.as_str().map(str::to_string).ok_or_else(|| "`key` items must be strings".to_string()))
            .collect(),
        Some(_) => Err("`key` must be a string or a list of strings".into()),
    }
}

/// The verdict of a compare. It is only given when it says what the exit code said, and it never says "same" for
/// something that was not compared. For two SQLite files the CLI prints tables, not rows (quarter-cli,
/// `sqlite_diff.py`, `diff_databases`).
fn verdict(out: &CompareOutcome) -> Result<String, String> {
    let unread = || format!("the engine stopped with {} and this version cannot read its report", out.exit.code());
    match out.json.get("mode").and_then(Value::as_str) {
        Some("sqlite") => database_verdict(out).ok_or_else(unread),
        None if out.json.is_object() && out.exit_matches_report() => Ok(out.report.verdict()),
        _ => Err(unread()),
    }
}

/// None when the report does not have the shape that is known, or does not fit the exit code.
fn database_verdict(out: &CompareOutcome) -> Option<String> {
    if out.report.error.is_some() {
        return (out.exit == ExitCode::Error).then(|| out.report.verdict());
    }
    let list = |name: &str| out.json.get(name)?.as_array();
    let names = |name: &str| list(name)?.iter().map(Value::as_str).collect::<Option<Vec<_>>>();
    let (new, gone) = (names("tables_added")?, names("tables_removed")?);
    let (mut added, mut removed, mut changed) = (0, 0, 0);
    let mut differs = !new.is_empty() || !gone.is_empty();
    let (mut skipped, mut refused) = (Vec::new(), Vec::new());
    for table in list("tables")? {
        let name = table.get("table")?.as_str()?;
        let r: Report = serde_json::from_value(table.clone()).ok()?;
        match &r.error {
            // The CLI goes on past a table without a key, and its exit code does not count it.
            Some(e) if e.kind == "no_key" => skipped.push(name),
            Some(e) => refused.push(format!("table {name}: {}", if e.message.is_empty() { &e.kind } else { &e.message })),
            None => {
                added += r.added.len() as u64;
                removed += r.removed.len() as u64;
                changed += r.changed_total();
                differs |= r.has_differences();
            }
        }
    }
    let expected = if !refused.is_empty() { ExitCode::Error } else if differs { ExitCode::Different } else { ExitCode::Fine };
    if out.exit != expected {
        return None;
    }
    if !refused.is_empty() {
        return Some(format!("refused: {}", refused.join("; ")));
    }
    // A warning is about something that was not read, such as changes that still wait in a -wal file.
    let warned: Vec<&str> = list("warnings").map(|w| w.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let mut said = match (differs, skipped.is_empty() && warned.is_empty()) {
        (true, _) => format!("differs: {added} added, {removed} removed, {changed} changed"),
        (false, true) => "same".to_string(),
        (false, false) => "not fully compared: no difference in what was compared".to_string(),
    };
    for (what, tables) in [("tables added", new), ("tables removed", gone), ("not compared (no key)", skipped)] {
        if !tables.is_empty() {
            said.push_str(&format!("; {what}: {}", tables.join(", ")));
        }
    }
    for warning in warned {
        said.push_str(&format!("; {warning}"));
    }
    Some(said)
}

/// Takes the old and the new value out of every changed cell. Which row and which column stays.
fn without_values(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (name, value) in map {
                match value {
                    Value::Array(cells) if name == "changed" => {
                        for cell in cells.iter_mut().filter_map(Value::as_object_mut) {
                            cell.retain(|k, _| matches!(k.as_str(), "key" | "column" | "columns" | "cell" | "change"));
                        }
                    }
                    other => without_values(other),
                }
            }
        }
        Value::Array(list) => list.iter_mut().for_each(without_values),
        _ => {}
    }
}

/// Run one compare through the engine.
pub fn compare_files(engine: &Found, confine: &Confine, args: &Value) -> Result<Value, String> {
    let a = confine.resolve(str_arg(args, "a")?)?;
    let b = confine.resolve(str_arg(args, "b")?)?;
    let req = CompareRequest {
        a: a.to_string_lossy().into_owned(),
        b: b.to_string_lossy().into_owned(),
        key: key_arg(args)?,
        // Agents never see cell values through this tool.
        show_values: false,
    };
    // The runner gives the exit code and the raw JSON as well as the typed report.
    let out = engine.runner().and_then(|r| r.compare(&req)).map_err(|e| e.to_string())?;
    let verdict = verdict(&out)?;
    let mut report = out.json;
    without_values(&mut report);
    Ok(json!({
        "verdict": verdict,
        "exit_code": out.exit.code(),
        // A verdict is only given when it says what the exit code said.
        "exit_matches_report": true,
        "report": report,
        "stderr": out.stderr.trim(),
    }))
}

/// Describe a CSV or TSV natively.
pub fn describe_file(confine: &Confine, args: &Value) -> Result<Value, String> {
    let shown = str_arg(args, "path")?;
    let path = confine.resolve(shown)?;
    if !path.is_file() {
        return Err(format!("{shown} is not a file"));
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let delim = match ext.as_str() {
        "csv" | "txt" => ',',
        "tsv" | "tab" => '\t',
        other => return Err(format!("describe_file reads .csv and .tsv files; this is .{other}")),
    };
    let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let f = File::open(&path).map_err(|e| format!("{shown}: {e}"))?;
    let d = csv::describe(BufReader::new(f), delim).map_err(|e| format!("{shown}: {e}"))?;
    let mut v = serde_json::to_value(&d).map_err(|e| e.to_string())?;
    v["path"] = json!(shown);
    v["bytes"] = json!(bytes);
    Ok(v)
}

/// The engine tools, wired to a real engine and confined to a folder.
pub fn engine_tools(engine: Found, confine: Confine) -> Registry {
    let engine = Arc::new(engine);
    let confine = Arc::new(confine);
    let mut r = Registry::new();

    let (e, c) = (engine.clone(), confine.clone());
    r.add_read(
        "compare_files",
        "Compare two versions of a table file (CSV, TSV, JSON, Parquet, ...) by key with the \
         quarter engine. Returns the verdict, the exit code (0 same, 1 differs, 2 refused) and \
         the report. Cell values are not shown. A database table with no key is not compared, and \
         the verdict says so. Read only.",
        json!({
            "type": "object",
            "properties": {
                "a": {"type": "string", "description": "The old file."},
                "b": {"type": "string", "description": "The new file."},
                "key": {
                    "description": "Key column(s) that match rows. Guessed when left out.",
                    "oneOf": [{"type": "string"}, {"type": "array", "items": {"type": "string"}}]
                }
            },
            "required": ["a", "b"],
            "additionalProperties": false
        }),
        move |args| compare_files(&e, &c, args),
    );

    let c = confine.clone();
    r.add_read(
        "describe_file",
        "Describe a CSV or TSV file: data rows, column names and a guessed kind per column \
         (integer, decimal, boolean, date, datetime, text, empty). No cell values. Read only.",
        json!({
            "type": "object",
            "properties": {"path": {"type": "string", "description": "The file to describe."}},
            "required": ["path"],
            "additionalProperties": false
        }),
        move |args| describe_file(&c, args),
    );

    r.add_write(
        "restore_checkpoint",
        "Put a saved checkpoint back. Returns a plan that a person must approve in the app; \
         nothing is changed.",
        json!({
            "type": "object",
            "properties": {"id": {"type": "string"}},
            "required": ["id"]
        }),
    );
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_from_string_or_list() {
        assert_eq!(key_arg(&json!({"key": "id, date"})).unwrap(), ["id", "date"]);
        assert_eq!(key_arg(&json!({"key": ["id"]})).unwrap(), ["id"]);
        assert!(key_arg(&json!({})).unwrap().is_empty());
        assert!(key_arg(&json!({"key": 3})).is_err());
    }

    #[test]
    fn confine_refuses_paths_outside_the_root() {
        let dir = std::env::temp_dir().join(format!("qmcp-confine-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::write(dir.join("in/a.csv"), "id\n1\n").unwrap();
        std::fs::write(dir.join("secret.csv"), "id\n1\n").unwrap();
        let c = Confine::to(dir.join("in")).unwrap();
        assert!(c.resolve("a.csv").is_ok());
        assert!(c.resolve("../secret.csv").unwrap_err().contains("outside"));
        assert!(c.resolve(dir.join("secret.csv").to_str().unwrap()).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
