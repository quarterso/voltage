//! `voltage corners cold=FOLDER hot=FOLDER --limits limits.txt` (row 126): margining. The captures of each corner are
//! measured as `voltage bench` measures them, and each limit is judged over all corners, with the smallest margin and where
//! it is.

use std::collections::BTreeMap;
use std::path::PathBuf;

use quarter_report::limits::Limit;
use quarter_report::{Answer, Report, Source, Verdict};
use serde_json::json;

pub const USAGE: &str = "usage: voltage corners NAME=FOLDER NAME=FOLDER... --limits limits.txt [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         voltage and timing margining: one folder of captures for each corner, such as cold=, room= and hot=, checked against the same limits, as bench checks them. A limit passes when it passes in every corner; the smallest margin and its corner are said; exit codes: 0 all passed, 2 could not run, 3 a limit failed in a corner, 5 something not checked";

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut corners, mut opts, mut list) = (vec![], crate::cmd::Opts::default(), None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--limits" => list = Some(crate::cmd::next(&a, &mut args)?),
            _ if opts.take(&a, &mut args)? => {}
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ => {
                let (name, folder) = a.split_once('=').ok_or(USAGE)?;
                if name.is_empty() || corners.iter().any(|c: &(String, PathBuf)| c.0 == name) {
                    return Err(format!("each corner needs a name of its own, and {name} is not one"));
                }
                let folder = quarter_report::place::real(folder).map_err(|e| format!("{folder} was not opened: {e}"))?;
                if corners.iter().any(|c| c.1 == folder) {
                    return Err(format!("the corner {name} has the folder of a different corner"));
                }
                corners.push((name.to_string(), folder));
            }
        }
    }
    let Some(list) = list else { return Err(USAGE.into()) };
    if corners.len() < 2 {
        return Err("margining needs two corners or more".into());
    }
    let text = quarter_report::read_text(&list, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{list} was not opened: {e}"))?;
    crate::bench::last_limit_open(&text).map_err(|e| format!("{list}: {e}"))?;
    let count = crate::bench::limits(&text).map_err(|e| format!("{list}: {e}"))?.limits.all.len();
    if count == 0 {
        return Err(format!("{list} has no limit"));
    }
    let mut benches = vec![];
    let mut sources = vec![Source { name: list.clone(), sha256: quarter_report::sha256(text.as_bytes()) }];
    let mut skipped: Vec<(String, String)> = vec![];
    // The corner in which a capture was first seen: one file in two corners was measured once.
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for (name, folder) in &corners {
        let b = crate::bench::bench(folder, crate::bench::limits(&text)?).map_err(|e| format!("{name}: {e}"))?;
        for f in &b.files {
            if let Some(why) = f.refused.as_ref().or(f.cut.as_ref()) {
                skipped.push((format!("{name}: {}", f.name), why.clone()));
            }
            if !f.sha256.is_empty() {
                sources.push(Source { name: format!("{name}: {}", f.name), sha256: f.sha256.clone() });
                if let Some(first) = seen.insert(f.sha256.clone(), name.clone()).filter(|first| first != name) {
                    skipped.push((format!("{name}: {}", f.name), format!("it is the same file as one of the corner {first}")));
                }
            }
        }
        for n in b.unnamed() {
            skipped.push((format!("{name}: {n}"), "it may be a capture and is not named .csv".into()));
        }
        benches.push((name.as_str(), b));
    }
    let mut verdicts = vec![];
    let mut table = vec![];
    // The limits of the list, and after them those that a rails.txt adds in a corner.
    let mut keys: Vec<(String, &str, String)> = vec![];
    for (_, b) in &benches {
        for l in &b.limits.all {
            let key = (l.text.clone(), l.what, l.of.clone());
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    for key in &keys {
        let same = |l: &Limit| l.text == key.0 && l.what == key.1 && l.of == key.2;
        let typed = benches[0].1.limits.all.iter().take(count).any(|l| same(l));
        let (mut found, mut failed, mut open) = (vec![], vec![], vec![]);
        // Amount, its words, corner.
        let mut least: Option<(f64, String, &str)> = None;
        for (name, b) in &benches {
            let here: Vec<_> = b.verdicts.iter().filter(|v| b.limits.all.get(v.limit).is_some_and(|l| same(l))).collect();
            if here.is_empty() {
                open.push(format!("{name}: nothing was measured"));
            }
            for v in here {
                let limit = &b.limits.all[v.limit];
                match &v.answer {
                    Answer::Crossed => failed.push(*name),
                    Answer::NotChecked(why) => open.push(format!("{name}: {}", why.trim_end_matches('.'))),
                    Answer::Held => {}
                }
                found.push(format!("{name} {}", if v.found.is_empty() { "no value" } else { v.found.as_str() }));
                let judged = Verdict { place: vec![], what: String::new(), value: v.value, found: String::new(), least: limit.least, most: limit.most, unit: limit.unit.clone(), answer: v.answer.clone() };
                if let Some(m) = judged.margin() {
                    if least.as_ref().map_or(true, |l| m.amount < l.0) {
                        least = Some((m.amount, judged.margin_text(), *name));
                    }
                }
            }
        }
        let answer = if !failed.is_empty() {
            Answer::Crossed
        } else if !open.is_empty() {
            Answer::NotChecked(format!("{}.", open.join("; ")))
        } else {
            Answer::Held
        };
        let smallest = least.map_or(String::new(), |l| format!("; smallest margin at {}: {}", l.2, l.1));
        table.push(json!({"limit": key.0, "of": key.2, "verdict": answer.word(), "corners": found, "failed_in": failed, "why": answer.why()}));
        let what = if typed { "in every corner".to_string() } else { format!("{} {}, in every corner", key.1, key.2) };
        verdicts.push(Verdict { place: vec![key.0.clone()], what, value: None, found: format!("{}{smallest}", found.join("; ")), least: None, most: None, unit: String::new(), answer });
    }
    let names = corners.iter().map(|c| c.0.as_str()).collect::<Vec<_>>().join(", ");
    // One list for every corner, so one decision rule.
    let rule = benches[0].1.rule;
    let r = Report {
        title: "Margins over corners".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} limits over the corners {names}.", keys.len()),
        places: vec!["Limit".into()],
        limits: verdicts.len(),
        verdicts,
        skipped,
        how: vec![rule.says().into()],
        sources,
        last_word: "A corner is the folder that you name for it. The temperature and supply at which its captures were taken are not in the files. The power budget of a rails.txt in a corner folder is judged with the limits.".into(),
        ..Report::default()
    };
    let mut words = format!("{}\n{}\n{}", r.headline(), r.summary, crate::cmd::points(&r));
    for (what, why) in &r.skipped {
        words += &format!("[not checked] {what}: {why}.\n");
    }
    let json = json!({"headline": r.headline(), "exit_code": r.exit_code(), "rule": rule.word(), "limits": table, "not_checked": r.skipped});
    opts.end(&r, &words, &json)
}
