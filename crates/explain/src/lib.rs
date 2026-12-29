//! What changed between two versions of an engineering file, told by the app that knows such files.
//!
//! The reading and comparing is each app's own engine, so Kernel, Hub and the apps always say the same thing. This
//! crate carries no engine. An app answers `--explain` with its own ([`serve`]); Kernel asks the app that is installed
//! ([`explain`]), and when it is not, says which app to install and shows the plain lines that changed. So Kernel does
//! not carry the others.

use std::path::Path;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use quarter_link::{Found, Kind, kind_of};
use quarter_shell::theme::AppId;
use serde::{Deserialize, Serialize};

/// Files above this are left to the app itself.
pub const LARGEST: usize = 24 * 1024 * 1024;
/// How many changes are told one by one.
pub const MOST: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    Added,
    Removed,
    Changed,
    /// Worth a look, though not a difference by itself.
    Look,
}

/// One change. `before` and `after` are empty where there is nothing to set side by side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub sort: Sort,
    /// The part, signal or metric.
    pub what: String,
    pub field: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Told {
    /// The app whose engine read it.
    pub by: String,
    /// "circuit parts list", "flight log"
    pub file: String,
    pub headline: String,
    pub lines: Vec<Line>,
    /// Changes that are there and not in `lines`.
    pub more: usize,
    /// What the engine did not look at, or left out on purpose. Always shown: silence would read as "the same".
    pub not_checked: Vec<String>,
    /// Why it could not be compared.
    pub refused: Option<String>,
}

pub fn line(sort: Sort, what: impl Into<String>, field: impl Into<String>, before: impl Into<String>, after: impl Into<String>) -> Line {
    Line { sort, what: what.into(), field: field.into(), before: before.into(), after: after.into() }
}

/// The kind of a file and whether two versions of it can be set side by side at all.
fn comparable(path: &Path, before: &[u8], after: &[u8]) -> Option<Kind> {
    if before == after || before.len() > LARGEST || after.len() > LARGEST {
        return None;
    }
    let head = |b: &[u8]| b[..b.len().min(8192)].to_vec();
    // The newer version decides. A file whose kind changed has no common ground to compare on.
    let kind = kind_of(path, &head(after)).filter(|k| kind_of(path, &head(before)) == Some(*k))?;
    match kind {
        // The apps open these, and do not compare them yet.
        Kind::Netlist | Kind::Waves | Kind::Notebook | Kind::Table | Kind::PlcProgram | Kind::MotorTest | Kind::OpticsSpec | Kind::OpticsMeasured | Kind::Handover(_) => None,
        // LTspice's and other drawings open in Voltage, and are not compared yet.
        Kind::Schematic | Kind::Board if !String::from_utf8_lossy(&head(after)).trim_start().trim_start_matches('\u{feff}').starts_with("(kicad_") => None,
        k => Some(k),
    }
}

/// Compares two versions of a file by asking the app that knows it, where the apps leave their cards. `None` when no app
/// knows this kind of file, or there is nothing to set side by side.
pub fn explain(path: &Path, before: &[u8], after: &[u8]) -> Option<Told> {
    explain_here(path, before, after, quarter_link::cards_dir().as_deref())
}

/// As [`explain`], with the folder of the cards given: the app's own program reads the two versions. When it is not
/// installed, or does not answer, that is what is told, with the app that explains the file and the plain lines that changed.
/// Never a guess at what they mean.
pub fn explain_here(path: &Path, before: &[u8], after: &[u8], cards: Option<&Path>) -> Option<Told> {
    let kind = comparable(path, before, after)?;
    let app = kind.app();
    if let Some(engine) = here(app) {
        return told_by(engine, path, before, after);
    }
    // Without the app, the lines of the file that changed are shown as they are, and the headline says what would tell more.
    // The words of why speak of lines only when there are lines to show.
    let missing = |headline: String, why: &dyn Fn(bool) -> String| {
        let (lines, more) = plain_lines(before, after);
        let why = why(!lines.is_empty());
        Told { by: app.name().into(), file: kind.name().into(), headline, lines, more, not_checked: vec![why], refused: None }
    };
    let found = cards.map_or(Found::Never, |d| quarter_link::look(d, app));
    let Found::Here(i) = found else {
        return Some(missing(format!("Install {} to see what changed in this {}", app.name(), kind.name()), &|shown| {
            let what = if shown { "these are the lines that changed, not what they mean" } else { "what changed in this file is not shown" };
            format!("{0} is not installed on this computer, so {what}. Install {0}, or open the file in it.", app.name())
        }));
    };
    // An older app would open its window on --explain, and Kernel would wait. It is not started at all.
    if !i.answers.iter().any(|a| a == "explain") {
        return Some(missing(format!("Update {} to see what changed in this {}", app.name(), kind.name()), &|_| format!("The {0} on this computer is older and cannot tell Kernel what changed. Update {0}, or open the file in it.", app.name())));
    }
    Some(match ask(&i.program, path, before, after) {
        Ok(t) => t,
        Err(e) => missing(format!("{} did not say what changed in this {}", app.name(), kind.name()), &|_| format!("{} did not answer: {e}", app.name())),
    })
}

/// The field of a line that is only a line of the file, told without the app that knows what it means.
pub const PLAIN: &str = "line";

/// The lines of a text file that changed, as they are: a line that took another's place is one change. Nothing for a file
/// that is not text. The second number is how many more there are than [`MOST`].
fn plain_lines(before: &[u8], after: &[u8]) -> (Vec<Line>, usize) {
    let (Ok(a), Ok(b)) = (std::str::from_utf8(before), std::str::from_utf8(after)) else { return (vec![], 0) };
    if a.contains('\0') || b.contains('\0') {
        return (vec![], 0);
    }
    let (a, b): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    // The longest run of lines that both have, in order, as a table: plenty for the files that come here.
    if a.len().saturating_mul(b.len()) > 4_000_000 {
        return (vec![], 0);
    }
    let mut same = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            same[i][j] = if a[i] == b[j] { same[i + 1][j + 1] + 1 } else { same[i + 1][j].max(same[i][j + 1]) };
        }
    }
    /// The lines that went and came between two that stayed: one beside the other is a line that changed.
    fn flush(gone: &mut Vec<(usize, &str)>, came: &mut Vec<(usize, &str)>, out: &mut Vec<Line>) {
        for k in 0..gone.len().max(came.len()) {
            out.push(match (gone.get(k), came.get(k)) {
                (Some(g), Some(c)) => line(Sort::Changed, format!("Line {}", c.0 + 1), PLAIN, g.1, c.1),
                (Some(g), None) => line(Sort::Removed, format!("Line {}", g.0 + 1), PLAIN, g.1, ""),
                (None, Some(c)) => line(Sort::Added, format!("Line {}", c.0 + 1), PLAIN, "", c.1),
                (None, None) => continue,
            });
        }
        gone.clear();
        came.clear();
    }
    let (mut out, (mut i, mut j)) = (vec![], (0, 0));
    let (mut gone, mut came): (Vec<(usize, &str)>, Vec<(usize, &str)>) = (vec![], vec![]);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            flush(&mut gone, &mut came, &mut out);
            (i, j) = (i + 1, j + 1);
        } else if j < b.len() && (i == a.len() || same[i][j + 1] >= same[i + 1][j]) {
            came.push((j, b[j]));
            j += 1;
        } else {
            gone.push((i, a[i]));
            i += 1;
        }
    }
    flush(&mut gone, &mut came, &mut out);
    let more = out.len().saturating_sub(MOST);
    out.truncate(MOST);
    (out, more)
}

/// Engines that answer in this process, in place of an installed app: for the tests of a program that does not carry
/// the engines itself, which have them as dev-dependencies. A program that ships never sets one.
static HERE: std::sync::Mutex<Vec<(AppId, Engine)>> = std::sync::Mutex::new(vec![]);
static PARAMS_HERE: std::sync::Mutex<Option<fn(&[u8]) -> Option<BTreeMap<String, f64>>>> = std::sync::Mutex::new(None);

/// Lets `engine` answer for `app` in this process. For tests.
pub fn serve_here(app: AppId, engine: Engine) {
    let mut h = HERE.lock().unwrap_or_else(|e| e.into_inner());
    h.retain(|(a, _)| *a != app);
    h.push((app, engine));
}

/// Lets `params` read the settings of flight logs in this process. For tests.
pub fn serve_params_here(params: fn(&[u8]) -> Option<BTreeMap<String, f64>>) {
    *PARAMS_HERE.lock().unwrap_or_else(|e| e.into_inner()) = Some(params);
}

fn here(app: AppId) -> Option<Engine> {
    HERE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(a, _)| *a == app).map(|(_, e)| *e)
}

/// How long an app may take to read two versions. A file of 24 MB is read in seconds; a review is not held up longer.
pub const WAIT: Duration = Duration::from_secs(15);

/// Runs `program --explain NAME BEFORE AFTER` on two files of its own, and reads its answer.
pub fn ask(program: &Path, path: &Path, before: &[u8], after: &[u8]) -> Result<Told, String> {
    let dir = scratch()?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    let (a, b) = (dir.join(format!("before-{name}")), dir.join(format!("after-{name}")));
    let wrote = std::fs::write(&a, before).and_then(|()| std::fs::write(&b, after));
    let out = wrote.map_err(|e| e.to_string()).and_then(|()| run(program, &[std::ffi::OsStr::new("--explain"), path.as_os_str(), a.as_os_str(), b.as_os_str()]));
    let _ = std::fs::remove_dir_all(&dir);
    serde_json::from_slice::<Told>(&out?).map_err(|e| format!("its answer could not be read: {e}"))
}

/// The settings a flight log was flown with, as Pilot reads them: `program --params LOG`.
pub fn ask_params(program: &Path, log: &[u8]) -> Result<BTreeMap<String, f64>, String> {
    let dir = scratch()?;
    let f = dir.join("flight.ulg");
    let out = std::fs::write(&f, log).map_err(|e| e.to_string()).and_then(|()| run(program, &[std::ffi::OsStr::new("--params"), f.as_os_str()]));
    let _ = std::fs::remove_dir_all(&dir);
    serde_json::from_slice(&out?).map_err(|e| format!("its answer could not be read: {e}"))
}

/// The settings of a flight log, from Pilot when it is installed. Why not, when it is not.
pub fn flight_params(log: &[u8], cards: Option<&Path>) -> Result<BTreeMap<String, f64>, String> {
    if let Some(f) = *PARAMS_HERE.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(log).ok_or_else(|| "the flight log could not be read".into());
    }
    match cards.map_or(Found::Never, |d| quarter_link::look(d, AppId::Pilot)) {
        Found::Here(i) if i.answers.iter().any(|a| a == "params") => ask_params(&i.program, log).map_err(|e| format!("Pilot did not answer: {e}")),
        Found::Here(_) => Err("the Pilot on this computer is older and cannot read the settings for Kernel; update Pilot".into()),
        _ => Err("Pilot reads the settings of flight logs, and it is not installed on this computer".into()),
    }
}

fn scratch() -> Result<PathBuf, String> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!("quarter-explain-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

/// Runs a program and gives what it wrote, or why not. It ends after [`WAIT`].
fn run(program: &Path, args: &[&std::ffi::OsStr]) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut child = std::process::Command::new(program).args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().map_err(|e| format!("it did not start: {e}"))?;
    let mut out = child.stdout.take().ok_or("no output")?;
    let reader = std::thread::spawn(move || {
        let mut v = vec![];
        out.read_to_end(&mut v).map(|_| v)
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > WAIT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("it took longer than {} s", WAIT.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let out = reader.join().map_err(|_| "its output was lost".to_string())?.map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("it ended with {}", status.code().map_or("a signal".into(), |c| c.to_string())));
    }
    Ok(out)
}

/// What an app's engine found, before it is a [`Told`].
#[derive(Default)]
pub struct Parts {
    pub headline: String,
    pub lines: Vec<Line>,
    pub not_checked: Vec<String>,
    pub refused: Option<String>,
}

impl Parts {
    pub fn no(why: impl Into<String>) -> Parts {
        Parts { refused: Some(why.into()), ..Parts::default() }
    }
}

/// The engine of one app: what changed between two versions of one kind of its files. `None` for a kind it does not
/// compare.
pub type Engine = fn(Kind, &Path, &[u8], &[u8]) -> Option<Parts>;

/// Compares two versions with an app's own engine, here in the app.
pub fn told_by(engine: Engine, path: &Path, before: &[u8], after: &[u8]) -> Option<Told> {
    let kind = comparable(path, before, after)?;
    let mut told = engine(kind, path, before, after)?;
    let more = told.lines.len().saturating_sub(MOST);
    told.lines.truncate(MOST);
    Some(Told { by: name(kind.app()).into(), file: kind.name().into(), headline: told.headline, lines: told.lines, more, not_checked: told.not_checked, refused: told.refused })
}

/// What an app does when it is started as `APP --explain NAME BEFORE AFTER` or `APP --params LOG`: it answers in JSON
/// on standard output and ends, with no window. `None` when it was started otherwise: then it opens as always.
pub fn serve(args: &[std::ffi::OsString], engine: Engine, params: Option<fn(&[u8]) -> Option<BTreeMap<String, f64>>>) -> Option<i32> {
    let word = args.get(1)?.to_str()?;
    let read = |i: usize| args.get(i).and_then(|p| std::fs::read(p).ok());
    match word {
        "--explain" => {
            let (Some(name), Some(a), Some(b)) = (args.get(2), read(3), read(4)) else { return Some(2) };
            let told = told_by(engine, Path::new(name), &a, &b).unwrap_or_else(|| Told { by: String::new(), file: String::new(), headline: "Nothing to set side by side".into(), lines: vec![], more: 0, not_checked: vec![], refused: Some("this app does not compare this kind of file".into()) });
            println!("{}", serde_json::to_string(&told).unwrap_or_default());
            Some(0)
        }
        "--params" => {
            let found = params.zip(read(2)).and_then(|(f, b)| f(&b));
            let code = if found.is_some() { 0 } else { 5 };
            println!("{}", serde_json::to_string(&found.unwrap_or_default()).unwrap_or_default());
            Some(code)
        }
        _ => None,
    }
}

fn name(a: AppId) -> &'static str {
    a.name()
}


pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// "2 parts added, 1 removed". Says so when nothing that matters moved.
pub fn headline(parts: &[(usize, &str, &str)], otherwise: &str) -> String {
    let said: Vec<String> = parts.iter().filter(|(n, ..)| *n > 0).map(|(n, one, many)| count(*n, one, many)).collect();
    if said.is_empty() { otherwise.to_string() } else { said.join(", ") }
}

/// A number as a person writes it: no tail of zeros, no false precision.
pub fn num(v: f64) -> String {
    if !v.is_finite() {
        return "no number".into();
    }
    let a = v.abs();
    if a < 1e-12 {
        return "0".into();
    }
    if a != 0. && !(1e-4..1e7).contains(&a) {
        return format!("{v:.3e}");
    }
    let places = if a >= 1000. { 1 } else if a >= 1. { 3 } else { 5 };
    let s = format!("{v:.places$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

pub fn with_unit(v: f64, unit: Option<&String>) -> String {
    match unit.map(|u| u.trim_matches(['(', ')', '[', ']'])).filter(|u| !u.is_empty()) {
        Some(u) => format!("{} {u}", num(v)),
        None => num(v),
    }
}

/// A field of a JSON report as plain words.
pub fn plain(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(a) => a.iter().map(plain).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests;
