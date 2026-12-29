//! `voltage bring SCHEMATIC --measured FILE.csv`: the voltages at rest that were worked out from a schematic, beside those that
//! somebody measured on the board. `--sheet FILE.csv` writes the table to fill in at the bench.
//!
//! A net agrees when the measured value lies within the tolerance around the one that was worked out, and further from the
//! edge than the error of the meter. Without a tolerance nothing is judged: how much a net may differ is the engineer's to say.

use std::collections::BTreeSet;

use quarter_report::limits::hold;
use quarter_report::{Answer, Cell, Part, Report, Table, Verdict};
use serde_json::json;

use crate::bring::Said;
use crate::lab;
use crate::units::exact_enough;

pub const HEAD: &str = "Net,Worked out (V),Measured (V),Meter ±\n";

/// How far a net may be from what was worked out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tol {
    Percent(f64),
    Volts(f64),
}

pub fn tolerance(text: &str) -> Result<Tol, String> {
    let t = text.trim().trim_start_matches(['±', '+', '-', '/']).trim();
    let bad = || format!("\"{text}\" is not a tolerance. Write it as \"5 %\" or \"50 mV\"");
    if let Some(p) = t.strip_suffix('%') {
        return p.trim().parse::<f64>().ok().filter(|v| *v > 0. && *v < 100.).map(Tol::Percent).ok_or_else(bad);
    }
    (lab::unit_name(t) == Some("V")).then(|| lab::number(t)).flatten().filter(|v| *v > 0. && v.is_finite()).map(Tol::Volts).ok_or_else(bad)
}

pub struct Compared {
    /// One for each row, and behind them one for each net that has none.
    pub verdicts: Vec<Verdict>,
    /// Net, worked out, measured, note. One for each verdict.
    pub rows: Vec<(String, Option<f64>, Option<f64>, String)>,
    pub not_measured: Vec<String>,
    /// Those of them that are supplies. Their voltage is given, so without a row they are named and are no fault.
    pub given: Vec<String>,
    pub notes: Vec<String>,
}

/// The table to fill in: every net that has a voltage, by its name.
pub fn sheet(said: &Said) -> String {
    let q = |n: &str| if n.contains([',', '"', ';']) { format!("\"{}\"", n.replace('"', "\"\"")) } else { n.to_string() };
    said.nets.iter().fold(HEAD.to_string(), |s, (n, v)| s + &format!("{},{},,\n", q(n), (v * 1e6).round() / 1e6))
}

/// "/SDA" and "SDA" are one net of the first sheet.
fn plain(n: &str) -> String {
    n.trim().trim_start_matches('/').to_lowercase()
}

pub fn compare(said: &Said, text: &str, tol: Option<Tol>) -> Result<Compared, String> {
    let rows = crate::csv::read_table(text);
    let is = |c: &str, names: &[&str]| { let l = c.trim().to_lowercase(); let l = l.split(['(', '±']).next().unwrap_or("").trim().to_string(); names.contains(&l.as_str()) };
    let head = rows.iter().position(|r| r.iter().any(|c| is(c, &["net", "node"])) && r.iter().any(|c| is(c, &["measured"]))).ok_or("it has no header with the columns Net and Measured (V)")?;
    let col = |names: &[&str]| -> Result<Option<usize>, String> {
        let all: Vec<usize> = rows[head].iter().enumerate().filter(|(_, c)| is(c, names)).map(|(i, _)| i).collect();
        if all.len() > 1 { Err(format!("it has {} columns called {}", all.len(), names[0])) } else { Ok(all.first().copied()) }
    };
    let (net, measured, meter) = (col(&["net", "node"])?.unwrap_or(0), col(&["measured"])?.unwrap_or(0), col(&["meter"])?);
    let unit = rows[head][measured].split_once('(').and_then(|x| x.1.split_once(')')).map(|x| x.0.trim().to_string());
    if let Some(u) = &unit {
        if lab::unit_name(&format!("1 {u}")) != Some("V") {
            return Err(format!("its column of measured values is in {u}, not in volts"));
        }
    }
    let mut out = Compared { verdicts: vec![], rows: vec![], not_measured: vec![], given: vec![], notes: vec![] };
    let mut seen = BTreeSet::new();
    let mut bare = 0;
    let filled: Vec<&Vec<String>> = rows[head + 1..].iter().filter(|r| r.iter().any(|c| !c.trim().is_empty())).collect();
    let kind = crate::csv::Last::of(Some(rows[head].as_slice()), crate::csv::width(&rows[head]), &rows[head + 1..]);
    // Half a number is a number too.
    let cut = !quarter_report::ends_its_line(text);
    for (at, r) in filled.iter().enumerate() {
        let cell = |i: usize| r.get(i).map_or("", |c| c.trim());
        let name = cell(net).to_string();
        let found: Vec<&(String, f64)> = said.nets.iter().filter(|n| plain(&n.0) == plain(&name)).collect();
        let worked = if let [one] = found[..] { Some(one.1) } else { None };
        let mut value = None;
        let mut limits = (None, None);
        let mut note = String::new();
        let answer = (|| {
            let no = |why: String| Answer::NotChecked(why);
            if name.is_empty() {
                return no("The row has no name of a net.".into());
            }
            if cut && at + 1 == filled.len() {
                return no("The last row has no line break, as in a file that was cut off. If the table is whole, add an empty line at its end.".into());
            }
            if let Some(row) = crate::csv::torn_under(&rows[head], r, &kind) {
                return no(format!("The row {row}. {}", crate::csv::TORN));
            }
            if ["0", "gnd", "ground"].contains(&plain(&name).as_str()) {
                return no("It is the net that every voltage is measured against.".into());
            }
            let Some(want) = worked else {
                return no(if found.len() > 1 {
                    "The schematic has several nets of this name.".into()
                } else if let Some(m) = said.missing.iter().find(|m| m.nets.values().any(|n| plain(n.trim_start_matches("net ")) == plain(&name))) {
                    m.why.clone()
                } else if said.unknown.iter().any(|u| plain(u) == plain(&name)) {
                    "Its name gives no voltage. Enter it with --volts.".into()
                } else {
                    "The schematic has no net of this name that was worked out.".into()
                });
            };
            if let Some(Tol::Percent(p)) = tol {
                limits = (Some(want - want.abs() * p / 100.), Some(want + want.abs() * p / 100.));
            } else if let Some(Tol::Volts(d)) = tol {
                limits = (Some(want - d), Some(want + d));
            }
            let text = cell(measured);
            if text.is_empty() {
                return no("It was not measured: the cell is empty.".into());
            }
            // "3.28" under Measured (V), or "3280 mV" in a column without a unit.
            let whole = match (lab::unit_name(text), &unit) {
                (Some("V"), _) => text.to_string(),
                (Some(u), _) => return no(format!("{text} is in {u}, not in volts.")),
                (None, Some(_)) if text.replace(',', ".").parse::<f64>().is_err() => return no(format!("{text} is not a number.")),
                (None, Some(u)) => format!("{text} {u}"),
                (None, None) => return no("It has no unit, neither in the cell nor in the header. Name the column Measured (V).".into()),
            };
            let Some(v) = lab::number(&whole).filter(|v| v.is_finite()) else { return no(format!("{text} is not a number.")) };
            value = Some(v);
            let doubt = match meter.map(cell).filter(|m| !m.is_empty()) {
                None => {
                    bare += 1;
                    0.
                }
                Some(m) => match lab::plus_minus(m, &whole).filter(|d| d.is_finite() && *d >= 0.) {
                    Some(d) => d,
                    None => return no(format!("The error of the meter, \"{m}\", is not understood. Write it as 0.5 % + 2 counts, or 10 mV.")),
                },
            };
            if said.supplies.iter().any(|s| plain(&s.0) == plain(&name)) {
                note = "A supply: its voltage is from its name or from --volts, not worked out.".into();
            }
            match tol {
                None => no("How far it may be off was not given. Add --tol \"5 %\" or --tol \"50 mV\".".into()),
                // 5 % of nothing is nothing, and no board measures exactly that.
                Some(Tol::Percent(_)) if want.abs() < 1e-3 => no("A part of 0 V is no tolerance. Give one in volts, such as --tol \"50 mV\".".into()),
                Some(_) => hold(v, doubt, limits.0, limits.1, "The error of the meter reaches over the limit."),
            }
        })();
        if !seen.insert(plain(&name)) {
            note = format!("{note} It stands in the table more than once.").trim().into();
        }
        out.rows.push((name.clone(), worked, value, note));
        let limits = if worked.is_some_and(|w| w.abs() < 1e-3) && matches!(tol, Some(Tol::Percent(_))) { (None, None) } else { limits };
        out.verdicts.push(Verdict { place: vec![name], what: "Voltage at rest".into(), value, found: value.map_or(String::new(), |v| exact_enough(v, "V")), least: limits.0, most: limits.1, unit: "V".into(), answer });
    }
    if out.verdicts.is_empty() {
        return Err("it has a header and no row".into());
    }
    out.not_measured = said.nets.iter().filter(|n| !seen.contains(&plain(&n.0)) && !said.ours.contains(&n.0)).map(|n| n.0.clone()).collect();
    if bare > 0 {
        out.notes.push(format!("{bare} value{} without the error of the meter: it is not counted, so a value just inside the tolerance may be outside. Add a column Meter ±.", if bare == 1 { "" } else { "s" }));
    }
    // A voltage that was worked out and that nobody measured is no net that agrees. That of a supply was given, not worked out.
    let (given, without): (Vec<String>, Vec<String>) = out.not_measured.iter().cloned().partition(|n| said.supplies.iter().any(|s| plain(&s.0) == plain(n)));
    let mut open: Vec<(String, String)> = without.into_iter().map(|n| (n, "It has no row in the table, so it was not measured.".to_string())).collect();
    // Nor is one that could not be worked out. One without a name of its own cannot stand in a table.
    let known: BTreeSet<String> = out.not_measured.iter().map(|n| plain(n)).chain(said.supplies.iter().map(|s| plain(&s.0))).chain(["0", "gnd", "ground"].map(String::from)).collect();
    let lost = said.unknown.iter().map(|n| (n.as_str(), "Its name gives no voltage. Enter it with --volts.")).chain(said.missing.iter().flat_map(|m| m.nets.values().filter_map(|n| n.strip_prefix("net ")).map(move |n| (n, m.why.as_str()))));
    for (n, why) in lost.filter(|(n, _)| !known.contains(&plain(n))) {
        if seen.insert(plain(n)) {
            out.not_measured.push(n.to_string());
            open.push((n.to_string(), format!("{}. It has no row in the table.", why.trim_end_matches('.'))));
        }
    }
    for (n, why) in open {
        let worked = said.nets.iter().find(|x| x.0 == n).map(|x| x.1);
        out.rows.push((n.clone(), worked, None, String::new()));
        out.verdicts.push(Verdict { place: vec![n], what: "Voltage at rest".into(), value: None, found: String::new(), least: None, most: None, unit: "V".into(), answer: Answer::NotChecked(why) });
    }
    if !given.is_empty() {
        out.notes.push(format!("Not in the table, so not compared: {}. The voltage of a supply is given, not worked out.", given.join(", ")));
    }
    out.given = given;
    if !said.left.is_empty() {
        out.notes.push(format!("Not in the simulation: {}. What they draw at rest is not in the voltages that were worked out.", said.left.iter().map(|l| l.0.as_str()).collect::<Vec<_>>().join(", ")));
    }
    Ok(out)
}

impl Compared {
    pub fn report(&self, title: &str, file: &str, bytes: &[u8], company: &str) -> Report {
        let mut r = Report {
            title: format!("{title}: voltages at rest, worked out and measured"),
            company: company.into(),
            made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
            date: quarter_report::today(),
            summary: self.summary(),
            places: vec!["Net".into()],
            verdicts: self.verdicts.clone(),
            margins: true,
            limits: self.verdicts.len(),
            how: vec!["The voltages at rest come from the schematic: resistors, sources, diodes and transistors as the simulator knows them. A net agrees when the measured value is within the tolerance, by more than the error of the meter. A net that has no row in the table is Not checked, also one whose voltage could not be worked out. A supply without a row is only named: its voltage is given.".into()],
            uncompared: if self.given.is_empty() { vec![] } else { vec![format!("Not compared: {}. The voltage of a supply is given, not worked out, and the table has no row for it.", self.given.join(", "))] },
            sources: vec![quarter_report::Source { name: file.into(), sha256: quarter_report::sha256(bytes) }],
            last_word: "This report compares a calculation with a measurement. Whether the board is right is the engineer's decision.".into(),
            ..Report::default()
        };
        let volts = |v: Option<f64>| v.map_or(Cell::Empty, |v| Cell::Text(exact_enough(v, "V")));
        r.parts.push(Part::Table(Table {
            title: "Worked out beside measured".into(),
            head: ["Net", "Worked out", "Measured", "Difference", "Note"].map(String::from).into(),
            rows: self.rows.iter().map(|(n, w, m, note)| vec![n.as_str().into(), volts(*w), volts(*m), volts(w.zip(*m).map(|(w, m)| m - w)), note.as_str().into()]).collect(),
        }));
        if !self.notes.is_empty() {
            r.parts.push(Part::List(self.notes.clone()));
        }
        r
    }

    fn summary(&self) -> String {
        format!("{} of {} nets measured.", self.rows.iter().filter(|r| r.2.is_some()).count(), self.rows.len() + self.given.len())
    }

    pub fn words(&self, r: &Report) -> String {
        let mut s = format!("{}\n{}\n", r.headline(), r.summary);
        for (n, w, m, note) in &self.rows {
            if let (Some(w), Some(m)) = (w, m) {
                s += format!("{n}: worked out {}, measured {}, difference {}. {note}", exact_enough(*w, "V"), exact_enough(*m, "V"), exact_enough(m - w, "V")).trim_end();
                s += "\n";
            }
        }
        s += &crate::cmd::lines(r);
        self.notes.iter().for_each(|n| s += &format!("{n}\n"));
        s
    }

    pub fn json(&self, r: &Report) -> serde_json::Value {
        json!({"made_by": r.made_by, "headline": r.headline(), "exit_code": r.exit_code(), "nets": self.rows.iter().zip(&self.verdicts).map(|((n, w, m, note), v)| json!({"net": n, "worked_out": w, "measured": m, "least": v.least, "most": v.most, "verdict": v.answer.word(), "why": v.answer.why(), "note": note})).collect::<Vec<_>>(), "not_measured": self.not_measured, "notes": self.notes})
    }
}
