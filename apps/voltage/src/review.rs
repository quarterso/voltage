//! `voltage review SCHEMATIC.kicad_sch --sheet review.csv`: a schematic held against a checklist. What Voltage can check
//! itself it checks each time. The rest are points for a person, in a sheet that is written once and filled in: a point without
//! a clear answer and a name stays open, and an answer for another version of the schematic counts for nothing.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use quarter_board::{check, Doc};
use quarter_report::{Answer, Part, Report, Source, Verdict};
use serde_json::json;

use crate::answers::{self, State};
use crate::footprints::{self, Library};
use crate::netlist::load;

pub const USAGE: &str = "usage: voltage review SCHEMATIC.kicad_sch|PROJECT [--sheet REVIEW.csv] [--list POINTS.txt] [--library FOLDER] [--actions ACTIONS.csv] [--sign SIGN.txt] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         a schematic review: the checks that Voltage runs, and points for a person in REVIEW.csv, which is written when it is not there (POINTS.txt: your own points, one on a line). Fill in Answer (ok, not ok, n/a) and By, and run it again. ACTIONS.csv: Action,Owner,State,Closed by, the actions of the review, open or closed. SIGN.txt signs this version off before a respin: lines such as Checked by: Ben Lee | 2026-12-18, also Prepared by and Approved by, and Statement: with the version that the review prints; exit codes: 2 could not run, 3 a check or a point failed, 5 a point is open or rests on a person's word, 0 only without any of these";

const KIND: &str = "review sheet";

/// The points that nobody can read out of the file. A person's own list takes their place with --list.
pub const POINTS: [&str; 10] = [
    "KiCad's own ERC was run on this version and has no open error",
    "Supply voltage and current of every IC are inside the limits of its data sheet",
    "Decoupling capacitors are as the data sheet of every IC asks",
    "Voltage rating of every capacitor and power rating of every resistor leave a margin",
    "Pin numbers of every IC and connector were read against the data sheet",
    "Enable, reset and boot pins have a defined level at start",
    "Logic levels fit between parts on different supplies",
    "Connectors to the outside have the protection they need (ESD, reverse polarity, overcurrent)",
    "Supplies, reset and programming have a place to measure and connect",
    "Every part can be bought, and its value and part number agree",
];

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn some(all: &[String]) -> String {
    let more = all.len().saturating_sub(8);
    format!("{}{}", all[..all.len() - more].join("; "), if more > 0 { format!("; and {more} more") } else { String::new() })
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let file = args.next().filter(|a| !a.starts_with("--")).ok_or(USAGE)?;
    let (mut opts, mut sheet, mut list, mut folder) = (crate::cmd::Opts::default(), None, None, None);
    let (mut actions, mut sign): (Option<String>, Option<String>) = (None, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--sheet" => sheet = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--list" => list = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--actions" => actions = Some(crate::cmd::next(&a, &mut args)?),
            "--sign" => sign = Some(crate::cmd::next(&a, &mut args)?),
            "--library" => folder = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            _ if opts.take(&a, &mut args)? => {}
            _ => return Err(USAGE.into()),
        }
    }
    let l = load(Path::new(&file))?;
    let points: Vec<String> = match &list {
        None => POINTS.map(String::from).to_vec(),
        Some(f) => {
            let text = quarter_report::read_text(f, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{} was not opened: {e}", f.display()))?;
            text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect()
        }
    };
    if points.is_empty() {
        return Err("The list has no point in it".into());
    }
    let mut verdicts = vec![];
    let mut add = |what: &str, found: String, answer: Answer| verdicts.push(Verdict { place: vec!["Voltage".into()], what: what.into(), value: None, found, least: None, most: None, unit: String::new(), answer });
    // What the netlist shows.
    let f = &l.found;
    let whole = f.unfollowed();
    let empty = l.list.parts.is_empty() && f.unnumbered.is_empty();
    // An empty sheet has no net, so none of them was followed.
    let followed = if !whole.is_empty() {
        Answer::NotChecked(format!("{}.", whole.join(". ")))
    } else if empty {
        Answer::NotChecked("The schematic has no component on the board.".into())
    } else {
        Answer::Held
    };
    add("All nets can be followed", String::new(), followed);
    let mut point = |what: &str, bad: Vec<String>, open: bool| {
        let answer = if !bad.is_empty() { Answer::Crossed } else if empty { Answer::NotChecked("The schematic has no component on the board.".into()) } else if open { Answer::NotChecked("The nets could not be followed.".into()) } else { Answer::Held };
        add(what, some(&bad), answer);
    };
    point("Every component has a reference of its own", f.twice.iter().chain(&f.unnumbered).cloned().collect(), false);
    point("Every component has a value", f.no_value.clone(), false);
    point("Every component has a footprint", f.no_footprint.iter().chain(&f.forms).cloned().collect(), false);
    point("Every pin is joined, or marked with a no-connect flag", if whole.is_empty() { f.open.clone() } else { vec![] }, !whole.is_empty());
    // The footprints against the library, as one point.
    let mut lib = Library::here(l.path.parent());
    if folder.is_some() {
        lib.folder = folder;
    }
    let held = footprints::check(&l, &lib);
    let of = |crossed: bool| held.iter().filter(|v| if crossed { v.answer == Answer::Crossed } else { !v.answer.why().is_empty() }).map(|v| if crossed { format!("{}: {}", v.place[0], v.found) } else { v.place[0].clone() }).collect::<Vec<_>>();
    let (bad, open) = (of(true), of(false));
    let answer = if !bad.is_empty() {
        Answer::Crossed
    } else if empty {
        Answer::NotChecked("The schematic has no component on the board.".into())
    } else if held.is_empty() || !open.is_empty() || !footprints::left_out(&l).is_empty() {
        let why = held.iter().find(|v| !v.answer.why().is_empty()).map_or("There is a component whose pins are not known.", |v| v.answer.why());
        Answer::NotChecked(format!("{} of {} are not checked{}. {why} See voltage footprints.", open.len(), held.len(), if open.is_empty() { String::new() } else { format!(": {}", some(&open)) }))
    } else {
        Answer::Held
    };
    add("Pads of every footprint fit the pins of the symbol", some(&bad), answer);
    // The electrical rule check, sheet file by sheet file.
    let mut not = std::collections::BTreeSet::new();
    let docs: Vec<Doc> = l.files.iter().map(|(name, bytes)| Doc::read(bytes).map_err(|e| format!("{name}: {e}"))).collect::<Result<_, _>>()?;
    // A supply that one sheet gives is there on all of them.
    let powered = docs.iter().flat_map(check::powered).collect();
    for ((name, _), doc) in l.files.iter().zip(&docs) {
        let found: Vec<String> = check::check_in(doc, &powered).into_iter().map(|f| f.text.trim_end_matches('.').to_string()).collect();
        let (ran, open) = check::scope(doc);
        not.extend(open.into_iter().map(|o| format!("{name}: {o}")));
        // Nothing to look at is no "none found". A page of notes beside the sheets of a circuit is no fault.
        let bare = doc.root().one("symbol").is_none() && doc.root().one("sheet").is_none() && (empty || doc.root().one("text").is_none());
        if found.is_empty() && bare {
            add(&format!("ERC of {name}"), String::new(), Answer::NotChecked("The sheet has no component on it, so the check had nothing to look at.".into()));
            continue;
        }
        let answer = if found.is_empty() { Answer::Held } else { Answer::Crossed };
        add(&format!("ERC of {name}"), if found.is_empty() { format!("{} kinds of error, none found", ran.len()) } else { format!("{} found, {}", found.len(), some(&found)) }, answer);
    }
    // The points for a person.
    let about = answers::sum(&l.files);
    let (filled, new) = match &sheet {
        Some(p) => answers::at(p, KIND, &about, &points)?,
        None => (answers::read(&answers::write(KIND, &about, &points), KIND, &about)?, false),
    };
    let mut by_word = vec![];
    let mut open = 0;
    let checks = verdicts.len();
    let mut person = |what: String, found: String, answer: Answer| verdicts.push(Verdict { place: vec!["Person".into()], what, value: None, found, least: None, most: None, unit: String::new(), answer });
    for r in &filled.rows {
        match filled.state(r) {
            State::Closed(w) => by_word.push(w),
            State::Failed(w) => person(r.point.clone(), w, Answer::Crossed),
            State::Open(w) => {
                open += 1;
                person(r.point.clone(), String::new(), Answer::NotChecked(w));
            }
        }
    }
    // Also when every row that is left has an answer.
    if let Some(d) = &filled.doubt {
        open += 1;
        person("The review sheet".into(), String::new(), Answer::NotChecked(format!("{d}.")));
    }
    // What the review asked for, and who has done it.
    let closed = by_word.len();
    let mut acted = None;
    if let Some(f) = &actions {
        let table = crate::table::read(f, &["action", "owner", "state", "closed by"], &["action", "owner", "state", "closed by"])?;
        for row in &table.rows {
            let (action, owner, by) = (table.get(row, "action"), table.get(row, "owner"), table.get(row, "closed by"));
            if action.is_empty() {
                return Err(format!("{f}: a row has no Action"));
            }
            let what = format!("Action: {action}");
            match (table.get(row, "state").to_lowercase().as_str(), by) {
                ("open", _) => person(what, String::new(), Answer::NotChecked(if owner.is_empty() { "It is open, and nobody owns it.".into() } else { format!("It is open, with {owner}.") })),
                ("closed", "") => person(what, String::new(), Answer::NotChecked("It is closed, with no name under Closed by.".into())),
                ("closed", by) => by_word.push(format!("{what}: closed by {by}")),
                (s, _) => return Err(format!("{f}: {action}: State is open or closed, not \"{s}\"")),
            }
        }
        acted = Some(crate::cmd::source(f, &table.bytes));
    }
    let mut r = Report {
        title: format!("{}: schematic review", l.name),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{checks} checks by Voltage, {} points for a person: {} closed, {open} open.", filled.rows.len(), closed),
        places: vec!["By".into()],
        limits: verdicts.len(),
        verdicts,
        by_word,
        parts: vec![Part::Head("What the ERC of Voltage does not check".into()), Part::List(not.iter().cloned().collect())],
        sources: l.files.iter().map(|(n, b)| Source { name: n.clone(), sha256: quarter_report::sha256(b) }).collect(),
        last_word: "A point that a person closed was not checked by Voltage. Whether the schematic is released is the engineer's decision.".into(),
        ..Report::default()
    };
    r.sources.extend(acted);
    // The first figures of its sum are enough to tell one version from another, and can be typed.
    let version = &about[..12];
    let mut signed = String::new();
    if let Some(f) = &sign {
        let text = quarter_report::read_text(f, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{f} was not opened: {e}"))?;
        quarter_report::sign::put(&mut r, f, &text, "Voltage")?;
        let mut open = |what: String, why: String| r.verdicts.push(Verdict { place: vec!["Sign-off".into()], what, value: None, found: String::new(), least: None, most: None, unit: String::new(), answer: Answer::NotChecked(why) });
        for s in r.sign.iter().flat_map(|s| &s.signers) {
            if s.name.is_empty() || s.date.is_empty() {
                open(s.role.clone(), "No name, or no date.".into());
            }
            signed += &format!("{}: {} {}\n", s.role, s.name, s.date);
        }
        if !text.lines().any(|l| l.trim().to_lowercase().starts_with("statement:") && l.contains(version)) {
            open("the version that is signed".into(), format!("No statement names version {version}, so these names may be for another one."));
        }
        r.limits = r.verdicts.len();
    }
    let mut words = format!("{}\n{}\n{}", r.headline(), r.summary, "\n");
    _ = writeln!(words, "Version of the schematic: {version}");
    words += &signed;
    words += &crate::cmd::points(&r);
    r.by_word.iter().for_each(|w| _ = writeln!(words, "[by word]     {w}"));
    _ = writeln!(words, "The ERC of Voltage does not check: {}.", some(&not.iter().cloned().collect::<Vec<_>>()));
    words += &match (&sheet, new, open) {
        (None, ..) => "Name a sheet to answer the points: --sheet review.csv. It is written when it is not there.\n".to_string(),
        (Some(p), true, _) => format!("Written: {}. Fill in Answer (ok, not ok, n/a) and By, save it as CSV, and run this again.\n", p.display()),
        (Some(p), _, 0) => format!("No point is open in {}.\n", p.display()),
        (Some(p), _, n) => format!("{n} still open in {}.\n", p.display()),
    };
    let rows: Vec<_> = r.verdicts.iter().map(|v| json!({"by": v.place[0], "point": v.what, "verdict": v.answer.word(), "found": v.found, "why": v.answer.why()})).collect();
    let json = json!({"schematic": l.name, "version": about, "headline": r.headline(), "exit_code": r.exit_code(), "open": open, "points": rows, "closed_by_a_person": r.by_word, "erc_does_not_check": not});
    opts.end(&r, &words, &json)
}
