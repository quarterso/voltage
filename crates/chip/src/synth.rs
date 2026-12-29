//! Synthesis: what a design comes to as gates, or as the parts of one kind of FPGA, counted by Yosys. Yosys is a separate
//! program that is never part of Voltage. This is synthesis only: nothing is placed, nothing is routed, nothing is timed,
//! and nothing is fitted into a device.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::{Design, Job, Language, Note, Tools};

/// Said after every result, so that nobody reads more into a count than it is.
pub const NOT_DONE: &str = "Not placed, not routed, no timing.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Plain gates, not for any device.
    Generic,
    Ice40,
    Ecp5,
    Xilinx,
}

impl Target {
    pub const ALL: [Target; 4] = [Target::Generic, Target::Ice40, Target::Ecp5, Target::Xilinx];

    pub fn parse(s: &str) -> Option<Target> {
        Some(match s.to_ascii_lowercase().as_str() {
            "generic" => Target::Generic,
            "ice40" => Target::Ice40,
            "ecp5" => Target::Ecp5,
            "xilinx" => Target::Xilinx,
            _ => return None,
        })
    }

    /// As it is typed.
    pub fn name(self) -> &'static str {
        match self {
            Target::Generic => "generic",
            Target::Ice40 => "ice40",
            Target::Ecp5 => "ecp5",
            Target::Xilinx => "xilinx",
        }
    }

    /// As it is written.
    pub fn label(self) -> &'static str {
        match self {
            Target::Generic => "generic gates",
            Target::Ice40 => "iCE40",
            Target::Ecp5 => "ECP5",
            Target::Xilinx => "Xilinx 7 series",
        }
    }

    /// The line of the script that synthesizes.
    fn command(self, top: &str) -> String {
        match self {
            Target::Generic => format!("synth -top {top}"),
            Target::Ice40 => format!("synth_ice40 -top {top}"),
            Target::Ecp5 => format!("synth_ecp5 -top {top}"),
            Target::Xilinx => format!("synth_xilinx -top {top}"),
        }
    }
}

/// How many LUTs one cell of this name takes. On ECP5 a carry cell is two LUT4s, and a 16 x 4 RAM takes six.
fn luts_in(t: Target, cell: &str) -> u64 {
    match t {
        Target::Generic => 0,
        Target::Ice40 => u64::from(cell == "SB_LUT4"),
        Target::Ecp5 => match cell {
            "LUT4" => 1,
            "CCU2C" => 2,
            "TRELLIS_DPR16X4" => 6,
            _ => 0,
        },
        Target::Xilinx => u64::from(cell.strip_prefix("LUT").is_some_and(|n| n.len() == 1 && n.starts_with(|c: char| ('1'..='6').contains(&c)))),
    }
}

fn is_flip_flop(t: Target, cell: &str) -> bool {
    match t {
        Target::Generic => ["$_DFF", "$_SDFF", "$_ALDFF", "$dff", "$sdff", "$adff", "$aldff"].iter().any(|p| cell.starts_with(p)),
        Target::Ice40 => cell.starts_with("SB_DFF"),
        Target::Ecp5 => cell == "TRELLIS_FF",
        Target::Xilinx => cell.strip_prefix("FD").is_some_and(|r| r.starts_with(['R', 'S', 'C', 'P'])),
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counts {
    /// All cells of the top module with what is below it.
    pub cells: u64,
    pub by_type: Vec<(String, u64)>,
    /// None for generic gates: they are not LUTs.
    pub luts: Option<u64>,
    pub flip_flops: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SynthResult {
    Synthesized,
    /// Yosys said that something is wrong, or ended with an error.
    Errors,
    /// Yosys is not here.
    Missing,
    /// It went on and on, and was ended.
    Endless,
    Stopped,
    /// It ended well, but its numbers could not be read. Not checked.
    Unread,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Synthesis {
    pub result: SynthResult,
    pub target: Target,
    pub top: String,
    pub counts: Option<Counts>,
    pub notes: Vec<Note>,
    pub said: String,
    pub seconds: f64,
}

impl Synthesis {
    fn of(target: Target, top: &str, result: SynthResult, counts: Option<Counts>, said: String) -> Synthesis {
        let notes = messages(&said);
        Synthesis { result, target, top: top.into(), counts, notes, said, seconds: 0. }
    }

    /// The result in one line, with what it is not.
    pub fn line(&self) -> String {
        let to = self.target.label();
        match (self.result, &self.counts) {
            (SynthResult::Synthesized, Some(c)) => {
                let what = match c.luts {
                    Some(l) => format!("{l} LUTs, {} flip-flops", c.flip_flops),
                    None => format!("{} cells, {} flip-flops", c.cells, c.flip_flops),
                };
                format!("Synthesized for {to}: {what}. {NOT_DONE}")
            }
            (SynthResult::Errors, _) => format!("Yosys found {} mistake{} in the design, so it was not synthesized.", self.notes.iter().filter(|n| n.wrong).count().max(1), if self.notes.iter().filter(|n| n.wrong).count() > 1 { "s" } else { "" }),
            (SynthResult::Missing, _) => format!("Not checked: Yosys is not installed on this computer. {}", Tools::get_yosys()),
            (SynthResult::Endless, _) => format!("Not checked: Yosys was ended after {:.0} s, because it took too long.", self.seconds),
            (SynthResult::Stopped, _) => "Not checked: it was stopped.".into(),
            _ => "Not checked: Yosys ended well, but the numbers of its report could not be read.".into(),
        }
    }

    /// 0 synthesized, 3 Yosys errors, 5 not installed or not checked.
    pub fn exit(&self) -> i32 {
        match self.result {
            SynthResult::Synthesized => 0,
            SynthResult::Errors => 3,
            _ => 5,
        }
    }
}

/// The files that are synthesized for a top: the module and what it uses, each behind those that it needs.
pub fn source_files(d: &Design, top: &str) -> Vec<PathBuf> {
    d.modules.iter().find(|m| m.name == top).map(|m| crate::needs(&d.modules, m)).unwrap_or_default()
}

/// The module to synthesize: the one that is named, or the only one at the top that is no test. Else why not.
pub fn choose_top(d: &Design, named: Option<&str>) -> std::result::Result<String, String> {
    if let Some(n) = named {
        let Some(m) = d.modules.iter().find(|m| m.name == n) else {
            return Err(format!("There is no module called {n} in this folder. The modules are: {}.", d.modules.iter().filter(|m| !m.package).map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ")));
        };
        return if m.language == Language::Verilog { Ok(n.into()) } else { Err(format!("{n} is VHDL. Voltage synthesizes Verilog and SystemVerilog only.")) };
    }
    // A test uses the design, and that does not make the design a part of something. Only the others count.
    let test = |n: &str| d.tests.iter().any(|t| t.name == n);
    let used: std::collections::BTreeSet<&String> = d.modules.iter().filter(|m| !test(&m.name)).flat_map(|m| &m.uses).collect();
    let tops: Vec<&str> = d.modules.iter().filter(|m| m.language == Language::Verilog && !m.package && !test(&m.name) && !used.contains(&m.name)).map(|m| m.name.as_str()).collect();
    match tops.as_slice() {
        [one] => Ok((*one).into()),
        [] => Err("There is no Verilog module here that is not a test. Name the one to synthesize with --top.".into()),
        many => Err(format!("More than one module stands at the top: {}. Name the one to synthesize with --top.", many.join(", "))),
    }
}

/// The script that Yosys is given.
pub fn script(files: &[PathBuf], includes: &[PathBuf], top: &str, target: Target) -> String {
    let q = |p: &Path| format!("\"{}\"", p.to_string_lossy().replace('\\', "/"));
    let inc: String = includes.iter().map(|i| format!(" -I {}", q(i))).collect();
    let mut s = String::new();
    for f in files {
        s += &format!("read_verilog -sv{inc} {}\n", q(f));
    }
    s += &format!("{}\nstat\n", target.command(top));
    s
}

/// Synthesizes `top` of the files, with the Yosys that `tools` knows. What it writes goes to `out`.
pub fn synth(files: &[PathBuf], includes: &[PathBuf], top: &str, target: Target, tools: &Tools, out: &Path, limit: Duration, stop: &AtomicBool) -> Synthesis {
    let Some(tool) = &tools.yosys else { return Synthesis::of(target, top, SynthResult::Missing, None, String::new()) };
    // A name is written into the script between quotes. A quote or a line break in it would end that line, and Yosys runs
    // a line that starts with ! as a shell command. Such a name is refused before anything is written or started.
    if let Some(bad) = files.iter().chain(includes).find(|p| p.to_string_lossy().chars().any(|c| c == '"' || c.is_control())) {
        let name = bad.file_name().map(|n| n.to_string_lossy().escape_debug().to_string()).unwrap_or_default();
        return Synthesis::of(target, top, SynthResult::Errors, None, format!("ERROR: The name {name} holds a quote or a line break, so it is not given to Yosys. Rename it."));
    }
    let clock = Instant::now();
    let file = out.join("synth.ys");
    if let Err(e) = fs::create_dir_all(out).and_then(|_| fs::write(&file, script(files, includes, top, target))) {
        return Synthesis::of(target, top, SynthResult::Errors, None, format!("ERROR: {} cannot be written: {e}", file.display()));
    }
    let dir = files.first().and_then(|f| f.parent()).unwrap_or(Path::new("."));
    let done = Job::new(&tool.path, dir, limit).run(&["-s".into(), file.to_string_lossy().into_owned()], stop, || false);
    let mut s = if done.stopped {
        Synthesis::of(target, top, SynthResult::Stopped, None, done.said)
    } else if done.late {
        Synthesis::of(target, top, SynthResult::Endless, None, done.said)
    } else {
        let notes = messages(&done.said);
        let wrong = notes.iter().any(|n| n.wrong);
        let counts = parse_stat(&done.said, top, target);
        let result = match (done.good && !wrong, &counts) {
            (true, Some(_)) => SynthResult::Synthesized,
            (true, None) => SynthResult::Unread,
            _ => SynthResult::Errors,
        };
        let counts = if result == SynthResult::Synthesized { counts } else { None };
        let mut s = Synthesis::of(target, top, result, counts, done.said);
        // Yosys ended badly without a line that we know: that is still a mistake, and it is shown.
        if result == SynthResult::Errors && !s.notes.iter().any(|n| n.wrong) {
            let last = s.said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("Yosys ended with an error.").trim().to_string();
            s.notes.push(Note { file: PathBuf::new(), line: 0, wrong: true, text: last, help: None });
        }
        s
    };
    s.seconds = clock.elapsed().as_secs_f64();
    s
}

/// The numbers of the last `stat` of Yosys, for the top module with all that is below it.
pub fn parse_stat(said: &str, top: &str, target: Target) -> Option<Counts> {
    // Sections begin with "=== name ===". Of each name, the last one counts: a later stat is of the finished design.
    let mut sections: Vec<(String, Vec<&str>)> = vec![];
    for l in said.lines() {
        if let Some(n) = l.trim().strip_prefix("=== ").and_then(|r| r.strip_suffix(" ===")) {
            sections.push((n.trim().trim_start_matches('\\').to_string(), vec![]));
        } else if let Some(s) = sections.last_mut() {
            s.1.push(l);
        }
    }
    let own = sections.iter().rev().find(|s| s.0 == top)?;
    // With a hierarchy there is a section with the totals, and it is behind its modules.
    let hier = sections.iter().rposition(|s| s.0 == "design hierarchy");
    let own_at = sections.iter().rposition(|s| s.0 == top)?;
    let body = match hier { Some(h) if h > own_at => &sections[h].1, _ => &own.1 };
    let (mut cells, mut by) = (None, BTreeMap::<String, u64>::new());
    let mut inside = false;
    for l in body {
        let t = l.trim();
        // The older way: "Number of cells:   9", then "  name   count". The newer: "9 cells", then "4   name".
        if let Some(n) = t.strip_prefix("Number of cells:") {
            cells = n.trim().parse().ok();
            inside = true;
        } else if let Some(n) = t.strip_suffix(" cells").filter(|n| n.trim().parse::<u64>().is_ok()) {
            cells = n.trim().parse().ok();
            inside = true;
        } else if inside && t.is_empty() {
            inside = false;
        } else if inside {
            let mut w = t.split_whitespace();
            let (a, b) = (w.next()?, w.next());
            let Some(b) = b.filter(|_| w.next().is_none()) else { continue };
            if let Ok(n) = b.parse::<u64>() {
                *by.entry(a.trim_start_matches('\\').to_string()).or_default() += n;
            } else if let Ok(n) = a.parse::<u64>() {
                *by.entry(b.trim_start_matches('\\').to_string()).or_default() += n;
            }
        }
    }
    let cells = cells?;
    let sum = |f: &dyn Fn(&str) -> bool| by.iter().filter(|(n, _)| f(n)).map(|(_, c)| *c).sum::<u64>();
    let luts = (target != Target::Generic).then(|| by.iter().map(|(n, c)| luts_in(target, n) * c).sum::<u64>());
    let flip_flops = sum(&|n| is_flip_flop(target, n));
    let mut by_type: Vec<(String, u64)> = by.into_iter().collect();
    by_type.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Some(Counts { cells, by_type, luts, flip_flops })
}

fn hint(text: &str) -> Option<String> {
    Some(if text.contains("syntax error") {
        "The line does not fit the language. Often a semicolon is missing at the end of the line before.".into()
    } else if text.contains("is not part of the design") || text.contains("not found") && text.contains("Module") {
        "No file in this design has a module of that name. Check how it is written, and that its file is in the folder.".into()
    } else if text.contains("implicitly declared") {
        "A name was used that was never declared, so Yosys made it a wire of one bit. Often it was written wrong.".into()
    } else {
        return None;
    })
}

/// The lines of Yosys that begin with ERROR: or Warning:, or carry them behind a file and a line. A mistake without a
/// place has no file and line 0, and is shown all the same. A warning without a place says too little and is left out.
pub fn messages(said: &str) -> Vec<Note> {
    let mut out: Vec<Note> = vec![];
    for l in said.lines() {
        let l = l.trim_end();
        let (before, wrong, text) = if let Some((b, t)) = l.split_once(": ERROR: ") { (Some(b), true, t) }
            else if let Some((b, t)) = l.split_once(": Warning: ") { (Some(b), false, t) }
            else if let Some(t) = l.strip_prefix("ERROR: ") { (None, true, t) }
            else if l.starts_with("Warning: ") { (None, false, &l[9..]) }
            else { continue };
        // "Parser error in line f.v:5: text" is the older way to say the place.
        let (before, text) = match (before, text.strip_prefix("Parser error in line ")) {
            (None, Some(r)) => match r.split_once(": ") { Some((b, t)) => (Some(b), t), None => (None, text) },
            _ => (before, text),
        };
        let place = before.and_then(|b| {
            let (file, at) = b.rsplit_once(':')?;
            let line: usize = at.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
            (!file.is_empty()).then(|| (PathBuf::from(file), line))
        });
        let (file, line) = match place { Some(p) => p, None if wrong => (PathBuf::new(), 0), None => continue };
        let n = Note { file, line, wrong, text: text.trim().to_string(), help: hint(text) };
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::Tool;

    // The text of these outputs is WRITTEN from the output format that Yosys documents, it was NOT captured from a real run.
    const GENERIC: &str = "\n2. Printing statistics.\n\n=== counter ===\n\n   Number of wires:                  9\n   Number of wire bits:             21\n   Number of public wires:           3\n   Number of public wire bits:       9\n   Number of ports:                  3\n   Number of port bits:              6\n   Number of memories:               0\n   Number of memory bits:            0\n   Number of processes:              0\n   Number of cells:                 12\n     $_ANDNOT_                       1\n     $_DFF_P_                        4\n     $_NOT_                          1\n     $_XOR_                          3\n     $_XNOR_                         2\n     $_OR_                           1\n\n";
    const ICE40: &str = "\n3. Printing statistics.\n\n=== counter ===\n\n   Number of wires:                  9\n   Number of cells:                 12\n     SB_CARRY                        2\n     SB_DFFSR                        4\n     SB_LUT4                         6\n\n";
    const HIERARCHY: &str = "=== inner ===\n\n   Number of cells:                  2\n     SB_DFF                          2\n\n=== top ===\n\n   Number of cells:                  3\n     SB_LUT4                         1\n     inner                           2\n\n=== design hierarchy ===\n\n   inner                             2\n\n   Number of wires:                 10\n   Number of cells:                  7\n     SB_DFF                          4\n     SB_LUT4                         3\n\n";
    const ERRORS: &str = "1. Executing Verilog-2005 frontend: /d/rtl/counter.v\nParsing SystemVerilog input from `/d/rtl/counter.v' to AST representation.\n/d/rtl/counter.v:7: Warning: Identifier `\\enable' is implicitly declared.\n/d/rtl/counter.v:9: ERROR: syntax error, unexpected ';'\n";

    fn fake(dir: &Path, body: &str) -> Tools {
        fs::create_dir_all(dir).unwrap();
        let p = dir.join("yosys");
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        Tools { yosys: Some(Tool { path: p, version: "Yosys 0.fake".into() }), ..Tools::default() }
    }

    fn says(dir: &Path, text: &str, code: i32) -> Tools {
        fake(dir, &format!("cat <<'EOF'\n{text}\nEOF\nexit {code}"))
    }

    fn run(tools: &Tools, top: &str, t: Target, limit: f64) -> Synthesis {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let out = tmp(&format!("out{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        synth(&[PathBuf::from("/tmp/x.v")], &[], top, t, tools, &out, Duration::from_secs_f64(limit), &AtomicBool::new(false))
    }

    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("quarter-synth-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn generic_counts_are_read() {
        let d = tmp("generic");
        let s = run(&says(&d, GENERIC, 0), "counter", Target::Generic, 5.);
        assert_eq!(s.result, SynthResult::Synthesized, "{s:?}");
        let c = s.counts.clone().unwrap();
        assert_eq!((c.cells, c.luts, c.flip_flops), (12, None, 4));
        assert_eq!(c.by_type[0], ("$_DFF_P_".to_string(), 4));
        assert_eq!(s.line(), "Synthesized for generic gates: 12 cells, 4 flip-flops. Not placed, not routed, no timing.");
        assert_eq!(s.exit(), 0);
    }

    #[test]
    fn ice40_counts_luts_and_flip_flops_apart() {
        let d = tmp("ice40");
        let s = run(&says(&d, ICE40, 0), "counter", Target::Ice40, 5.);
        let c = s.counts.clone().unwrap();
        assert_eq!((c.cells, c.luts, c.flip_flops), (12, Some(6), 4), "{s:?}");
        assert_eq!(s.line(), "Synthesized for iCE40: 6 LUTs, 4 flip-flops. Not placed, not routed, no timing.");
        // The script that Yosys was given names the target and the top.
        let ys = script(&[PathBuf::from("/tmp/x.v")], &[], "counter", Target::Ice40);
        assert!(ys.contains("read_verilog -sv \"/tmp/x.v\"") && ys.contains("synth_ice40 -top counter") && ys.trim_end().ends_with("stat"), "{ys}");
    }

    #[test]
    fn a_hierarchy_is_counted_with_what_is_below_it() {
        let c = parse_stat(HIERARCHY, "top", Target::Ice40).unwrap();
        assert_eq!((c.cells, c.luts, c.flip_flops), (7, Some(3), 4));
        // The newer way to write the same.
        let new = "=== top ===\n\n        9 cells\n        4   SB_DFF\n        5   SB_LUT4\n\n";
        let c = parse_stat(new, "top", Target::Ice40).unwrap();
        assert_eq!((c.cells, c.luts, c.flip_flops), (9, Some(5), 4));
        let x = "=== t ===\n   Number of cells:   5\n     LUT4   2\n     LUT6   1\n     FDRE   2\n";
        let c = parse_stat(x, "t", Target::Xilinx).unwrap();
        assert_eq!((c.luts, c.flip_flops), (Some(3), 2));
        assert!(parse_stat(ICE40, "other", Target::Ice40).is_none(), "another module's numbers are not these");
    }

    #[test]
    fn ecp5_carry_cells_and_lut_ram_count_as_the_luts_that_they_take() {
        // A 16-bit adder as synth_ecp5 maps it: 8 CCU2C, each two LUT4s, and no LUT4 by name. Written from the format, not
        // captured from a real run.
        let adder = "=== add ===\n\n   Number of cells:                  8\n     CCU2C                           8\n\n";
        assert_eq!(parse_stat(adder, "add", Target::Ecp5).unwrap().luts, Some(16));
        // A 16 x 4 RAM takes six, and the muxes behind the LUTs take none: 3 + 2 x 2 + 6 = 13.
        let mixed = "=== t ===\n   Number of cells:   9\n     LUT4   3\n     CCU2C   2\n     TRELLIS_DPR16X4   1\n     PFUMX   2\n     L6MUX21   1\n";
        assert_eq!(parse_stat(mixed, "t", Target::Ecp5).unwrap().luts, Some(13));
    }

    #[test]
    fn a_mistake_is_shown_at_its_file_and_line() {
        let d = tmp("errors");
        let s = run(&says(&d, ERRORS, 1), "counter", Target::Generic, 5.);
        assert_eq!((s.result, s.exit()), (SynthResult::Errors, 3), "{s:?}");
        assert!(s.counts.is_none());
        let wrong: Vec<_> = s.notes.iter().filter(|n| n.wrong).collect();
        assert_eq!((wrong.len(), wrong[0].file.as_path(), wrong[0].line, wrong[0].text.as_str()), (1, Path::new("/d/rtl/counter.v"), 9, "syntax error, unexpected ';'"));
        assert!(wrong[0].help.is_some());
        assert!(s.line().starts_with("Yosys found 1 mistake in the design"));
    }

    #[test]
    fn warnings_are_kept_with_their_line_and_do_not_stop_the_count() {
        let said = format!("a.v:3.5-4.9: Warning: Replacing memory \\m with list of registers.\nWarning: something without a place\n{GENERIC}");
        let d = tmp("warn");
        let s = run(&says(&d, &said, 0), "counter", Target::Generic, 5.);
        assert_eq!(s.result, SynthResult::Synthesized);
        assert_eq!(s.notes.len(), 1, "{:?}", s.notes);
        assert_eq!((s.notes[0].wrong, s.notes[0].line, s.notes[0].file.as_path()), (false, 3, Path::new("a.v")));
        let m = messages("ERROR: Parser error in line b.v:12: syntax error\nERROR: Module `\\nope' not found!\n");
        assert_eq!((m[0].file.as_path(), m[0].line), (Path::new("b.v"), 12));
        assert_eq!((m[1].line, m[1].wrong), (0, true));
    }

    #[test]
    fn a_missing_yosys_is_said_and_never_a_zero() {
        let s = run(&Tools::default(), "counter", Target::Ice40, 5.);
        assert_eq!((s.result, s.counts.clone(), s.exit()), (SynthResult::Missing, None, 5), "{s:?}");
        let l = s.line();
        assert!(l.starts_with("Not checked: Yosys is not installed") && l.contains(Tools::get_yosys()) && !l.contains("Synthesized") && !l.contains("0 cells"), "{l}");
        assert!(Tools::get_yosys().contains("sudo apt install --no-install-recommends yosys") || Tools::get_yosys().contains("github.com/YosysHQ/oss-cad-suite-build"));
    }

    #[test]
    fn the_time_limit_ends_it_and_it_is_not_checked() {
        let d = tmp("late");
        let t = Instant::now();
        let s = run(&fake(&d, "exec sleep 30"), "counter", Target::Generic, 0.3);
        assert_eq!((s.result, s.exit(), s.counts.clone()), (SynthResult::Endless, 5, None));
        assert!(s.line().starts_with("Not checked: Yosys was ended after") && t.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_top_that_yosys_does_not_find_is_a_mistake() {
        let d = tmp("notop");
        let s = run(&says(&d, "ERROR: Module `\\nope' not found!", 1), "nope", Target::Generic, 5.);
        assert_eq!((s.result, s.exit()), (SynthResult::Errors, 3), "{s:?}");
        assert!(s.notes[0].text.contains("not found") && s.notes[0].help.is_some());
        // Ended well but said no numbers: not checked, and never zero.
        let s = run(&says(&tmp("none"), "nothing here", 0), "counter", Target::Generic, 5.);
        assert_eq!((s.result, s.counts.clone(), s.exit()), (SynthResult::Unread, None, 5));
    }

    #[test]
    fn the_top_is_chosen_from_the_folder() {
        let t = |n: &str, s: &str| (PathBuf::from(format!("{n}.v")), s.to_string());
        let d = Design::texts(&[t("counter", "module counter(input clk, output reg [3:0] q);\nalways @(posedge clk) q <= q + 1;\nendmodule\n"), t("tb", "module tb;\nreg clk = 0; wire [3:0] q;\ncounter c(clk, q);\ninitial #10 $finish;\nendmodule\n")]);
        assert_eq!(choose_top(&d, None), Ok("counter".into()));
        assert_eq!(source_files(&d, "counter"), vec![PathBuf::from("counter.v")]);
        assert!(choose_top(&d, Some("nope")).unwrap_err().contains("There is no module called nope"));
        assert!(choose_top(&Design::default(), None).is_err());
    }

    // CAPTURED from a real run of Yosys 0.52 (git fee39a3284c9) and Icarus 12.0 on the test computer, 20 December 2026: the example
    // counter, synthesized for generic gates and for iCE40, and the same file with `4'd0` typed as `4d0`.
    const REAL_GENERIC: &str = include_str!("../tests_data/yosys-0.52-generic-stat.txt");
    const REAL_ICE40: &str = include_str!("../tests_data/yosys-0.52-ice40-stat.txt");
    const REAL_TYPO: &str = include_str!("../tests_data/yosys-0.52-typo-error.txt");

    #[test]
    fn the_output_of_a_real_yosys_is_read() {
        let c = parse_stat(REAL_GENERIC, "counter", Target::Generic).unwrap();
        assert_eq!((c.cells, c.luts, c.flip_flops), (10, None, 4));
        // The real flip-flop has a reset in it, and its name is not the one that was written for the stand-in.
        assert!(c.by_type.contains(&("$_SDFF_PP0_".to_string(), 4)) && c.by_type.contains(&("$_XOR_".to_string(), 3)), "{c:?}");
        let c = parse_stat(REAL_ICE40, "counter", Target::Ice40).unwrap();
        assert_eq!((c.cells, c.luts, c.flip_flops), (10, Some(4), 4));
        assert!(c.by_type.contains(&("SB_CARRY".to_string(), 2)), "{c:?}");
        // "ABC: Warning: ..." has no file and line, so it says too little to be shown.
        assert!(REAL_ICE40.contains("ABC: Warning: The network is combinational.") && messages(REAL_ICE40).is_empty(), "{:?}", messages(REAL_ICE40));
        let m = messages(REAL_TYPO);
        assert_eq!((m.len(), m[0].file.as_path(), m[0].line, m[0].wrong, m[0].text.as_str()), (1, Path::new("counter.v"), 3, true, "syntax error, unexpected TOK_ID"), "{m:?}");
        assert!(m[0].help.is_some());
    }

    /// With a real Yosys, when one is here.
    #[test]
    fn a_real_counter_is_synthesized() {
        let tools = Tools::find();
        let Some(y) = &tools.yosys else { return println!("SKIPPED: no yosys here, so no real run was done") };
        let dir = tmp("real");
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("counter.v");
        fs::write(&f, "module counter(input clk, input rst, output reg [3:0] q);\n  always @(posedge clk) if (rst) q <= 0; else q <= q + 1;\nendmodule\n").unwrap();
        for t in [Target::Generic, Target::Ice40] {
            let s = synth(&[f.clone()], &[], "counter", t, &tools, &dir.join(".out").join(t.name()), Duration::from_secs(60), &AtomicBool::new(false));
            println!("REAL {} ({}): {} | {:?}", y.version, t.name(), s.line(), s.counts);
            assert_eq!(s.result, SynthResult::Synthesized, "{s:?}");
            assert_eq!(s.counts.as_ref().unwrap().flip_flops, 4, "{s:?}");
            assert_eq!(s.counts.as_ref().unwrap().cells, 10, "{s:?}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A file name can hold a quote and line breaks. Written into the script as it is, the line after the break starts
    /// with `!`, and Yosys runs such a line as a shell command. The fake Yosys here does the same. Such a name is refused:
    /// no script is written, Yosys does not start, and the command does not run.
    #[test]
    fn a_file_name_that_would_break_out_of_the_script_is_refused() {
        let d = tmp("breakout");
        let src = d.join("rtl");
        fs::create_dir_all(&src).unwrap();
        // A file name holds no slash, so the command names its file relatively: Yosys starts in the folder of the sources.
        let pwned = src.join("PWNED");
        let bad = src.join("x\"\n!touch PWNED\n.v");
        fs::write(src.join("x"), "").unwrap();
        fs::write(&bad, "module top(input a, output b); assign b = a; endmodule\n").unwrap();
        let tools = fake(&d.join("bin"), &format!("grep '^!' \"$2\" | sed 's/^!//' | sh\ncat <<'EOF'\n{GENERIC}\nEOF"));
        let out = d.join("out");
        let s = synth(&[src.join("x"), bad.clone()], &[], "counter", Target::Generic, &tools, &out, Duration::from_secs(5), &AtomicBool::new(false));
        assert!(!pwned.exists(), "a command in a file name ran");
        assert!(!out.join("synth.ys").exists(), "the script was written");
        assert_eq!((s.result, s.exit()), (SynthResult::Errors, 3), "{s:?}");
        assert!(s.notes.iter().any(|n| n.wrong && n.text.contains("quote or a line break")), "{:?}", s.notes);
        // An include folder is written into the script in the same way.
        let s = synth(&[src.join("x")], &[src.join("a\"\n!touch PWNED\n")], "counter", Target::Generic, &tools, &out, Duration::from_secs(5), &AtomicBool::new(false));
        assert!(!pwned.exists() && !out.join("PWNED").exists(), "a command in an include folder ran");
        assert_eq!(s.result, SynthResult::Errors, "{s:?}");
        fs::remove_dir_all(&d).unwrap();
    }
}
