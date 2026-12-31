//! `voltage mcp --root FOLDER`: Voltage's tools for any agent (Claude, Codex and others) over MCP, on standard input and output.
//!
//! Every tool is read only. It writes no file, starts no other program, opens no network connection and reads only below
//! FOLDER: `..`, links that lead out and Windows paths to another drive or computer are refused, and refused before the disk
//! is asked (see [`Place::walk`]). Each tool calls the library functions that the command line calls and puts the command
//! line's `--json` answer in `result`, so that the two always say the same.
//!
//! The answer is compact JSON: `verdict` (PASS, FAIL, Not checked, or null for a tool that only reports), `reason`,
//! `exit_code` (the command line's), `sha256` of every file that was read, `result`, `notes`, and `cut_off`, which says what the limit
//! on the size of an answer took away.
//!
//! To add a command: write `fn my_tool(p: &Place, a: &Value) -> Result<Answer, String>` and add one row to [`TOOLS`]. The
//! list, the schema, the check of the arguments, the limit on the size and the panic guard are the same for every row.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use quarter_engine::reach;
use quarter_mcp::{Registry, Server};
use quarter_report::{place, sha256};
use quarter_schematic::Sheet;
use serde_json::{Map, Value, json};

use crate::engine::{Detail, Kind, VoltageEngine};
use crate::sim_check;

pub const USAGE: &str = "usage: voltage mcp --root FOLDER\n         gives your agent (Claude Code, Codex or any other MCP client) Voltage's tools over standard input and output: list the files, read and simulate a schematic, board check, bench check, check a drawing against its limits, compare two BOMs, measure a capture, and the calculators. Read only: it reads nothing outside FOLDER, writes no file and starts no program; exit codes: 0 the client closed it, 2 could not run";

/// What one call may cost.
#[derive(Debug, Clone, Copy)]
pub struct Caps {
    /// A larger file is not read.
    pub file_bytes: u64,
    /// A larger answer is cut, and says so.
    pub answer_bytes: usize,
    /// A longer simulation is stopped, and nothing is said of its numbers.
    pub simulation: Duration,
}

impl Default for Caps {
    fn default() -> Self {
        Caps { file_bytes: 64 << 20, answer_bytes: 48_000, simulation: Duration::from_secs(120) }
    }
}

/// The most that `voltage_list_files` looks at, that a folder of captures may hold, and how deep the list goes.
const MOST_ENTRIES: usize = 5000;
const MOST_IN_FOLDER: usize = 2000;
const DEEPEST: usize = 8;
/// More links than this in one path go round in a circle.
const MOST_LINKS: usize = 40;
/// The most bytes of a reason.
const MOST_REASON: usize = 4000;

/// The folder that may be read.
struct Place {
    /// Where it really is, and as it was typed: an agent may write a whole path in either way.
    root: PathBuf,
    typed: PathBuf,
    caps: Caps,
}

/// What a tool gives back, before it is put into the one shape.
#[derive(Default)]
struct Answer {
    /// "PASS", "FAIL", "Not checked", or `None` for a tool that only reports.
    verdict: Option<&'static str>,
    reason: String,
    exit_code: Option<i32>,
    sha256: Value,
    result: Value,
    notes: Vec<String>,
}

struct Arg {
    name: &'static str,
    about: &'static str,
    /// The JSON type: "string" or "object".
    kind: &'static str,
    needed: bool,
}

struct Tool {
    name: &'static str,
    about: &'static str,
    args: &'static [Arg],
    run: fn(&Place, &Value) -> Result<Answer, String>,
}

const fn arg(name: &'static str, about: &'static str, kind: &'static str, needed: bool) -> Arg {
    Arg { name, about, kind, needed }
}

const BENCH_LIMITS: Arg = arg("limits", "A limits file below the root. Without it: limits.txt in the folder of captures", "string", false);
const DRAWING_LIMITS: Arg = arg("limits", "A limits file below the root, checked together with NAME.limits.txt beside the drawing and the `* limit` lines in it", "string", false);

/// The tools, one row each.
static TOOLS: &[Tool] = &[
    Tool { name: "voltage_list_files", about: "Lists the files below the root that Voltage can read (KiCad schematics, boards and projects, LTspice drawings, tables, scope files, limits files) and which tool reads each. Use it first. It does not open the files, so it does not say whether they can be read. Names that begin with a dot are not listed. Links that lead out of the root are named and not followed.", args: &[arg("path", "A folder below the root. Without it: the root", "string", false)], run: list_files },
    Tool { name: "voltage_read_schematic", about: "Reads a KiCad schematic (.kicad_sch, with its sheets) and simulates it at the DC operating point: the voltage of every named net, the current of each supply, the components that were not included and why, and the nets without a known voltage. Use it to learn what a schematic is. Supply voltages are assumed from the names of the power symbols. It does not compare anything with a limit, and it is not an ERC.", args: &[arg("file", "The .kicad_sch file below the root", "string", true), arg("volts", "Voltages of supply nets whose name gives none: an object such as {\"VCC\": 5}", "object", false)], run: read_schematic },
    Tool { name: "voltage_board_check", about: "Checks a KiCad project (its folder, or its .kicad_pro, .kicad_sch or .kicad_pcb): duplicate references, a value and a footprint on every component, nets with a single pad, every component of the schematic on the board with the same value, footprint and nets, and the power rails that limits.txt or rails.txt names. Each check is PASS, FAIL with the references, or Not checked with the reason. It does not replace KiCad's ERC and DRC: clearances, track widths and unrouted nets are not checked.", args: &[arg("project", "The project folder or one of its KiCad files, below the root", "string", true)], run: board_check },
    Tool { name: "voltage_bench_check", about: "Measures every capture in a folder (CSV, TSV and scope files) and checks it against limits, one per line in limits.txt beside them or in a file that you name: `CH1 max <= 3.6 V`. A rails.txt adds the power budget. Each limit is PASS, FAIL with the margin, or Not checked with the reason. Without a limit the answer is Not checked. It does not read subfolders or pictures of traces: it names them. A limit that cannot be read stops the whole check.", args: &[arg("folder", "The folder of captures below the root", "string", true), BENCH_LIMITS], run: bench_check },
    Tool { name: "voltage_check_drawing", about: "Simulates an LTspice drawing (.asc) with Voltage's own simulator and checks it against limits: `* limit t63 value 0.9..1.1 ms` lines in the drawing, NAME.limits.txt beside NAME.asc, where Voltage's window keeps them, and a limits file that you name. All of them are checked. Each limit is PASS, FAIL or Not checked, and so is a line that cannot be read. Use it before a circuit is built. It does not run LTspice or ngspice, and it does not know the ratings of the components. A simulation that takes more than two minutes is stopped and nothing is checked.", args: &[arg("file", "The .asc drawing below the root", "string", true), DRAWING_LIMITS], run: check_drawing },
    Tool { name: "voltage_compare_boms", about: "Compares two BOM tables (CSV) by reference designator or part number: what was added, removed or changed, with the values and the quantities. PASS: nothing differs. FAIL: they differ. Not checked: something could not be compared, and it says what. It does not know prices, stock, or whether a component is the right one.", args: &[arg("a", "The older BOM, a file below the root", "string", true), arg("b", "The newer BOM, a file below the root", "string", true), arg("key", "designator or part_number. Without it: chosen from the files", "string", false)], run: compare_boms },
    Tool { name: "voltage_measure_capture", about: "Measures one capture (CSV, TSV or a scope file). For each channel: highest, lowest, peak to peak, mean, RMS, levels, frequency, duty cycle, rise and fall time, widths, overshoot. A value that cannot be measured is not in the list, for example the highest one of a waveform that may be clipped. It does not compare anything with a limit: voltage_bench_check does.", args: &[arg("file", "The capture below the root", "string", true)], run: measure_capture },
    Tool { name: "voltage_list_calculators", about: "Lists the calculators (dividers, filters, regulators, traces, radio links and more) with their ids and the unit or the choices of each input. With `calculator` it gives one of them in full: the formula and the starting value of each input. Use it before voltage_calculate. It does not calculate anything.", args: &[arg("calculator", "An id from the list, to see it in full", "string", false)], run: list_calculators },
    Tool { name: "voltage_calculate", about: "Runs one calculator: component values from the E-series, the results with their units, and PASS, FAIL or Not checked where the calculator has a limit. An input that you do not give has its starting value, the answer names it, and no limit is then checked. It is a calculation from the inputs, not a simulation, and it does not know your board.", args: &[arg("calculator", "The id from voltage_list_calculators", "string", true), arg("inputs", "The inputs by name: a number in the unit of the list, or text such as \"10k\", \"100n\" or the word of a choice. Example: {\"coil\": 1e-5, \"capacitor\": \"100n\"}", "object", true)], run: calculate },
];

/// The tools, confined to `root`.
pub fn registry(root: &Path, caps: Caps) -> Result<Registry, String> {
    let real = place::real(root).map_err(|e| format!("Could not open {}: {e}", root.display()))?;
    if !real.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    let typed = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    let p = Arc::new(Place { root: real, typed, caps });
    let mut r = Registry::new();
    for t in TOOLS {
        let props: Map<String, Value> = t.args.iter().map(|a| (a.name.to_string(), json!({"type": a.kind, "description": a.about}))).collect();
        let needed: Vec<&str> = t.args.iter().filter(|a| a.needed).map(|a| a.name).collect();
        let schema = json!({"type": "object", "properties": props, "required": needed, "additionalProperties": false});
        let p = p.clone();
        r.add_read(t.name, t.about, schema, move |v| call(&p, t, v));
    }
    Ok(r)
}

fn call(p: &Place, t: &Tool, args: &Value) -> Result<Value, String> {
    arguments(t, args)?;
    // A damaged file must give an answer that an agent can use, and not end the server.
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (t.run)(p, args)));
    let a = run.unwrap_or_else(|_| Err("Voltage has a fault with this input, so there is no result. The file may be damaged. No file was changed. Try a different file".into())).map_err(|e| format!("{}.", e.trim_end_matches('.')))?;
    let (mut long, cut_off) = cut_down(json!({"result": a.result, "sha256": a.sha256, "notes": a.notes}), p.caps.answer_bytes);
    // The reason can name every file or part that was not compared, so it has an end too.
    let mut reason = a.reason;
    if reason.len() > MOST_REASON {
        let end = (0..=MOST_REASON).rev().find(|i| reason.is_char_boundary(*i)).unwrap_or(0);
        reason.truncate(end);
        reason += " ... The rest of this reason was cut.";
    }
    Ok(json!({"tool": t.name, "verdict": a.verdict, "reason": reason, "exit_code": a.exit_code, "cut_off": cut_off, "notes": long["notes"].take(), "result": long["result"].take(), "sha256": long["sha256"].take()}))
}

/// The arguments, before anything is read: which one is wrong, and what is allowed.
fn arguments(t: &Tool, args: &Value) -> Result<(), String> {
    let given = args.as_object().ok_or("the arguments must be a JSON object")?;
    if let Some(k) = given.keys().find(|k| !t.args.iter().any(|a| a.name == k.as_str())) {
        let all: Vec<&str> = t.args.iter().map(|a| a.name).collect();
        return Err(format!("`{k}` is not an argument of {}. The arguments are: {}", t.name, all.join(", ")));
    }
    for a in t.args {
        let v = given.get(a.name).unwrap_or(&Value::Null);
        if v.is_null() {
            if a.needed {
                return Err(format!("`{}` is needed: {}", a.name, a.about));
            }
        } else if !(if a.kind == "string" { v.is_string() } else { v.is_object() }) {
            return Err(format!("`{}` must be {}: {}", a.name, if a.kind == "string" { "a string" } else { "an object" }, a.about));
        }
    }
    Ok(())
}

/// Cuts lists and long texts until the answer fits, and says what was cut.
fn cut_down(all: Value, room: usize) -> (Value, Vec<Value>) {
    let fits = |v: &Value| v.to_string().len() <= room;
    if fits(&all) {
        return (all, vec![]);
    }
    for keep in [200, 100, 50, 20, 10, 5, 2, 1, 0] {
        let (mut v, mut cuts) = (all.clone(), vec![]);
        trim(&mut v, "", keep, &mut cuts);
        if fits(&v) {
            return (v, cuts);
        }
    }
    (json!({"result": null, "sha256": null, "notes": []}), vec![json!({"field": "result", "why": format!("the answer is larger than {room} bytes. Ask about less: one file, or a smaller folder")})])
}

/// No answer has more names than this in one object by its form: one with more is a list of files.
const MOST_NAMES: usize = 40;

fn trim(v: &mut Value, at: &str, keep: usize, cuts: &mut Vec<Value>) {
    let mut say = |kept: usize, of: usize| if cuts.len() < 50 { cuts.push(json!({"field": at, "kept": kept, "of": of})) };
    match v {
        Value::Array(a) => {
            if a.len() > keep {
                say(keep, a.len());
                // What failed is the last to go.
                a.sort_by_key(|x| match x["verdict"].as_str() { Some("FAIL") => 0, Some("Not checked") => 1, _ => 2 });
                a.truncate(keep);
            }
            let inner = format!("{at}[]");
            a.iter_mut().for_each(|x| trim(x, &inner, keep, cuts));
        }
        Value::Object(m) => {
            let most = keep.max(MOST_NAMES);
            if m.len() > most {
                say(most, m.len());
                let gone: Vec<String> = m.keys().skip(most).cloned().collect();
                gone.iter().for_each(|k| _ = m.remove(k));
            }
            // Two times are two places, and one of them alone would read as the only one: `at_s` stays whole. It never has more.
            m.iter_mut().filter(|(k, _)| *k != "at_s").for_each(|(k, x)| trim(x, &if at.is_empty() { k.clone() } else { format!("{at}.{k}") }, keep, cuts));
        }
        Value::String(s) if s.len() > 4000 && keep <= 20 => {
            let end = (0..=4000).rev().find(|i| s.is_char_boundary(*i)).unwrap_or(0);
            say(end, s.len());
            s.truncate(end);
        }
        _ => {}
    }
}

fn text<'a>(a: &'a Value, name: &str) -> Option<&'a str> {
    a.get(name).and_then(Value::as_str)
}

/// The word for an exit code of the command line. Only 0 is a pass and only 3 a failure.
fn word(code: i32) -> &'static str {
    match code {
        0 => "PASS",
        3 => "FAIL",
        _ => "Not checked",
    }
}

fn ends(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn stem(p: &Path) -> String {
    p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn folder_of(p: &Path) -> PathBuf {
    p.parent().map(PathBuf::from).unwrap_or_default()
}

fn names(path: &str) -> Vec<OsString> {
    path.split('/').map(OsString::from).collect()
}

impl Place {
    /// A path as an agent wrote it: from the root, or a whole one below it. `\` is a `/` on every system.
    fn resolve(&self, field: &str, given: &str) -> Result<PathBuf, String> {
        let found = || -> Result<PathBuf, String> {
            if given.trim().is_empty() {
                return Err("the path is empty".into());
            }
            // The words of the path first. On Windows only asking whether \\host\share is there signs in at that host.
            if crate::work::near(&self.root, given).is_none() {
                return Err(format!("{given} is outside the folder that this server may read: it is on a different drive or computer, or has a colon where Windows reads a drive or a stream"));
            }
            let path = Path::new(given);
            let rest = if path.has_root() || given.starts_with('\\') { self.below(path).ok_or_else(|| outside(given))? } else { given.to_string() };
            self.walk(&self.root, names(&rest.replace('\\', "/")), given)
        };
        found().map_err(|e| format!("`{field}`: {e}. Give a path below the root, as voltage_list_files shows it"))
    }

    /// What a whole path has after the root, by its names alone.
    fn below(&self, path: &Path) -> Option<String> {
        [&self.root, &self.typed].into_iter().find_map(|r| quarter_engine::place::below(r, path))
    }

    /// Goes from a folder inside the root one name at a time, so that nothing outside the root is ever asked for: a `..` that
    /// leaves the root and a link that leads out are refused before they are followed. `said` is how the path is named.
    fn walk(&self, from: &Path, mut todo: Vec<OsString>, said: &str) -> Result<PathBuf, String> {
        let failed = |e: std::io::Error| match e.kind() {
            // Here "a.csv:b" is the name of a file. Whoever means a stream of a.csv, as on Windows, is told that it is not read.
            std::io::ErrorKind::NotFound if said.contains(':') => format!("there is no {said} below the root. If the colon means a stream of a file or a drive, as on Windows, it is outside the folder that this server may read"),
            std::io::ErrorKind::NotFound => format!("there is no {said} below the root"),
            _ => format!("could not open {said}: {e}"),
        };
        let (mut at, mut links) = (from.to_path_buf(), 0);
        todo.reverse();
        while let Some(name) = todo.pop() {
            if name.is_empty() || name == "." {
                continue;
            }
            if name == ".." {
                if !at.pop() || !place::lies_in(&at, &self.root) {
                    return Err(outside(said));
                }
                continue;
            }
            let next = at.join(&name);
            if !std::fs::symlink_metadata(&next).map_err(failed)?.file_type().is_symlink() {
                at = next;
                continue;
            }
            links += 1;
            if links > MOST_LINKS {
                return Err(format!("{said} has more than {MOST_LINKS} links in it"));
            }
            let target = place::plain(std::fs::read_link(&next).map_err(failed)?);
            if cfg!(windows) && reach::near(&at, &target.to_string_lossy()).is_none() {
                return Err(outside(said));
            }
            if target.has_root() {
                let rest = self.below(&target).ok_or_else(|| outside(said))?;
                at = self.root.clone();
                todo.extend(names(&rest).into_iter().rev());
            } else {
                todo.extend(target.components().rev().map(|c| c.as_os_str().to_os_string()));
            }
        }
        // The system's own answer has the last word.
        let real = place::real(&at).map_err(failed)?;
        if !place::lies_in(&real, &self.root) {
            return Err(outside(said));
        }
        let about = real.metadata().map_err(failed)?;
        // To open a pipe can wait for ever.
        if !about.is_file() && !about.is_dir() {
            return Err(format!("{said} is neither a file nor a folder"));
        }
        Ok(real)
    }

    /// Something in a folder that [`Place::walk`] gave, by its name there.
    fn entry(&self, folder: &Path, name: &std::ffi::OsStr) -> Result<PathBuf, String> {
        self.walk(folder, vec![name.to_os_string()], &self.shown(&folder.join(name)))
    }

    /// A path from the root, with `/` on every system.
    fn shown(&self, p: &Path) -> String {
        if p == self.root { ".".into() } else { place::within(p, &self.root) }
    }

    fn small(&self, file: &Path) -> Result<(), String> {
        let (size, most) = (file.metadata().map_or(0, |m| m.len()), self.caps.file_bytes);
        if size > most {
            return Err(format!("{} is {} MB, larger than the {} MB that this server reads. Nothing was read. Use the command line for it", self.shown(file), size.div_ceil(1 << 20), most >> 20));
        }
        Ok(())
    }

    /// The file that an argument names, and its bytes.
    fn file(&self, field: &str, a: &Value) -> Result<(PathBuf, Vec<u8>), String> {
        let given = text(a, field).unwrap_or_default();
        let real = self.resolve(field, given)?;
        if !real.is_file() {
            return Err(format!("`{field}`: {given} is not a file. voltage_list_files shows what is there"));
        }
        self.small(&real).map_err(|e| format!("`{field}`: {e}"))?;
        let bytes = quarter_report::read_file(&real, self.caps.file_bytes).map_err(|e| format!("`{field}`: could not open {given}: {e}"))?;
        Ok((real, bytes))
    }

    /// A limits file that an argument names: its path from the root, its sum and its words.
    fn limits(&self, a: &Value) -> Result<Option<(String, String, String)>, String> {
        if text(a, "limits").is_none() {
            return Ok(None);
        }
        let (path, bytes) = self.file("limits", a)?;
        let (name, sum) = (self.shown(&path), sha256(&bytes));
        let words = String::from_utf8(bytes).map_err(|_| format!("`limits`: {name} is not a UTF-8 text file"))?;
        Ok(Some((name, sum, words)))
    }

    /// The limits file beside a drawing, where the window keeps them, with its path. One that is there and cannot be read here, or
    /// is a link that leads out of the root, comes back as unread, so that nothing passes without it. `drawing` is where the
    /// drawing really is and `given` how the agent named it: beside a link to a drawing, the file of the link's name comes first,
    /// as on the command line.
    fn beside_drawing(&self, drawing: &Path, given: &str) -> Option<(PathBuf, sim_check::Beside)> {
        let given = given.replace('\\', "/");
        let (folder, name) = given.rsplit_once('/').unwrap_or((".", given.as_str()));
        let linked = self.resolve("file", if folder.is_empty() { "/" } else { folder }).ok().map(|f| f.join(name));
        let there = |f: &PathBuf| !std::fs::symlink_metadata(f).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        let file = linked.into_iter().chain([drawing.to_path_buf()]).map(|d| sim_check::beside(&d)).find(there)?;
        let name = file.file_name()?.to_os_string();
        let read = self.entry(&folder_of(&file), &name).and_then(|real| {
            if !real.is_file() {
                return Err("it is not a file".to_string());
            }
            self.small(&real)?;
            quarter_report::read_file(&real, self.caps.file_bytes).map_err(|e| e.to_string())
        });
        let b = sim_check::Beside::new(&name.to_string_lossy(), read);
        Some((file, b))
    }

    /// A folder of captures. Everything in it is looked at before the library opens any of it, because the library follows
    /// links at the top of the folder. In its subfolders it only counts names, and asks for the target of no link
    /// (`bench::tables_in`). With it the sums of the files that are no captures and count in the check: limits, setup, rails, masks.
    fn captures(&self, field: &str, a: &Value) -> Result<(PathBuf, Map<String, Value>), String> {
        let given = text(a, field).unwrap_or_default();
        let real = self.resolve(field, given)?;
        if !real.is_dir() {
            return Err(format!("`{field}`: {given} is not a folder. voltage_list_files shows what is there"));
        }
        let failed = |e: std::io::Error| format!("`{field}`: could not open {given}: {e}");
        let mut sums = Map::new();
        for (i, e) in std::fs::read_dir(&real).map_err(failed)?.enumerate() {
            if i >= MOST_IN_FOLDER {
                return Err(format!("`{field}`: {given} has more than {MOST_IN_FOLDER} files in it. Name a folder that has only the captures"));
            }
            let os = e.map_err(failed)?.file_name();
            let name = os.to_string_lossy().into_owned();
            // As in `bench::read`: these are never opened. A lab table is the exception: beside a rails.txt the library looks
            // for one before it leaves the hidden names out, and would follow a link called `.x.lab.csv`.
            if name.starts_with('.') && !name.to_lowercase().ends_with(".lab.csv") {
                continue;
            }
            let file = self.entry(&real, &os).map_err(|e| format!("`{field}`: {e}. Nothing was read. Remove it from the folder first"))?;
            // A picture, and the file of a scope that is not read, are opened too, to say what they are.
            let opened = kind_of(&name).is_some() || crate::isf::is_picture(&name) || crate::sealed::by_name(&name).is_some();
            if file.is_file() && opened {
                self.small(&file).map_err(|e| format!("`{field}`: {e}"))?;
                if beside_captures(&name.to_lowercase()) {
                    let bytes = quarter_report::read_file(&file, self.caps.file_bytes).map_err(|e| format!("Could not open {name}: {e}"))?;
                    sums.insert(name, json!(sha256(&bytes)));
                }
            }
        }
        Ok((real, sums))
    }
}

fn outside(path: &str) -> String {
    format!("{path} is outside the folder that this server may read")
}

/// Runs something with an end to how long it may take. When it was stopped there is no answer, for a part of the runs of a
/// drawing looks like all of them.
fn in_time<T>(limit: Duration, run: impl FnOnce(&AtomicBool) -> T) -> Result<T, String> {
    let stop = Arc::new(AtomicBool::new(limit.is_zero()));
    let (done, wait) = mpsc::channel::<()>();
    let flag = stop.clone();
    std::thread::spawn(move || {
        if wait.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
            flag.store(true, Ordering::Relaxed);
        }
    });
    let out = run(&stop);
    drop(done);
    if stop.load(Ordering::Relaxed) {
        return Err(format!("The simulation did not finish in {} s and was stopped. Nothing was checked. Make the run shorter, or use the command line", limit.as_secs()));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------------------------------
// The tools.

/// The files that count in a check of captures and are none, by their name in small letters.
fn beside_captures(name: &str) -> bool {
    [crate::bench::LIMITS, crate::bench::SETUP, crate::power::RAILS, crate::bench::math::MATH].contains(&name) || name.ends_with(crate::bench::mask_test::ENDING) || name.ends_with(".lab.csv")
}

fn kind_of(name: &str) -> Option<(&'static str, &'static [&'static str])> {
    let low = name.to_lowercase();
    let found: (&'static str, &'static [&'static str]) = if low.ends_with(".kicad_sch") {
        ("KiCad schematic", &["voltage_read_schematic", "voltage_board_check"])
    } else if low.ends_with(".kicad_pcb") {
        ("KiCad board", &["voltage_board_check"])
    } else if low.ends_with(".kicad_pro") {
        ("KiCad project", &["voltage_board_check"])
    } else if low.ends_with(".asc") {
        ("LTspice drawing", &["voltage_check_drawing"])
    } else if low.ends_with(".limits.txt") {
        ("limits of the drawing with the same name, read with it", &["voltage_check_drawing"])
    } else if beside_captures(&low) {
        ("limits, rails, setup, mask or lab table, read with the files beside it", &["voltage_bench_check"])
    } else if crate::isf::is_isf(&low) || crate::binwave::is_bin(&low) || low.ends_with(".wfm") {
        ("scope file", &["voltage_measure_capture", "voltage_bench_check"])
    } else if low.ends_with(".csv") || low.ends_with(".tsv") {
        ("table: a capture or a BOM", &["voltage_measure_capture", "voltage_bench_check", "voltage_compare_boms"])
    } else {
        return None;
    };
    Some(found)
}

fn list_files(p: &Place, a: &Value) -> Result<Answer, String> {
    let start = match text(a, "path") {
        Some(g) => p.resolve("path", g)?,
        None => p.root.clone(),
    };
    if !start.is_dir() {
        return Err(format!("`path`: {} is not a folder", p.shown(&start)));
    }
    let (mut files, mut links, mut closed, mut other, mut seen, mut stopped) = (vec![], vec![], vec![], 0, 0, false);
    let mut todo = vec![(start.clone(), 0)];
    'walk: while let Some((dir, depth)) = todo.pop() {
        let read = match std::fs::read_dir(&dir) {
            Ok(r) if depth <= DEEPEST => r,
            _ => {
                closed.push(p.shown(&dir));
                continue;
            }
        };
        let mut entries: Vec<OsString> = read.flatten().map(|e| e.file_name()).collect();
        entries.sort();
        for os in entries {
            let name = os.to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            seen += 1;
            if seen > MOST_ENTRIES {
                stopped = true;
                break 'walk;
            }
            let path = dir.join(&os);
            let Ok(about) = std::fs::symlink_metadata(&path) else { continue };
            let linked = about.file_type().is_symlink();
            let real = if linked {
                match p.entry(&dir, &os) {
                    // It may lead back and round. What it leads to is listed at its own place.
                    Ok(r) if r.is_dir() => {
                        links.push(json!({"path": p.shown(&path), "why": format!("a link to the folder {}", p.shown(&r))}));
                        continue;
                    }
                    Ok(r) => r,
                    Err(why) => {
                        links.push(json!({"path": p.shown(&path), "why": why}));
                        continue;
                    }
                }
            } else {
                path.clone()
            };
            if about.is_dir() {
                todo.push((path, depth + 1));
            } else if let Some((kind, with)) = kind_of(&name) {
                files.push(json!({"path": p.shown(&path), "kind": kind, "size_bytes": real.metadata().map_or(0, |m| m.len()), "read_with": with}));
            } else {
                other += 1;
            }
        }
    }
    files.sort_by(|x, y| x["path"].as_str().cmp(&y["path"].as_str()));
    let mut reason = format!("{} files that Voltage can read in {}. They were not opened.", files.len(), p.shown(&start));
    if stopped {
        reason += &format!(" The list is not complete: it stopped after {MOST_ENTRIES} files and folders. Name a smaller folder.");
    }
    if !closed.is_empty() {
        reason += " Some folders were not opened: see folders_not_opened.";
    }
    let result = json!({"folder": p.shown(&start), "files": files, "other_files_not_listed": other, "links_not_followed": links, "folders_not_opened": closed, "complete": !stopped && closed.is_empty()});
    Ok(Answer { reason, result, ..Answer::default() })
}

fn read_schematic(p: &Place, a: &Value) -> Result<Answer, String> {
    let (path, bytes) = p.file("file", a)?;
    let shown = p.shown(&path);
    if !ends(&path, "kicad_sch") {
        return Err(format!("`file`: {shown} is not a .kicad_sch file. voltage_check_drawing reads a drawing, voltage_board_check a project"));
    }
    let (dir, title) = (folder_of(&path), stem(&path));
    let seen = crate::work::Seen::default();
    let open = crate::work::beside_seen(&dir, &seen);
    let wired = crate::wired::read(&String::from_utf8_lossy(&bytes), &open).map_err(|e| format!("Could not open {shown}: {e}"))?;
    let mut volts: Vec<(String, f64)> = vec![];
    for (k, v) in a.get("volts").and_then(Value::as_object).into_iter().flatten() {
        let v = v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| format!("`volts`: {k} must be a number of volts, such as 3.3"))?;
        if !wired.nets.iter().any(|n| n.name == *k || n.name.trim_start_matches('/').eq_ignore_ascii_case(k)) {
            return Err(format!("`volts`: {shown} has no net {k}. Call the tool without `volts` to see the names"));
        }
        volts.push((k.clone(), v));
    }
    let b = crate::bring::bring(&wired, &open, &volts).map_err(|e| format!("{shown} was not simulated: {e}"))?;
    let work = in_time(p.caps.simulation, |stop| crate::work::work(&b.sheet, &title, Some(&dir), stop))?;
    let result = crate::bring::said(&b, &work).json();
    let (verdict, code, mut reason) = match work.faults.first() {
        Some(f) => (Some("Not checked"), 1, format!("The schematic could not be simulated: {}", f.text)),
        None => (None, 0, format!("{} components simulated, {} not included. Nothing was compared with a limit.", b.parts, b.left.len())),
    };
    if !b.unknown.is_empty() {
        reason += &format!(" The voltage of {} is not known: give it with `volts`.", b.unknown.join(", "));
    }
    // The other sheets and the models too: with them this is every file that the answer comes from.
    let mut sums: Map<String, Value> = seen.sums().iter().chain(&work.files).map(|(f, sum)| (p.shown(f), json!(sum))).collect();
    sums.insert(shown, json!(sha256(&bytes)));
    Ok(Answer { verdict, reason, exit_code: Some(code), sha256: Value::Object(sums), result, notes: work.doubts.into_iter().map(|d| d.text).collect() })
}

fn board_check(p: &Place, a: &Value) -> Result<Answer, String> {
    let path = p.resolve("project", text(a, "project").unwrap_or_default())?;
    let dir = if path.is_dir() { path.clone() } else { folder_of(&path) };
    let failed = |e: std::io::Error| format!("`project`: could not open {}: {e}", p.shown(&dir));
    // The check opens its files by their names and follows links, so each link is looked at first.
    for e in std::fs::read_dir(&dir).map_err(failed)? {
        let e = e.map_err(failed)?;
        let (os, linked) = (e.file_name(), e.file_type().map_err(failed)?.is_symlink());
        let name = os.to_string_lossy().to_lowercase();
        let read = [crate::bench::LIMITS, crate::power::RAILS].contains(&name.as_str()) || kind_of(&name).is_some_and(|k| k.1.contains(&"voltage_board_check"));
        if linked && read {
            p.entry(&dir, &os).map_err(|e| format!("`project`: {e}. Nothing was checked"))?;
        }
    }
    let project = crate::board_check::find(&path)?;
    for f in project.sch.iter().chain(&project.pcb).cloned().chain([crate::bench::LIMITS, crate::power::RAILS].map(|n| dir.join(n))) {
        p.small(&f).map_err(|e| format!("`project`: {e}"))?;
    }
    let r = crate::board_check::check(&path)?;
    let sums: Map<String, Value> = r.sources.iter().map(|(n, b)| (n.clone(), json!(sha256(b)))).collect();
    Ok(Answer { verdict: Some(word(r.exit())), reason: format!("{}. This is not an ERC or a DRC.", r.headline()), exit_code: Some(r.exit()), sha256: Value::Object(sums), result: r.json(), ..Answer::default() })
}

fn bench_check(p: &Place, a: &Value) -> Result<Answer, String> {
    let (folder, mut sums) = p.captures("folder", a)?;
    let (name, words) = match p.limits(a)? {
        Some((name, sum, words)) => {
            sums.insert(name.clone(), json!(sum));
            (name, words)
        }
        None => (crate::bench::LIMITS.to_string(), crate::bench::read_limits(&folder)?),
    };
    crate::bench::last_limit_open(&words).map_err(|e| format!("{name}: {e}"))?;
    let limits = crate::bench::limits(&words).map_err(|e| format!("{name} has errors, so nothing was checked:\n{e}"))?;
    let named = text(a, "limits").map(|given| p.resolve("limits", given)).transpose()?;
    let b = crate::bench::bench_by(&folder, limits, named.as_deref())?;
    b.files.iter().filter(|f| !f.sha256.is_empty()).for_each(|f| _ = sums.insert(f.name.clone(), json!(f.sha256)));
    let (first, more) = crate::bench_out::line(&b, false);
    let hint = match crate::bench_out::list_not_read(&b) {
        Some(why) => format!(" {}", why.replace("--limits", "`limits`")),
        None if b.unheld() => " Write limits.txt beside the captures, with a line such as CH1 max <= 3.6 V, or name a file with `limits`.".into(),
        None => String::new(),
    };
    Ok(Answer { verdict: Some(word(b.exit())), reason: format!("{first} {more}{hint}"), exit_code: Some(b.exit()), sha256: Value::Object(sums), result: crate::bench_out::json(&b), ..Answer::default() })
}

fn check_drawing(p: &Place, a: &Value) -> Result<Answer, String> {
    let (path, bytes) = p.file("file", a)?;
    let shown = p.shown(&path);
    if !ends(&path, "asc") && !quarter_schematic::is_deck(&shown) {
        return Err(format!("`file`: {shown} is not an .asc drawing. voltage_board_check checks a KiCad project"));
    }
    if let Some(why) = crate::work::cut_off_in(&shown, &bytes) {
        return Err(format!("{shown}: {why}. Nothing was checked"));
    }
    let mut sums = Map::new();
    sums.insert(shown.clone(), json!(sha256(&bytes)));
    let (mut limits, named) = match p.limits(a)? {
        Some((name, sum, words)) => {
            sums.insert(name.clone(), json!(sum));
            (sim_check::limits(&words).map_err(|e| format!("{name} has errors, so nothing was checked:\n{e}"))?, Some((name, sum)))
        }
        None => (quarter_report::limits::Limits::default(), None),
    };
    // As on the command line: no limit is left out, wherever it is written.
    let own = p.beside_drawing(&path, text(a, "file").unwrap_or_default());
    if let Some((file, b)) = own.as_ref().filter(|o| !o.1.sha256.is_empty()) {
        sums.insert(p.shown(file), json!(b.sha256));
    }
    let own_limits = sim_check::together(&mut limits, own.map(|o| o.1), named.as_ref().map(|n| n.1.as_str()));
    let sheet = Sheet::open(&shown, &bytes).map_err(|e| format!("Could not open {shown}: {e}"))?;
    let (dir, title) = (folder_of(&path), stem(&path));
    let work = in_time(p.caps.simulation, |stop| crate::work::work(&sheet, &title, Some(&dir), stop))?;
    work.files.iter().for_each(|(f, sum)| _ = sums.insert(p.shown(f), json!(sum)));
    let (written, unread) = sim_check::in_drawing(&work.netlist);
    if !unread.is_empty() {
        return Err(format!("{shown} has limits that cannot be read, so nothing was checked:\n{}", sim_check::unread_words(&unread)));
    }
    let in_drawing = written.len();
    limits.all.extend(written);
    let mut unread = own_limits.as_ref().map(|b| b.unread.clone()).unwrap_or_default();
    // What looks like a limit and was not read as one is not left out either.
    unread.extend(sim_check::unsaid(&sheet, limits.all.len()));
    if limits.all.is_empty() && unread.is_empty() {
        return Err(format!("There are no limits. Write one in the drawing as a SPICE directive, such as `* limit t63 value 0.9..1.1 ms`, or in {}.limits.txt beside it, or name a file with `limits`", stem(&path)));
    }
    let mut v = sim_check::check(&work, &limits);
    // A limit that could not be read counts as one that was not checked.
    let asked = limits.all.len() + unread.len();
    v.extend(unread);
    let code = sim_check::exit(&v);
    let from = own_limits.as_ref().map_or(String::new(), |b| format!(". {}", b.says(named.as_ref().map(|n| n.0.as_str()))));
    let notes = work.faults.iter().chain(&work.doubts).map(|d| d.text.clone()).chain(work.models.iter().cloned()).collect();
    Ok(Answer { verdict: Some(word(code)), reason: format!("{}{from}", sim_check::headline(&v, asked)), exit_code: Some(code), sha256: Value::Object(sums), result: sim_check::json_with(&v, asked, in_drawing, own_limits.as_ref()), notes })
}

fn compare_boms(p: &Place, a: &Value) -> Result<Answer, String> {
    let ((pa, ba), (pb, bb)) = (p.file("a", a)?, p.file("b", a)?);
    let key = match text(a, "key") {
        Some(k) if crate::bom::BomKey::from_name(k).is_none() => return Err(format!("`key`: {k} is not a key of a BOM. Use designator or part_number")),
        k => k.map(String::from).into_iter().collect(),
    };
    let engine = VoltageEngine { kind: Some(Kind::Bom), ..VoltageEngine::default() };
    let req = quarter_engine::CompareRequest { a: pa.to_string_lossy().into_owned(), b: pb.to_string_lossy().into_owned(), key, show_values: true };
    let mut out = engine.compare_full(&req);
    let Detail::Bom(d) = &out.detail else {
        let why = out.report.error.as_ref().map_or("they were not read as BOMs", |e| e.message.as_str());
        return Err(format!("The BOMs were not compared: {}", why.trim_end_matches('.')));
    };
    let code = out.exit.code();
    let open = if d.not_checked.is_empty() { String::new() } else { format!(" Not compared: {}.", d.not_checked.join("; ")) };
    let (verdict, reason) = match code {
        0 => ("PASS", "Nothing differs in what was compared.".to_string()),
        1 => ("FAIL", format!("The BOMs differ: {} added, {} removed, {} changed, {} quantities.{open}", d.added.len(), d.removed.len(), d.changes.len(), d.quantity_changes.len())),
        _ => ("Not checked", format!("Nothing differs in what was compared.{open}")),
    };
    // As they are called below the root, and not where that is on this computer.
    (out.report.a, out.report.b) = (p.shown(&pa), p.shown(&pb));
    let sums = json!({"a": sha256(&ba), "b": sha256(&bb)});
    let mut result = serde_json::to_value(&out.report).map_err(|e| e.to_string())?;
    result["exit_code"] = json!(code);
    result["not_checked"] = json!(d.not_checked);
    Ok(Answer { verdict: Some(verdict), reason, exit_code: Some(code), sha256: sums, result, notes: d.notes.clone() })
}

fn measure_capture(p: &Place, a: &Value) -> Result<Answer, String> {
    let given = text(a, "file").unwrap_or_default();
    let path = p.resolve("file", given)?;
    if !path.is_file() {
        return Err(format!("`file`: {given} is not a file. voltage_list_files shows what is there"));
    }
    p.small(&path).map_err(|e| format!("`file`: {e}"))?;
    let b = crate::bench::read_one(&path)?;
    let shown = p.shown(&path);
    let f = b.files.first().ok_or_else(|| format!("{shown} was not read"))?;
    if let Some(why) = &f.refused {
        return Err(format!("{shown} was not read: {why}"));
    }
    let mut result = crate::bench_out::json(&b);
    let result = json!({"file": shown, "samples": f.time.len(), "channels": result["channels"].take(), "empty_channels": f.empty, "not_whole": f.broken()});
    let reason = format!("{} Voltages and currents are in the unit of the channel, times in s, frequency in Hz, duty cycle and overshoot in %. Nothing was compared with a limit.", crate::bench_out::summary(&b));
    Ok(Answer { reason, sha256: json!({shown: f.sha256}), result, notes: f.notes.clone(), ..Answer::default() })
}

/// What `voltage calc --json` prints.
fn calculators() -> Result<Vec<Value>, String> {
    serde_json::from_str(&crate::calc::cli::cli(&["--json".to_string()]).0).map_err(|e| e.to_string())
}

fn no_calculator(id: &str) -> String {
    format!("`calculator`: there is no calculator {id}. The ids are: {}", crate::calc::ALL.iter().map(|c| c.id).collect::<Vec<_>>().join(", "))
}

fn list_calculators(_: &Place, a: &Value) -> Result<Answer, String> {
    let mut all = calculators()?;
    if let Some(id) = text(a, "calculator") {
        let one = all.into_iter().find(|c| c["id"] == id).ok_or_else(|| no_calculator(id))?;
        return Ok(Answer { reason: "One calculator. `value` is the starting value of an input that you do not give.".into(), result: json!({"calculators": [one]}), ..Answer::default() });
    }
    // Short, so that the whole list fits into one answer.
    for c in &mut all {
        let inputs: Map<String, Value> = c["inputs"].as_array().into_iter().flatten().map(|i| (i["key"].as_str().unwrap_or_default().to_string(), i.get("choices").unwrap_or(&i["unit"]).clone())).collect();
        *c = json!({"id": c["id"], "title": c["title"], "group": c["group"], "inputs": inputs});
    }
    Ok(Answer { reason: format!("{} calculators. Each input has its unit, or the words to choose from. Name one with `calculator` to see its formula and its starting values.", all.len()), result: json!({"calculators": all}), ..Answer::default() })
}

fn calculate(_: &Place, a: &Value) -> Result<Answer, String> {
    let id = text(a, "calculator").unwrap_or_default();
    let c = crate::calc::Calc::find(id).ok_or_else(|| no_calculator(id))?;
    let mut words = vec![c.id.to_string()];
    for (k, v) in a.get("inputs").and_then(Value::as_object).into_iter().flatten() {
        let v = match v {
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.clone(),
            _ => return Err(format!("`inputs`: {k} must be a number, or text such as \"10k\"")),
        };
        // It has a "=" in it, so it is never taken for an option.
        words.push(format!("{k}={v}"));
    }
    words.push("--json".into());
    let (said, code) = crate::calc::cli::cli(&words);
    if code == 2 {
        return Err(format!("`inputs`: {}", said.trim()));
    }
    let result: Value = serde_json::from_str(&said).map_err(|e| e.to_string())?;
    let started: Vec<&str> = result["inputs"].as_array().into_iter().flatten().filter(|i| i["given"] == false).filter_map(|i| i["key"].as_str()).collect();
    let mut reason = format!("{}: {}. A calculation from the inputs, not a simulation.", c.title, c.how);
    if !started.is_empty() {
        reason += &format!(" You did not give {}, so the starting value was used: these results are not for your circuit.", started.join(", "));
    }
    let verdict = result["verdict"].as_str().map(|_| word(code));
    Ok(Answer { verdict, reason, exit_code: Some(code), result, ..Answer::default() })
}

/// `voltage mcp --root FOLDER`: serves until the client closes the input. Returns the exit code.
pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    let words: Vec<String> = args.collect();
    let Some((_, root)) = words.first().zip(words.get(1)).filter(|(flag, _)| *flag == "--root" && words.len() == 2) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let registry = match registry(Path::new(root), Caps::default()) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}.");
            return 2;
        }
    };
    let server = Server { registry, name: "voltage".into(), version: env!("CARGO_PKG_VERSION").into() };
    match server.serve(std::io::stdin().lock(), std::io::stdout().lock()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("voltage mcp stopped: {e}.");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_that_panics_gives_an_error_and_not_the_end_of_the_server() {
        let p = Place { root: PathBuf::new(), typed: PathBuf::new(), caps: Caps::default() };
        let t = Tool { name: "broken", about: "", args: &[], run: |_, _| panic!("a fault in a reader") };
        let e = call(&p, &t, &json!({})).unwrap_err();
        assert!(e.contains("there is no result") && !e.contains("a fault in a reader"), "{e}");
    }

    #[test]
    fn a_long_reason_is_cut_and_says_so() {
        let p = Place { root: PathBuf::new(), typed: PathBuf::new(), caps: Caps::default() };
        let t = Tool { name: "long", about: "", args: &[], run: |_, _| Ok(Answer { reason: "é".repeat(10_000), ..Answer::default() }) };
        let v = call(&p, &t, &json!({})).unwrap();
        let reason = v["reason"].as_str().unwrap();
        assert!(reason.len() < MOST_REASON + 50 && reason.ends_with("was cut."), "{}", reason.len());
    }

    #[test]
    fn a_list_that_is_cut_keeps_what_failed() {
        let row = |k: usize| json!({"n": k, "verdict": if k == 299 { "FAIL" } else if k == 298 { "Not checked" } else { "PASS" }});
        let (v, cuts) = cut_down(json!({"result": {"checks": (0..300).map(row).collect::<Vec<_>>()}}), 1000);
        let kept = v["result"]["checks"].as_array().unwrap();
        assert_eq!((kept[0]["n"].as_u64(), kept[1]["n"].as_u64(), kept[2]["n"].as_u64()), (Some(299), Some(298), Some(0)), "{v}");
        assert_eq!(cuts, [json!({"field": "result.checks", "kept": kept.len(), "of": 300})]);
        assert!(v.to_string().len() <= 1000);
    }

    /// With room for one item in a list, 1.9 and 4.9 ms became 1.9 ms alone, which is the time on the other signal.
    #[test]
    fn the_two_times_of_a_limit_are_never_one() {
        let row = |k: usize| json!({"n": k, "verdict": if k == 3 { "FAIL" } else { "PASS" }, "at_s": [0.0019, 0.0049], "why": "x".repeat(300)});
        // One limit is about 360 bytes and two are about 720, so 500 have room for one.
        let (v, cuts) = cut_down(json!({"result": {"limits": (0..4).map(row).collect::<Vec<_>>()}}), 500);
        let kept = v["result"]["limits"].as_array().unwrap();
        assert_eq!((kept.len(), &kept[0]["n"], &kept[0]["at_s"]), (1, &json!(3), &json!([0.0019, 0.0049])), "{v}");
        assert_eq!(cuts, [json!({"field": "result.limits", "kept": 1, "of": 4})]);
        assert!(v.to_string().len() <= 500);
    }

    #[test]
    fn the_sums_of_many_files_are_cut_too_and_said() {
        let sums: Map<String, Value> = (0..900).map(|k| (format!("board-{k:03}.csv"), json!("0".repeat(64)))).collect();
        let (v, cuts) = cut_down(json!({"result": {"headline": "x"}, "sha256": sums}), 48_000);
        assert_eq!(v["sha256"].as_object().unwrap().len(), 200);
        assert_eq!(cuts, [json!({"field": "sha256", "kept": 200, "of": 900})]);
        assert_eq!(v["result"]["headline"], "x");
    }
}
