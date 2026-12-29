//! `voltage synth`, with a FAKE yosys: a small script that prints a stat block and messages. Their text is WRITTEN from the
//! output format that Yosys documents; it was NOT captured from a real run. The folder is a counter and its testbench.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

const STAT: &str = "=== counter ===\n\n   Number of wires:                  9\n   Number of cells:                 12\n     SB_CARRY                        2\n     SB_DFFSR                        4\n     SB_LUT4                         6\n\n";
const GENERIC: &str = "=== counter ===\n\n   Number of cells:                 10\n     $_DFF_P_                        4\n     $_XOR_                          6\n\n";

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("voltage-synth-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("rtl")).unwrap();
    std::fs::write(d.join("rtl/counter.v"), "module counter(input clk, input rst, output reg [3:0] q);\n  always @(posedge clk) if (rst) q <= 0; else q <= q + 1;\nendmodule\n").unwrap();
    std::fs::write(d.join("tb.v"), "module tb;\n  reg clk = 0, rst = 1; wire [3:0] q;\n  counter dut(clk, rst, q);\n  initial #10 $finish;\nendmodule\n").unwrap();
    d
}

fn fake(d: &Path, text: &str, code: i32) -> PathBuf {
    let p = d.join("fake-yosys");
    std::fs::write(&p, format!("#!/bin/sh\ncat <<'EOF'\n{text}\nEOF\nexit {code}\n")).unwrap();
    std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    p
}

fn voltage(d: &Path, yosys: &str, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("synth").arg(d).args(args).arg("--trust").env("VOLTAGE_YOSYS", yosys).output().unwrap();
    (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

#[test]
fn a_design_is_synthesized_and_the_counts_are_said_with_what_was_not_done() {
    let d = folder("ok");
    let y = fake(&d, STAT, 0);
    let (code, out, err) = voltage(&d, y.to_str().unwrap(), &["--target", "ice40"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.starts_with("Synthesized for iCE40: 6 LUTs, 4 flip-flops. Not placed, not routed, no timing."), "{out}");
    let (code, out, _) = voltage(&d, y.to_str().unwrap(), &["--json", "--top", "counter"]);
    let j: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((code, j["result"].as_str(), j["target"].as_str(), j["top"].as_str(), j["not_done"].as_str()), (0, Some("synthesized"), Some("generic"), Some("counter"), Some("Not placed, not routed, no timing.")), "{out}");
    let y = fake(&d, GENERIC, 0);
    let (_, out, _) = voltage(&d, y.to_str().unwrap(), &["--json"]);
    let j: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((j["cells"].as_u64(), j["luts"].is_null(), j["flip_flops"].as_u64()), (Some(10), true, Some(4)), "{out}");
    // The page and the workbook carry the target and the words.
    let (to, xl) = (d.join("synth.html"), d.join("synth.xlsx"));
    let (code, _, err) = voltage(&d, y.to_str().unwrap(), &["--to", to.to_str().unwrap(), "--to", xl.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    let page = std::fs::read_to_string(&to).unwrap();
    assert!(page.contains("generic gates") && page.contains("Not placed, not routed, no timing."), "the page names the target and what was not done");
    assert!(std::fs::metadata(&xl).unwrap().len() > 500);
}

#[test]
fn a_mistake_is_shown_at_its_file_and_line_and_the_exit_is_3() {
    let d = folder("err");
    let y = fake(&d, "rtl/counter.v:7: Warning: Identifier `\\en' is implicitly declared.\nrtl/counter.v:9: ERROR: syntax error, unexpected ';'", 1);
    let (code, out, _) = voltage(&d, y.to_str().unwrap(), &[]);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("rtl/counter.v:9: error: syntax error") && out.contains("rtl/counter.v:7: warning:"), "{out}");
    let (_, out, _) = voltage(&d, y.to_str().unwrap(), &["--json"]);
    let j: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((j["messages"][1]["line"].as_u64(), j["messages"][1]["error"].as_bool(), j["cells"].is_null()), (Some(9), Some(true), true), "{out}");
}

#[test]
fn a_missing_yosys_exits_5_with_the_hint_and_no_zero() {
    let d = folder("none");
    let (code, out, _) = voltage(&d, "none", &[]);
    assert_eq!(code, 5, "{out}");
    assert!(out.starts_with("Not checked: Yosys is not installed") && !out.contains("Synthesized") && !out.contains("0 cells"), "{out}");
    let (code, out, _) = voltage(&d, "none", &["--json"]);
    let j: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((code, j["result"].as_str(), j["cells"].is_null()), (5, Some("yosys-missing"), true), "{out}");
    assert!(j["hint"].as_str().unwrap().contains("apt install --no-install-recommends yosys") || j["hint"].as_str().unwrap().contains("oss-cad-suite-build"));
}

/// The settings of this person are a folder of the test. The fake Yosys leaves a mark when it is started.
#[test]
fn a_folder_that_is_not_trusted_is_not_synthesized() {
    let (d, me) = (folder("trust"), folder("trust-me"));
    let mark = me.join("ran");
    let y = fake(&me, STAT, 0);
    let script = std::fs::read_to_string(&y).unwrap().replacen("#!/bin/sh\n", &format!("#!/bin/sh\ntouch '{}'\n", mark.display()), 1);
    std::fs::write(&y, script).unwrap();
    let go = |more: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("synth").arg(&d).args(more).env("VOLTAGE_YOSYS", &y).env("HOME", &me).env("XDG_CONFIG_HOME", me.join(".config")).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stderr).into_owned())
    };
    let (code, err) = go(&[]);
    assert!(code == 2 && err.contains("Nothing was run") && !mark.exists(), "{code} {err}");
    assert!(go(&["--trust"]).0 == 0 && mark.exists());
    std::fs::remove_file(&mark).unwrap();
    assert!(go(&[]).0 == 2 && !mark.exists(), "--trust is for one run");
    let list = me.join(if cfg!(target_os = "macos") { "Library/Application Support/Quarter/trusted-projects.json" } else { ".config/Quarter/trusted-projects.json" });
    voltage::Answers::at(&list).say(&d, true).unwrap();
    assert!(go(&[]).0 == 0 && mark.exists(), "the kept yes");
}

#[test]
fn bad_input_exits_2() {
    let d = folder("bad");
    let y = fake(&d, STAT, 0);
    let y = y.to_str().unwrap();
    for args in [&["--top", "nope"][..], &["--target", "stratix"], &["--wat"]] {
        assert_eq!(voltage(&d, y, args).0, 2, "{args:?}");
    }
    assert_eq!(Command::new(env!("CARGO_BIN_EXE_voltage")).args(["synth", "/no/such/folder"]).env("VOLTAGE_YOSYS", y).status().unwrap().code(), Some(2));
}
