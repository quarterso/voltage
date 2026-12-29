//! `voltage conform REQUIREMENTS.csv FOLDER`: a product held against its specification, requirement by requirement. The folder
//! holds the captures and the limits, and a limit names the requirement it checks: `CH1 mean 3.2..3.4 V [PWR-001]`.
//!
//! A requirement passes only when every result that names it passes. One without a result is not checked, and then the whole is
//! not checked either. That a limit says the same as its requirement is for a person to read: they stand side by side.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::PathBuf;

use quarter_report::{Answer, Cell, Part, Report, Source, Table, Verdict};
use serde_json::json;

use crate::{bench, bench_out};

pub const USAGE: &str = "usage: voltage conform REQUIREMENTS.csv FOLDER [--limits FILE] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         holds a product against its specification: REQUIREMENTS.csv has the columns ID and Requirement, FOLDER the captures of one product with limits.txt, where a limit names its requirement at the end: CH1 mean 3.2..3.4 V [PWR-001]. Every requirement with the results that show it; exit codes: 0 every requirement passed, 2 could not run, 3 one failed, 5 one has no result or was not checked";

#[derive(Debug, Clone, PartialEq)]
pub struct Requirement {
    pub id: String,
    pub text: String,
    /// What is wrong with its row, when a comma inside a number may have moved its cells.
    pub torn: Option<String>,
}

/// The list: ID and Requirement. The second are the columns that nobody reads here.
pub fn requirements(text: &str) -> Result<(Vec<Requirement>, Vec<String>), String> {
    let rows = crate::csv::read_text(text);
    let head = rows.first().ok_or("it is empty")?;
    let col = |names: &[&str]| -> Result<Option<usize>, String> {
        let all: Vec<usize> = head.iter().enumerate().filter(|(_, h)| names.iter().any(|n| h.trim().eq_ignore_ascii_case(n))).map(|h| h.0).collect();
        if all.len() > 1 { Err(format!("it has {} columns for {}", all.len(), names[0])) } else { Ok(all.first().copied()) }
    };
    let (Some(id), Some(what)) = (col(&["ID"])?, col(&["Requirement", "Text"])?) else { return Err("its first line needs the columns ID and Requirement".into()) };
    if !quarter_report::ends_its_line(text) {
        return Err("its last line has no line break, as in a file that was cut off. If it is whole, add an empty line at its end".into());
    }
    let unread = head.iter().enumerate().filter(|(i, h)| *i != id && *i != what && !h.trim().is_empty()).map(|(_, h)| h.trim().to_string()).collect();
    let wide = crate::csv::width(head);
    let kind = crate::csv::Last::of(Some(head.as_slice()), wide, &rows[1..]);
    let mut out: Vec<Requirement> = vec![];
    for (i, r) in rows.iter().enumerate().skip(1).filter(|(_, r)| r.iter().any(|c| !c.trim().is_empty())) {
        let cell = |c: usize| r.get(c).map_or("", |c| c.trim());
        if !quarter_report::record::requirement_ok(cell(id)) {
            return Err(format!("row {} has the ID \"{}\". An ID has letters, digits, . _ and - only, such as PWR-001", i + 1, cell(id)));
        }
        if out.iter().any(|o| o.id.eq_ignore_ascii_case(cell(id))) {
            return Err(format!("the ID {} stands in it twice", cell(id)));
        }
        // The words behind a comma in the last column are the rest of the sentence.
        let further = r.iter().skip(wide).filter(|_| what + 1 == wide).map(|c| c.trim()).filter(|c| !c.is_empty());
        let text = std::iter::once(cell(what)).chain(further).collect::<Vec<_>>().join(", ");
        // "The rail is 3" with "3 V" in the next column is one number, whatever stands behind it, when the row has a cell too many.
        let digit = |c: char| c.is_ascii_digit();
        let cut = what + 1 < wide && crate::csv::width(r) > wide && cell(what).ends_with(digit) && cell(what + 1).starts_with(digit);
        let torn = crate::csv::torn_under(head, r, &kind).or_else(|| cut.then(|| crate::csv::too_wide(r, wide)));
        out.push(Requirement { id: cell(id).into(), text, torn });
    }
    if out.is_empty() { Err("it has a header and no requirement".into()) } else { Ok((out, unread)) }
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (Some(list), Some(folder)) = (args.next().filter(|a| !a.starts_with("--")), args.next().filter(|a| !a.starts_with("--"))) else { return Err(USAGE.into()) };
    let (mut opts, mut limits) = (crate::cmd::Opts::default(), None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--limits" => limits = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            _ if opts.take(&a, &mut args)? => {}
            _ => return Err(USAGE.into()),
        }
    }
    let bytes = quarter_report::read_file(&list, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{list} was not opened: {e}"))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| format!("{list} is not a UTF-8 file"))?;
    let (wanted, unread) = requirements(text).map_err(|e| format!("{list} was not read: {e}"))?;
    let whole = std::path::absolute(&folder).unwrap_or_else(|_| folder.clone().into());
    if !whole.is_dir() {
        return Err(format!("{folder} is not a folder"));
    }
    let (name, held) = match &limits {
        Some(f) => (f.display().to_string(), quarter_report::read_text(f, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{} was not opened: {e}", f.display()))?),
        None => (bench::LIMITS.to_string(), bench::read_limits(&whole)?),
    };
    bench::last_limit_open(&held).map_err(|e| format!("{name}: {e}"))?;
    let ask = bench::limits(&held).map_err(|e| format!("{name} has errors, so nothing was checked:\n{e}"))?;
    let b = bench::bench(&whole, ask)?;
    let shown = bench_out::verdicts(&b);
    // One product, one answer: captures of two boards would let one stand in for the other.
    let boards = bench_out::several_boards(&b, &whole).map(|w| w.split(". One handover").next().unwrap_or_default().trim_end_matches('.').to_string());
    let names = |v: &bench::Verdict| b.limits.all[v.limit].requirement.iter().flat_map(|r| r.split(',').map(String::from).collect::<Vec<_>>()).collect::<Vec<_>>();
    let mut verdicts = vec![];
    let mut trace = vec![];
    // What to look at before a result that passed is trusted, once for each requirement and channel.
    let mut notes: Vec<String> = vec![];
    for w in &wanted {
        let mine: Vec<usize> = (0..b.verdicts.len()).filter(|i| names(&b.verdicts[*i]).contains(&w.id)).collect();
        let count = |f: &dyn Fn(&Answer) -> bool| mine.iter().filter(|i| f(&b.verdicts[**i].answer)).count();
        let (failed, open) = (count(&|a| *a == Answer::Crossed), count(&|a| matches!(a, Answer::NotChecked(_))));
        let first = |f: &dyn Fn(&Answer) -> bool| mine.iter().map(|i| &shown[*i].1).find(|v| f(&v.answer));
        let said = |v: &Verdict| format!("{} {} {}", v.place.join(" "), v.what.split(" (").next().unwrap_or_default().to_lowercase(), if v.found.is_empty() { String::new() } else { format!("{} (limit {})", v.found, v.range()) }).trim().to_string();
        let (found, answer) = if mine.is_empty() {
            (String::new(), Answer::NotChecked(format!("No result: no limit in {name} names {}.", w.id)))
        } else if failed > 0 {
            (format!("{failed} of {} results failed, {}", mine.len(), first(&|a| *a == Answer::Crossed).map_or(String::new(), said)), Answer::Crossed)
        } else if open > 0 {
            let why = first(&|a| matches!(a, Answer::NotChecked(_))).map_or(String::new(), |v| format!("{}: {}", said(v), v.answer.why()));
            (String::new(), Answer::NotChecked(format!("{open} of {} results are not checked. {why}", mine.len())))
        } else if let Some(row) = &w.torn {
            (String::new(), Answer::NotChecked(format!("The row {row}. A comma inside a number moves what stands behind it, so its words are not certain.")))
        } else if let Some(why) = &boards {
            (String::new(), Answer::NotChecked(format!("{why}. A specification is held against one product: put each in a folder of its own.")))
        } else if w.text.is_empty() {
            (String::new(), Answer::NotChecked("The list has no words for it, so nobody can say what it asks for.".into()))
        } else {
            (format!("{} passed, {}", if mine.len() == 1 { "1 result".into() } else { format!("{} results", mine.len()) }, mine.iter().map(|i| said(&shown[*i].1)).collect::<Vec<_>>().join("; ")), Answer::Held)
        };
        if mine.is_empty() {
            trace.push(vec![w.id.as_str().into(), w.text.as_str().into(), Cell::Empty, Cell::Empty, Cell::Empty, "Not checked".into()]);
        }
        for i in mine {
            let v = &shown[i].1;
            if let Some(look) = bench_out::look_at(&b, &b.verdicts[i]) {
                let line = format!("{}, {}: {look}", w.id, v.place.first().map_or("", String::as_str));
                if !notes.contains(&line) {
                    notes.push(line);
                }
            }
            trace.push(vec![w.id.as_str().into(), w.text.as_str().into(), b.limits.all[b.verdicts[i].limit].text.trim().into(), v.place.join(" ").trim().into(), v.found.as_str().into(), v.answer.word().into()]);
        }
        verdicts.push(Verdict { place: vec![w.id.clone()], what: if w.text.is_empty() { "(no words)".into() } else { w.text.clone() }, value: None, found, least: None, most: None, unit: String::new(), answer });
    }
    let mut skipped = vec![];
    let known: BTreeSet<&str> = wanted.iter().map(|w| w.id.as_str()).collect();
    let strange: BTreeSet<String> = b.limits.all.iter().flat_map(|l| l.requirement.iter().flat_map(|r| r.split(',')).map(String::from)).filter(|r| !known.contains(r.as_str())).collect();
    for s in strange {
        skipped.push((s, format!("a limit in {name} names it, and the list of requirements does not have it")));
    }
    for (i, v) in b.verdicts.iter().enumerate().filter(|(_, v)| v.answer == Answer::Crossed && names(v).is_empty()) {
        skipped.push((format!("\"{}\"", b.limits.all[v.limit].text.trim()), format!("this limit failed ({} is {}) and names no requirement", shown[i].1.place.join(" "), shown[i].1.found)));
    }
    let bare = b.limits.all.iter().filter(|l| l.requirement.is_none()).count();
    let measured = bench_out::report(&b, "");
    let unit = b.setup.unit.trim();
    let mut sources = vec![Source { name: list.clone(), sha256: quarter_report::sha256(&bytes) }, Source { name: name.clone(), sha256: quarter_report::sha256(held.as_bytes()) }];
    sources.extend(measured.sources);
    let mut parts = vec![Part::Table(Table { title: "Each requirement with its results".into(), head: ["ID", "Requirement", "Limit as written", "File and channel", "Found", "Verdict"].map(String::from).into(), rows: trace })];
    if !notes.is_empty() {
        parts.push(Part::Head("Notes of the captures".into()));
        parts.push(Part::List(notes.clone()));
    }
    let r = Report {
        title: format!("{}: conformance to the specification", if unit.is_empty() { &b.folder } else { unit }),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} requirements, {} with a result.", wanted.len(), wanted.iter().filter(|w| b.verdicts.iter().any(|v| names(v).contains(&w.id))).count()),
        places: vec!["Requirement".into()],
        limits: verdicts.len(),
        verdicts,
        not_read: measured.not_read,
        only_unread: true,
        skipped,
        settings: measured.settings,
        parts,
        how: measured.how,
        sources,
        last_word: "This report holds captures against limits. That each limit says the same as its requirement, and that the captures show the product in the right state, is for the engineer: they stand side by side in the table.".into(),
        ..Report::default()
    };
    let mut words = format!("{}\n{}\n{}", r.headline(), r.summary, crate::cmd::points(&r));
    r.not_read.iter().for_each(|n| _ = writeln!(words, "[not checked] Not read: {n}"));
    r.skipped.iter().for_each(|(w, y)| _ = writeln!(words, "[not checked] {w}: {y}."));
    notes.iter().for_each(|n| _ = writeln!(words, "[note]        {n}"));
    if bare > 0 {
        _ = writeln!(words, "{bare} limits name no requirement. They are in voltage bench, and not here.");
    }
    if !unread.is_empty() {
        _ = writeln!(words, "Columns of the list that were not read: {}.", unread.join(", "));
    }
    words += "That a limit says the same as its requirement is for you to read.\n";
    let rows: Vec<_> = r.verdicts.iter().map(|v| json!({"id": v.place[0], "requirement": v.what, "verdict": v.answer.word(), "found": v.found, "why": v.answer.why()})).collect();
    let json = json!({"unit": unit, "headline": r.headline(), "exit_code": r.exit_code(), "requirements": rows, "not_read": r.not_read, "left_out": r.skipped.iter().map(|s| json!({"what": s.0, "why": s.1})).collect::<Vec<_>>(), "columns_not_read": unread, "notes": notes});
    opts.end(&r, &words, &json)
}
