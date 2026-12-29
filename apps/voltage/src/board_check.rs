//! The Board check: what Voltage can say honestly about a real KiCad project today, each as PASS, FAIL with the parts or
//! nets named, or Not checked with the reason. Nothing here simulates: a check that needs a limit file or a board that is
//! not there says so, and never passes.
//!
//! The checks, in this order:
//! 1. Duplicate references, on the board and in the schematic with all its sheets.
//! 2. Value and footprint of every part, in the sheets of the schematic (and the value on the board when there is no
//!    schematic). With both, those on the board are the ones of the schematic.
//! 3. Single-pad nets: a named net of the board with one pad on it joins nothing.
//! 4. The schematic's parts are all on the board.
//! 5. The power rails named in `limits.txt` (or `rails.txt`) are nets of the project.
//!
//! With a schematic and a board, each pad is on the net of its pin too. That is a row of its own when a pad is not, or when it
//! cannot be told ([`joined`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use quarter_report::limits::{Answer, Verdict};

use crate::kicad::{Drawing, Node};
use crate::wired::Wired;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    /// What is wrong, by name, in the order a person reads them: R2 before R10.
    Fail(Vec<String>),
    NotChecked(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: &'static str,
    /// What was held: "265 parts on the board".
    pub held: String,
    pub outcome: Outcome,
}

impl Check {
    pub fn word(&self) -> &'static str {
        match self.outcome {
            Outcome::Pass => "PASS",
            Outcome::Fail(_) => "FAIL",
            Outcome::NotChecked(_) => "Not checked",
        }
    }

    /// The refs or nets, or the reason, in one line.
    pub fn says(&self) -> String {
        match &self.outcome {
            Outcome::Pass => String::new(),
            Outcome::Fail(w) => w.join(", "),
            Outcome::NotChecked(why) => why.clone(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Project {
    pub name: String,
    pub dir: PathBuf,
    pub sch: Option<PathBuf>,
    pub pcb: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub project: Project,
    pub checks: Vec<Check>,
    /// How many pads of the board were held against the pins of the schematic.
    pub pads_compared: usize,
    /// The files that were read, with their bytes' sums, for the shared report.
    pub sources: Vec<(String, Vec<u8>)>,
}

/// The project that a folder, or one of its KiCad files, names.
pub fn find(path: &Path) -> Result<Project, String> {
    let kicad = |p: &Path, e: &str| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(e));
    let (dir, stem) = if path.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(path).map_err(|e| format!("{} was not opened: {e}", path.display()))?.flatten().map(|f| f.path()).collect();
        files.sort();
        let by = |ext: &str| files.iter().find(|f| kicad(f, ext)).and_then(|f| f.file_stem().map(|s| s.to_string_lossy().into_owned()));
        let stem = by("kicad_pro").or_else(|| by("kicad_pcb")).or_else(|| by("kicad_sch")).ok_or_else(|| format!("{} holds no KiCad project (no .kicad_pro, .kicad_pcb or .kicad_sch)", path.display()))?;
        (path.to_path_buf(), stem)
    } else if ["kicad_pro", "kicad_sch", "kicad_pcb"].iter().any(|e| kicad(path, e)) {
        (path.parent().map(Path::to_path_buf).unwrap_or_default(), path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
    } else {
        return Err(format!("{} is not a KiCad project: name its folder, or its .kicad_pro, .kicad_sch or .kicad_pcb", path.display()));
    };
    let there = |ext: &str| Some(dir.join(format!("{stem}.{ext}"))).filter(|p| p.is_file());
    let (sch, pcb) = (there("kicad_sch"), there("kicad_pcb"));
    if sch.is_none() && pcb.is_none() {
        return Err(format!("{} has no {stem}.kicad_sch and no {stem}.kicad_pcb", dir.display()));
    }
    Ok(Project { name: stem, dir, sch, pcb })
}

/// R2 before R10.
pub fn order(name: &str) -> (String, u64, String) {
    let letters: String = name.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let n = name[letters.len()..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
    (letters, n, name.into())
}

pub(crate) fn sorted(set: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut v: Vec<String> = set.into_iter().collect::<BTreeSet<_>>().into_iter().collect();
    v.sort_by_key(|n| order(n));
    v
}

fn text(p: &Path) -> Result<(String, Vec<u8>), String> {
    let b = std::fs::read(p).map_err(|e| format!("{} was not opened: {e}", p.display()))?;
    Ok((String::from_utf8_lossy(&b).into_owned(), b))
}

/// The schematic's sheet files, the root first, each once. A sheet that cannot be read is said, never skipped.
pub(crate) fn sheets(root: &Path) -> Result<Vec<(PathBuf, crate::kicad::Drawing, Vec<u8>)>, String> {
    let mut out: Vec<(PathBuf, crate::kicad::Drawing, Vec<u8>)> = vec![];
    // The other sheets are read from the folder of the project and below it, and from no other place: a sheet file of
    // "/dev/zero" was read until the memory was gone (hunt of 23 December).
    let home = home(root).map_err(|e| format!("{} was not opened: {e}", root.display()))?;
    let typed = root.parent().unwrap_or(Path::new(""));
    let mut todo = vec![(root.to_path_buf(), String::new())];
    while let Some((p, named)) = todo.pop() {
        if out.iter().any(|o| o.0 == p) || out.len() > 500 {
            continue;
        }
        // From the real folder: the links of the project are looked at, and not those on the way that a person typed.
        let p = if named.is_empty() { p } else { inside(&home, &p.strip_prefix(typed).map_or_else(|_| p.clone(), |rest| home.join(rest)), &named)? };
        if out.iter().any(|o| o.0 == p) {
            continue;
        }
        let (t, b) = text(&p)?;
        let d = crate::kicad::read(&t).map_err(|e| format!("{}: {e}", p.display()))?;
        let folder = p.parent().map(Path::to_path_buf).unwrap_or_default();
        todo.extend(d.sheets.iter().rev().map(|s| (folder.join(s), s.clone())));
        out.push((p, d, b));
    }
    Ok(out)
}

/// The folder that a project's root sheet really is in.
fn home(root: &Path) -> std::io::Result<PathBuf> {
    quarter_report::place::real(root.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))
}

/// The most a sheet file may hold.
const MOST_SHEET: u64 = 20_000_000;

/// A sheet's file, when it is a file of the project's folder or below it, and not too large to read.
fn inside(home: &Path, p: &Path, named: &str) -> Result<PathBuf, String> {
    // Looked at before the disk is: asking Windows for \\host\share signs in there.
    if crate::work::near(home, named).is_none() {
        return Err(format!("the sheet file {named} is on a different drive or computer, or has a colon where Windows reads a drive or a stream, so it was not read"));
    }
    let file = match quarter_engine::reach::through_links(home, p) {
        Ok(Some(file)) => quarter_report::place::real(file),
        Ok(None) => return Err(format!("the sheet file {named} is a link to a different drive or computer, so it was not read")),
        Err(e) => Err(e),
    }.map_err(|e| format!("{} was not opened: {e}", p.display()))?;
    if !quarter_report::place::lies_in(&file, home) {
        return Err(format!("the sheet file {named} is outside the project folder, so it was not read"));
    }
    let meta = file.metadata().map_err(|e| format!("{} was not opened: {e}", p.display()))?;
    if !meta.is_file() {
        return Err(format!("the sheet file {named} is not a file"));
    }
    if meta.len() > MOST_SHEET {
        return Err(format!("the sheet file {named} is larger than {} MB, which is more than is read", MOST_SHEET / 1_000_000));
    }
    Ok(file)
}

/// A limits file beside the project, as text and as bytes. None when there is none. One that is there and cannot be read is an
/// error with the reason: without its rails nothing may pass.
fn limits_file(f: &Path) -> Result<Option<(String, Vec<u8>)>, String> {
    let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let failed = |e: std::io::Error| format!("{name} could not be read: {e}");
    match std::fs::symlink_metadata(f) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(e)),
        Ok(_) => {}
    }
    let home = home(f).map_err(failed)?;
    let Some(file) = quarter_engine::reach::through_links(&home, &home.join(&name)).map_err(failed)? else {
        return Err(format!("{name} is a link to a different drive or computer, so it was not read"));
    };
    if !file.metadata().map_err(failed)?.is_file() {
        return Err(format!("{name} is not a file, so it was not read"));
    }
    text(&file).map(Some)
}

/// The rails that a limits file names: `rail 3V3 3.3 V ±3 %` and `supply 5V0 5.0 V` lines.
fn rails(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| {
        let mut w = l.split_whitespace();
        matches!(w.next().map(str::to_lowercase).as_deref(), Some("rail" | "supply")).then(|| w.next().map(String::from)).flatten()
    }).collect()
}

fn tilde(v: &str) -> bool {
    matches!(v.trim(), "" | "~")
}

/// The reference of a footprint: version 8 writes a property, the ones before it a text.
fn reference(f: &Node) -> String {
    let by_property = f.all("property").find(|p| p.at(1) == "Reference").map(|p| p.at(2).to_string());
    by_property.or_else(|| f.all("fp_text").find(|t| t.at(1) == "reference").map(|t| t.at(2).to_string())).unwrap_or_default()
}

/// Whether two texts give one value. "4k7" and "4.7k", "100nF" and "100n" are one. "1n 50V C0G" and "1n" do not contradict each
/// other. "10k 1%" and "10k 5%" do, and so do "1M" and "1m".
fn one_value(a: &str, b: &str) -> bool {
    let words = |t: &str| {
        let mut out: Vec<String> = vec![];
        for w in t.split_whitespace() {
            let w = if w.starts_with(|c: char| c.is_ascii_digit()) && w.matches(',').count() == 1 { w.replace(',', ".") } else { w.to_string() };
            match out.last_mut() {
                // "10 k" and "1 %" are one word.
                Some(n) if n.chars().all(|c| c.is_ascii_digit() || c == '.') && w.chars().count() < 5 && w.chars().all(|c| c.is_alphabetic() || c == '%') => n.push_str(&w),
                _ => out.push(w),
            }
        }
        out
    };
    let one = |a: &String, b: &String| match (crate::lab::quantity(a), crate::lab::quantity(b)) {
        (Some((x, p)), Some((y, q))) => (x - y).abs() <= 1e-9 * x.abs().max(y.abs()) && (p.is_none() || q.is_none() || p == q),
        _ => a.eq_ignore_ascii_case(b),
    };
    let (a, b) = (words(a), words(b));
    !a.is_empty() && !b.is_empty() && a.iter().zip(&b).all(|(a, b)| one(a, b))
}

/// The parts whose value or footprint on the board is another one than in the schematic, and those where a text variable
/// hides it. A reference that is used twice is said by its own check.
fn changed(w: &Wired, b: &Drawing) -> (Vec<String>, Vec<String>) {
    let (mut other, mut hidden) = (vec![], vec![]);
    for r in &b.rows[1..] {
        let units: Vec<_> = w.units.iter().filter(|u| u.name == r[0] && !u.off_board).collect();
        if units.is_empty() || r[0].ends_with('?') || b.rows[1..].iter().filter(|o| o[0] == r[0]).count() > 1 {
            continue;
        }
        // The units of one part have one value.
        let drawn = units.iter().map(|u| u.value.trim()).find(|v| !tilde(v)).unwrap_or_default();
        // "10k{slash}1%" is "10k/1%", as the values of the schematic were read.
        let value = crate::wired::plain(&r[1]);
        if !drawn.is_empty() && !units.iter().any(|u| one_value(&u.value, &value)) {
            let is = if tilde(&value) { "no value" } else { value.trim() };
            let to = if drawn.contains("${") || is.contains("${") { &mut hidden } else { &mut other };
            to.push(format!("{} ({drawn} in the schematic, {is} on the board)", r[0]));
        }
        // By its own name: the library in front of it can have another name.
        let form = |f: &str| f.trim().rsplit(':').next().unwrap_or_default().to_string();
        let forms: Vec<String> = units.iter().map(|u| form(u.field("Footprint"))).filter(|f| !f.is_empty()).collect();
        let is = form(&r[2]);
        if !forms.is_empty() && !is.is_empty() && !forms.contains(&is) {
            let to = if forms[0].contains("${") { &mut hidden } else { &mut other };
            to.push(format!("{} (footprint {} in the schematic, {is} on the board)", r[0], forms[0]));
        }
    }
    (other, hidden)
}

/// What came of holding the pads of the board against the pins of the schematic.
#[derive(Default)]
struct Joined {
    /// Each pad that is on another net than its pin.
    wrong: Vec<String>,
    /// Why it cannot be told for all.
    open: Vec<String>,
    pads: usize,
}

/// Whether the board joins what the schematic joins. A net is the pads that it joins: one that only has another name on the
/// board is no difference, and the pads that differ are those that left the others of their net.
fn joined(w: &Wired, board: &str) -> Joined {
    let mut out = Joined::default();
    let (list, found) = crate::netlist::build(w);
    let Ok(root) = crate::kicad::parse(board) else { return out };
    let mut parts: BTreeMap<String, usize> = BTreeMap::new();
    let mut pads: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for f in root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module")) {
        let r = reference(f);
        *parts.entry(r.clone()).or_default() += 1;
        for p in f.all("pad").filter(|p| !p.at(1).is_empty()) {
            // "(net 3 "/X")", and since version 10 "(net "/X")". A pad without a net joins nothing.
            let net = p.all("net").next().map(|n| if n.items().len() > 2 { n.at(2) } else { n.at(1) }).filter(|n| !n.is_empty());
            pads.entry((r.clone(), p.at(1).to_string())).or_default().extend(net.map(String::from));
        }
    }
    // Two symbols of one unit, units that are not alike, or a pin number on two nets: it is not known which pin is meant.
    let unclear: BTreeSet<&str> = found.twice.iter().chain(&found.torn).filter_map(|t| t.split(' ').next()).collect();
    // The pad, its net in the schematic, its net on the board, and whether the schematic joins it to another pin.
    let (mut both, mut bare): (Vec<(String, &str, Option<String>, bool)>, Vec<String>) = (vec![], vec![]);
    // Pins that are marked as joined to nothing join nothing, also where several of them lie on each other.
    for (net, pins) in list.nets.iter().filter(|n| !n.1.iter().all(|p| p.kind.contains("no_connect"))) {
        for p in pins.iter().filter(|p| parts.get(&p.part) == Some(&1) && !unclear.contains(p.part.as_str())) {
            let pad = format!("{}.{}", p.part, p.pin);
            match pads.get(&(p.part.clone(), p.pin.clone())) {
                Some(on) if on.is_empty() => both.push((pad, net.as_str(), None, pins.len() > 1)),
                Some(on) => both.extend(on.iter().map(|n| (pad.clone(), net.as_str(), Some(n.clone()), pins.len() > 1))),
                None if pins.len() > 1 => bare.push(pad),
                None => {}
            }
        }
    }
    out.pads = both.len();
    // Which net of the board a net of the schematic is, and the other way round: the one of its own name, or the one that most
    // of its pads are on.
    let (mut there, mut back): (BTreeMap<&str, BTreeMap<&str, usize>>, BTreeMap<&str, BTreeMap<&str, usize>>) = Default::default();
    for (_, s, b, _) in &both {
        if let Some(b) = b {
            *there.entry(*s).or_default().entry(b.as_str()).or_default() += 1;
            *back.entry(b.as_str()).or_default().entry(*s).or_default() += 1;
        }
    }
    let most = |all: &BTreeMap<&str, BTreeMap<&str, usize>>, name: &str| -> String {
        let Some(of) = all.get(name) else { return String::new() };
        if of.contains_key(name) { name.to_string() } else { of.iter().max_by_key(|x| *x.1).map(|x| x.0.to_string()).unwrap_or_default() }
    };
    let homes: BTreeMap<&str, String> = there.keys().map(|s| (*s, most(&there, s))).collect();
    let owners: BTreeMap<&str, String> = back.keys().map(|b| (*b, most(&back, b))).collect();
    let short = |n: &str| n.trim_start_matches('/').to_string();
    let mut pieces = vec![];
    for (pad, s, b, more) in &both {
        let Some(b) = b else {
            if *more {
                out.wrong.push(format!("{pad} ({} in the schematic, no net on the board)", short(s)));
            }
            continue;
        };
        let (left, mixed) = (homes[s] != *b, owners[b.as_str()] != *s);
        // Two nets of the schematic that a bus joins, or that have one name, may be one net.
        if left && !found.one_name.iter().any(|n| n == s) || mixed && !w.bus_names {
            out.wrong.push(format!("{pad} ({} in the schematic, {} on the board)", short(s), short(b)));
        } else if left || mixed {
            pieces.push(pad.clone());
        }
    }
    out.wrong = sorted(std::mem::take(&mut out.wrong));
    let some = |l: Vec<String>| { let l = sorted(l); if l.len() > 10 { format!("{} and {} more", l[..10].join(", "), l.len() - 10) } else { l.join(", ") } };
    if !pieces.is_empty() {
        out.open.push(format!("a bus with names, or a name that two nets have, joins nets that are not followed here, so it is not known whether these pads are on their net: {}", some(pieces)));
    }
    if !bare.is_empty() {
        out.open.push(format!("no pad on the board has the number of these pins: {}", some(bare)));
    }
    // A reference that the board has twice fails by itself.
    let left: Vec<String> = found.twice.iter().chain(&found.torn).filter(|t| t.split(' ').next().is_some_and(|p| parts.get(p) == Some(&1))).cloned().collect();
    if !left.is_empty() {
        out.open.push(format!("the symbols of these parts are not alike, or a pin number is on two nets, so their pads were not compared: {}", some(left)));
    }
    if !w.lost.is_empty() {
        out.open.push(format!("the schematic holds no symbol for {}, so the pins are not known", some(w.lost.clone())));
    }
    out
}

/// What joins a net without a second pad: the nets that a copper zone is on, and the pads (as "U1.3") that KiCad marks
/// "no_connect".
fn joined_otherwise(board: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let Ok(root) = crate::kicad::parse(board) else { return Default::default() };
    let zoned = root.all("zone").filter_map(|z| z.all("net_name").next().map(|n| n.at(1).trim_start_matches('/').to_lowercase())).filter(|n| !n.is_empty()).collect();
    let mut marked = BTreeSet::new();
    for f in root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module")) {
        let reference = reference(f);
        for p in f.all("pad") {
            if p.all("pintype").next().is_some_and(|t| t.at(1).contains("no_connect")) {
                marked.insert(format!("{reference}.{}", p.at(1)));
            }
        }
    }
    (zoned, marked)
}

pub fn check(path: &Path) -> Result<Report, String> {
    let project = find(path)?;
    let mut sources: Vec<(String, Vec<u8>)> = vec![];
    let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let board = match &project.pcb {
        Some(p) => {
            let (t, b) = text(p)?;
            let d = crate::kicad::read(&t).map_err(|e| format!("{}: {e}", p.display()))?;
            sources.push((name_of(p), b));
            Some((d, t))
        }
        None => None,
    };
    let schematic = match &project.sch {
        Some(p) => {
            let s = sheets(p)?;
            // The other sheets with their folder: two folders can have a sheet file of the same name.
            let home = home(p).map_err(|e| format!("{} was not opened: {e}", p.display()))?;
            sources.extend(s.iter().enumerate().map(|(k, x)| (if k == 0 { name_of(&x.0) } else { quarter_report::place::within(&x.0, &home) }, x.2.clone())));
            Some(s)
        }
        None => None,
    };
    let (board, board_text) = match board {
        Some((d, t)) => (Some(d), t),
        None => (None, String::new()),
    };
    let mut checks = vec![];
    let no_board = || Outcome::NotChecked("the project has no .kicad_pcb".into());

    // 1. Duplicate references: two footprints of one name on the board, or two symbols of one name and unit in the schematic.
    let followed = match &project.sch {
        Some(p) => {
            let (t, _) = text(p)?;
            Some(crate::wired::read(&t, &crate::work::beside(&project.dir)))
        }
        None => None,
    };
    let drawn = match &followed {
        Some(Ok(w)) => {
            let mut n: BTreeMap<(&str, i64), usize> = BTreeMap::new();
            w.units.iter().filter(|u| !u.name.starts_with('#') && !u.name.ends_with('?')).for_each(|u| *n.entry((u.name.as_str(), u.unit)).or_default() += 1);
            n.iter().filter(|x| *x.1 > 1).map(|x| x.0.0.to_string()).collect()
        }
        _ => Vec::new(),
    };
    checks.push({
        let mut n: BTreeMap<&str, usize> = BTreeMap::new();
        board.iter().flat_map(|b| b.rows[1..].iter()).for_each(|r| *n.entry(r[0].as_str()).or_default() += 1);
        let twice = sorted(n.iter().filter(|x| *x.1 > 1).map(|x| x.0.to_string()).chain(drawn));
        let held = if board.is_some() { format!("{} references on the board", n.len()) } else { String::new() };
        let outcome = match &followed {
            _ if !twice.is_empty() => Outcome::Fail(twice),
            _ if board.is_none() => no_board(),
            Some(Err(e)) => Outcome::NotChecked(format!("the sheets could not be followed: {e}")),
            // Nothing is there twice where nothing is.
            _ if n.is_empty() => Outcome::NotChecked("the board has no part with a reference".into()),
            _ => Outcome::Pass,
        };
        Check { name: "Duplicate references", held, outcome }
    });

    // 2. A value and a footprint on every part.
    checks.push(match (&schematic, &board) {
        (Some(s), _) => {
            let (mut bad, mut parts) = (vec![], 0);
            for (k, (file, d, _)) in s.iter().enumerate() {
                let prefix = if k == 0 { String::new() } else { format!("{}:", file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()) };
                let mut nth: BTreeMap<&str, usize> = BTreeMap::new();
                for r in &d.rows[1..] {
                    parts += 1;
                    let n = nth.entry(r[0].as_str()).or_default();
                    *n += 1;
                    let on_board = d.fields.get(&crate::kicad::key(&r[0], *n)).and_then(|f| f.get("on the board")).is_none_or(|w| w != "no");
                    let (value, footprint) = (!tilde(&r[1]), !r[2].trim().is_empty() || !on_board);
                    if !(value && footprint) {
                        bad.push(format!("{prefix}{}{}", r[0], match (value, footprint) { (false, false) => " (no value, no footprint)", (false, _) => " (no value)", _ => " (no footprint)" }));
                    }
                }
            }
            // A value that is another one on the board is not passed because it is there.
            let mut open = String::new();
            match (&followed, &board) {
                (Some(Ok(w)), Some(b)) => {
                    let (other, hidden) = changed(w, b);
                    bad.extend(other);
                    if !hidden.is_empty() {
                        open = format!("a text variable is not worked out here: {}", sorted(hidden).join(", "));
                    }
                }
                (Some(Err(e)), Some(_)) => open = format!("the sheets could not be followed, so the board was not compared: {e}"),
                _ => {}
            }
            bad.sort_by_key(|n| order(n));
            let held = format!("{parts} parts in {} sheet files{}", s.len(), if bad.is_empty() || open.is_empty() { String::new() } else { format!("; {open}") });
            Check { name: "Value and footprint", held, outcome: if parts == 0 { Outcome::NotChecked("the schematic has no part".into()) } else if !bad.is_empty() { Outcome::Fail(bad) } else if open.is_empty() { Outcome::Pass } else { Outcome::NotChecked(open) } }
        }
        (None, Some(b)) => {
            let bad = sorted(b.rows[1..].iter().filter(|r| tilde(&r[1])).map(|r| format!("{} (no value)", r[0])));
            Check { name: "Value and footprint", held: format!("{} parts on the board; no schematic, so values only", b.rows.len() - 1), outcome: if b.rows.len() == 1 { Outcome::NotChecked("the board has no part".into()) } else if bad.is_empty() { Outcome::Pass } else { Outcome::Fail(bad) } }
        }
        (None, None) => unreachable!("find() has one of them"),
    });

    // 3. Single-pad nets.
    checks.push(match &board {
        None => Check { name: "Single-pad nets", held: String::new(), outcome: no_board() },
        Some(b) => {
            let (zoned, marked) = joined_otherwise(&board_text);
            let mut n: BTreeMap<&str, Vec<String>> = BTreeMap::new();
            b.pads.iter().for_each(|p| n.entry(p.net.as_str()).or_default().push(format!("{}.{}", p.part, p.pad)));
            // A net with one pad is alone, unless a copper zone is on it (the pour joins it to the board) or the pad was
            // marked "no connect" by the person who drew it.
            let alone = sorted(n.iter().filter(|x| x.1.len() == 1 && !zoned.contains(&x.0.to_lowercase()) && !marked.contains(&x.1[0])).map(|x| format!("{} ({})", x.0, x.1[0])));
            Check { name: "Single-pad nets", held: format!("{} named nets, {} pads, {} nets with a zone", n.len(), b.pads.len(), zoned.len()), outcome: if b.pads.is_empty() { Outcome::NotChecked("the board has no pad on a named net".into()) } else if alone.is_empty() { Outcome::Pass } else { Outcome::Fail(alone) } }
        }
    });

    // 4. Every part of the schematic is on the board.
    checks.push(match (&followed, &board) {
        (_, None) => Check { name: "Schematic parts on the board", held: String::new(), outcome: no_board() },
        (None, _) => Check { name: "Schematic parts on the board", held: String::new(), outcome: Outcome::NotChecked("the project has no .kicad_sch".into()) },
        (Some(followed), Some(b)) => {
            match followed {
                Err(e) => Check { name: "Schematic parts on the board", held: String::new(), outcome: Outcome::NotChecked(format!("the sheets could not be followed: {e}")) },
                Ok(w) => {
                    let on: BTreeSet<&str> = b.rows[1..].iter().map(|r| r[0].as_str()).collect();
                    let parts: BTreeSet<&str> = w.units.iter().filter(|u| !u.name.starts_with('#') && !u.off_board).map(|u| u.name.as_str()).collect();
                    let gone = sorted(parts.iter().filter(|p| !on.contains(*p)).map(|p| p.to_string()));
                    Check { name: "Schematic parts on the board", held: format!("{} parts of the schematic, {} sheets", parts.len(), w.sheets.len()), outcome: if parts.is_empty() { Outcome::NotChecked("the schematic has no part for the board".into()) } else if gone.is_empty() { Outcome::Pass } else { Outcome::Fail(gone) } }
                }
            }
        }
    });

    // The board joins what the schematic joins. Said when it does not, or when that is not known.
    let mut pads_compared = 0;
    if let (Some(Ok(w)), Some(_)) = (&followed, &board) {
        let j = joined(w, &board_text);
        pads_compared = j.pads;
        let open = j.open.join(", and ");
        if !j.wrong.is_empty() {
            let held = if open.is_empty() { format!("{pads_compared} pads compared") } else { format!("{pads_compared} pads compared; {open}") };
            checks.push(Check { name: "Nets of schematic and board", held, outcome: Outcome::Fail(j.wrong) });
        } else if !open.is_empty() {
            checks.push(Check { name: "Nets of schematic and board", held: format!("{pads_compared} pads compared"), outcome: Outcome::NotChecked(open) });
        }
    }

    // 5. The power rails that the limits name are nets. A bench's limits.txt and a budget's rails.txt can both name them.
    let (mut named, mut there, mut naming, mut unread) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for f in ["limits.txt", "rails.txt"].map(|f| project.dir.join(f)) {
        let (t, b) = match limits_file(&f) {
            Ok(Some(x)) => x,
            Ok(None) => continue,
            Err(why) => {
                unread.push(why);
                continue;
            }
        };
        sources.push((name_of(&f), b));
        there.push(name_of(&f));
        let more = rails(&t);
        if !more.is_empty() {
            naming.push(name_of(&f));
            named.extend(more);
        }
    }
    let named = sorted(named);
    checks.push(if there.is_empty() {
        let why: String = if unread.is_empty() { "there is no limits.txt beside the project".into() } else { unread.join(", and ") };
        Check { name: "Power rails of limits.txt", held: String::new(), outcome: Outcome::NotChecked(why) }
    } else if named.is_empty() {
        let none = format!("{} {} no rail (a line such as `rail 3V3 3.3 V`)", there.join(" and "), if there.len() == 1 { "names" } else { "name" });
        Check { name: "Power rails of limits.txt", held: String::new(), outcome: Outcome::NotChecked(std::iter::once(none).chain(unread).collect::<Vec<String>>().join(", and ")) }
    } else {
        let mut nets: BTreeSet<String> = board.iter().flat_map(|b| b.nets.iter()).map(|n| n.trim_start_matches('/').to_lowercase()).collect();
        if let Some(Ok(w)) = &followed {
            nets.extend(w.nets.iter().flat_map(|n| [n.name.clone(), n.written.clone()]).map(|n| n.trim_start_matches('/').to_lowercase()));
        }
        let lost = sorted(named.iter().filter(|r| !nets.contains(&r.trim_start_matches('/').to_lowercase())).cloned());
        Check { name: "Power rails of limits.txt", held: format!("{} rails named in {}", named.len(), naming.join(" and ")), outcome: if !lost.is_empty() { Outcome::Fail(lost) } else if unread.is_empty() { Outcome::Pass } else { Outcome::NotChecked(unread.join(", and ")) } }
    });
    Ok(Report { project, checks, pads_compared, sources })
}

impl Report {
    pub fn count(&self, word: &str) -> usize {
        self.checks.iter().filter(|c| c.word() == word).count()
    }

    /// 0 all passed, 3 a check failed, 5 something not checked.
    pub fn exit(&self) -> i32 {
        if self.count("FAIL") > 0 { 3 } else if self.count("Not checked") > 0 { 5 } else { 0 }
    }

    pub fn headline(&self) -> String {
        format!("{}: {} passed, {} failed, {} not checked", self.project.name, self.count("PASS"), self.count("FAIL"), self.count("Not checked"))
    }

    /// The worst first: FAIL, Not checked, PASS.
    pub fn sorted(&self) -> Vec<&Check> {
        let mut v: Vec<&Check> = self.checks.iter().collect();
        v.sort_by_key(|c| match c.outcome { Outcome::Fail(_) => 0, Outcome::NotChecked(_) => 1, Outcome::Pass => 2 });
        v
    }

    pub fn words(&self) -> String {
        let mut out = String::new();
        for c in self.sorted() {
            let held = if c.held.is_empty() { String::new() } else { format!("  [{}]", c.held) };
            let says = c.says();
            out += &format!("{:<12} {}{}{}\n", c.word(), c.name, held, if says.is_empty() { String::new() } else { format!(": {says}") });
        }
        out
    }

    /// What was held of the nets, for the page: a pass of the other checks says nothing about them.
    fn compared(&self) -> String {
        match self.pads_compared {
            0 => "No net was compared between a schematic and a board: one of them is not there, or no pin of the schematic has a pad on the board.".into(),
            n => format!("{n} pads of the board were held against the pins of the schematic. A pad on another net than its pin is a failure with its own line. A net that only has another name on the board is not one."),
        }
    }

    pub fn json(&self) -> serde_json::Value {
        let checks: Vec<_> = self.checks.iter().map(|c| serde_json::json!({"check": c.name, "verdict": c.word(), "held": c.held, "found": match &c.outcome { Outcome::Fail(w) => w.clone(), _ => vec![] }, "why": if let Outcome::NotChecked(w) = &c.outcome { w.as_str() } else { "" }})).collect();
        serde_json::json!({"headline": self.headline(), "exit_code": self.exit(), "checks": checks, "pads_compared": self.pads_compared})
    }

    /// The shared report: one verdict for each check.
    pub fn report(&self) -> quarter_report::Report {
        let verdicts = self.checks.iter().map(|c| Verdict {
            place: vec![c.name.to_string()],
            what: c.held.clone(),
            value: None,
            found: match &c.outcome { Outcome::Fail(w) => w.join(", "), _ => String::new() },
            least: None,
            most: None,
            unit: String::new(),
            answer: match &c.outcome { Outcome::Pass => Answer::Held, Outcome::Fail(_) => Answer::Crossed, Outcome::NotChecked(w) => Answer::NotChecked(w.clone()) },
        }).collect();
        quarter_report::Report {
            title: format!("{}: board check", self.project.name),
            made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
            date: quarter_report::today(),
            summary: self.headline(),
            places: vec!["Check".into()],
            verdicts,
            limits: self.checks.len(),
            sources: self.sources.iter().map(|(n, b)| quarter_report::Source { name: n.clone(), sha256: quarter_report::sha256(b) }).collect(),
            unproven: vec![("Buses".into(), "Voltage does not follow buses, so nets that only a bus joins are not seen on the schematic. The single pads are counted on the board's own nets".into())],
            how: vec![self.compared()],
            last_word: "This report holds what Voltage can read from the KiCad files. It does not replace KiCad's own ERC and DRC.".into(),
            ..quarter_report::Report::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOARD: &str = "(kicad_pcb (version 20221018) (net 0 \"\")\n(footprint \"R_0402\" (layer \"F.Cu\") (property \"Reference\" \"R1\" (at 0 0)) (property \"Value\" \"1k\" (at 0 0)) (pad \"1\" smd rect (net 1 \"A\")))\n)";

    fn folder(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("voltage-board-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// QA V6: what is another value on the board, and what is the same one written in another way.
    #[test]
    fn a_value_is_the_same_however_it_is_written() {
        for (a, b) in [("10k", "10K"), ("4k7", "4.7k"), ("100nF", "100n"), ("0.1u", "100 nF"), ("0,1 µF", "100n"), ("10R", "10Ω"), ("100", "100R"), ("1n 50V C0G", "1n"), ("10k 1 %", "10k 1%"), ("BAT54", "bat54"), ("${VAL}", "${VAL}")] {
            assert!(one_value(a, b) && one_value(b, a), "{a} {b}");
        }
        for (a, b) in [("10k", "999R"), ("1M", "1m"), ("10 k", "10"), ("10k 1%", "10k 5%"), ("1N4148", "1N4007"), ("2N3904", "2N3906"), ("1u", "1H"), ("1F", "1H"), ("LM358", "LM324"), ("10k", "")] {
            assert!(!one_value(a, b) && !one_value(b, a), "{a} {b}");
        }
    }

    /// The rails of rails.txt passed, and nothing said that the limits.txt beside it was never read.
    #[test]
    fn a_limits_file_that_cannot_be_read_is_not_checked() {
        let d = folder("limits");
        std::fs::write(d.join("p.kicad_pcb"), BOARD).unwrap();
        let ask = || check(&d).unwrap().checks.pop().unwrap().outcome;
        std::fs::write(d.join("rails.txt"), "rail A 3.3 V\n").unwrap();
        assert_eq!(ask(), Outcome::Pass);
        std::fs::create_dir(d.join("limits.txt")).unwrap();
        assert!(matches!(ask(), Outcome::NotChecked(w) if w.contains("limits.txt is not a file")));
        // A rail that is no net still fails.
        std::fs::write(d.join("rails.txt"), "rail 3V3 3.3 V\n").unwrap();
        assert_eq!(ask(), Outcome::Fail(vec!["3V3".into()]));
        std::fs::write(d.join("rails.txt"), "rail A 3.3 V\n").unwrap();
        std::fs::remove_dir(d.join("limits.txt")).unwrap();
        #[cfg(unix)]
        {
            for (to, says) in [("gone.txt", "could not be read"), ("//host/share/limits.txt", "different drive or computer")] {
                std::os::unix::fs::symlink(to, d.join("limits.txt")).unwrap();
                assert!(matches!(ask(), Outcome::NotChecked(w) if w.contains(says)), "{to}");
                std::fs::remove_file(d.join("limits.txt")).unwrap();
            }
        }
        assert_eq!(ask(), Outcome::Pass);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// On Unix "//folder/file" is the plain file in the project, so the answer shows whether the link was followed.
    #[test]
    #[cfg(unix)]
    fn a_sheet_that_is_a_link_to_a_different_computer_is_refused_before_it_is_followed() {
        use std::os::unix::fs::symlink;
        let d = folder("links");
        let sheet = |boxes: &str| format!("(kicad_sch (version 20230121) (generator \"eeschema\") (lib_symbols (symbol \"Device:R\"))\n{boxes})");
        std::fs::write(d.join("p.kicad_sch"), sheet("(sheet (at 0 0) (size 10 10) (property \"Sheetname\" \"more\" (at 0 0 0)) (property \"Sheetfile\" \"more.kicad_sch\" (at 0 0 0)))")).unwrap();
        std::fs::write(d.join("real.kicad_sch"), sheet("")).unwrap();
        let whole = d.canonicalize().unwrap().join("real.kicad_sch").display().to_string();
        let ask = |to: &str| {
            let _ = std::fs::remove_file(d.join("more.kicad_sch"));
            symlink(to, d.join("more.kicad_sch")).unwrap();
            sheets(&d.join("p.kicad_sch")).map(|s| s.len())
        };
        assert_eq!((ask("real.kicad_sch"), ask(&whole)), (Ok(2), Ok(2)), "ordinary links in the folder are followed");
        let e = ask(&format!("/{whole}")).unwrap_err();
        assert!(e.contains("link to a different drive or computer") && e.contains("not read"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
