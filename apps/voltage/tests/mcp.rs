//! `voltage mcp --root FOLDER`, driven through standard input and output as an agent's client does: initialize, tools/list,
//! tools/call. The answers are compared with the command line's `--json`, with numbers calculated another way, and with the
//! rule that the server reads below its root only and changes nothing.
//!
//! Real input: the Glasgow revC3 board in tests/data/real-kicad, whose numbers are counted by the count.py beside it.
//! Everything else here is made up.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};
use voltage::mcp::{Caps, registry};

const VOLTAGE: &str = env!("CARGO_BIN_EXE_voltage");

struct Client {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: i64,
}

impl Client {
    fn start(root: &Path) -> Client {
        let mut child = Command::new(VOLTAGE).arg("mcp").arg("--root").arg(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("spawn voltage mcp");
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut c = Client { child, stdin, stdout, next: 1 };
        let r = c.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}));
        assert_eq!(r["result"]["serverInfo"]["name"], "voltage", "{r}");
        c.send_line(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string());
        c
    }

    fn send_line(&mut self, line: &str) {
        writeln!(self.stdin, "{line}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn recv(&mut self) -> Value {
        let mut line = String::new();
        assert!(self.stdout.read_line(&mut line).unwrap() > 0, "the server closed its output");
        serde_json::from_str(&line).unwrap()
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send_line(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string());
        let r = self.recv();
        assert_eq!(r["id"], id, "{r}");
        r
    }

    /// A tool call: `Ok` with the answer, or `Err` with the text of the tool error.
    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let r = self.request("tools/call", json!({"name": tool, "arguments": args}));
        let result = &r["result"];
        assert!(result.is_object(), "no result: {r}");
        if result["isError"] == true {
            return Err(result["content"][0]["text"].as_str().unwrap().to_string());
        }
        Ok(result["structuredContent"].clone())
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

fn fresh(tag: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("voltage-mcp-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("root")).unwrap();
    std::fs::create_dir_all(base.join("outside")).unwrap();
    quarter_report::place::real(&base).unwrap()
}

/// The real project, copied below the root as a person has it. Returns the base.
fn glasgow(tag: &str) -> PathBuf {
    let base = fresh(tag);
    let (from, to) = (Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/real-kicad/glasgow-revC3"), base.join("root/glasgow"));
    std::fs::create_dir(&to).unwrap();
    for f in ["glasgow.kicad_pcb", "glasgow.kicad_pro", "glasgow.kicad_sch", "io_banks.kicad_sch", "io_buffer.kicad_sch"] {
        std::fs::copy(from.join(f), to.join(f)).unwrap();
    }
    base
}

fn write(root: &Path, name: &str, text: &str) {
    let f = root.join(name);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(f, text).unwrap();
}

// A made-up KiCad project: the pieces of tests/board_check.rs.
const PCB: &str = "(kicad_pcb (version 20221018) (net 0 \"\")\n(footprint \"R_0402\" (layer \"F.Cu\") (property \"Reference\" \"R1\" (at 0 0)) (property \"Value\" \"10k\" (at 0 0)) (pad \"1\" smd rect (net 1 \"A\")) (pad \"2\" smd rect (net 1 \"B\")))\n(footprint \"R_0402\" (layer \"F.Cu\") (property \"Reference\" \"R2\" (at 0 0)) (property \"Value\" \"1k\" (at 0 0)) (pad \"1\" smd rect (net 1 \"A\")) (pad \"2\" smd rect (net 1 \"B\")))\n)";
const SCH: &str = "(kicad_sch (version 20230121) (generator \"eeschema\") (lib_symbols (symbol \"Device:R\"))\n(symbol (lib_id \"Device:R\") (at 10 10 0) (unit 1) (property \"Reference\" \"R1\" (at 0 0 0)) (property \"Value\" \"10k\" (at 0 0 0)) (property \"Footprint\" \"R_0402\" (at 0 0 0)))\n(symbol (lib_id \"Device:R\") (at 10 20 0) (unit 1) (property \"Reference\" \"R2\" (at 0 0 0)) (property \"Value\" \"1k\" (at 0 0 0)) (property \"Footprint\" \"R_0402\" (at 0 0 0))))";

// A divider as somebody draws it: 3.3 V over 10k and 22k, with the middle called FB (the pieces of tests/bring.rs).
const LIB: &str = r#"(lib_symbols
 (symbol "Device:R" (symbol "R_1_1" (pin passive line (at 0 3.81 270) (length 1.27) (name "~") (number "1")) (pin passive line (at 0 -3.81 90) (length 1.27) (name "~") (number "2"))))
 (symbol "power:GND" (power) (symbol "GND_1_1" (pin power_in line (at 0 0 270) (length 0) hide (name "GND") (number "1"))))
 (symbol "power:X" (power) (symbol "X_0_1" (pin power_in line (at 0 0 90) (length 0) (name "X") (number "1")))))"#;

fn divider() -> String {
    let part = |kind: &str, name: &str, value: &str, at: (f64, f64)| format!("(symbol (lib_id \"{kind}\") (at {} {} 0) (unit 1) (uuid \"{name}-id\") (property \"Reference\" \"{name}\") (property \"Value\" \"{value}\"))\n", at.0, at.1);
    let body = [
        part("power:X", "#PWR", "+3V3", (50.8, 46.99)),
        part("Device:R", "R1", "10k 1%", (50.8, 50.8)),
        "(wire (pts (xy 50.8 54.61) (xy 50.8 57.15)))\n".to_string(),
        "(label \"FB\" (at 50.8 55.88 0))\n".to_string(),
        part("Device:R", "R2", "R0603_22K_1%", (50.8, 60.96)),
        part("power:GND", "#PWR", "GND", (50.8, 64.77)),
    ]
    .concat();
    format!("(kicad_sch (version 20231120) (uuid \"root\") {LIB}\n{body})")
}

// Two BOMs of tests/compare.rs, cut down.
const BOM_A: &str = "\"Refs\",\"Value\",\"Footprint\",\"Qty\",\"MPN\"\n\"C1,C2\",\"100nF\",\"C_0402\",\"2\",\"GRM155\"\n\"R3\",\"4k7\",\"R_0402\",\"1\",\"RC0402\"\n";
const BOM_B: &str = "\"Refs\",\"Value\",\"Footprint\",\"Qty\",\"MPN\"\n\"C1,C2\",\"100nF\",\"C_0402\",\"2\",\"GRM155\"\n\"R3\",\"2k2\",\"R_0402\",\"1\",\"RC0402\"\n";

/// A tree of everything the tools read, with a file outside it and links that lead out of it. Returns the base; the
/// root is `base/root`.
fn tree(tag: &str) -> PathBuf {
    let base = fresh(tag);
    let root = base.join("root");
    write(&root, "drawings/rc.asc", &voltage::samples::SAMPLES.iter().find(|s| s.id == "rc-limits").unwrap().sheet().write());
    voltage::captures_sample::put(&root).unwrap();
    write(&root, "proj/p.kicad_pro", "{}");
    write(&root, "proj/p.kicad_pcb", PCB);
    write(&root, "proj/p.kicad_sch", SCH);
    write(&root, "sch/div.kicad_sch", &divider());
    write(&root, "boms/a.csv", BOM_A);
    write(&root, "boms/b.csv", BOM_B);
    write(&root, "boms/same.csv", BOM_A);
    voltage::captures_sample::put_rc_step(&root.join("caps")).unwrap();
    write(&base, "outside/secret.csv", "Time (s),CH1 (V)\n0,1\n1,2\n2,3\n");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(base.join("outside/secret.csv"), root.join("links-leak.csv")).unwrap();
        std::fs::create_dir_all(root.join("links")).unwrap();
        std::os::unix::fs::symlink(base.join("outside/secret.csv"), root.join("links/leak.csv")).unwrap();
        std::fs::write(root.join("links/limits.txt"), "CH1 max <= 9 V\n").unwrap();
    }
    base
}

fn cli(args: &[&str]) -> (i32, Value) {
    let o = Command::new(VOLTAGE).args(args).output().unwrap();
    let text = String::from_utf8_lossy(&o.stdout);
    (o.status.code().unwrap(), serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}{}", String::from_utf8_lossy(&o.stderr))))
}

fn path(root: &Path, p: &str) -> String {
    root.join(p).to_string_lossy().into_owned()
}

/// The answer has what the command line prints. A list that was cut says how long it was.
fn as_printed(a: &Value, printed: &Value) {
    for (k, v) in printed.as_object().unwrap() {
        let field = format!("result.{k}");
        let cuts: Vec<&Value> = a["cut_off"].as_array().unwrap().iter().filter(|c| c["field"].as_str().unwrap().starts_with(&field)).collect();
        if cuts.is_empty() {
            assert_eq!(&a["result"][k], v, "{k}");
        }
        cuts.iter().filter(|c| c["field"] == field).for_each(|c| assert_eq!(c["of"], v.as_array().unwrap().len(), "{k}"));
    }
}

/// Every file with its bytes and its time, every folder, every link: to see that a call changed nothing.
fn snapshot(base: &Path) -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    let mut todo = vec![base.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let (p, m) = (e.path(), std::fs::symlink_metadata(e.path()).unwrap());
            let key = p.strip_prefix(base).unwrap().display().to_string();
            if m.file_type().is_symlink() {
                all.insert(key, format!("link to {}", std::fs::read_link(&p).unwrap().display()));
            } else if m.is_dir() {
                all.insert(key, "folder".into());
                todo.push(p);
            } else {
                all.insert(key, format!("{} {:?} {}", m.len(), m.modified().unwrap(), quarter_report::sha256(&std::fs::read(&p).unwrap())));
            }
        }
    }
    all
}

const ALL: [&str; 9] = ["voltage_list_files", "voltage_read_schematic", "voltage_board_check", "voltage_bench_check", "voltage_check_drawing", "voltage_compare_boms", "voltage_measure_capture", "voltage_list_calculators", "voltage_calculate"];

#[test]
fn the_server_lists_every_tool_as_read_only_with_a_schema() {
    let base = tree("list");
    let mut c = Client::start(&base.join("root"));
    let r = c.request("tools/list", json!({}));
    let tools = r["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ALL);
    for t in tools {
        assert!(t["description"].as_str().unwrap().len() > 80, "{t}");
        assert!(t["description"].as_str().unwrap().contains("does not"), "a description says what the tool does not do: {t}");
        assert_eq!(t["inputSchema"]["type"], "object");
        assert_eq!(t["inputSchema"]["additionalProperties"], false);
        assert_eq!(t["annotations"]["readOnlyHint"], true, "{t}");
        assert_eq!(t["annotations"]["destructiveHint"], false);
        assert_eq!(t["annotations"]["openWorldHint"], false);
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_files_are_listed_and_a_link_out_is_named_and_not_followed() {
    let base = tree("files");
    let root = base.join("root");
    let mut c = Client::start(&root);
    let a = c.call("voltage_list_files", json!({})).unwrap();
    let files = a["result"]["files"].as_array().unwrap();
    let find = |p: &str| files.iter().find(|f| f["path"] == p).unwrap_or_else(|| panic!("{p} not listed: {files:?}"));
    assert_eq!(find("drawings/rc.asc")["kind"], "LTspice drawing");
    assert_eq!(find("drawings/rc.asc")["read_with"], json!(["voltage_check_drawing"]));
    assert_eq!(find("proj/p.kicad_pcb")["kind"], "KiCad board");
    assert_eq!(find("caps/rc-step.csv")["size_bytes"], std::fs::metadata(root.join("caps/rc-step.csv")).unwrap().len());
    assert!(files.iter().all(|f| f["path"] != "links-leak.csv"), "a link that leaves the root is not listed as a file");
    let out: Vec<&str> = a["result"]["links_not_followed"].as_array().unwrap().iter().map(|l| l["path"].as_str().unwrap()).collect();
    assert_eq!(out, if cfg!(unix) { vec!["links-leak.csv", "links/leak.csv"] } else { vec![] }, "{a}");
    assert_eq!(a["result"]["complete"], true);
    assert!(a["verdict"].is_null(), "a list judges nothing");
    // A folder, named below the root.
    let b = c.call("voltage_list_files", json!({"path": "boms"})).unwrap();
    assert_eq!(b["result"]["files"].as_array().unwrap().len(), 3);
    assert!(c.call("voltage_list_files", json!({"path": "drawings/rc.asc"})).unwrap_err().contains("not a folder"));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_big_list_is_cut_and_the_answer_says_what_was_cut() {
    let base = fresh("big");
    let root = base.join("root");
    for i in 0..1500 {
        write(&root, &format!("many/t{i:04}.csv"), "a\n");
    }
    let mut c = Client::start(&root);
    let a = c.call("voltage_list_files", json!({})).unwrap();
    assert_eq!(a["result"]["files"].as_array().unwrap().len(), 200);
    assert_eq!(a["cut_off"], json!([{"field": "result.files", "kept": 200, "of": 1500}]), "{a}");
    assert!(a["result"].to_string().len() <= Caps::default().answer_bytes);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_bench_check_equals_the_command_line_and_a_failed_limit_is_a_fail() {
    let base = tree("bench");
    let root = base.join("root");
    let mut c = Client::start(&root);
    let folder = path(&root, "power-up-captures");
    let a = c.call("voltage_bench_check", json!({"folder": "power-up-captures"})).unwrap();
    let (code, json) = cli(&["bench", &folder, "--json"]);
    assert_eq!(a["result"], json);
    assert_eq!(a["exit_code"], code);
    assert_eq!((code, a["verdict"].as_str()), (3, Some("FAIL")), "board 3 overshoots its 3.6 V limit");
    assert!(a["reason"].as_str().unwrap().contains("board-3.csv"), "the reason names the board: {a}");
    assert!(a["sha256"]["limits.txt"].is_string(), "{a}");
    assert_eq!(a["sha256"]["board-1.csv"], quarter_report::sha256(&std::fs::read(root.join("power-up-captures/board-1.csv")).unwrap()));
    assert_eq!(a["cut_off"], json!([]));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_drawing_check_equals_the_command_line() {
    let base = tree("draw");
    let root = base.join("root");
    let mut c = Client::start(&root);
    let a = c.call("voltage_check_drawing", json!({"file": "drawings/rc.asc"})).unwrap();
    let (code, json) = cli(&["check", &path(&root, "drawings/rc.asc"), "--json"]);
    assert_eq!(a["result"], json);
    assert_eq!((a["exit_code"].as_i64(), a["verdict"].as_str(), code), (Some(3), Some("FAIL"), 3));
    assert!(a["reason"].as_str().unwrap().starts_with("1 of 2 checks failed"), "{a}");
    assert_eq!(a["sha256"]["drawings/rc.asc"], quarter_report::sha256(&std::fs::read(root.join("drawings/rc.asc")).unwrap()));
    // Half a value is a value too: a drawing that was cut off is not checked.
    let whole = std::fs::read_to_string(root.join("drawings/rc.asc")).unwrap();
    write(&root, "drawings/cut.asc", whole.trim_end());
    let e = c.call("voltage_check_drawing", json!({"file": "drawings/cut.asc"})).unwrap_err();
    assert!(e.contains("cut off") && e.contains("Nothing was checked"), "{e}");
    // No limit anywhere: nothing to check, and an agent is told how to give one.
    let plain = voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write();
    write(&root, "drawings/plain.asc", &plain);
    let e = c.call("voltage_check_drawing", json!({"file": "drawings/plain.asc"})).unwrap_err();
    assert!(e.contains("There are no limits") && e.contains("limits"), "{e}");
    let _ = std::fs::remove_dir_all(&base);
}

/// The window keeps a drawing's limits in NAME.limits.txt. The output rises to 5 V * (1 - e^-5) = 4.966 V, so 1 V fails there,
/// and the answer was PASS without a word of that file.
#[test]
fn the_limits_file_beside_a_drawing_is_read_listed_and_never_left_out() {
    let base = tree("kept");
    let root = base.join("root");
    let passes = std::fs::read_to_string(root.join("drawings/rc.asc")).unwrap().replace(">= 4.99 V", ">= 4.9 V");
    write(&root, "drawings/ok.asc", &passes);
    let mut c = Client::start(&root);
    let ask = json!({"file": "drawings/ok.asc"});
    let a = c.call("voltage_check_drawing", ask.clone()).unwrap();
    assert_eq!((a["verdict"].as_str(), a["exit_code"].as_i64()), (Some("PASS"), Some(0)), "{a}");
    // One that fails, one that cannot be read, and the first line good and the second half typed.
    for (limits, word, code) in [("V(out) max <= 1 V\n", "FAIL", 3), ("V(out) max <=\n", "Not checked", 5), ("V(out) max <= 5 V\nV(out) max <=\n", "Not checked", 5), ("V(out) max <= 5 V\n", "PASS", 0)] {
        write(&root, "drawings/ok.limits.txt", limits);
        let a = c.call("voltage_check_drawing", ask.clone()).unwrap();
        assert_eq!((a["verdict"].as_str(), a["exit_code"].as_i64()), (Some(word), Some(code)), "{limits}: {a}");
        assert!(a["reason"].as_str().unwrap().contains("ok.limits.txt"), "{a}");
        assert_eq!(a["sha256"]["drawings/ok.limits.txt"], quarter_report::sha256(limits.as_bytes()));
        let (exit, printed) = cli(&["check", &path(&root, "drawings/ok.asc"), "--json"]);
        assert_eq!((&a["result"], i64::from(exit)), (&printed, code));
    }
    // A limits file that is named does not hide the one beside the drawing.
    write(&root, "drawings/ok.limits.txt", "V(out) max <= 1 V\n");
    write(&root, "drawings/named.txt", "V(out) max <= 5 V\n");
    let a = c.call("voltage_check_drawing", json!({"file": "drawings/ok.asc", "limits": "drawings/named.txt"})).unwrap();
    assert_eq!(a["verdict"], "FAIL", "{a}");
    assert!(a["reason"].as_str().unwrap().contains("together with those in drawings/named.txt"), "{a}");
    let list = c.call("voltage_list_files", json!({"path": "drawings"})).unwrap();
    let row = list["result"]["files"].as_array().unwrap().iter().find(|f| f["path"] == "drawings/ok.limits.txt").unwrap_or_else(|| panic!("{list}")).clone();
    assert_eq!(row["read_with"], json!(["voltage_check_drawing"]));
    // A link out of the root is not followed, and nothing passes without what it leads to.
    #[cfg(unix)]
    {
        write(&base, "outside/l.txt", "V(out) max <= 5 V\n");
        std::fs::remove_file(root.join("drawings/ok.limits.txt")).unwrap();
        std::os::unix::fs::symlink(base.join("outside/l.txt"), root.join("drawings/ok.limits.txt")).unwrap();
        let a = c.call("voltage_check_drawing", ask).unwrap();
        assert_eq!((a["verdict"].as_str(), a["exit_code"].as_i64()), (Some("Not checked"), Some(5)), "{a}");
        assert!(a["result"]["checks"].to_string().contains("outside the folder") && a["result"]["checks"].as_array().unwrap().len() == 3, "{a}");
        // A drawing named by a link has the limits of the link's name, as on the command line.
        std::os::unix::fs::symlink("ok.asc", root.join("drawings/new.asc")).unwrap();
        write(&root, "drawings/new.limits.txt", "V(out) max <= 1 V\n");
        let a = c.call("voltage_check_drawing", json!({"file": "drawings/new.asc"})).unwrap();
        assert_eq!(a["verdict"], "FAIL", "{a}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// The sums are of every file that was read: with a changed model or sheet the answer can be a different one.
#[test]
fn the_sums_cover_the_model_files_and_the_other_sheets() {
    let base = glasgow("sums");
    let root = base.join("root");
    let sum = |name: &str| quarter_report::sha256(&std::fs::read(root.join(name)).unwrap());
    let text = voltage::samples::SAMPLES.iter().find(|s| s.id == "rc-limits").unwrap().sheet().write() + "TEXT 96 900 Left 2 !.include models/m.lib\n";
    write(&root, "d/rc.asc", &text);
    let mut c = Client::start(&root);
    for model in [".model MYD D(Is=1e-14)\n", ".model MYD D(Is=2e-14)\n"] {
        write(&root, "d/models/m.lib", model);
        let a = c.call("voltage_check_drawing", json!({"file": "d/rc.asc"})).unwrap();
        assert_eq!(a["sha256"], json!({"d/rc.asc": sum("d/rc.asc"), "d/models/m.lib": quarter_report::sha256(model.as_bytes())}), "{a}");
    }
    let a = c.call("voltage_read_schematic", json!({"file": "glasgow/glasgow.kicad_sch"})).unwrap();
    let all = ["glasgow/glasgow.kicad_sch", "glasgow/io_banks.kicad_sch", "glasgow/io_buffer.kicad_sch"];
    assert_eq!(a["sha256"], Value::Object(all.iter().map(|f| (f.to_string(), json!(sum(f)))).collect()), "{a}");
    let _ = std::fs::remove_dir_all(&base);
}

/// A colon is a letter in a file name of macOS and Linux: a scope or a script writes "run 14:03.csv".
#[cfg(unix)]
#[test]
fn a_file_with_a_colon_in_its_name_is_read_where_the_system_has_such_names() {
    let base = tree("colon");
    let root = base.join("root");
    std::fs::create_dir(root.join("runs")).unwrap();
    std::fs::copy(root.join("caps/rc-step.csv"), root.join("runs/run 14:03.csv")).unwrap();
    let mut c = Client::start(&root);
    let list = c.call("voltage_list_files", json!({"path": "runs"})).unwrap();
    assert_eq!(list["result"]["files"][0]["path"], "runs/run 14:03.csv", "{list}");
    let plain = c.call("voltage_measure_capture", json!({"file": "caps/rc-step.csv"})).unwrap();
    for given in ["runs/run 14:03.csv".to_string(), path(&root, "runs/run 14:03.csv")] {
        let a = c.call("voltage_measure_capture", json!({"file": given})).unwrap();
        assert_eq!(a["result"]["channels"][0]["measured"], plain["result"]["channels"][0]["measured"], "{a}");
    }
    // It opens no way out.
    for given in ["runs/../../outside/a:b.csv", "/etc/a:b.csv", "C:/a.csv", "c:a.csv", "//host/share/a:b.csv"] {
        let e = c.call("voltage_measure_capture", json!({"file": given})).unwrap_err();
        assert!(e.contains("outside the folder"), "{given}: {e}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// The library counts the captures in the subfolders of a folder. It asked the disk where each link there leads, and so the answer
/// was a different one for a link to a folder and a link to a file outside the root.
#[cfg(unix)]
#[test]
fn a_link_in_a_subfolder_of_captures_is_counted_by_its_name_and_not_followed() {
    use std::os::unix::fs::symlink;
    let base = tree("sublinks");
    let root = base.join("root");
    for (dir, target) in [("file", "outside/secret.csv"), ("folder", "outside"), ("nothing", "outside/nope.csv")] {
        std::fs::create_dir_all(root.join(dir).join("caps/old")).unwrap();
        std::fs::copy(root.join("caps/rc-step.csv"), root.join(dir).join("caps/rc-step.csv")).unwrap();
        std::fs::write(root.join(dir).join("caps/limits.txt"), "CH1 max <= 9 V\n").unwrap();
        symlink(base.join(target), root.join(dir).join("caps/old/x.csv")).unwrap();
    }
    let mut c = Client::start(&root);
    let all: Vec<Value> = ["file/caps", "folder/caps", "nothing/caps"].map(|d| c.call("voltage_bench_check", json!({"folder": d})).unwrap()).into();
    for a in &all {
        assert_eq!((&a["reason"], &a["verdict"], &a["result"]), (&all[0]["reason"], &all[0]["verdict"], &all[0]["result"]));
        // A folder with captures that were not read is no pass, and the capture that was read has its verdict.
        assert_eq!(a["verdict"], "Not checked", "{a}");
        assert!(a["result"].to_string().contains("PASS") && a["result"].to_string().contains("a subfolder with 1 capture"), "{a}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_board_check_equals_the_command_line_and_not_checked_is_never_a_pass() {
    let base = tree("board");
    let root = base.join("root");
    let mut c = Client::start(&root);
    let a = c.call("voltage_board_check", json!({"project": "proj"})).unwrap();
    let (code, json) = cli(&["check", &path(&root, "proj"), "--json"]);
    assert_eq!(a["result"], json);
    assert_eq!(code, 5, "there is no limits.txt, so one check is not checked");
    assert_eq!((a["exit_code"].as_i64(), a["verdict"].as_str()), (Some(5), Some("Not checked")), "{a}");
    assert!(a["sha256"]["p.kicad_pcb"].is_string());
    // A reference used twice on the board fails and names it.
    write(&root, "proj/p.kicad_pcb", &PCB.replace("\"R2\"", "\"R1\""));
    let b = c.call("voltage_board_check", json!({"project": "proj/p.kicad_pro"})).unwrap();
    assert_eq!((b["verdict"].as_str(), b["exit_code"].as_i64()), (Some("FAIL"), Some(3)), "{b}");
    assert!(serde_json::to_string(&b["result"]).unwrap().contains("R1"));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_schematic_is_read_as_the_command_line_reads_it_and_the_divider_is_right_by_hand() {
    let base = tree("sch");
    let root = base.join("root");
    let mut c = Client::start(&root);
    let a = c.call("voltage_read_schematic", json!({"file": "sch/div.kicad_sch"})).unwrap();
    let (code, json) = cli(&["bring", &path(&root, "sch/div.kicad_sch"), "--json"]);
    assert_eq!(a["result"], json);
    assert_eq!((a["exit_code"].as_i64(), code), (Some(0), 0));
    // 3.3 V over 10 k and 22 k gives 3.3 * 22 / 32 = 2.26875 V, by hand.
    let fb = a["result"]["at_rest"].as_array().unwrap().iter().find(|n| n["net"] == "FB").unwrap_or_else(|| panic!("{a}"))["volts"].as_f64().unwrap();
    assert!((fb - 2.26875).abs() < 1e-6, "{fb}");
    assert!(a["verdict"].is_null());
    // A supply whose name gives no voltage is said, and then given by the agent: 6.4 * 22 / 32 = 4.4 V.
    write(&root, "sch/vcc.kicad_sch", &divider().replace("+3V3", "VCC"));
    let a = c.call("voltage_read_schematic", json!({"file": "sch/vcc.kicad_sch"})).unwrap();
    assert!(a["reason"].as_str().unwrap().contains("The voltage of VCC is not known"), "{a}");
    let a = c.call("voltage_read_schematic", json!({"file": "sch/vcc.kicad_sch", "volts": {"VCC": 6.4}})).unwrap();
    let fb = a["result"]["at_rest"].as_array().unwrap().iter().find(|n| n["net"] == "FB").unwrap_or_else(|| panic!("{a}"))["volts"].as_f64().unwrap();
    assert!((fb - 4.4).abs() < 1e-6, "{fb}");
    let e = c.call("voltage_read_schematic", json!({"file": "sch/div.kicad_sch", "volts": {"FB": "x"}})).unwrap_err();
    assert!(e.contains("`volts`") && e.contains("number"), "{e}");
    let e = c.call("voltage_read_schematic", json!({"file": "sch/div.kicad_sch", "volts": {"VDD": 3}})).unwrap_err();
    assert!(e.contains("has no net VDD"), "a name that fits no net is not dropped without a word: {e}");
    assert!(c.call("voltage_read_schematic", json!({"file": "drawings/rc.asc"})).unwrap_err().contains("not a .kicad_sch"));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn two_boms_compare_as_the_command_line_does() {
    let base = tree("bom");
    let root = base.join("root");
    let mut c = Client::start(&root);
    let a = c.call("voltage_compare_boms", json!({"a": "boms/a.csv", "b": "boms/b.csv"})).unwrap();
    let (code, json) = cli(&["compare", &path(&root, "boms/a.csv"), &path(&root, "boms/b.csv"), "--bom", "--values"]);
    for k in ["added", "removed", "changed", "exit_code", "not_checked"] {
        assert_eq!(a["result"][k], json[k], "{k}");
    }
    assert_eq!((a["result"]["a"].as_str(), a["result"]["b"].as_str()), (Some("boms/a.csv"), Some("boms/b.csv")), "named from the root");
    let changed = a["result"]["changed"].to_string();
    assert!(changed.contains("R3") && changed.contains("4k7") && changed.contains("2k2"), "the agent sees what changed: {changed}");
    assert_eq!((a["exit_code"].as_i64(), a["verdict"].as_str(), code), (Some(1), Some("FAIL"), 1));
    assert!(a["reason"].as_str().unwrap().contains("1 changed"), "{a}");
    let same = c.call("voltage_compare_boms", json!({"a": "boms/a.csv", "b": "boms/same.csv", "key": "designator"})).unwrap();
    assert_eq!((same["verdict"].as_str(), same["exit_code"].as_i64()), (Some("PASS"), Some(0)), "{same}");
    let e = c.call("voltage_compare_boms", json!({"a": "boms/a.csv", "b": "boms/b.csv", "key": "colour"})).unwrap_err();
    assert!(e.contains("`key`") && e.contains("designator or part_number"), "{e}");
    let e = c.call("voltage_compare_boms", json!({"a": "caps/rc-step.csv", "b": "boms/b.csv"})).unwrap_err();
    assert!(e.contains("not compared"), "{e}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_capture_is_measured_and_judged_by_nothing() {
    let base = tree("measure");
    let mut c = Client::start(&base.join("root"));
    let a = c.call("voltage_measure_capture", json!({"file": "caps/rc-step.csv"})).unwrap();
    let ch = &a["result"]["channels"][0];
    // The sample is a 5 V step through 10 kOhm and 100 nF, read for 8 ms: it ends at 5 V (1 - e^-7.7 of it is left).
    assert_eq!((ch["channel"].as_str(), ch["unit"].as_str(), ch["samples"].as_u64()), (Some("CH1"), Some("V"), Some(900)), "{a}");
    let m = &ch["measured"];
    assert!((m["highest"].as_f64().unwrap() - 5.0).abs() < 0.1 && m["lowest"].as_f64().unwrap().abs() < 0.1, "{ch}");
    assert!(a["verdict"].is_null() && a["exit_code"].is_null());
    assert_eq!(a["sha256"]["caps/rc-step.csv"], quarter_report::sha256(&std::fs::read(base.join("root/caps/rc-step.csv")).unwrap()));
    // The same numbers as in a check of the folder, for they are measured by the same code.
    let folder = c.call("voltage_bench_check", json!({"folder": "caps"})).unwrap();
    assert_eq!(folder["result"]["channels"], a["result"]["channels"]);
    // A BOM has no capture in it.
    let e = c.call("voltage_measure_capture", json!({"file": "boms/a.csv"})).unwrap_err();
    assert!(e.contains("boms/a.csv was not read"), "{e}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_calculator_matches_the_closed_form_and_its_inputs_are_checked() {
    let base = tree("calc");
    let mut c = Client::start(&base.join("root"));
    let list = c.call("voltage_list_calculators", json!({})).unwrap();
    assert_eq!(list["cut_off"], json!([]), "every calculator is in the list");
    assert_eq!(list["result"]["calculators"].as_array().unwrap().len(), voltage::calc::ALL.len());
    let lc = list["result"]["calculators"].as_array().unwrap().iter().find(|k| k["id"] == "lc").unwrap();
    assert_eq!(lc["inputs"], json!({"coil": "H", "capacitor": "F"}));
    let one = c.call("voltage_list_calculators", json!({"calculator": "lc"})).unwrap();
    assert_eq!((one["result"]["calculators"][0]["inputs"][0]["key"].as_str(), one["result"]["calculators"][0]["inputs"][0]["value"].as_f64()), (Some("coil"), Some(1e-5)), "{one}");
    // f = 1 / (2 pi sqrt(L C)) with L = 10 uH and C = 100 nF: sqrt(1e-12) = 1e-6 exactly, so f = 1 / (2 pi 1e-6) = 159154.9431 Hz.
    for inputs in [json!({"Coil": 1e-5, "capacitor": 1e-7}), json!({"coil": "10u", "capacitor": "100 nF"})] {
        let a = c.call("voltage_calculate", json!({"calculator": "lc", "inputs": inputs})).unwrap();
        let main = &a["result"]["outputs"][0];
        assert_eq!((main["unit"].as_str(), main["main"].as_bool()), (Some("Hz"), Some(true)));
        assert!((main["value"].as_f64().unwrap() - 159154.9431).abs() < 0.01, "{main}");
        assert!(a["verdict"].is_null() && !a["reason"].as_str().unwrap().contains("starting value"), "{a}");
    }
    let e = c.call("voltage_calculate", json!({"calculator": "nope", "inputs": {}})).unwrap_err();
    assert!(e.contains("no calculator nope") && e.contains("divider") && e.contains("lc"), "{e}");
    // An option of the command line is no calculator and no input: --smith writes a file.
    let e = c.call("voltage_calculate", json!({"calculator": "--smith", "inputs": {}})).unwrap_err();
    assert!(e.contains("no calculator --smith"), "{e}");
    let e = c.call("voltage_calculate", json!({"calculator": "lmatch", "inputs": {"--smith": "match.svg"}})).unwrap_err();
    assert!(e.contains("`inputs`") && !base.join("root/match.svg").exists(), "{e}");
    let e = c.call("voltage_calculate", json!({"calculator": "lc", "inputs": {"Coil": 1e-5, "Capacitor": 1e-7, "Henry": 1}})).unwrap_err();
    assert!(e.contains("no input called Henry") && e.contains("coil"), "{e}");
    let e = c.call("voltage_calculate", json!({"calculator": "lc", "inputs": {"Coil": 1e-5, "Capacitor": -1}})).unwrap_err();
    assert!(e.contains("Capacitor has to be more than nothing"), "a value that the calculator refuses is said, not guessed: {e}");
    let e = c.call("voltage_calculate", json!({"calculator": "lc", "inputs": {"Coil": [1]}})).unwrap_err();
    assert!(e.contains("Coil must be a number"), "{e}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_limit_in_a_calculator_gives_a_verdict_and_never_on_a_starting_value() {
    let base = fresh("calclimit");
    let mut c = Client::start(&base.join("root"));
    // A linear regulator by hand: (5 - 3.3) V * 0.3 A = 0.51 W, and 0.51 W * 60 °C/W = 30.6 °C over the air.
    for (air, gets, word, code) in [(40., 70.6, "PASS", 0), (110., 140.6, "FAIL", 3)] {
        let a = c.call("voltage_calculate", json!({"calculator": "linear", "inputs": {"Input": 5, "Output": 3.3, "Current": 0.3, "Thermal resistance to air": 60, "Air": air, "Limit of the chip": 125}})).unwrap();
        assert!((a["result"]["outputs"][0]["value"].as_f64().unwrap() - gets).abs() < 1e-9, "{a}");
        assert_eq!((a["verdict"].as_str(), a["exit_code"].as_i64()), (Some(word), Some(code)), "{a}");
    }
    let a = c.call("voltage_calculate", json!({"calculator": "linear", "inputs": {"Input": 5, "Output": 3.3, "Current": 0.3, "Thermal resistance to air": 60, "Limit of the chip": 125}})).unwrap();
    assert_eq!((a["verdict"].as_str(), a["exit_code"].as_i64()), (Some("Not checked"), Some(5)), "{a}");
    assert!(a["reason"].as_str().unwrap().contains("You did not give air"), "{a}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_wrong_argument_says_which_field_and_what_is_allowed() {
    let base = tree("args");
    let mut c = Client::start(&base.join("root"));
    let e = c.call("voltage_measure_capture", json!({})).unwrap_err();
    assert!(e.contains("`file` is needed"), "{e}");
    let e = c.call("voltage_measure_capture", json!({"file": "caps/rc-step.csv", "unit": "V"})).unwrap_err();
    assert!(e.contains("`unit` is not an argument") && e.contains("The arguments are: file"), "{e}");
    let e = c.call("voltage_measure_capture", json!({"file": 3})).unwrap_err();
    assert!(e.contains("`file` must be a string"), "{e}");
    let e = c.call("voltage_calculate", json!({"calculator": "lc", "inputs": "many"})).unwrap_err();
    assert!(e.contains("`inputs` must be an object"), "{e}");
    let r = c.request("tools/call", json!({"name": "voltage_format_disk", "arguments": {}}));
    assert_eq!(r["error"]["code"], -32602, "{r}");
    let _ = std::fs::remove_dir_all(&base);
}

const ONE_PATH: [(&str, &str); 6] = [("voltage_measure_capture", "file"), ("voltage_read_schematic", "file"), ("voltage_check_drawing", "file"), ("voltage_board_check", "project"), ("voltage_bench_check", "folder"), ("voltage_list_files", "path")];

#[test]
fn a_path_outside_the_root_is_refused_by_every_tool_that_takes_one() {
    let base = tree("outside");
    let root = base.join("root");
    let mut c = Client::start(&root);
    let secret = base.join("outside/secret.csv").to_string_lossy().into_owned();
    // What is not there is refused in the same words: whether a file outside exists is not said either.
    let missing = base.join("outside/nope.csv").to_string_lossy().into_owned();
    // The root by its name, and then out of it.
    let through = format!("{}/../outside/secret.csv", root.display());
    for given in ["../outside/secret.csv", "caps/../../outside/secret.csv", "../outside/nope.csv", "..", &secret, &missing, &through, "/etc/hostname", "/"] {
        for (tool, field) in ONE_PATH {
            let e = c.call(tool, json!({field: given})).unwrap_err();
            assert!(e.contains(&format!("`{field}`")) && e.contains("outside the folder"), "{tool} {given}: {e}");
        }
    }
    let e = c.call("voltage_compare_boms", json!({"a": "boms/a.csv", "b": "../outside/secret.csv"})).unwrap_err();
    assert!(e.contains("`b`") && e.contains("outside"), "{e}");
    for (tool, field, given) in [("voltage_bench_check", "folder", "power-up-captures"), ("voltage_check_drawing", "file", "drawings/rc.asc")] {
        let e = c.call(tool, json!({field: given, "limits": &secret})).unwrap_err();
        assert!(e.contains("`limits`") && e.contains("outside"), "{e}");
    }
    // A whole path below the root, and one that goes up and stays inside, are fine.
    for given in [path(&root, "caps/rc-step.csv"), "boms/../caps/./rc-step.csv".into(), "caps\\rc-step.csv".into()] {
        assert!(c.call("voltage_measure_capture", json!({"file": &given})).is_ok(), "{given}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// The same on every system. On Windows asking whether `\\host\share` is there signs the person in at that host, so these are
/// refused by their words, before the disk is asked.
#[test]
fn a_windows_path_to_another_place_is_refused_on_every_system() {
    let base = tree("windows");
    let mut c = Client::start(&base.join("root"));
    for given in [r"\\host\share\x.csv", "//host/share/x.csv", r"\\?\UNC\host\share\x.csv", r"\\.\pipe\x", r"Z:\x.csv", "Z:x.csv", r"C:\Windows\win.ini", r"\Windows\win.ini", r"..\outside\secret.csv", r"caps\..\..\outside\secret.csv", "file://host/x.csv", "caps/rc-step.csv:stream"] {
        for (tool, field) in ONE_PATH {
            let e = c.call(tool, json!({field: given})).unwrap_err();
            assert!(e.contains("outside the folder"), "{tool} {given}: {e}");
        }
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_sheet_outside_the_project_is_not_read() {
    let base = tree("sheets");
    let root = base.join("root");
    write(&base, "outside/more.kicad_sch", SCH);
    let mut c = Client::start(&root);
    for (sheet, why) in [("../../outside/more.kicad_sch", "outside the project folder"), ("//host/share/x.kicad_sch", "different drive or computer"), ("Z:/x.kicad_sch", "different drive or computer")] {
        write(&root, "proj2/p.kicad_sch", &SCH.replace("(lib_symbols", &format!("(sheet (at 0 0) (property \"Sheetfile\" \"{sheet}\" (at 0 0 0)))\n(lib_symbols")));
        write(&root, "proj2/p.kicad_pcb", PCB);
        let e = c.call("voltage_board_check", json!({"project": "proj2"})).unwrap_err();
        assert!(e.contains("sheet") && e.contains(why) && e.contains("not read"), "{e}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_out_of_the_root_is_refused() {
    use std::os::unix::fs::symlink;
    let base = tree("links");
    let root = base.join("root");
    write(&base, "outside/limits.txt", "CH1 max <= 9 V\n");
    write(&base, "outside/p.kicad_sch", SCH);
    write(&base, "outside/p.kicad_pcb", PCB);
    // To a file, by a whole path and by a short one; through a folder; through a second link.
    symlink("../../outside/secret.csv", root.join("caps/short.csv")).unwrap();
    symlink(base.join("outside"), root.join("away")).unwrap();
    symlink("away", root.join("again")).unwrap();
    let mut c = Client::start(&root);
    for given in ["links-leak.csv", "caps/short.csv", "away/secret.csv", "again/secret.csv", "again/nope.csv"] {
        let e = c.call("voltage_measure_capture", json!({"file": given})).unwrap_err();
        assert!(e.contains("outside the folder"), "{given}: {e}");
    }
    assert!(c.call("voltage_list_files", json!({"path": "away"})).unwrap_err().contains("outside the folder"));
    // A folder with such a link in it is not handed to the bench: the library would follow the link.
    for folder in ["links", "caps"] {
        let e = c.call("voltage_bench_check", json!({"folder": folder})).unwrap_err();
        assert!(e.contains("outside") && e.contains("Nothing was read"), "{e}");
    }
    // Each file that the board check opens by its name.
    for (n, linked) in ["p.kicad_sch", "p.kicad_pcb", "limits.txt"].into_iter().enumerate() {
        let dir = format!("linked-{n}");
        for (name, text) in [("p.kicad_sch", SCH), ("p.kicad_pcb", PCB)] {
            if name != linked {
                write(&root, &format!("{dir}/{name}"), text);
            }
        }
        symlink(base.join("outside").join(linked), root.join(&dir).join(linked)).unwrap();
        let e = c.call("voltage_board_check", json!({"project": dir})).unwrap_err();
        assert!(e.contains(linked) && e.contains("outside") && e.contains("Nothing was checked"), "{e}");
    }
    // Links that stay inside are fine, and two that lead to each other come to an end.
    symlink(root.join("caps/rc-step.csv"), root.join("inside.csv")).unwrap();
    symlink("caps", root.join("folder")).unwrap();
    symlink("two.csv", root.join("one.csv")).unwrap();
    symlink("one.csv", root.join("two.csv")).unwrap();
    for given in ["inside.csv", "folder/rc-step.csv"] {
        assert!(c.call("voltage_measure_capture", json!({"file": given})).is_ok(), "{given}");
    }
    assert!(c.call("voltage_measure_capture", json!({"file": "one.csv"})).unwrap_err().contains("links in it"));
    let _ = std::fs::remove_dir_all(&base);
}

/// The library looks for the lab table of a rails.txt among hidden names too.
#[cfg(unix)]
#[test]
fn a_hidden_lab_table_that_is_a_link_out_is_refused() {
    let base = tree("hiddenlab");
    let root = base.join("root");
    write(&root, "hid/rails.txt", "rail 3V3 3.3 V max 450 mA from 5V0\nsupply 5V0 5.0 V max 1.5 A\n");
    write(&root, "hid/c.csv", "Time (s),CH1 (V)\n0,1\n1,2\n2,3\n");
    std::os::unix::fs::symlink(base.join("outside/secret.csv"), root.join("hid/.x.lab.csv")).unwrap();
    let mut c = Client::start(&root);
    let e = c.call("voltage_bench_check", json!({"folder": "hid"})).unwrap_err();
    assert!(e.contains("hid/.x.lab.csv is outside") && e.contains("Nothing was read"), "{e}");
    let _ = std::fs::remove_dir_all(&base);
}

/// To open a pipe waits until somebody writes into it, and a server that waits answers nobody.
#[cfg(unix)]
#[test]
fn a_pipe_is_refused_and_never_opened() {
    let base = tree("pipe");
    let pipe = base.join("root/caps/pipe.csv");
    assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let mut c = Client::start(&base.join("root"));
    for (tool, field, given) in [("voltage_measure_capture", "file", "caps/pipe.csv"), ("voltage_bench_check", "folder", "caps")] {
        let e = c.call(tool, json!({field: given})).unwrap_err();
        assert!(e.contains("caps/pipe.csv is neither a file nor a folder"), "{e}");
    }
    // A sheet that a schematic names is opened by the library, not by an argument. It is not waited for either.
    let root = base.join("root");
    write(&root, "piped/p.kicad_sch", &SCH.replace("(lib_symbols", "(sheet (at 0 0) (property \"Sheetfile\" \"pipe.kicad_sch\" (at 0 0 0)))\n(lib_symbols"));
    assert!(Command::new("mkfifo").arg(root.join("piped/pipe.kicad_sch")).status().unwrap().success());
    let e = c.call("voltage_read_schematic", json!({"file": "piped/p.kicad_sch"})).unwrap_err();
    assert!(e.contains("pipe.kicad_sch is not there"), "{e}");
    let _ = std::fs::remove_dir_all(&base);
}

/// A folder is often opened by a link to it: whole paths in either way are below the root.
#[cfg(unix)]
#[test]
fn a_root_that_is_itself_a_link_is_served() {
    let base = tree("alias");
    let alias = base.join("alias");
    std::os::unix::fs::symlink(base.join("root"), &alias).unwrap();
    let mut c = Client::start(&alias);
    for given in [path(&alias, "caps/rc-step.csv"), path(&base.join("root"), "caps/rc-step.csv"), "caps/rc-step.csv".into()] {
        assert!(c.call("voltage_measure_capture", json!({"file": &given})).is_ok(), "{given}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_missing_file_is_named_and_the_way_out_is_said() {
    let base = tree("missing");
    let mut c = Client::start(&base.join("root"));
    let e = c.call("voltage_measure_capture", json!({"file": "caps/nope.csv"})).unwrap_err();
    assert!(e.contains("`file`") && e.contains("nope.csv") && e.contains("voltage_list_files"), "{e}");
    let e = c.call("voltage_bench_check", json!({"folder": "caps/nope"})).unwrap_err();
    assert!(e.contains("nope"), "{e}");
    let e = c.call("voltage_measure_capture", json!({"file": "caps"})).unwrap_err();
    assert!(e.contains("is not a file"), "{e}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_huge_file_is_refused_before_it_is_read() {
    let base = tree("huge");
    let root = base.join("root");
    // A sparse file: it is 65 MiB long and holds no bytes on disk.
    std::fs::File::create(root.join("caps/huge.csv")).unwrap().set_len(65 << 20).unwrap();
    let mut c = Client::start(&root);
    for (tool, field, given) in [("voltage_measure_capture", "file", "caps/huge.csv"), ("voltage_bench_check", "folder", "caps"), ("voltage_check_drawing", "file", "caps/huge.csv")] {
        let e = c.call(tool, json!({field: given})).unwrap_err();
        assert!(e.contains("is 65 MB, larger than the 64 MB") && e.contains("Nothing was read"), "{tool}: {e}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_damaged_file_gets_an_answer_and_the_server_goes_on() {
    let base = tree("damaged");
    let root = base.join("root");
    write(&root, "bad/empty.csv", "");
    write(&root, "bad/nan.csv", "Time (s),CH1 (V)\n0,NaN\n1,inf\n2,-inf\n");
    write(&root, "bad/junk.csv", &"\u{0}\u{1}\u{2},,,\n".repeat(50));
    write(&root, "bad/deep.kicad_sch", &"(".repeat(200_000));
    write(&root, "bad/cut.kicad_sch", "(kicad_sch (version 20231120) (symbol (lib_id \"Device:R\") (at 1 ");
    write(&root, "bad/wide.csv", &format!("t,{}\n1,2\n", "c,".repeat(40_000)));
    write(&root, "bad/junk.asc", "Version 4\nSHEET 1 880 680\nWIRE nope\nSYMBOL\n");
    let mut c = Client::start(&root);
    for f in ["bad/empty.csv", "bad/nan.csv", "bad/junk.csv", "bad/wide.csv"] {
        if let Err(e) = c.call("voltage_measure_capture", json!({"file": f})) {
            assert!(!e.contains("Voltage has a fault"), "a reader panicked on {f}: {e}");
        }
    }
    let e = c.call("voltage_read_schematic", json!({"file": "bad/deep.kicad_sch"})).unwrap_err();
    assert!(e.contains("brackets go deeper"), "{e}");
    assert!(c.call("voltage_read_schematic", json!({"file": "bad/cut.kicad_sch"})).is_err());
    assert!(c.call("voltage_check_drawing", json!({"file": "bad/junk.asc"})).is_err());
    let _ = c.call("voltage_bench_check", json!({"folder": "bad"}));
    // After all of that it still answers.
    assert!(c.call("voltage_list_calculators", json!({})).is_ok());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_folder_without_limits_is_not_checked_and_never_passes() {
    let base = tree("nolimits");
    let root = base.join("root");
    let mut c = Client::start(&root);
    let a = c.call("voltage_bench_check", json!({"folder": "caps"})).unwrap();
    assert_eq!((a["verdict"].as_str(), a["exit_code"].as_i64()), (Some("Not checked"), Some(5)), "{a}");
    assert!(a["reason"].as_str().unwrap().contains("No limits set") && a["reason"].as_str().unwrap().contains("limits.txt"), "{a}");
    // A list with nearly the right name is named, with what to do about it.
    write(&root, "caps/limits.txt.txt", "CH1 max <= 4 V\n");
    let a = c.call("voltage_bench_check", json!({"folder": "caps"})).unwrap();
    assert!(a["exit_code"].as_i64() == Some(5) && a["reason"].as_str().unwrap().contains("limits.txt.txt: no limit in it was checked"), "{a}");
    std::fs::remove_file(root.join("caps/limits.txt.txt")).unwrap();
    // The step goes to 5 V: under 9 V, and over 4 V. The limits come from a file somewhere else below the root.
    for (most, word, code) in [("9", "PASS", 0), ("4", "FAIL", 3)] {
        write(&root, "lim/most.txt", &format!("CH1 max <= {most} V\n"));
        let a = c.call("voltage_bench_check", json!({"folder": "caps", "limits": "lim/most.txt"})).unwrap();
        assert_eq!((a["verdict"].as_str(), a["exit_code"].as_i64()), (Some(word), Some(code)), "{a}");
        assert!(a["sha256"]["lim/most.txt"].is_string() && a["sha256"]["rc-step.csv"].is_string(), "{a}");
    }
    // The list that is named may lie between the captures: it is no capture that was not read, as in the command.
    for name in ["most.txt", "most.csv"] {
        write(&root, &format!("caps/{name}"), "CH1 max <= 9 V\n");
        let a = c.call("voltage_bench_check", json!({"folder": "caps", "limits": format!("caps/{name}")})).unwrap();
        assert_eq!(a["exit_code"].as_i64(), Some(0), "{a}");
        std::fs::remove_file(root.join("caps").join(name)).unwrap();
    }
    // A list that was cut off in the middle, or that has an error in it, checks nothing.
    write(&root, "lim/most.txt", "CH1 max <= nine V\n");
    let e = c.call("voltage_bench_check", json!({"folder": "caps", "limits": "lim/most.txt"})).unwrap_err();
    assert!(e.contains("lim/most.txt has errors, so nothing was checked"), "{e}");
    let _ = std::fs::remove_dir_all(&base);
}

/// A drawing with steps that is stopped has some of its runs, and those look like all of them.
#[test]
fn a_simulation_that_takes_too_long_gives_no_verdict() {
    let base = tree("time");
    let root = base.join("root");
    let whole = std::fs::read_to_string(root.join("drawings/rc.asc")).unwrap();
    write(&root, "drawings/steps.asc", &format!("{whole}TEXT 96 720 Left 2 !.step temp 0 50 25\n"));
    let tools = registry(&root, Caps { simulation: std::time::Duration::ZERO, ..Caps::default() }).unwrap();
    for file in ["drawings/rc.asc", "drawings/steps.asc"] {
        let e = tools.call("voltage_check_drawing", json!({"file": file})).unwrap_err().to_string();
        assert!(e.contains("did not finish") && e.contains("Nothing was checked"), "{file}: {e}");
    }
    let e = tools.call("voltage_read_schematic", json!({"file": "sch/div.kicad_sch"})).unwrap_err().to_string();
    assert!(e.contains("did not finish"), "{e}");
    let _ = std::fs::remove_dir_all(&base);
}

/// The real board. The numbers are those of count.py beside it, which reads the files without any of our code.
#[test]
fn the_real_board_is_checked_as_on_the_command_line() {
    let base = glasgow("realboard");
    let root = base.join("root");
    let mut c = Client::start(&root);
    let a = c.call("voltage_board_check", json!({"project": "glasgow"})).unwrap();
    let (code, printed) = cli(&["check", &path(&root, "glasgow"), "--json"]);
    assert_eq!((&a["result"], a["exit_code"].as_i64(), code), (&printed, Some(5), 5));
    assert_eq!(a["verdict"], "Not checked", "there is no limits.txt, so the rails were not checked: {a}");
    assert!(a["reason"].as_str().unwrap().starts_with("glasgow: 4 passed, 0 failed, 1 not checked"), "{a}");
    let held: Vec<&str> = a["result"]["checks"].as_array().unwrap().iter().map(|c| c["held"].as_str().unwrap()).collect();
    assert_eq!(held, ["265 references on the board", "190 parts in 3 sheet files", "192 named nets, 1024 pads, 12 nets with a zone", "257 parts of the schematic, 4 sheets", ""]);
    let read: Vec<&String> = a["sha256"].as_object().unwrap().keys().collect();
    assert_eq!(read, ["glasgow.kicad_pcb", "glasgow.kicad_sch", "io_banks.kicad_sch", "io_buffer.kicad_sch"]);
    assert_eq!(a["sha256"]["glasgow.kicad_pcb"], quarter_report::sha256(&std::fs::read(root.join("glasgow/glasgow.kicad_pcb")).unwrap()));
    // With its three supplies named (made up here: the project has no such file) every check passes. One that it does not
    // have fails, by name.
    write(&root, "glasgow/limits.txt", "rail +3V3 3.3 V ±3 %\nrail +1V2 1.2 V ±3 %\nsupply +5V 5.0 V\n");
    let a = c.call("voltage_board_check", json!({"project": "glasgow/glasgow.kicad_pro"})).unwrap();
    assert_eq!((a["verdict"].as_str(), a["exit_code"].as_i64()), (Some("PASS"), Some(0)), "{a}");
    write(&root, "glasgow/limits.txt", "rail +3V3 3.3 V ±3 %\nrail +9V 9 V ±3 %\n");
    let a = c.call("voltage_board_check", json!({"project": "glasgow"})).unwrap();
    assert_eq!((a["verdict"].as_str(), a["exit_code"].as_i64(), &a["result"]["checks"][4]["found"]), (Some("FAIL"), Some(3), &json!(["+9V"])), "{a}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_real_schematic_is_read_with_its_sheets_and_supplies() {
    let base = glasgow("realsch");
    let root = base.join("root");
    let mut c = Client::start(&root);
    let a = c.call("voltage_read_schematic", json!({"file": "glasgow/glasgow.kicad_sch"})).unwrap();
    let (code, printed) = cli(&["bring", &path(&root, "glasgow/glasgow.kicad_sch"), "--json"]);
    assert_eq!(a["exit_code"], code);
    as_printed(&a, &printed);
    // Its power symbols are +3.3V, +5V and +1V2, and GND (counted in the three files by python3).
    let mut volts: Vec<f64> = printed["supplies"].as_array().unwrap().iter().map(|s| s["volts"].as_f64().unwrap()).collect();
    volts.sort_by(f64::total_cmp);
    assert_eq!(volts, [1.2, 3.3, 5.0], "{printed}");
    // U20, a DAC, is on io_buffer.kicad_sch: the other sheets were followed, and what is not simulated is named.
    assert!(printed["left_out"].as_array().unwrap().iter().any(|l| l["part"] == "U20" && l["value"] == "DAC081C081CIMK"), "{printed}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_real_files_are_listed_with_the_tool_that_reads_each() {
    let base = glasgow("reallist");
    let mut c = Client::start(&base.join("root"));
    let a = c.call("voltage_list_files", json!({})).unwrap();
    let files: Vec<(&str, &str)> = a["result"]["files"].as_array().unwrap().iter().map(|f| (f["path"].as_str().unwrap(), f["read_with"][0].as_str().unwrap())).collect();
    assert_eq!(files, [("glasgow/glasgow.kicad_pcb", "voltage_board_check"), ("glasgow/glasgow.kicad_pro", "voltage_board_check"), ("glasgow/glasgow.kicad_sch", "voltage_read_schematic"), ("glasgow/io_banks.kicad_sch", "voltage_read_schematic"), ("glasgow/io_buffer.kicad_sch", "voltage_read_schematic")]);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn malformed_json_gets_a_parse_error_and_the_server_goes_on() {
    let base = tree("json");
    let mut c = Client::start(&base.join("root"));
    for line in ["{nope", "[1,2]", "{\"jsonrpc\":\"2.0\",\"id\":9}", "{\"jsonrpc\":\"1.0\",\"id\":9,\"method\":\"ping\"}"] {
        c.send_line(line);
        let r = c.recv();
        assert!(r["error"]["code"].is_i64(), "{line}: {r}");
    }
    let r = c.request("tools/call", json!({"name": "voltage_calculate", "arguments": [1]}));
    assert_eq!(r["error"]["code"], -32602, "{r}");
    assert!(c.call("voltage_list_calculators", json!({})).is_ok());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_root_has_to_be_a_folder_that_exists() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    for args in [vec!["mcp", "--root", file], vec!["mcp", "--root"], vec!["mcp", "--root", ".", "more"], vec!["mcp", "--write", "."]] {
        let o = Command::new(VOLTAGE).args(&args).stdin(Stdio::null()).output().unwrap();
        assert_eq!((o.status.code(), o.stdout.len()), (Some(2), 0), "{args:?}");
    }
    let o = Command::new(VOLTAGE).args(["mcp", "--root", "/no/such/folder/anywhere"]).stdin(Stdio::null()).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    let o = Command::new(VOLTAGE).args(["mcp"]).stdin(Stdio::null()).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("--root"));
}

#[test]
fn nothing_under_the_root_changed_after_every_tool_was_called() {
    let base = tree("readonly");
    let root = base.join("root");
    let before = snapshot(&base);
    {
        let mut c = Client::start(&root);
        let calls: [(&str, Value); 9] = [
            ("voltage_list_files", json!({})),
            ("voltage_read_schematic", json!({"file": "sch/div.kicad_sch"})),
            ("voltage_board_check", json!({"project": "proj"})),
            ("voltage_bench_check", json!({"folder": "power-up-captures"})),
            ("voltage_check_drawing", json!({"file": "drawings/rc.asc"})),
            ("voltage_compare_boms", json!({"a": "boms/a.csv", "b": "boms/b.csv"})),
            ("voltage_measure_capture", json!({"file": "caps/rc-step.csv"})),
            ("voltage_list_calculators", json!({})),
            ("voltage_calculate", json!({"calculator": "lc", "inputs": {"Coil": 1e-5, "Capacitor": 1e-7}})),
        ];
        assert_eq!(calls.iter().map(|c| c.0).collect::<Vec<_>>(), ALL);
        for (tool, args) in calls {
            assert!(c.call(tool, args).is_ok(), "{tool}");
        }
    }
    assert_eq!(snapshot(&base), before);
    let _ = std::fs::remove_dir_all(&base);
}

/// The names of the tools in the sentence of README step 7 that starts with `marker`, up to its full stop.
fn readme_names(marker: &str) -> Vec<String> {
    let step = include_str!("../examples/agent/README.md").lines().find(|l| l.starts_with("7.")).expect("step 7");
    let from = step.find(marker).unwrap_or_else(|| panic!("step 7 does not say `{marker}`: {step}")) + marker.len();
    let said = step[from..].split(". ").next().unwrap().trim_end_matches('.');
    let mut names: Vec<String> = said.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| w.starts_with("voltage_")).map(String::from).collect();
    names.sort();
    names
}

#[test]
fn the_readme_names_exactly_the_tools_whose_verdict_or_sha256_is_null() {
    let base = tree("readme");
    let mut c = Client::start(&base.join("root"));
    let calls = [
        ("voltage_list_files", json!({})),
        ("voltage_read_schematic", json!({"file": "sch/div.kicad_sch"})),
        ("voltage_board_check", json!({"project": "proj"})),
        ("voltage_bench_check", json!({"folder": "caps"})),
        ("voltage_check_drawing", json!({"file": "drawings/rc.asc"})),
        ("voltage_compare_boms", json!({"a": "boms/a.csv", "b": "boms/b.csv"})),
        ("voltage_measure_capture", json!({"file": "caps/rc-step.csv"})),
        ("voltage_list_calculators", json!({})),
        ("voltage_calculate", json!({"calculator": "lc", "inputs": {"Coil": 1e-5, "Capacitor": 1e-7}})),
    ];
    assert_eq!(calls.len(), ALL.len());
    let (mut no_verdict, mut no_sha) = (vec![], vec![]);
    for (tool, args) in calls {
        let a = c.call(tool, args).unwrap();
        if a["verdict"].is_null() {
            no_verdict.push(tool.to_string());
        }
        if a["sha256"].is_null() {
            no_sha.push(tool.to_string());
        }
    }
    no_verdict.sort();
    no_sha.sort();
    assert!(!no_verdict.is_empty() && !no_sha.is_empty());
    assert_eq!(readme_names("verdict is null:"), no_verdict, "README step 7 and the tools disagree about the verdict");
    assert_eq!(readme_names("sha256 is null:"), no_sha, "README step 7 and the tools disagree about the sha256");
    let _ = std::fs::remove_dir_all(&base);
}
