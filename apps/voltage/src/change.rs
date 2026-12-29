//! `voltage change OLD NEW`: what an engineering change does to a KiCad schematic, what it touches, which tests have to be done
//! again, and the line for the revision record.
//!
//! What is touched is what the wires show: the nets of the parts that changed, the nets whose pins changed, and the parts on
//! those nets. What a chip does with it on its other pins is not followed, and that is said. A test that names something that
//! is touched is to be done again. A net that is touched and that no test names is open, and so is a test that nobody has
//! answered yet.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

use quarter_report::{Answer, Part, Report, Source, Table, Verdict};
use serde_json::json;

use crate::answers::{self, line, State};
use crate::board_check::sorted;
use crate::netlist::{load, Loaded, Netlist};

pub const USAGE: &str = "usage: voltage change OLD.kicad_sch|PROJECT NEW.kicad_sch|PROJECT [--tests TESTS.csv] [--sheet RETEST.csv] [--record REVISIONS.csv --rev REVISION --by NAME --why TEXT] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         what changed between two versions of a schematic, the nets and components it touches, and the tests to do again. TESTS.csv (or tests.csv beside NEW) has the columns Test, On (nets or components, such as \"+3V3 U1\") and Requirement. RETEST.csv is written when it is not there: fill in Answer (ok, not ok) and By, and run it again. --record adds one line to the revision record; exit codes: 0 nothing changed, 2 could not run, 3 a test failed, 5 a test is open or rests on a person's word";

const KIND: &str = "retest sheet";
const RECORD: [&str; 9] = ["Revision", "Date", "By", "Why", "From", "To", "Changes", "Tests to do again", "State"];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Diff {
    /// What changed, a sentence each.
    pub lines: Vec<String>,
    /// Nets that the change touches, by their names in the new version, or in the old one when they are gone.
    pub nets: BTreeSet<String>,
    /// Parts that changed themselves.
    pub changed: BTreeSet<String>,
    /// Those, and every part on a touched net that is no ground.
    pub parts: BTreeSet<String>,
}

/// A name that a person gave, and not one that KiCad makes from a pin.
fn given(net: &str) -> bool {
    !net.starts_with("Net-(") && !net.starts_with("unconnected-(")
}

pub fn difference(a: &Netlist, b: &Netlist) -> Diff {
    let mut d = Diff::default();
    let (pa, pb): (BTreeMap<_, _>, BTreeMap<_, _>) = (a.parts.iter().map(|p| (p.name.as_str(), p)).collect(), b.parts.iter().map(|p| (p.name.as_str(), p)).collect());
    let words = |s: &str| if s.is_empty() { "nothing".to_string() } else { format!("\"{s}\"") };
    let names: Vec<String> = sorted(pa.keys().chain(pb.keys()).map(|n| n.to_string()));
    for n in &names {
        match (pa.get(n.as_str()), pb.get(n.as_str())) {
            (Some(p), None) => d.lines.push(format!("{n} ({}) was removed", p.value)),
            (None, Some(p)) => {
                let was = a.parts.iter().find(|o| !pb.contains_key(o.name.as_str()) && o.path == p.path && o.ids.iter().any(|i| p.ids.contains(i)));
                d.lines.push(format!("{n} ({}) was added{}", p.value, was.map_or(String::new(), |o| format!(": it is the symbol that was called {}", o.name))));
            }
            (Some(x), Some(y)) => {
                let before = d.lines.len();
                for (what, from, to) in [("value", &x.value, &y.value), ("footprint", &x.footprint, &y.footprint), ("symbol", &x.symbol, &y.symbol)] {
                    if from != to {
                        d.lines.push(format!("{n}: {what} from {} to {}", words(from), words(to)));
                    }
                }
                if x.dnp != y.dnp {
                    d.lines.push(format!("{n}: {}", if y.dnp { "is not fitted any more (DNP)" } else { "is fitted now, and was not (DNP)" }));
                }
                for k in x.fields.keys().chain(y.fields.keys()).collect::<BTreeSet<_>>() {
                    let of = |p: &crate::netlist::Part| p.fields.get(k).cloned().unwrap_or_default();
                    if of(x) != of(y) {
                        d.lines.push(format!("{n}: field {k} from {} to {}", words(&of(x)), words(&of(y))));
                    }
                }
                if d.lines.len() == before {
                    continue;
                }
            }
            (None, None) => continue,
        }
        d.changed.insert(n.clone());
    }
    // Pins, each with its net in both versions. Nets are the same when they join the same pins, whatever they are called.
    type Id<'a> = (&'a str, &'a str);
    fn pins(n: &Netlist) -> BTreeMap<Id<'_>, (&str, &str, &str)> {
        n.nets.iter().flat_map(|(net, all)| all.iter().map(move |p| ((p.part.as_str(), p.pin.as_str()), (net.as_str(), p.function.as_str(), p.kind.as_str())))).collect()
    }
    let (na, nb) = (pins(a), pins(b));
    let mates = |n: &'_ Netlist, net: &str| -> BTreeSet<(String, String)> { n.nets.get(net).into_iter().flatten().filter(|p| na.contains_key(&(p.part.as_str(), p.pin.as_str())) && nb.contains_key(&(p.part.as_str(), p.pin.as_str()))).map(|p| (p.part.clone(), p.pin.clone())).collect() };
    let mut same: BTreeMap<(&str, &str), bool> = BTreeMap::new();
    let mut renamed: BTreeSet<(&str, &str)> = BTreeSet::new();
    let mut moved = vec![];
    for (id, (from, name, kind)) in &na {
        let Some((to, name2, kind2)) = nb.get(id) else {
            if pb.contains_key(id.0) {
                moved.push(format!("{} pin {} is gone. It was on {from}", id.0, id.1));
                d.changed.insert(id.0.into());
            }
            d.nets.insert(from.to_string());
            continue;
        };
        if (name, kind) != (name2, kind2) {
            moved.push(format!("{} pin {}: was {} ({kind}), is {} ({kind2})", id.0, id.1, words(name), words(name2)));
            d.changed.insert(id.0.into());
        }
        if !*same.entry((from, to)).or_insert_with(|| mates(a, from) == mates(b, to)) {
            d.nets.extend([from.to_string(), to.to_string()]);
            if from != to {
                moved.push(format!("{} pin {} went from {from} to {to}", id.0, id.1));
            }
        } else if from != to && (given(from) || given(to)) {
            renamed.insert((from, to));
        }
    }
    for (id, (to, ..)) in nb.iter().filter(|(id, _)| !na.contains_key(*id)) {
        if pa.contains_key(id.0) {
            moved.push(format!("{} pin {} is new. It is on {to}", id.0, id.1));
            d.changed.insert(id.0.into());
        }
        d.nets.insert(to.to_string());
    }
    d.lines.extend(sorted(moved));
    for (from, to) in renamed {
        d.lines.push(format!("Net {from} is called {to} now, with the same pins"));
        d.nets.extend([from.to_string(), to.to_string()]);
    }
    for (_, (net, ..)) in na.iter().chain(&nb).filter(|(id, _)| d.changed.contains(id.0)) {
        d.nets.insert(net.to_string());
    }
    // What KiCad called after a pin, and what only the old version has, is told by the pins that are still there.
    let gone: Vec<String> = d.nets.iter().filter(|n| !b.nets.contains_key(*n) && !given(n)).cloned().collect();
    for n in gone {
        let now: BTreeSet<String> = a.nets.get(&n).into_iter().flatten().filter_map(|p| nb.get(&(p.part.as_str(), p.pin.as_str()))).map(|x| x.0.to_string()).collect();
        d.nets.remove(&n);
        d.nets.extend(now);
    }
    d.parts = d.changed.clone();
    for n in d.nets.iter().filter(|n| !crate::bring::ground(n)) {
        d.parts.extend(a.nets.get(n).into_iter().chain(b.nets.get(n)).flatten().map(|p| p.part.clone()));
    }
    d
}

#[derive(Debug, Clone, PartialEq)]
pub struct Test {
    pub name: String,
    pub on: Vec<String>,
    pub requirement: String,
    /// What stands behind the names in a row with more cells than the heading: with a comma between them, it can be names too.
    pub further: Vec<String>,
    /// What is wrong with its row, when a comma inside a number may have moved its cells.
    pub torn: Option<String>,
}

/// The list of tests: Test, On, Requirement. The second are the columns that nobody reads here.
pub fn tests(text: &str) -> Result<(Vec<Test>, Vec<String>), String> {
    let rows = crate::csv::read_text(text);
    let head = rows.first().ok_or("it is empty")?;
    let col = |name: &str| -> Result<Option<usize>, String> {
        let all: Vec<usize> = head.iter().enumerate().filter(|(_, h)| h.trim().eq_ignore_ascii_case(name)).map(|h| h.0).collect();
        if all.len() > 1 { Err(format!("it has {} columns called {name}", all.len())) } else { Ok(all.first().copied()) }
    };
    let (Some(name), Some(on)) = (col("Test")?, col("On")?) else { return Err("its first line needs the columns Test and On".into()) };
    let requirement = col("Requirement")?;
    if !quarter_report::ends_its_line(text) {
        return Err("its last line has no line break, as in a file that was cut off. If it is whole, add an empty line at its end".into());
    }
    let unread = head.iter().enumerate().filter(|(i, h)| *i != name && *i != on && Some(*i) != requirement && !h.trim().is_empty()).map(|(_, h)| h.trim().to_string()).collect();
    let wide = crate::csv::width(head);
    let kind = crate::csv::Last::of(Some(head.as_slice()), wide, &rows[1..]);
    let mut out: Vec<Test> = vec![];
    for (i, r) in rows.iter().enumerate().skip(1).filter(|(_, r)| r.iter().any(|c| !c.trim().is_empty())) {
        let cell = |c: usize| r.get(c).map_or("", |c| c.trim());
        if cell(name).is_empty() {
            return Err(format!("row {} has no name of a test", i + 1));
        }
        if out.iter().any(|t| t.name == cell(name)) {
            return Err(format!("it has two tests called \"{}\"", cell(name)));
        }
        let words = |c: &str| c.split([' ', ';', ',']).filter(|w| !w.is_empty()).map(String::from).collect::<Vec<_>>();
        let further = if crate::csv::width(r) > wide { r.iter().skip(on + 1).flat_map(|c| words(c.trim())).collect() } else { vec![] };
        // A last column On holds names, and "+5V" is one that begins with a number.
        let torn = if on + 1 == wide { crate::csv::torn(r, wide) } else { crate::csv::torn_under(head, r, &kind) };
        out.push(Test { name: cell(name).into(), on: words(cell(on)), requirement: requirement.map_or("", cell).into(), further, torn });
    }
    if out.is_empty() { Err("it has a header and no test".into()) } else { Ok((out, unread)) }
}

/// What becomes of a test.
#[derive(Debug, Clone, PartialEq)]
pub enum Again {
    /// It names these, and they are touched.
    Yes(Vec<String>),
    /// Why nobody can tell. It counts as one to do again.
    Unsure(String),
    No,
}

fn plain(n: &str) -> String {
    n.trim_start_matches('/').to_lowercase()
}

pub fn again(t: &Test, d: &Diff, a: &Netlist, b: &Netlist) -> Again {
    if t.on.is_empty() {
        return Again::Unsure("it names no net and no component".into());
    }
    fn is<'a>(all: impl IntoIterator<Item = &'a String>, n: &str) -> bool {
        all.into_iter().any(|x| plain(x) == plain(n))
    }
    let hit: Vec<String> = t.on.iter().chain(&t.further).filter(|n| is(&d.nets, n) || is(&d.parts, n)).cloned().collect();
    if !hit.is_empty() {
        return Again::Yes(hit);
    }
    if let Some(row) = &t.torn {
        return Again::Unsure(format!("the row {row}. A comma inside a number moves what stands behind it, so its names are not certain"));
    }
    let known = |l: &Netlist, n: &str| is(l.nets.keys(), n) || l.parts.iter().any(|p| plain(&p.name) == plain(n));
    let lost: Vec<String> = t.on.iter().filter(|n| !known(b, n)).map(|n| if known(a, n) { format!("{n} (it was in the old version)") } else { n.clone() }).collect();
    if lost.is_empty() { Again::No } else { Again::Unsure(format!("the new schematic has no net and no component called {}", lost.join(", "))) }
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn ready(l: &Loaded) -> Result<(), String> {
    match l.found.wrong().into_iter().map(|(w, who)| format!("{w}: {}", who.join(", "))).chain(l.found.unfollowed()).next() {
        Some(why) => Err(format!("{} cannot be compared. {why}", l.path.display())),
        None => Ok(()),
    }
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (Some(old), Some(new)) = (args.next().filter(|a| !a.starts_with("--")), args.next().filter(|a| !a.starts_with("--"))) else { return Err(USAGE.into()) };
    let mut opts = crate::cmd::Opts::default();
    let (mut list, mut sheet, mut record, mut rev, mut by, mut why) = (None, None, None, String::new(), String::new(), String::new());
    while let Some(a) = args.next() {
        match a.as_str() {
            "--tests" => list = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--sheet" => sheet = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--record" => record = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--rev" => rev = crate::cmd::next(&a, &mut args)?.trim().into(),
            "--by" => by = crate::cmd::next(&a, &mut args)?.trim().into(),
            "--why" => why = crate::cmd::next(&a, &mut args)?.trim().into(),
            _ if opts.take(&a, &mut args)? => {}
            _ => return Err(USAGE.into()),
        }
    }
    if record.is_some() && [&rev, &by, &why].iter().any(|s| s.is_empty()) {
        return Err("A line in the revision record needs --rev, --by and --why".into());
    }
    let (a, b) = (load(Path::new(&old))?, load(Path::new(&new))?);
    ready(&a)?;
    ready(&b)?;
    let (from, to) = (answers::sum(&a.files), answers::sum(&b.files));
    let d = difference(&a.list, &b.list);
    let beside = b.path.parent().map(|p| p.join("tests.csv")).filter(|p| p.is_file());
    let list = list.or(beside);
    let (all, unread) = match &list {
        Some(f) => tests(&quarter_report::read_text(f, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{} was not opened: {e}", f.display()))?).map_err(|e| format!("{} was not read: {e}", f.display()))?,
        None => (vec![], vec![]),
    };
    let quiet = d.lines.is_empty();
    // The tests to do again, and those that are not touched.
    let (mut redo, mut rest) = (vec![], vec![]);
    for t in all.iter().filter(|_| !quiet) {
        let id = if t.requirement.is_empty() { t.name.clone() } else { format!("{} [{}]", t.name, t.requirement) };
        match again(t, &d, &a.list, &b.list) {
            Again::Yes(hit) => redo.push((id, format!("touched: {}", hit.join(", ")), t)),
            Again::Unsure(why) => redo.push((id, why, t)),
            Again::No => rest.push(id),
        }
    }
    let covers = |net: &str| redo.iter().any(|(_, _, t)| t.on.iter().chain(&t.further).any(|n| plain(n) == plain(net) || b.list.nets.get(net).into_iter().flatten().any(|p| plain(&p.part) == plain(n))));
    let bare: Vec<String> = d.nets.iter().filter(|n| !quiet && !crate::bring::ground(n) && b.list.nets.contains_key(*n) && !covers(n)).cloned().collect();
    let mut verdicts = vec![];
    let mut by_word = vec![];
    let mut add = |place: &str, what: String, found: String, answer: Answer| verdicts.push(Verdict { place: vec![place.into()], what, value: None, found, least: None, most: None, unit: String::new(), answer });
    let mut said_sheet = String::new();
    let points: Vec<String> = redo.iter().map(|(id, why, _)| format!("{id} ({why})")).collect();
    if !redo.is_empty() {
        let about = format!("{from} {to}");
        let (filled, new) = match &sheet {
            Some(p) => answers::at(p, KIND, &about, &points)?,
            None => (answers::read(&answers::write(KIND, &about, &points), KIND, &about)?, false),
        };
        // Each test is looked up by its own words: a sheet that was made from another list has not answered it.
        for p in &points {
            let mine: Vec<_> = filled.rows.iter().filter(|r| r.point == p.trim()).collect();
            match mine.as_slice() {
                [r] => match filled.state(r) {
                    State::Closed(w) => by_word.push(w),
                    State::Failed(w) => add("Test", p.clone(), w, Answer::Crossed),
                    State::Open(w) => add("Test", p.clone(), String::new(), Answer::NotChecked(if w.starts_with("No answer") { "It was not done again yet.".into() } else { w })),
                },
                _ => add("Test", p.clone(), String::new(), Answer::NotChecked(format!("The sheet has this test {} times.", mine.len()))),
            }
        }
        for r in filled.rows.iter().filter(|r| !points.iter().any(|p| p.trim() == r.point)) {
            match filled.state(r) {
                State::Failed(w) => add("Test", r.point.clone(), w, Answer::Crossed),
                State::Closed(w) => by_word.push(w),
                State::Open(w) => add("Test", r.point.clone(), String::new(), Answer::NotChecked(w)),
            }
        }
        said_sheet = match (&sheet, new) {
            (None, _) => "Name a sheet to answer the tests: --sheet retest.csv. It is written when it is not there.\n".into(),
            (Some(p), true) => format!("Written: {}. Fill in Answer (ok, not ok) and By, save it as CSV, and run this again.\n", p.display()),
            _ => String::new(),
        };
    }
    for n in &bare {
        add("Net", n.clone(), String::new(), Answer::NotChecked(if all.is_empty() { "It is touched, and there is no list of tests. Name one with --tests.".into() } else { "It is touched, and no test names it or a component on it.".into() }));
    }
    let mut skipped: Vec<(String, String)> = vec![];
    for (l, which) in [(&a, "old"), (&b, "new")] {
        if from != to && !l.found.aside.is_empty() {
            skipped.push((l.found.aside.join(", "), format!("not on the board in the {which} version, so what changed in them was not compared")));
        }
    }
    if !unread.is_empty() && !quiet {
        skipped.push((unread.join(", "), "columns of the test list that Voltage does not read".into()));
    }
    if !quiet && verdicts.is_empty() && by_word.is_empty() && skipped.is_empty() {
        skipped.push(("The change".into(), "it is on no net that a test could name".into()));
    }
    let mut wrote = String::new();
    let mut state = String::new();
    if let Some(f) = &record {
        if quiet {
            return Err("Nothing changed in the parts and nets, so there is no revision to record".into());
        }
        let was = match quarter_report::read_text(f, crate::csv::LARGEST_CAPTURE) {
            Ok(t) => Some(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{} was not opened: {e}", f.display())),
        };
        if let Some(t) = &was {
            let rows = crate::csv::read_text(t);
            if !t.ends_with('\n') || !rows.first().is_some_and(|r| r.iter().map(|c| c.trim()).eq(RECORD)) || rows.iter().any(|r| r.len() != RECORD.len()) {
                return Err(format!("{} is not a whole revision record of Voltage, so nothing was added", f.display()));
            }
            if let Some(r) = rows[1..].iter().find(|r| r[0].trim() == rev && (r[4] != from || r[5] != to)) {
                return Err(format!("Revision {rev} is in {} already, of {}, for another change. Give this one another name", f.display(), r[1]));
            }
            if rows[1..].last().is_some_and(|r| r[5] != from && (r[4] != from || r[5] != to)) {
                skipped.push(("The revision record".into(), "its last line ends at another schematic than OLD, so there is a change between them that nobody recorded".into()));
            }
        }
        let failed = verdicts.iter().filter(|v: &&Verdict| v.answer == Answer::Crossed).count();
        let open = verdicts.len() - failed + skipped.len();
        state = match (failed, open) {
            (0, 0) => format!("All {} tests passed on a person's word", by_word.len()),
            (0, n) => format!("Open: {n} not checked, {} passed on a person's word", by_word.len()),
            (f, n) => format!("FAIL: {f} failed, {n} not checked, {} passed on a person's word", by_word.len()),
        };
        let text = was.unwrap_or_else(|| line(&RECORD)) + &line(&[&rev, &quarter_report::today(), &by, &why, &from, &to, &d.lines.join("; "), &points.join("; "), &state]);
        // All of it or nothing: a full disk must not leave half a record.
        quarter_link::whole(f, text).map_err(|e| format!("{} was not written: {e}", f.display()))?;
        wrote = format!("Recorded in {}: revision {rev}, {state}.\n", f.display());
    }
    let r = Report {
        title: format!("Engineering change: {} to {}", a.name, b.name),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: if quiet { if from == to { "The two files are the same.".into() } else { "No component, value, footprint, field or connection changed. The files differ in the drawing only.".into() } } else { format!("{} changes, {} nets and {} components touched, {} tests to do again, {} not touched.", d.lines.len(), d.nets.len(), d.parts.len(), redo.len(), rest.len()) },
        places: vec!["Kind".into()],
        limits: verdicts.len(),
        verdicts,
        by_word,
        skipped,
        settings: [("Revision", &rev), ("By", &by), ("Why", &why), ("State", &state)].iter().filter(|s| !s.1.is_empty()).map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        parts: vec![
            Part::Table(Table { title: "What changed".into(), head: vec!["Change".into()], rows: d.lines.iter().map(|l| vec![l.as_str().into()]).collect() }),
            Part::Facts(vec![("Nets touched".into(), d.nets.iter().cloned().collect::<Vec<_>>().join(", ")), ("Components touched".into(), sorted(d.parts.iter().cloned()).join(", ")), ("Tests not touched".into(), rest.join(", "))]),
        ],
        how: vec![HOW.into()],
        sources: a.files.iter().map(|f| ("old", f)).chain(b.files.iter().map(|f| ("new", f))).map(|(w, (n, s))| Source { name: format!("{w}: {n}"), sha256: quarter_report::sha256(s) }).collect(),
        last_word: "A test that a person answered was not checked by Voltage. Whether the revision is released is the engineer's decision.".into(),
        ..Report::default()
    };
    let mut words = format!("{}\n", r.summary);
    if !quiet && !r.headline().is_empty() {
        _ = writeln!(words, "{}", r.headline());
    }
    if !quiet {
        d.lines.iter().for_each(|l| _ = writeln!(words, "Changed: {l}."));
        _ = writeln!(words, "Touched nets: {}.\nTouched components: {}.", d.nets.iter().cloned().collect::<Vec<_>>().join(", "), sorted(d.parts.iter().cloned()).join(", "));
        words += &crate::cmd::points(&r);
        r.by_word.iter().for_each(|w| _ = writeln!(words, "[by word]     {w}"));
        if !rest.is_empty() {
            _ = writeln!(words, "Not touched, as far as the wires show: {}.", rest.join(", "));
        }
        _ = writeln!(words, "{HOW}");
    }
    r.skipped.iter().for_each(|(w, y)| _ = writeln!(words, "[not checked] {w}: {y}."));
    words += &said_sheet;
    words += &wrote;
    let rows: Vec<_> = r.verdicts.iter().map(|v| json!({"kind": v.place[0], "what": v.what, "verdict": v.answer.word(), "found": v.found, "why": v.answer.why()})).collect();
    let json = json!({"from": from, "to": to, "summary": r.summary, "headline": r.headline(), "exit_code": r.exit_code(), "changes": d.lines, "nets": d.nets, "components": d.parts, "tests_again": points, "tests_not_touched": rest, "open_or_failed": rows, "by_a_person": r.by_word, "left_out": r.skipped.iter().map(|s| json!({"what": s.0, "why": s.1})).collect::<Vec<_>>(), "recorded": state});
    opts.end(&r, &words, &json)
}

const HOW: &str = "Touched are the nets of what changed, and every component on them but not through ground. What a chip does with it on its other pins is not followed: look at those yourself.";
