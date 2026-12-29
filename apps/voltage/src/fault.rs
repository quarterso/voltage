//! `voltage fault NODES.csv` (row 115): where to look on a failing board, from what was measured, and the log of its faults.
//!
//! Every node names what feeds it. A node that is wrong while everything that feeds it is right is where a fault begins; one that
//! is wrong behind another wrong one says nothing yet. The log keeps each fault from its symptom to the proof after the repair.

use std::collections::BTreeMap;

use quarter_report::{Answer, Verdict};

use crate::answers::line;
use crate::cmd::{day, number, verdict};

pub const USAGE: &str = "usage: voltage fault NODES.csv [--log LOG.csv --serial S --symptom WHAT --by NAME] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n       voltage fault --check LOG.csv [--json] [--to PAGE.html|TABLE.xlsx]...\n         finds where the fault of a board begins. NODES.csv: Node,Fed by,Least,Most,Unit,Measured. Fed by names the nodes that a node needs, with ; between them, and is empty for an input; Measured is empty until you measured it. It names the nodes that are wrong while all that feeds them is right, and what to measure next. With --log one line is added to the fault log: Number,Date,Serial,Symptom,Begins at,By,Cause,Evidence,Fix,Proof,Closed. Fill in the last five in a spreadsheet, and --check says which faults are really closed: with their cause, what shows it, the fix and a measurement after it. Runs of one user on one computer wait for each other. When somebody else changed the log in between, nothing is added and the exit code is 2; let only one person at a time add to a log in a shared folder; exit codes: 0 nothing is wrong, 2 could not run, 3 a node is wrong or a fault is open, 5 something is not measured";

const HEAD: [&str; 11] = ["Number", "Date", "Serial", "Symptom", "Begins at", "By", "Cause", "Evidence", "Fix", "Proof", "Closed"];

struct Node {
    name: String,
    fed: Vec<usize>,
    /// None when it was not measured.
    good: Option<bool>,
}

/// Every node that has to be right for this one, near and far. Behind a node that is right nothing matters any more, unless
/// `past` asks for all of them.
fn before(all: &[Node], k: usize, past: bool, seen: &mut Vec<usize>) {
    for f in &all[k].fed {
        if !seen.contains(f) {
            seen.push(*f);
            if past || all[*f].good != Some(true) {
                before(all, *f, past, seen);
            }
        }
    }
}

/// Where faults begin; the nodes that are wrong and have one before them that was not measured; and what to measure next.
fn search(all: &[Node]) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
    let (mut begins, mut unsure, mut next) = (vec![], vec![], vec![]);
    for k in (0..all.len()).filter(|k| all[*k].good == Some(false)) {
        let mut up = vec![];
        before(all, k, false, &mut up);
        let open: Vec<usize> = up.iter().copied().filter(|f| all[*f].good.is_none()).collect();
        if up.iter().any(|f| all[*f].good == Some(false)) {
            // It may only follow from the one before it.
            continue;
        }
        if open.is_empty() {
            begins.push(k);
        } else {
            unsure.push(k);
            next.extend(open);
        }
    }
    next.sort_unstable();
    next.dedup();
    // The first of them in the way of the supply: what feeds it is known.
    let first: Vec<usize> = next.iter().copied().filter(|k| all[*k].fed.iter().all(|f| all[*f].good.is_some())).collect();
    (begins, unsure, first)
}

fn circle(all: &[Node]) -> Option<usize> {
    (0..all.len()).find(|k| {
        let mut up = vec![];
        before(all, *k, true, &mut up);
        up.contains(k)
    })
}

fn check(path: &str, opts: &crate::cmd::Opts) -> Result<i32, String> {
    let head = HEAD.map(str::to_lowercase);
    let known: Vec<&str> = head.iter().map(String::as_str).collect();
    let t = crate::table::read(path, &known, &known)?;
    let mut verdicts = vec![];
    let mut causes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for r in &t.rows {
        let get = |c: &str| t.get(r, c);
        let place = format!("{} {}", get("number"), get("serial"));
        let empty: Vec<&str> = ["serial", "symptom", "cause", "evidence", "fix", "proof", "by"].into_iter().filter(|c| get(c).is_empty()).collect();
        let answer = match get("closed") {
            "" => Answer::Crossed,
            d if !day(d) => Answer::NotChecked(format!("Closed is \"{d}\" and no day written 2026-12-24.")),
            d if !day(get("date")) || d < get("date") => Answer::NotChecked("It is closed before it was found.".into()),
            d if *d > *quarter_report::today() => Answer::NotChecked("It is closed on a day that has not come.".into()),
            _ if !empty.is_empty() => Answer::NotChecked(format!("It is closed without: {}.", empty.join(", "))),
            _ => Answer::Held,
        };
        verdicts.push(verdict(&place, format!("closed: {}", get("symptom")), if get("closed").is_empty() { "open".to_string() } else { get("fix").to_string() }, answer));
        if !get("cause").is_empty() {
            causes.entry(get("cause").to_lowercase()).or_default().push(get("serial").into());
        }
    }
    let mut often: Vec<_> = causes.into_iter().filter(|c| c.1.len() > 1).collect();
    often.sort_by_key(|c| std::cmp::Reverse(c.1.len()));
    let more: String = often.iter().map(|c| format!("{} faults have the cause \"{}\": {}.\n", c.1.len(), c.0, c.1.join(", "))).collect();
    let mut r = crate::rows_b::report("Fault log", opts, format!("{} faults.", t.rows.len()), "Fault", verdicts);
    r.sources = vec![crate::cmd::source(path, &t.bytes)];
    r.last_word = "Whether the cause is the real one is for the engineer to say: the log says only that it was shown.".into();
    crate::cmd::finish(opts, &r, &more)
}

/// Adds a fault to the log and gives its number.
fn add(path: &str, serial: &str, symptom: &str, begins: &str, by: &str) -> Result<usize, String> {
    let head = line(&HEAD);
    // From before it is read until it is written: two that add a fault at one moment both keep it, each with its own number.
    let _turn = quarter_board::mine::hold(std::path::Path::new(path))?;
    let there = match quarter_report::read_text(path, crate::csv::LARGEST_CAPTURE) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{path} was not opened: {e}")),
    };
    let was = there.as_deref().unwrap_or(&head);
    let rows = crate::csv::parse(was, ',');
    if !was.ends_with('\n') || !rows.first().is_some_and(|r| r.iter().map(|c| c.trim()).eq(HEAD)) || rows.iter().any(|r| r.len() != HEAD.len()) {
        return Err(format!("{path} is not a whole fault log with commas between its cells, so it is left as it is"));
    }
    let n = rows.iter().skip(1).filter_map(|r| r[0].trim().parse::<usize>().ok()).max().unwrap_or(0) + 1;
    // A cell that a spreadsheet would run as a formula.
    let cell = |s: &str| if s.starts_with(['=', '@', '+', '-']) { format!("'{s}") } else { s.to_string() };
    let new = line(&[&n.to_string(), &quarter_report::today(), &cell(serial), &cell(symptom), &cell(begins), &cell(by), "", "", "", "", ""]);
    // All of it or nothing: a full disk must not leave half a log. Another person or another computer has a lock of its own, so
    // the log is written only while it is still what was read.
    quarter_link::whole_over(std::path::Path::new(path), there.as_deref().map(str::as_bytes), format!("{was}{new}")).map_err(|e| format!("{path} was not written: {e}"))?;
    Ok(n)
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args.into_iter(), USAGE, &["--log", "--serial", "--symptom", "--by", "--check"])?;
    if let Some(log) = own.get("--check") {
        return if files.is_empty() && own.len() == 1 { check(log, &opts) } else { Err(USAGE.into()) };
    }
    let [file] = files.as_slice() else { return Err(USAGE.into()) };
    let given = |k: &str| own.get(k).map(|v| v.trim()).filter(|v| !v.is_empty());
    let entry = match (given("--log"), given("--serial"), given("--symptom"), given("--by")) {
        (None, None, None, None) => None,
        (Some(l), Some(s), Some(w), Some(b)) => Some((l, s, w, b)),
        _ => return Err("--log, --serial, --symptom and --by go together".into()),
    };
    let known = ["node", "fed by", "least", "most", "unit", "measured"];
    let t = crate::table::read(file, &known, &known)?;
    let names: Vec<&str> = t.rows.iter().map(|r| t.get(r, "node")).collect();
    let mut all = vec![];
    let mut verdicts: Vec<Verdict> = vec![];
    for (k, r) in t.rows.iter().enumerate() {
        let (name, unit) = (names[k], t.get(r, "unit").to_string());
        if name.is_empty() || names[..k].iter().any(|n| n.eq_ignore_ascii_case(name)) {
            return Err(format!("{file}: a row has no Node, or {name} has two rows"));
        }
        let fed = t.get(r, "fed by").split(';').map(str::trim).filter(|f| !f.is_empty()).map(|f| names.iter().position(|n| n.eq_ignore_ascii_case(f)).ok_or_else(|| format!("{file}: {name} is fed by {f}, which has no row"))).collect::<Result<Vec<_>, _>>()?;
        let cell = |c: &str| number(file, name, c, t.get(r, c));
        let (least, most, value) = (cell("least")?, cell("most")?, cell("measured")?);
        if least.is_none() && most.is_none() || least.zip(most).is_some_and(|(a, b)| a > b) {
            return Err(format!("{file}: {name} needs Least or Most, and Least is not above Most"));
        }
        let answer = value.map_or(Answer::NotChecked("It was not measured.".into()), |v| quarter_report::limits::hold(v, 0., least, most, ""));
        all.push(Node { name: name.into(), fed, good: value.map(|_| answer == Answer::Held) });
        verdicts.push(Verdict { place: vec![name.into()], what: "level".into(), value, found: value.map_or(String::new(), |v| quarter_report::exact(v, &unit)), least, most, unit, answer });
    }
    if let Some(k) = circle(&all) {
        return Err(format!("{file}: {} feeds itself in a circle, so nobody can say which is first", all[k].name));
    }
    let (begins, unsure, next) = search(&all);
    let called = |v: &[usize]| v.iter().map(|k| all[*k].name.as_str()).collect::<Vec<_>>().join(", ");
    let mut more = String::new();
    for k in &begins {
        let fed = if all[*k].fed.is_empty() { "it is an input".to_string() } else { format!("{} is right", called(&all[*k].fed)) };
        more += &format!("A fault begins at {}: {fed}. Look at what makes it, and at what loads it.\n", all[*k].name);
    }
    if !unsure.is_empty() {
        more += &format!("{} is wrong, and what feeds it was not all measured. Measure next: {}.\n", called(&unsure), called(&next));
    }
    let wrong: Vec<usize> = (0..all.len()).filter(|k| all[*k].good == Some(false)).collect();
    let after: Vec<usize> = wrong.iter().copied().filter(|k| !begins.contains(k) && !unsure.contains(k)).collect();
    if !after.is_empty() {
        more += &format!("These may only follow from it: {}. Measure them again after the repair.\n", called(&after));
    }
    if wrong.is_empty() && all.iter().all(|n| n.good == Some(true)) {
        more += "Every node is right. The fault is not in these nodes, or not there now.\n";
    }
    if let Some((log, serial, symptom, by)) = entry {
        let from = if begins.is_empty() { "not found yet".to_string() } else { called(&begins) };
        more += &format!("Fault {} was added to {log}.\n", add(log, serial, symptom, &from, by)?);
    }
    let mut r = crate::rows_b::report("Fault finding", &opts, format!("{} nodes, {} wrong, {} not measured.", all.len(), wrong.len(), all.iter().filter(|n| n.good.is_none()).count()), "Node", verdicts);
    r.sources = vec![crate::cmd::source(file, &t.bytes)];
    r.last_word = "A node can be pulled down by what it feeds, too: a short behind it looks like a fault in what makes it. Part the load from it to tell the two.".into();
    crate::cmd::finish(&opts, &r, &more)
}
