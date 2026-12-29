//! `voltage inspect DESIGN --serial SN1 --rev B --sheet SN1.csv` (row 99): the check of one assembled board before any power,
//! made from its design: the label, what to look at, what has to be joined and what must not be shorted. A person answers; the
//! sheet is for one design and one serial number, and counts for no other board.

use std::collections::BTreeSet;
use std::path::PathBuf;

use quarter_report::{Answer, Report};

use crate::answers::{self, State};
use crate::board_check::sorted;
use crate::bring::ground;
use crate::circuit::{letters, supply};
use crate::cmd::verdict;
use crate::netlist::Netlist;

pub const USAGE: &str = "usage: voltage inspect BOARD.kicad_pcb|SCHEMATIC.kicad_sch --serial SERIAL --rev REVISION --sheet SHEET.csv [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         the check of one assembled board before its first power: label, look, continuity and shorts, as a sheet made from the design. SHEET.csv is written when it is not there: fill in Answer (ok, not ok, n/a) and By, and run it again. A sheet counts for its own serial number and version only; exit codes: 2 could not run, 3 a point failed, 5 a point is open or rests on a person's word";

const KIND: &str = "inspection sheet";

/// The points of one board, in the order in which they are done.
fn points(list: &Netlist, serial: &str, rev: &str) -> Vec<String> {
    let named = |f: &dyn Fn(&crate::netlist::Part) -> bool| sorted(list.parts.iter().filter(|p| f(*p)).map(|p| p.name.clone()));
    let of = |kinds: &[&str]| named(&|p| !p.dnp && kinds.contains(&letters(&p.name)));
    let mut out = vec![format!("The board has a label that reads serial {serial}, revision {rev}")];
    let mut add = |words: &str, parts: Vec<String>| {
        if !parts.is_empty() {
            out.push(format!("{words}: {}", parts.join(" ")));
        }
    };
    add("Look: these are not fitted", named(&|p| p.dnp));
    add("Look: pin 1 is at its mark", of(&["U", "IC", "Q", "T", "X", "Y"]));
    add("Look: the cathode or plus side is at its mark", of(&["D", "LED", "BT"]));
    add("Look: polarized capacitors among these are the right way round", of(&["C"]));
    add("Look: connectors are the right way round and fully seated", of(&["J", "P", "CN", "CON"]));
    out.push("Look, with a magnifier: no solder bridge, no open or cold joint, no lifted pin, nothing missing, on both sides".into());
    // The grounds of the connectors belong together; every supply is apart from ground and from every other supply.
    for (net, pins) in list.nets.iter().filter(|(n, _)| ground(n)) {
        let at = sorted(pins.iter().filter(|p| ["J", "P", "CN", "CON"].contains(&letters(&p.part))).map(|p| p.part.clone()).collect::<BTreeSet<_>>());
        if at.len() > 1 {
            out.push(format!("Meter, no power: {net} is joined between {}", at.join(" ")));
        }
    }
    let grounds: Vec<&String> = list.nets.keys().filter(|n| ground(n)).collect();
    let rails: Vec<&String> = list.nets.iter().filter(|(n, p)| supply(n) && !ground(n) && !n.starts_with("unconnected-(") && p.len() > 1).map(|x| x.0).collect();
    let across = |a: &str, b: &str| {
        let on = |net: &str| -> BTreeSet<&str> { list.nets.get(net).into_iter().flatten().map(|p| p.part.as_str()).filter(|p| letters(p) == "C" && !list.parts.iter().any(|x| x.name == *p && x.dnp)).collect() };
        let (one, two) = (on(a), on(b));
        let both = one.intersection(&two).next().copied();
        both.map_or(String::new(), |c| format!(", across {c}"))
    };
    for (i, r) in rails.iter().enumerate() {
        for g in &grounds {
            out.push(format!("Meter, no power: no short from {r} to {g}{}", across(r, g)));
        }
        for o in rails.iter().skip(i + 1) {
            out.push(format!("Meter, no power: no short from {r} to {o}"));
        }
    }
    out
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--serial", "--rev", "--sheet"])?;
    let [design] = files.as_slice() else { return Err(USAGE.into()) };
    let get = |k: &str| own.get(k).map(|v| v.trim()).filter(|v| !v.is_empty()).ok_or_else(|| format!("{k} is needed. {USAGE}"));
    let (serial, rev, sheet) = (get("--serial")?, get("--rev")?, PathBuf::from(get("--sheet")?));
    let circuit = crate::circuit::read(design.as_ref())?;
    if circuit.list.parts.is_empty() {
        return Err(format!("{design} has no component"));
    }
    let list = points(&circuit.list, serial, rev);
    let about = quarter_report::sha256(format!("{}\n{serial}\n{rev}\n", answers::sum(&circuit.files)).as_bytes());
    let (filled, new) = answers::at(&sheet, KIND, &about, &list)?;
    let (mut verdicts, mut by_word) = (vec![], vec![]);
    // Each point is looked up by its own words, so a sheet that lost one has not answered it.
    for p in &list {
        let mine: Vec<_> = filled.rows.iter().filter(|r| r.point == p.trim()).collect();
        match mine.as_slice() {
            [r] => match filled.state(r) {
                // A failed point too: it is of the other board.
                _ if filled.about != about => verdicts.push(verdict(serial, p.clone(), "", Answer::NotChecked("The sheet is of another board, revision or version of the design. Name a new sheet for this one.".into()))),
                State::Closed(w) => by_word.push(w),
                State::Failed(w) => verdicts.push(verdict(serial, p.clone(), w, Answer::Crossed)),
                State::Open(w) => verdicts.push(verdict(serial, p.clone(), "", Answer::NotChecked(w))),
            },
            _ => verdicts.push(verdict(serial, p.clone(), "", Answer::NotChecked(format!("The sheet has this point {} times.", mine.len())))),
        }
    }
    let failed = verdicts.iter().filter(|v| v.answer == Answer::Crossed).count();
    let more = if new {
        format!("Written: {}. Fill in Answer (ok, not ok, n/a) and By, save it as CSV, and run this again.\n", sheet.display())
    } else if failed > 0 {
        "Do not power this board.\n".to_string()
    } else if verdicts.is_empty() {
        "Every point is closed by a person. Next: voltage bringup.\n".to_string()
    } else {
        format!("{} points are open in {}.\n", verdicts.len(), sheet.display())
    };
    let r = Report {
        title: format!("Inspection of board {serial}"),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{}, serial {serial}, revision {rev}: {} points, {} closed, {failed} failed.", circuit.name, list.len(), by_word.len()),
        places: vec!["Serial".into()],
        limits: verdicts.len(),
        verdicts,
        by_word,
        sources: circuit.sources(),
        last_word: "Everything here is what a person saw and measured. Voltage made the list from the design, and checked none of it.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &more)
}
