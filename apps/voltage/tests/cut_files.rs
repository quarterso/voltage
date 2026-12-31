//! Every kind of file that Voltage reads, cut off at every byte (at 400 places when it is over 20 KB) and opened by the command
//! that a person uses. A cut file never crashes or hangs the command, and never gives a PASS that rests on what is missing.
//!
//! What may still pass: a text file cut exactly at the end of a line. A table, a limit list or a drawing says nowhere how many
//! lines it has, so nobody can see from the file that more followed, and the answer is that of the lines that are there. A file
//! that lost only its last line break holds all of its values, and may pass or be doubted, and so may one that ends between two
//! values: then single lines may say PASS on what is there, and the exit code says that not all was checked. A binary file says its own length:
//! it has to be refused at every byte.
//!
//! Voltage has no reader for LTspice .raw files: those are refused in words. A netlist (.cir, .net, .sp) says with `.end` where
//! it ends, so nothing of it is checked when it was cut anywhere before that, also at the end of a line.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-cut-{name}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn put(&self, name: &str, bytes: impl AsRef<[u8]>) -> &Dir {
        std::fs::write(self.0.join(name), bytes).unwrap();
        self
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn sample(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The exit code, and all that was said. A command that runs for 60 s hangs.
fn run(dir: &Dir, args: &[&str]) -> (i32, String, String) {
    let child = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&dir.0).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || tell.send(child.wait_with_output()));
    let o = told.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| panic!("{args:?} hangs")).unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

fn passes(code: i32, out: &str) -> bool {
    code == 0 || out.lines().any(|l| l.trim_start_matches('[').starts_with("PASS"))
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Rows of numbers, or a drawing: every PASS rests on what is there.
    Rows,
    /// A list of limits: each line is judged by itself, so the lines above a cut one keep their PASS, and the exit code must
    /// not be 0.
    List,
    /// The file of models: the transistor of the drawing is whole, and nothing that is used is missing, once its section is
    /// closed. The last thing in it is `RB=10)`, and `.endl` closes it, with or without the name.
    Models,
    /// A file that says its own length: refused at every byte.
    Sized,
}
use Kind::{List, Models, Rows, Sized};

/// Cuts `name` at every place and runs the command.
fn cut(dir: &Dir, name: &str, whole: &[u8], args: &[&str], kind: Kind) {
    dir.put(name, whole);
    let (code, out, err) = run(dir, args);
    assert!(passes(code, &out), "the whole {name} has to pass, or this test shows nothing: {code} {out} {err}");
    let step = if whole.len() > 20_000 { whole.len() / 400 } else { 1 };
    // What is behind the last value: line breaks and the commas of empty cells.
    let bare = whole.iter().rposition(|b| !matches!(b, b'\n' | b'\r' | b',' | b' ')).map_or(0, |i| i + 1);
    let mut bad = vec![];
    for at in (0..whole.len()).step_by(step) {
        dir.put(name, &whole[..at]);
        let (code, out, err) = run(dir, args);
        assert!([0, 2, 3, 5].contains(&code) && !err.contains("panicked"), "{name} cut at {at}: exit {code} {err}");
        assert!(code != 2 || !err.trim().is_empty(), "{name} cut at {at}: refused without a word");
        // At the end of a line, or before its line break or a comma: no value that is there is half of itself. Without the line
        // break a table is doubted, so its exit code is not 0. A limit is whole there.
        let whole_values = matches!(whole.get(at), Some(b'\n' | b'\r' | b',')) && (code != 0 || kind == List);
        let line = kind != Sized && (whole[..at].ends_with(b"\n") || at >= bare || whole_values) || kind == Models && whole[..at].windows(12).any(|w| w == b"RB=10)\n.endl");
        if (if kind == List { code == 0 } else { passes(code, &out) }) && !line {
            let from = at.saturating_sub(40);
            bad.push(format!("at {at}, after {:?}: exit {code} {}", String::from_utf8_lossy(&whole[from..at]), out.lines().find(|l| l.contains("PASS")).unwrap_or("").chars().take(160).collect::<String>()));
        }
    }
    assert!(bad.is_empty(), "{name}: {} cuts passed on a file with a part missing:\n{}", bad.len(), bad.iter().take(12).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn a_cut_scope_csv() {
    let d = Dir::new("csv");
    d.put("limits.txt", "accuracy 0.1 %\n3V3 dip <= 100 mV\n3V3 recover <= 385 us\n");
    cut(&d, "capture.csv", &sample("examples/load-step/capture.csv"), &["bench", "."], Rows);
}

#[test]
fn a_cut_limits_list() {
    let d = Dir::new("limits");
    d.put("capture.csv", sample("examples/load-step/capture.csv"));
    cut(&d, "limits.txt", b"# Load step on 3V3\naccuracy 0.1 %\n3V3 dip <= 100 mV\n3V3 recover <= 385 us\n3V3 max <= 3.45 V\n", &["bench", "."], List);
    let d = Dir::new("limits-clock");
    d.put("capture.csv", sample("examples/clock-reset/capture.csv"));
    cut(&d, "limits.txt", &sample("examples/clock-reset/limits.txt"), &["bench", "."], List);
}

#[test]
fn a_cut_keysight_and_a_cut_rigol_bin() {
    let v: Vec<f32> = (0..200).map(|i| 3.3 + 0.01 * (i as f32 * 0.7).sin()).collect();
    for (name, flavor) in [("keysight", voltage::binwave::Flavor::Keysight), ("rigol", voltage::binwave::Flavor::Rigol)] {
        let d = Dir::new(name);
        d.put("limits.txt", "CH1 mean 3.2..3.4 V\nCH2 max <= 3.5 V\n");
        cut(&d, "a.bin", &voltage::binwave::write(flavor, 1e-6, 0., &[("CH1", &v), ("CH2", &v)]), &["bench", "."], Sized);
    }
}

#[test]
fn a_cut_isf() {
    let raw: Vec<i32> = (0..500).map(|i| 3300 + (i % 7) * 4).collect();
    let d = Dir::new("isf");
    d.put("limits.txt", "CH1 mean 3.2..3.4 V\n");
    cut(&d, "a.isf", &voltage::isf::write("CH1", 1e-6, 0., 1e-3, 0., 0., 2, true, &raw), &["bench", "."], Sized);
}

#[test]
fn a_cut_touchstone_file_and_a_cut_mask() {
    let d = Dir::new("s2p");
    d.put("m.txt", sample("examples/rf/low-pass.txt"));
    cut(&d, "a.s2p", &sample("examples/rf/low-pass.s2p"), &["rf", "a.s2p", "--mask", "m.txt"], Rows);
    let d = Dir::new("mask");
    d.put("a.s2p", sample("examples/rf/low-pass.s2p"));
    cut(&d, "m.txt", &sample("examples/rf/low-pass.txt"), &["rf", "a.s2p", "--mask", "m.txt"], List);
}

#[test]
fn a_cut_phase_noise_table() {
    let d = Dir::new("noise");
    d.put("m.txt", sample("examples/rf/oscillator.txt"));
    cut(&d, "a.csv", &sample("examples/rf/oscillator.csv"), &["rf", "a.csv", "--mask", "m.txt"], Rows);
}

#[test]
fn a_cut_drawing_and_a_cut_model_file() {
    let d = Dir::new("asc");
    // The collector of the example lies at 12 V - 2.2 kΩ · Ic, some 7.6 V; the limit is wide, so a part with half a value could pass.
    d.put("l.txt", "V(c) value 0.1..11.9 V\n").put("discrete.lib", sample("examples/vendor-models/discrete.lib")).put("parts.inc", sample("examples/vendor-models/parts.inc"));
    let whole = sample("examples/vendor-models/bjt-bias.asc");
    let args = ["check", "bjt-bias.asc", "--limits", "l.txt"];
    cut(&d, "bjt-bias.asc", &whole, &args, Rows);
    d.put("bjt-bias.asc", &whole);
    cut(&d, "discrete.lib", &sample("examples/vendor-models/discrete.lib"), &args, Models);
}

#[test]
fn a_cut_converter_folder() {
    let head = "name x\nvin 12 V\nvout 3.3 V ±2 %\nrated 5 A\n";
    for (file, spec) in [("loop.csv", "phase margin >= 45 °\ngain margin >= 10 dB\nfile loop loop.csv phase margin\n"), ("efficiency.csv", "efficiency >= 80 % from 0.5 A to 5 A\nfile table efficiency.csv\n")] {
        let d = Dir::new("converter");
        d.put("converter.txt", format!("{head}{spec}"));
        cut(&d, file, &sample(&format!("examples/converter/{file}")), &["converter", "."], Rows);
    }
}

/// A table that a Windows program wrote ends its lines with \r\n. Cut between the two, it ends with a \r, and that is no whole line.
#[test]
fn a_table_of_windows_cut_inside_its_line_end() {
    let d = Dir::new("converter-windows");
    d.put("converter.txt", "name x\nvin 12 V\nvout 3.3 V ±2 %\nrated 5 A\nphase margin >= 45 °\ngain margin >= 10 dB\nfile loop loop.csv phase margin\n");
    let table = String::from_utf8(sample("examples/converter/loop.csv")).unwrap().replace("\r\n", "\n").replace('\n', "\r\n");
    let says = |t: &str| run(d.put("loop.csv", t), &["converter", "."]);
    assert_eq!(says(&table).0, 0);
    for (at, _) in table.match_indices("\r\n") {
        let (code, out, err) = says(&table[..=at]);
        assert!(code != 0, "cut at {at}: {out} {err}");
    }
}

#[test]
fn a_cut_states_list_a_cut_board_and_a_cut_table_of_the_bench() {
    let d = Dir::new("states");
    let table = (0..1000).fold("Time (s),3V3 (V),I(BAT) (A)\n".to_string(), |s, i| s + &format!("{:.4},{:.2},{:.2e}\n", f64::from(i) * 1e-4, 3.3 + 0.01 * f64::from(i % 2), 15e-6 + 1e-7 * f64::from(i % 3)));
    d.put("board.csv", &table);
    let states = b"accuracy 1 %\nstate Sleep: board.csv from 10 ms to 50 ms\n3V3 mean 3.2..3.4 V\nI(BAT) mean <= 20 uA\n";
    cut(&d, "states.txt", states, &["states", "."], List);
    d.put("states.txt", states);
    cut(&d, "board.csv", table.as_bytes(), &["states", "."], Rows);
    // The board is 400 places of a large file. Its last bracket closes the whole, so no cut of it is a board.
    let d = Dir::new("pcb");
    let board = sample("tests/data/real-kicad/glasgow-revC3/glasgow.kicad_pcb");
    let end = board.iter().rposition(|b| *b == b')').unwrap();
    d.put("b.kicad_pcb", &board[..end]);
    let (code, out, err) = run(&d, &["impedance", "b.kicad_pcb"]);
    assert!(code == 2 && out.is_empty() && !err.is_empty(), "{code} {out} {err}");
    cut(&d, "b.kicad_pcb", &board, &["impedance", "b.kicad_pcb"], Sized);
}

#[test]
fn a_cut_table_of_a_fit_of_a_comparison_and_of_a_plant() {
    let d = Dir::new("fit");
    let decay = (0..60).fold("t (s),v (V)\n".to_string(), |s, i| { let t = f64::from(i) * 5e-5; s + &format!("{t:.5},{:.4}\n", 5. * (-t / 1e-3).exp()) });
    cut(&d, "a.csv", decay.as_bytes(), &["fit", "a.csv", "--x", "t (s)", "--y", "v (V)", "--model", "exp", "--x-from", "0", "--expect", "tau=1 ms ± 20 %"], Rows);
    // A drawing at rest at 5 V beside a capture of it.
    let d = Dir::new("against");
    d.put("a.asc", "Version 4\nSHEET 1 880 680\nSYMBOL voltage 0 0 R0\nSYMATTR InstName V1\nSYMATTR Value 5\nFLAG 0 16 out\nFLAG 0 96 0\nTEXT 0 200 Left 2 !.tran 1m\n");
    let flat = (0..=100).fold("Time (s),CH1 (V)\n".to_string(), |s, i| s + &format!("{:.5},5.00\n", f64::from(i) * 1e-5));
    cut(&d, "c.csv", flat.as_bytes(), &["against", "a.asc", "c.csv", "--band", "0.1 V, 10 us"], Rows);
    let d = Dir::new("plant");
    let plant = (0..=40).fold("Frequency (Hz),Gain (dB),Phase (deg)\n".to_string(), |s, i| { let f = 100. * 10f64.powf(f64::from(i) / 10.); s + &format!("{f:.1},{:.3},{:.2}\n", 20. - 10. * (1. + (f / 1e3).powi(2)).log10(), -(f / 1e3).atan().to_degrees()) });
    cut(&d, "p.csv", plant.as_bytes(), &["compensate", "p.csv", "--crossover", "10k", "--margin", "60", "--gbw", "10M", "--bottom", "none", "--least", "40"], Rows);
}

/// What Voltage does not read is refused in words, whole or cut.
#[test]
fn a_raw_file_is_refused_in_words() {
    let d = Dir::new("other");
    d.put("a.raw", b"Title: * a\nDate: x\nPlotname: Transient Analysis\nFlags: real forward\nNo. Variables: 2\nNo. Points: 3\nBinary:\n\0\0\0\0").put("l.txt", "V(out) max <= 6 V\n");
    for args in [&["run", "a.raw"][..], &["check", "a.raw", "--limits", "l.txt"]] {
        let (code, out, err) = run(&d, args);
        assert!(code == 2 && !passes(code, &out) && !err.trim().is_empty() && !err.contains("panicked"), "{args:?}: {code} {out} {err}");
    }
}

/// A divider of 10 V: 5 V with its load, and 10 V when the line of the load is cut away. Whole it passes. Cut at any byte before
/// the end of its `.end` it is refused with exit code 2 and in words, also between two lines, where the part that is left is a
/// circuit that runs.
#[test]
fn a_cut_netlist_is_refused_at_every_byte() {
    let d = Dir::new("netlist");
    d.put("l.txt", "V(out) value >= 4 V\n");
    let whole = "* divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.op\n.end\n";
    for name in ["a.cir", "a.net", "a.sp"] {
        d.put(name, whole);
        let args = ["check", name, "--limits", "l.txt"];
        let (code, out, err) = run(&d, &args);
        assert!(code == 0 && passes(code, &out), "{name}: the whole one passes: {code} {out} {err}");
        refused(&d, name, whole, &args, "none.html");
    }
}

/// A netlist that is whole and wrong passes nothing, and says what is wrong with it.
#[test]
fn a_broken_netlist_passes_nothing_and_says_why() {
    let d = Dir::new("broken");
    d.put("l.txt", "V(out) value <= 100 V\n");
    for (text, word) in [
        ("t\nV1 in 0 10\nR1 in out\nR2 out 0 1k\n.op\n.end\n", "R1"),
        ("t\nV1 in 0 10\nX1 in out NONE\nR2 out 0 1k\n.op\n.end\n", "NONE"),
        ("t\nV1 in 0 10\n.lib gone.lib\nR2 in out 1k\nR3 out 0 1k\n.op\n.end\n", "gone.lib"),
        ("t\nV1 in 0 10\nM1 out in 0 0 MB\nR2 in out 1k\n.model MB NMOS(LEVEL=3 VTO=1)\n.op\n.end\n", "level 3"),
        ("(export (version \"E\"))\n.end\n", "KiCad"),
        ("t\n\0\0\u{1}\u{2}\n.end\n", "text"),
    ] {
        d.put("b.cir", text);
        let (code, out, err) = run(&d, &["check", "b.cir", "--limits", "l.txt"]);
        let said = format!("{out}{err}");
        assert!([2, 5].contains(&code) && !passes(code, &out) && said.contains(word) && !err.contains("panicked"), "{word}: {code} {said}");
    }
}

/// Cuts a file that says where it ends, at every byte before its last sign: refused each time, in words and with exit code 2.
fn refused(dir: &Dir, name: &str, whole: &str, args: &[&str], leave: &str) {
    let end = whole.trim_end().len();
    let step = if end > 6_000 { end / 200 } else { 1 };
    for at in (0..end).step_by(step).chain([end - 1]) {
        dir.put(name, &whole.as_bytes()[..at]);
        std::fs::remove_file(dir.0.join(leave)).ok();
        let (code, out, err) = run(dir, args);
        assert!(code == 2 && !err.trim().is_empty() && !err.contains("panicked"), "{name} cut at {at}: exit {code} {out} {err}");
        assert!(!dir.0.join(leave).exists(), "{name} cut at {at}: {leave} was written");
    }
    dir.put(name, whole);
}

/// The schematic for the netlist, the footprints, the review, the simulation and both sides of a change, and one of its sheets:
/// a schematic is made of several files, and half of the second is as bad as half of the first.
#[test]
fn a_cut_schematic_and_a_cut_sheet_of_it() {
    let board = String::from_utf8(sample("tests/data/simulate/board.kicad_sch")).unwrap();
    let top = "(kicad_sch (version 20231120) (uuid \"top\") (lib_symbols)\n (sheet (at 10 10) (size 10 10) (uuid \"s\") (property \"Sheetname\" \"Power\") (property \"Sheetfile\" \"part.kicad_sch\")))\n";
    let d = Dir::new("sch");
    d.put("part.kicad_sch", &board).put("top.kicad_sch", top).put("whole.kicad_sch", &board);
    // The file is named without a folder: the sheets beside it have to be found all the same.
    let whole = run(&d, &["netlist", "top.kicad_sch"]);
    assert!(whole.1.contains("4 components"), "the whole one is read: {whole:?}");
    refused(&d, "top.kicad_sch", top, &["netlist", "top.kicad_sch", "--to", "n.net"], "n.net");
    refused(&d, "part.kicad_sch", &board, &["netlist", "top.kicad_sch", "--to", "n.net"], "n.net");
    // The other commands open it through the same reader: a few places are enough.
    for at in [0, 1, 100, board.len() / 2, board.trim_end().len() - 1] {
        d.put("part.kicad_sch", &board[..at]);
        for args in [&["footprints", "top.kicad_sch"][..], &["review", "top.kicad_sch"], &["bring", "top.kicad_sch"], &["change", "top.kicad_sch", "whole.kicad_sch"], &["change", "whole.kicad_sch", "top.kicad_sch"]] {
            let (code, out, err) = run(&d, args);
            assert!(code == 2 && !err.trim().is_empty() && !err.contains("panicked"), "{args:?} cut at {at}: exit {code} {out} {err}");
        }
    }
}

/// The sheets that a person fills in have a last line, and the lists have a line break at their end.
#[test]
fn a_cut_review_sheet_a_cut_retest_sheet_and_a_cut_revision_record() {
    let board = String::from_utf8(sample("tests/data/simulate/board.kicad_sch")).unwrap();
    let d = Dir::new("sheets");
    d.put("a.kicad_sch", &board).put("b.kicad_sch", board.replace("\"22k\"", "\"33k\"")).put("points.txt", "One\nTwo\n").put("t.csv", "Test,On\nFB voltage,FB\nReg voltage,U1\n");
    let review = ["review", "a.kicad_sch", "--list", "points.txt", "--sheet", "r.csv"];
    run(&d, &review);
    let sheet = std::fs::read_to_string(d.0.join("r.csv")).unwrap().replace("1,One,,,", "1,One,ok,Ada,").replace("2,Two,,,", "2,Two,ok,Ada,");
    // An empty file is there, so it is not made anew, and it is no sheet.
    refused(&d, "r.csv", &sheet, &review, "none");
    let change = ["change", "a.kicad_sch", "b.kicad_sch", "--tests", "t.csv", "--sheet", "re.csv"];
    run(&d, &change);
    let sheet = std::fs::read_to_string(d.0.join("re.csv")).unwrap();
    refused(&d, "re.csv", &sheet, &change, "none");
    // The record: a cut one is never written to. Cut at the end of a line it is a shorter record, and cut to nothing it is refused.
    let record = ["change", "a.kicad_sch", "b.kicad_sch", "--record", "rev.csv", "--rev", "B", "--by", "Ada", "--why", "x"];
    run(&d, &record);
    let whole = std::fs::read(d.0.join("rev.csv")).unwrap();
    for at in 0..whole.len() - 1 {
        if whole[..at].ends_with(b"\n") {
            continue;
        }
        d.put("rev.csv", &whole[..at]);
        let (code, _, err) = run(&d, &record);
        assert!(code == 2 && !err.trim().is_empty() && !err.contains("panicked"), "record cut at {at}: exit {code} {err}");
        assert_eq!(std::fs::read(d.0.join("rev.csv")).unwrap(), &whole[..at], "a cut record was written to, at {at}");
    }
}

#[test]
fn a_cut_list_of_requirements() {
    let d = Dir::new("req");
    let capture = (0..100).fold("Time (s),CH1 (V)\n".to_string(), |o, i| o + &format!("{:.6},3.3000\n", i as f64 * 1e-6));
    std::fs::create_dir_all(d.0.join("list")).unwrap();
    d.put("limits.txt", "accuracy 0.1 %\nCH1 mean 3.2..3.4 V [P-1]\nCH1 max <= 3.4 V [P-2]\n").put("rail.csv", capture);
    let list = "ID,Requirement\nP-1,The rail is 3.2 V to 3.4 V\nP-2,The rail is never over 3.4 V\n";
    d.put("list/req.csv", list);
    for at in 0..=list.len() {
        d.put("list/req.csv", &list[..at]);
        let (code, out, err) = run(&d, &["conform", "list/req.csv", "."]);
        // Cut after a line, the list is a shorter list, and nothing in it says that more followed.
        let line = list[..at].ends_with('\n') && at > 15;
        assert!(if line { code == 0 || code == 5 } else { code == 2 && !err.trim().is_empty() }, "cut at {at}: exit {code} {out} {err}");
    }
}
