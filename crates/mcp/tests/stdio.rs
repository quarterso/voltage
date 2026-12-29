//! Spawns the real `quarter-mcp` binary and talks to it over pipes with JSON-RPC.
//! `compare_files` runs a stand-in `quarter` script (written here) through the real
//! engine crate, so the spawn, args, exit code and JSON parsing are all exercised.
//! Set QUARTER_MCP_REAL_QUARTER=1 with QUARTER_BIN to use the real CLI instead.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

struct Session {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl Session {
    fn start(root: &Path, quarter: &str, extra: &[&str]) -> Session {
        let mut child = Command::new(env!("CARGO_BIN_EXE_quarter-mcp"))
            .arg("--root")
            .arg(root)
            .arg("--quarter")
            .arg(quarter)
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn quarter-mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Session { child, stdin, stdout, next_id: 1 }
    }

    fn send(&mut self, msg: &Value) {
        let mut line = serde_json::to_string(msg).unwrap();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).unwrap();
        self.stdin.flush().unwrap();
    }

    fn recv(&mut self) -> Value {
        let mut line = String::new();
        let n = self.stdout.read_line(&mut line).unwrap();
        assert!(n > 0, "server closed stdout");
        serde_json::from_str(&line).unwrap()
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let r = self.recv();
        assert_eq!(r["jsonrpc"], "2.0");
        assert_eq!(r["id"], id, "reply id: {r}");
        r
    }

    fn call(&mut self, name: &str, arguments: Value) -> Value {
        let r = self.request("tools/call", json!({"name": name, "arguments": arguments}));
        assert!(r.get("error").is_none(), "{r}");
        r["result"].clone()
    }

    fn finish(mut self) {
        drop(self.stdin);
        let status = self.child.wait().unwrap();
        assert!(status.success(), "server exited {status}");
    }
}

fn workdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("qmcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Small, made-up ledger exports: one row changed, one added.
fn write_fixtures(dir: &Path) {
    std::fs::write(
        dir.join("payouts_nov.csv"),
        "payout_id,arrival_date,amount,currency,memo\n\
         po_001,2026-11-03,1250.00,usd,\"weekly, card\"\n\
         po_002,2026-11-10,980.50,usd,\n\
         po_003,2026-11-17,1104.25,usd,weekly\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("payouts_dec.csv"),
        "payout_id,arrival_date,amount,currency,memo\n\
         po_001,2026-11-03,1250.00,usd,\"weekly, card\"\n\
         po_002,2026-11-10,990.50,usd,\n\
         po_003,2026-11-17,1104.25,usd,weekly\n\
         po_004,2026-11-24,1010.00,usd,weekly\n",
    )
    .unwrap();
}

/// A stand-in `quarter` CLI: answers `--version` as quarter-cli does, checks its argv is `diff A B --key K --format json`,
/// prints a report like quarter-cli's, and exits 1 (differs).
#[cfg(unix)]
fn fake_quarter(dir: &Path) -> String {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join("bin-quarter");
    std::fs::write(
        &p,
        r#"#!/bin/sh
if [ "$*" = --version ]; then echo "quarter 0.2.0"; exit 0; fi
if [ "$1" != diff ] || [ "$4" != --key ] || [ "$6" != --format ] || [ "$7" != json ]; then
  echo "bad args: $*" >&2; exit 2
fi
cat <<JSON
{
  "a": "$2",
  "b": "$3",
  "key": ["$5"],
  "added": [["po_004"]],
  "removed": [],
  "changed": [{"key": ["po_002"], "columns": ["amount"]}],
  "changed_count": 1,
  "unchanged_count": 2,
  "possible_rekey": [],
  "schema": {"renamed": [], "added_columns": [], "removed_columns": [], "type_changed": []},
  "error": null
}
JSON
exit 1
"#,
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p.to_string_lossy().into_owned()
}

#[cfg(unix)]
#[test]
fn full_session_over_pipes() {
    let dir = workdir("session");
    write_fixtures(&dir);
    let real = std::env::var("QUARTER_MCP_REAL_QUARTER").is_ok();
    let quarter = if real {
        std::env::var("QUARTER_BIN").unwrap_or_else(|_| "quarter".into())
    } else {
        fake_quarter(&dir)
    };
    let mut s = Session::start(&dir, &quarter, &[]);

    let init = s.request(
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert_eq!(init["result"]["serverInfo"]["name"], "quarter-mcp");
    s.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

    let list = s.request("tools/list", json!({}));
    let names: Vec<&str> =
        list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["compare_files", "describe_file"]);
    assert_eq!(list["result"]["tools"][0]["inputSchema"]["required"], json!(["a", "b"]));

    // describe_file: native, no values.
    let d = s.call("describe_file", json!({"path": "payouts_dec.csv"}));
    assert_eq!(d["isError"], false);
    let sc = &d["structuredContent"];
    assert_eq!(sc["rows"], 4);
    let kinds: Vec<(&str, &str)> = sc["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap(), c["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(
        kinds,
        [("payout_id", "text"), ("arrival_date", "date"), ("amount", "decimal"), ("currency", "text"), ("memo", "text")]
    );
    assert_eq!(sc["columns"][4]["empty"], 1);
    assert!(!d["content"][0]["text"].as_str().unwrap().contains("po_004"), "values leaked");

    // compare_files: through the engine crate and the quarter process.
    let c = s.call("compare_files", json!({"a": "payouts_nov.csv", "b": "payouts_dec.csv", "key": "payout_id"}));
    assert_eq!(c["isError"], false, "{c}");
    let sc = &c["structuredContent"];
    assert_eq!(sc["exit_code"], 1);
    assert_eq!(sc["verdict"], "differs: 1 added, 0 removed, 1 changed");
    assert_eq!(sc["report"]["key"], json!(["payout_id"]));
    if !real {
        assert!(sc["report"]["b"].as_str().unwrap().ends_with("payouts_dec.csv"));
        assert_eq!(sc["exit_matches_report"], true);
    }

    // Tool errors come back as isError results, not protocol errors.
    let e = s.call("describe_file", json!({"path": "../../etc/passwd.csv"}));
    assert_eq!(e["isError"], true);
    let e = s.call("describe_file", json!({"path": "nope.csv"}));
    assert_eq!(e["isError"], true);

    // Write tools are hidden unless --plans.
    let w = s.request("tools/call", json!({"name": "restore_checkpoint", "arguments": {"id": "c1"}}));
    assert_eq!(w["error"]["code"], -32602);

    let p = s.request("ping", json!({}));
    assert_eq!(p["result"], json!({}));
    let m = s.request("resources/list", json!({}));
    assert_eq!(m["error"]["code"], -32601);

    s.finish();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn missing_engine_is_a_tool_error() {
    let dir = workdir("noengine");
    write_fixtures(&dir);
    let mut s = Session::start(&dir, "/nonexistent/quarter-cli-missing", &[]);
    let c = s.call("compare_files", json!({"a": "payouts_nov.csv", "b": "payouts_dec.csv", "key": "payout_id"}));
    assert_eq!(c["isError"], true);
    assert!(c["content"][0]["text"].as_str().unwrap().contains("not found"), "{c}");
    s.finish();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Other programs are called quarter too. One of them is said by name, not read as a broken report, and once the right
/// one is there the same session goes on.
#[cfg(unix)]
#[test]
fn another_program_called_quarter_is_said() {
    use std::os::unix::fs::PermissionsExt;
    let dir = workdir("another");
    write_fixtures(&dir);
    let place = dir.join("quarter");
    std::fs::write(&place, "#!/bin/sh\necho 'quarter flows check PIPELINE.toml'\nexit 2\n").unwrap();
    std::fs::set_permissions(&place, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut s = Session::start(&dir, place.to_str().unwrap(), &[]);
    let files = json!({"a": "payouts_nov.csv", "b": "payouts_dec.csv", "key": "payout_id"});
    let c = s.call("compare_files", files.clone());
    assert_eq!(c["isError"], true);
    let text = c["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("another program, not quarter-cli") && text.contains(place.to_str().unwrap()), "{text}");
    std::fs::rename(fake_quarter(&dir), &place).unwrap();
    let c = s.call("compare_files", files);
    assert_eq!(c["structuredContent"]["verdict"], "differs: 1 added, 0 removed, 1 changed", "{c}");
    s.finish();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn plans_flag_lists_write_tools_that_only_plan() {
    let dir = workdir("plans");
    write_fixtures(&dir);
    let before = std::fs::read(dir.join("payouts_nov.csv")).unwrap();
    let mut s = Session::start(&dir, "/nonexistent/quarter", &["--plans"]);
    let list = s.request("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    let w = tools.iter().find(|t| t["name"] == "restore_checkpoint").unwrap();
    assert_eq!(w["annotations"]["readOnlyHint"], false);
    let r = s.call("restore_checkpoint", json!({"id": "c1"}));
    assert_eq!(r["structuredContent"]["type"], "plan");
    assert_eq!(r["structuredContent"]["needs_human_approval"], true);
    s.finish();
    assert_eq!(std::fs::read(dir.join("payouts_nov.csv")).unwrap(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn garbage_line_gets_parse_error_and_server_keeps_going() {
    let dir = workdir("garbage");
    let mut s = Session::start(&dir, "quarter", &[]);
    s.stdin.write_all(b"this is not json\n").unwrap();
    s.stdin.flush().unwrap();
    let r = s.recv();
    assert_eq!(r["error"]["code"], -32700);
    assert!(r["id"].is_null());
    let p = s.request("ping", json!({}));
    assert_eq!(p["result"], json!({}));
    s.finish();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A stand-in that answers `diff` with this report and this exit code, as quarter-cli would.
#[cfg(unix)]
fn printing_quarter(dir: &Path, report: &str, code: i32) -> String {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join("bin-quarter");
    std::fs::write(&p, format!("#!/bin/sh\nif [ \"$*\" = --version ]; then echo \"quarter 0.2.0\"; exit 0; fi\ncat <<'JSON'\n{report}\nJSON\nexit {code}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p.to_string_lossy().into_owned()
}

/// One compare through the server, with a CLI that prints this report.
#[cfg(unix)]
fn compared(name: &str, report: &str, code: i32) -> Value {
    let dir = workdir(name);
    write_fixtures(&dir);
    let mut s = Session::start(&dir, &printing_quarter(&dir, report, code), &[]);
    let c = s.call("compare_files", json!({"a": "payouts_nov.csv", "b": "payouts_dec.csv", "key": "payout_id"}));
    s.finish();
    std::fs::remove_dir_all(&dir).unwrap();
    c
}

/// old.db has t(id, qty) with (1, 3) and new.db has (1, 4). quarter-cli prints tables, not rows, and exits 1
/// (quarter-cli, `sqlite_diff.py`, `diff_databases`).
#[cfg(unix)]
#[test]
fn a_database_is_never_same_when_it_differs_or_was_not_compared() {
    const TABLE: &str = r#"{"a":"old.db:t","b":"new.db:t","key":["id"],"added":[],"removed":[],"changed":[{"key":[1],"column":"qty","a":3,"b":4}],"possible_rekey":[],"schema":{"renamed":[],"added_columns":[],"removed_columns":[],"type_changed":[]},"error":null,"changed_count":1,"unchanged_count":0,"table":"t"}"#;
    const LOG: &str = r#"{"table":"log","key":[],"error":{"kind":"no_key","message":"no primary key and no column unique on both sides"},"a":"old.db:log","b":"new.db:log"}"#;
    let db = |added: &str, tables: &str| format!(r#"{{"a":"old.db","b":"new.db","mode":"sqlite","tables_added":[{added}],"tables_removed":[],"tables":[{tables}],"warnings":[],"error":null}}"#);

    let c = compared("db-changed", &db("", TABLE), 1);
    let sc = &c["structuredContent"];
    assert_eq!(sc["verdict"], "differs: 0 added, 0 removed, 1 changed", "{c}");
    assert_eq!((sc["exit_code"].clone(), sc["exit_matches_report"].clone()), (json!(1), json!(true)), "{c}");
    assert_eq!(sc["report"]["tables"][0]["changed"], json!([{"key": [1], "column": "qty"}]), "no cell values: {c}");

    let c = compared("db-nokey", &db("", LOG), 0);
    assert_eq!(c["structuredContent"]["verdict"], "not fully compared: no difference in what was compared; not compared (no key): log", "{c}");

    let c = compared("db-both", &db(r#""runs""#, &format!("{TABLE},{LOG}")), 1);
    assert_eq!(c["structuredContent"]["verdict"], "differs: 0 added, 0 removed, 1 changed; tables added: runs; not compared (no key): log", "{c}");

    let dup = r#"{"table":"t","key":["id"],"added":[],"removed":[],"changed":[],"error":{"kind":"duplicate_key","message":"key [1] appears 2 times in file a"}}"#;
    let c = compared("db-refused", &db("", dup), 2);
    assert_eq!(c["structuredContent"]["verdict"], "refused: table t: key [1] appears 2 times in file a", "{c}");

    let c = compared("db-same", &db("", ""), 0);
    assert_eq!(c["structuredContent"]["verdict"], "same", "{c}");

    // Changes that still wait in a -wal file are not read, so the two are not called the same.
    let waiting = "new.db-wal exists: changes still in it are not read (the file is opened immutable)";
    let c = compared("db-wal", &db("", "").replace(r#""warnings":[]"#, &format!(r#""warnings":["{waiting}"]"#)), 0);
    assert_eq!(c["structuredContent"]["verdict"], format!("not fully compared: no difference in what was compared; {waiting}"), "{c}");

    // A report that does not say what the exit code said has no verdict: a shape from a newer CLI, or exit 5.
    let c = compared("db-unread", &db("", ""), 1);
    assert_eq!(c["isError"], true, "{c}");
    let c = compared("flat-unchecked", r#"{"a":"a.csv","b":"b.csv","key":["id"],"added":[],"removed":[],"changed":[],"error":null}"#, 5);
    assert_eq!(c["isError"], true, "{c}");
}

/// a.csv is "id,salary / 1,50000" and b.csv is "id,salary / 1,61000". The CLI prints the old and the new value of
/// every changed cell (quarter-cli, `core.py`, `_diff`). The agent gets the row and the column only.
#[cfg(unix)]
#[test]
fn cell_values_never_reach_the_agent() {
    let report = r#"{"a":"a.csv","b":"b.csv","key":["id"],"added":[],"removed":[],"changed":[{"key":[1],"column":"salary","a":"50000","b":"61000"}],"changed_count":1,"unchanged_count":0,"possible_rekey":[],"schema":{"renamed":[],"added_columns":[],"removed_columns":[],"type_changed":[]},"error":null}"#;
    let c = compared("values", report, 1);
    let sc = &c["structuredContent"];
    assert_eq!(sc["verdict"], "differs: 0 added, 0 removed, 1 changed", "{c}");
    assert_eq!(sc["report"]["changed"], json!([{"key": [1], "column": "salary"}]), "{c}");
    let all = c.to_string();
    assert!(!all.contains("\\\"50000\\\"") && !all.contains("\\\"61000\\\"") && !all.contains("\"50000\"") && !all.contains("\"61000\""), "{all}");
}
