//! `voltage testplan REQUIREMENTS.csv PLAN.csv` (row 125): the validation test plan, held against the specification before
//! anybody measures. Every requirement has a test, every test has its method, its equipment, its limit and what a fail means,
//! and the equipment is good enough for the limit. The plan goes out as a page with room for the results and the signatures.

use std::collections::BTreeSet;

use quarter_report::{Answer, Part, Report, Sign, Signer, Table};

use crate::cmd::verdict;
use crate::value::parse_eng;

pub const USAGE: &str = "usage: voltage testplan REQUIREMENTS.csv PLAN.csv [--ratio 4] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks a validation test plan against its requirements and writes it as a page to fill in and sign. REQUIREMENTS.csv: ID,Requirement. PLAN.csv: Test,Requirement,Method,Equipment,Condition,Limit,Accuracy,Fail means. Limit is <= 50 mV, >= 85 %, 3.2..3.4 V, or observe: and what has to be seen; Accuracy is how far the equipment may be off, in the unit of the limit, such as 5 mV; Fail means is no-go or conditions. With --ratio the room between two limits has to be that many times the accuracy to both sides, and a single limit that many times the accuracy; without it, 4; exit codes: 0 the plan is whole, 2 could not run, 3 a requirement has no test, a test names an unknown one, or the equipment is not good enough, 5 something of a test is missing";

/// What a test is held against.
#[derive(Debug, Clone, PartialEq)]
pub enum Limit {
    /// The least and the most, in the plain unit, and that unit as it is written.
    Number(Option<f64>, Option<f64>, String),
    See(String),
}

/// "3.2 mV" as the number that stands there, its prefix and unit as written. Of "52,5 mV" and "1 000 mV" only the beginning would be
/// read, so they are none. "3000 1/min" is a number and its unit.
fn split(s: &str) -> Option<(f64, String)> {
    let s = s.trim();
    let at = s.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))).unwrap_or(s.len());
    let unit = s[at..].trim();
    let reciprocal = unit.strip_prefix("1/").is_some_and(|u| u.starts_with(char::is_alphabetic));
    if !reciprocal && unit.starts_with(|c: char| c.is_ascii_digit() || matches!(c, ',' | '\'' | '’')) {
        return None;
    }
    Some((s[..at].parse::<f64>().ok().filter(|v| v.is_finite())?, unit.to_string()))
}

/// A number with its unit, in the plain unit: (0.05, "V") of "50 mV".
pub(crate) fn amount(s: &str) -> Option<(f64, String)> {
    let (n, unit) = split(s)?;
    for plain in ["V", "A", "W", "Hz", "s", "ohm", "Ω", "F", "H"] {
        if let Some(prefix) = unit.strip_suffix(plain) {
            // A letter in front that is no prefix makes another unit: "mAs" is none of these.
            let times = match prefix {
                "" => 1.,
                "p" => 1e-12,
                "n" => 1e-9,
                "u" | "µ" | "μ" => 1e-6,
                "m" => 1e-3,
                "k" => 1e3,
                "M" => 1e6,
                "G" => 1e9,
                _ => continue,
            };
            return Some((n * times, plain.into()));
        }
    }
    Some((n, unit))
}

/// How far the equipment may be off: "5 mV", and "±5 mV" as a data sheet writes it.
pub(crate) fn accuracy(s: &str) -> Option<(f64, String)> {
    let s = s.trim();
    amount(["±", "+/-", "+-"].iter().find_map(|sign| s.strip_prefix(*sign)).unwrap_or(s))
}

pub fn limit(s: &str) -> Result<Limit, String> {
    let s = s.trim().replace('≤', "<=").replace('≥', ">=");
    let bad = || format!("\"{s}\" is no limit. Write <= 50 mV, >= 85 %, 3.2..3.4 V, with a decimal point and no comma, or observe: and what has to be seen");
    if let Some(words) = s.strip_prefix("observe:") {
        return if words.trim().is_empty() { Err(bad()) } else { Ok(Limit::See(words.trim().into())) };
    }
    if let Some(rest) = s.strip_prefix("<=") {
        let (v, unit) = amount(rest).ok_or_else(bad)?;
        return Ok(Limit::Number(None, Some(v), unit));
    }
    if let Some(rest) = s.strip_prefix(">=") {
        let (v, unit) = amount(rest).ok_or_else(bad)?;
        return Ok(Limit::Number(Some(v), None, unit));
    }
    let (a, b) = s.split_once("..").ok_or_else(bad)?;
    // "3200..3400 mV": the unit behind the second is the unit of both.
    let written = split(b).ok_or_else(bad)?.1;
    let first = match split(a).ok_or_else(bad)? {
        (_, u) if u.is_empty() => format!("{} {written}", a.trim()),
        _ => a.to_string(),
    };
    let ((lo, u1), (hi, u2)) = (amount(&first).ok_or_else(bad)?, amount(b).ok_or_else(bad)?);
    if u1 != u2 || lo >= hi {
        return Err(bad());
    }
    Ok(Limit::Number(Some(lo), Some(hi), u1))
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--ratio"])?;
    let [list, plan] = files.as_slice() else { return Err(USAGE.into()) };
    let ratio = own.get("--ratio").map_or(Some(4.), |v| parse_eng(v)).filter(|v| *v >= 1.).ok_or("--ratio is a number of 1 or more")?;
    let text = quarter_report::read_text(list, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{list} was not opened: {e}"))?;
    let (wanted, _) = crate::conform::requirements(&text).map_err(|e| format!("{list} was not read: {e}"))?;
    let known = ["test", "requirement", "method", "equipment", "condition", "limit", "accuracy", "fail means"];
    let table = crate::table::read(plan, &known, &known)?;
    let mut verdicts = vec![];
    let mut covered: BTreeSet<String> = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut rows = vec![];
    for row in &table.rows {
        let get = |c: &str| table.get(row, c);
        let test = get("test");
        if test.is_empty() || !seen.insert(test.to_lowercase()) {
            return Err(format!("{plan}: a row has no Test, or {test} has two rows"));
        }
        let ids: Vec<&str> = get("requirement").split([' ', ';']).filter(|s| !s.is_empty()).collect();
        let strange: Vec<&str> = ids.iter().copied().filter(|i| !wanted.iter().any(|w| w.id == *i)).collect();
        let answer = if ids.is_empty() { Answer::NotChecked("It names no requirement, so nobody knows what it shows.".into()) } else if strange.is_empty() { Answer::Held } else { Answer::Crossed };
        verdicts.push(verdict(test, "names its requirement", if strange.is_empty() { ids.join(" ") } else { format!("not in {list}: {}", strange.join(" ")) }, answer));
        let empty: Vec<&str> = ["method", "equipment", "condition"].into_iter().filter(|c| get(c).is_empty()).collect();
        verdicts.push(verdict(test, "has method, equipment and condition", "", if empty.is_empty() { Answer::Held } else { Answer::NotChecked(format!("Empty: {}.", empty.join(", "))) }));
        let means = get("fail means").to_lowercase();
        let answer = match means.as_str() {
            "no-go" | "conditions" => Answer::Held,
            "" => Answer::NotChecked("It does not say what a fail means.".into()),
            s => return Err(format!("{plan}: {test}: Fail means is no-go or conditions, not \"{s}\"")),
        };
        verdicts.push(verdict(test, "says what a fail means", means.clone(), answer));
        let mut accept = String::new();
        let answer = if get("limit").is_empty() {
            (String::new(), Answer::NotChecked("It has no limit.".into()))
        } else {
            match limit(get("limit")).map_err(|e| format!("{plan}: {test}: {e}"))? {
                Limit::See(w) => {
                    accept = w;
                    ("a thing to see, with no number".into(), Answer::Held)
                }
                Limit::Number(least, most, unit) => {
                    let off = match get("accuracy") {
                        "" => None,
                        a => {
                            let (v, u) = accuracy(a).filter(|x| x.0 >= 0.).ok_or_else(|| format!("{plan}: {test}: the accuracy \"{a}\" is no number with a unit. Write it as 5 mV, with a decimal point and no comma"))?;
                            if u != unit {
                                return Err(format!("{plan}: {test}: the accuracy is in \"{u}\" and the limit in \"{unit}\""));
                            }
                            Some(v)
                        }
                    };
                    match off {
                        None => (String::new(), Answer::NotChecked("The accuracy of the equipment is not given.".into())),
                        Some(off) => {
                            // What the meter has to show, so that the true value is inside the limit.
                            let show = |v: f64| quarter_report::exact(v, &unit);
                            accept = match (least, most) {
                                (Some(a), Some(b)) => format!("reads {} to {}", show(a + off), show(b - off)),
                                (Some(a), None) => format!("reads {} or more", show(a + off)),
                                (None, Some(b)) => format!("reads {} or less", show(b - off)),
                                (None, None) => String::new(),
                            };
                            // With one limit there is no room between two, and the size of the limit stands for it.
                            let room = match (least, most) {
                                (Some(a), Some(b)) => (b - a) / 2.,
                                (a, b) => a.or(b).unwrap_or(0.).abs(),
                            };
                            if off == 0. {
                                (String::new(), Answer::NotChecked("The accuracy is 0, and no equipment is without error.".into()))
                            } else if room == 0. {
                                (String::new(), Answer::NotChecked("The limit is 0, so there is nothing to hold the accuracy against.".into()))
                            } else {
                                let is = room / off;
                                (format!("{is:.1} to 1"), if is >= ratio * (1. - 1e-9) { Answer::Held } else { Answer::Crossed })
                            }
                        }
                    }
                }
            }
        };
        verdicts.push(verdict(test, format!("equipment good enough for the limit, {ratio} to 1"), answer.0, answer.1));
        covered.extend(ids.iter().map(|s| s.to_string()));
        let mut cells: Vec<quarter_report::Cell> = known.iter().map(|c| get(c).into()).collect();
        cells.extend([quarter_report::Cell::from(accept), quarter_report::Cell::Empty, quarter_report::Cell::Empty]);
        rows.push(cells);
    }
    for w in &wanted {
        let tests: Vec<&str> = table.rows.iter().filter(|r| table.get(r, "requirement").split([' ', ';']).any(|i| i == w.id)).map(|r| table.get(r, "test")).collect();
        verdicts.push(verdict(&w.id, format!("has a test: {}", w.text), tests.join(", "), if covered.contains(&w.id) { Answer::Held } else { Answer::Crossed }));
    }
    let stops: Vec<&str> = table.rows.iter().filter(|r| table.get(r, "fail means").eq_ignore_ascii_case("no-go")).map(|r| table.get(r, "test")).collect();
    let rule = format!("Go: every test passed. No-go: one of these failed: {}. Go with conditions: only other tests failed, and each has its condition written down. A test that was not done is no pass.", if stops.is_empty() { "(none is marked)".to_string() } else { stops.join(", ") });
    if stops.is_empty() {
        verdicts.push(verdict("Plan", "has a test that stops the release", "", Answer::NotChecked("No test is marked no-go.".into())));
    }
    let head = ["Test", "Requirement", "Method", "Equipment", "Condition", "Limit", "Accuracy", "Fail means", "Accept when", "Result", "Pass or fail"];
    let more: String = rows.iter().map(|r| match (&r[0], &r[8]) {
        (quarter_report::Cell::Text(t), quarter_report::Cell::Text(a)) => format!("{t}: accept when {a}.\n"),
        _ => String::new(),
    }).collect::<String>() + &rule + "\n";
    let r = Report {
        title: "Validation test plan".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} tests for {} requirements.", table.rows.len(), wanted.len()),
        places: vec!["Test or requirement".into()],
        limits: verdicts.len(),
        verdicts,
        parts: vec![Part::Table(Table { title: "The tests, with room for the results".into(), head: head.map(String::from).into(), rows }), Part::Text(rule)],
        sources: vec![crate::cmd::source(list, text.as_bytes()), crate::cmd::source(plan, &table.bytes)],
        last_word: "A pass here says that the plan is whole, and nothing about the product. Whether a test shows what its requirement asks is for the engineer to read.".into(),
        sign: Some(Sign { signers: ["Prepared by", "Checked by", "Approved by"].map(|role| Signer { role: role.into(), ..Signer::default() }).into() }),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &more)
}
