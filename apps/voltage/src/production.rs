//! `voltage production PLAN.csv BOM.csv` (row 142): the test plan of a production line: every part of the board is tested by a step
//! that would see it, every step has its equipment, its limit and its time, the line keeps its pace, and the yield of the units
//! that went through it is held against the target.

use std::collections::{BTreeMap, BTreeSet};

use quarter_report::{Answer, Cell, Part, Report, Sign, Signer, Table, Verdict};

use crate::cmd::verdict;
use crate::rows_b::{needed, positive};
use crate::testplan::{limit, Limit};

pub const USAGE: &str = "usage: voltage production PLAN.csv BOM.csv --takt SECONDS [--results RESULTS.csv --yield PERCENT] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks the test plan of a production line and writes it as a page to sign. PLAN.csv: Step,Kind,Parts,Equipment,Limit,Seconds,Stations. Kind is in-circuit, flying probe, boundary scan or functional, which measure, or inspection, which looks. Parts is what the step would find missing, wrong or badly soldered: R1-R20, C5, or * for all. Limit is <= 50 mV, >= 85 %, 3.2..3.4 V, or observe: and what has to be seen. --takt is the time in which the line has to give one unit. RESULTS.csv: Serial,Step,Result, in the order of time, with pass or fail: the first result of a unit in a step counts for the yield, and a retest does not. The yield passes when the units show it with 95 % confidence; exit codes: 0 whole, 2 could not run, 3 a part is not tested, a step is too slow or the yield is too low, 5 something is missing or too few units";

/// The chance of `k` or more good units of `n` when each is good with the chance `p`.
fn or_more(k: usize, n: usize, p: f64) -> f64 {
    if k == 0 || p >= 1. {
        return 1.;
    }
    if p <= 0. {
        return 0.;
    }
    // Each term from the one before it, as logarithms: a thousand units do not fit into a number otherwise.
    let mut term = n as f64 * (1. - p).ln();
    let mut below = 0.;
    for i in 0..k {
        below += term.exp();
        term += ((n - i) as f64 / (i + 1) as f64).ln() + (p / (1. - p)).ln();
    }
    (1. - below).clamp(0., 1.)
}

/// The least and the most that the yield can be, each with 95 % confidence (Clopper and Pearson).
fn bounds(good: usize, n: usize) -> (f64, f64) {
    let find = |target: f64, k: usize| {
        let (mut a, mut b) = (0., 1.);
        for _ in 0..60 {
            let m = (a + b) / 2.;
            if or_more(k, n, m) < target { a = m } else { b = m }
        }
        (a + b) / 2.
    };
    (if good == 0 { 0. } else { find(0.05, good) }, if good == n { 1. } else { find(0.95, good + 1) })
}

struct Outcome {
    verdicts: Vec<Verdict>,
    rows: Vec<Vec<Cell>>,
}

/// The first result of every unit in every step, held against the target.
fn results(path: &str, t: &crate::table::Table, steps: &[String], target: f64) -> Result<Outcome, String> {
    let mut first: BTreeMap<String, BTreeMap<usize, bool>> = BTreeMap::new();
    for (i, r) in t.rows.iter().enumerate() {
        let get = |c: &str| t.get(r, c);
        let at = format!("{path}: row {}", i + 2);
        let step = steps.iter().position(|s| s.eq_ignore_ascii_case(get("step"))).ok_or_else(|| format!("{at}: the plan has no step \"{}\"", get("step")))?;
        let good = match get("result").to_lowercase().as_str() {
            "pass" => true,
            "fail" => false,
            w => return Err(format!("{at}: Result is pass or fail, not \"{w}\"")),
        };
        if get("serial").is_empty() {
            return Err(format!("{at} has no Serial"));
        }
        first.entry(get("serial").to_lowercase()).or_default().entry(step).or_insert(good);
    }
    // A unit that failed is done; one that passed so far and did not go through every step says nothing yet.
    let bad = first.values().filter(|u| u.values().any(|g| !g)).count();
    let whole = first.values().filter(|u| u.len() == steps.len() && u.values().all(|g| *g)).count();
    let open = first.len() - bad - whole;
    let n = bad + whole;
    let mut verdicts = vec![verdict("Yield", "every unit went through every step", format!("{open} of {} did not", first.len()), if open > 0 { Answer::NotChecked("They passed as far as they came, and are not counted.".into()) } else { Answer::Held })];
    if n > 0 {
        let is = whole as f64 * 100. / n as f64;
        let (low, high) = bounds(whole, n);
        let (low, high) = (low * 100., high * 100.);
        let answer = if low >= target {
            Answer::Held
        } else if high < target {
            Answer::Crossed
        } else {
            Answer::NotChecked(format!("{n} units show only that it is between {low:.1} and {high:.1} %."))
        };
        verdicts.push(Verdict { place: vec!["Yield".into()], what: "first pass yield".into(), value: Some(is), found: format!("{is:.1} %, {whole} of {n} units, at least {low:.1} % with 95 % confidence"), least: Some(target), most: None, unit: "%".into(), answer });
    }
    let mut by: Vec<(usize, usize, &String)> = steps.iter().enumerate().map(|(k, s)| (first.values().filter(|u| u.get(&k) == Some(&false)).count(), first.values().filter(|u| u.contains_key(&k)).count(), s)).collect();
    by.sort_by(|a, b| b.0.cmp(&a.0));
    let rows = by.into_iter().map(|(bad, all, s)| vec![Cell::from(s.as_str()), Cell::from(all.to_string()), Cell::from(bad.to_string())]).collect();
    Ok(Outcome { verdicts, rows })
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args.into_iter(), USAGE, &["--takt", "--results", "--yield"])?;
    let [plan, bom_file] = files.as_slice() else { return Err(USAGE.into()) };
    let takt = positive(&own, "--takt")?.ok_or("--takt is needed: the time for one unit, in seconds")?;
    let target = positive(&own, "--yield")?;
    if target.is_some() != own.contains_key("--results") || target.is_some_and(|t| t >= 100.) {
        return Err("--results and --yield go together, and the yield is under 100 %: no number of units shows 100".into());
    }
    let (bom, bom_bytes, doubts) = crate::bom::load(bom_file)?;
    let parts: BTreeSet<String> = bom.lines.iter().flat_map(|l| l.designators.iter().cloned()).collect();
    if parts.is_empty() {
        return Err(format!("{bom_file} names no designators, so nobody knows which parts have to be tested"));
    }
    let known = ["step", "kind", "parts", "equipment", "limit", "seconds", "stations"];
    let t = crate::table::read(plan, &known, &known)?;
    let mut verdicts: Vec<Verdict> = vec![];
    let mut steps: Vec<String> = vec![];
    let (mut measured, mut seen): (BTreeSet<&String>, BTreeSet<&String>) = (BTreeSet::new(), BTreeSet::new());
    let mut rows: Vec<Vec<Cell>> = vec![];
    let mut slowest = (0., String::new());
    for r in &t.rows {
        let get = |c: &str| t.get(r, c);
        let name = get("step");
        if name.is_empty() || steps.iter().any(|s| s.eq_ignore_ascii_case(name)) {
            return Err(format!("{plan}: a row has no Step, or {name} has two rows"));
        }
        steps.push(name.into());
        let looks = match get("kind").to_lowercase().as_str() {
            "in-circuit" | "flying probe" | "boundary scan" | "functional" => false,
            "inspection" => true,
            k => return Err(format!("{plan}: {name}: the Kind \"{k}\" is not in-circuit, flying probe, boundary scan, functional or inspection")),
        };
        let mut strange = vec![];
        for p in crate::bom::expand_designators(get("parts")) {
            let hit: Vec<&String> = parts.iter().filter(|x| p == "*" || x.eq_ignore_ascii_case(&p)).collect();
            if hit.is_empty() {
                strange.push(p);
            }
            if looks { seen.extend(hit) } else { measured.extend(hit) }
        }
        verdicts.push(verdict(name, "tests parts that the BOM has", if strange.is_empty() { String::new() } else { format!("not in {bom_file}: {}", strange.join(" ")) }, if get("parts").is_empty() { Answer::NotChecked("Parts is empty.".into()) } else if strange.is_empty() { Answer::Held } else { Answer::Crossed }));
        let judged = match get("limit") {
            "" => Answer::NotChecked("It has no limit, so nobody knows when a unit fails.".into()),
            l => {
                // Looking is no measurement: a step that measures has a number.
                match limit(l).map_err(|e| format!("{plan}: {name}: {e}"))? {
                    Limit::See(_) if get("kind").eq_ignore_ascii_case("in-circuit") || get("kind").eq_ignore_ascii_case("flying probe") => Answer::NotChecked("A step that measures parts needs a number as its limit.".into()),
                    _ => Answer::Held,
                }
            }
        };
        verdicts.push(verdict(name, "has a limit", get("limit"), judged));
        verdicts.push(verdict(name, "has its equipment", get("equipment"), if get("equipment").is_empty() { Answer::NotChecked("Equipment is empty.".into()) } else { Answer::Held }));
        let (seconds, stations) = (needed(plan, name, "Seconds", get("seconds"))?, needed(plan, name, "Stations", get("stations"))?);
        if seconds <= 0. || stations < 1. || stations.fract() != 0. {
            return Err(format!("{plan}: {name}: Seconds is above 0 and Stations a whole number of 1 or more"));
        }
        let each = seconds / stations;
        if each > slowest.0 {
            slowest = (each, name.to_string());
        }
        verdicts.push(Verdict { place: vec![name.into()], what: "time for each unit".into(), value: Some(each), found: format!("{each:.1} s, {seconds} s on {stations} stations"), least: None, most: Some(takt), unit: "s".into(), answer: if each <= takt * (1. + 1e-9) { Answer::Held } else { Answer::Crossed } });
        rows.push(known.iter().map(|c| Cell::from(get(c))).collect());
    }
    let list = |v: Vec<&String>| crate::board_check::sorted(v.into_iter().cloned()).join(" ");
    let only: Vec<&String> = parts.iter().filter(|p| !measured.contains(p) && seen.contains(p)).collect();
    let none: Vec<&String> = parts.iter().filter(|p| !measured.contains(p) && !seen.contains(p)).collect();
    verdicts.push(verdict("Plan", "every part is tested by a step", if none.is_empty() { format!("{} parts", parts.len()) } else { format!("in no step: {}", list(none.clone())) }, if none.is_empty() { Answer::Held } else { Answer::Crossed }));
    if !only.is_empty() {
        verdicts.push(verdict("Plan", "every part is measured and not only looked at", list(only), Answer::NotChecked("Looking finds a part that is missing or turned, and not one of a wrong value.".into())));
    }
    let mut sources = vec![crate::cmd::source(plan, &t.bytes), crate::cmd::source(bom_file, &bom_bytes)];
    let mut tables = vec![Part::Table(Table { title: "The steps, in their order".into(), head: ["Step", "Kind", "Parts", "Equipment", "Limit", "Seconds", "Stations"].map(String::from).into(), rows })];
    if let (Some(path), Some(target)) = (own.get("--results"), target) {
        let res = crate::table::read(path, &["serial", "step", "result"], &["serial", "step", "result"])?;
        let o = results(path, &res, &steps, target)?;
        verdicts.extend(o.verdicts);
        tables.push(Part::Table(Table { title: "Units that failed at first, the worst step first".into(), head: ["Step", "Units", "Failed"].map(String::from).into(), rows: o.rows }));
        sources.push(crate::cmd::source(path, &res.bytes));
    }
    let more = format!("The slowest step is {}: {:.1} s for each unit, {:.0} units an hour.\n", slowest.1, slowest.0, 3600. / slowest.0);
    let mut r: Report = crate::rows_b::report("Production test plan", &opts, format!("{} steps for {} parts, one unit every {takt} s.", steps.len(), parts.len()), "Step", verdicts);
    r.skipped = doubts.into_iter().map(|d| (bom_file.clone(), d)).collect();
    r.parts = tables;
    r.sources = sources;
    r.how = vec!["The bounds of the yield are those of Clopper and Pearson, each with 95 % confidence.".into()];
    r.last_word = "Which parts a step would really find is what the plan says: it is shown with boards that have a known fault. Loading and unloading belong into Seconds.".into();
    r.sign = Some(Sign { signers: ["Prepared by", "Checked by", "Approved by"].map(|role| Signer { role: role.into(), ..Signer::default() }).into() });
    crate::cmd::finish(&opts, &r, &more)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By hand: with no failure the lower bound is 0.05^(1/n), and with none good the upper one is 1 - 0.05^(1/n). For 9 good of 10
    /// the tables of Clopper and Pearson have 60.6 % (one side, 95 %).
    #[test]
    fn the_bounds_of_a_yield_are_those_of_the_tables() {
        assert!((bounds(59, 59).0 - 0.05f64.powf(1. / 59.)).abs() < 1e-9 && bounds(59, 59).1 == 1.);
        assert!((bounds(0, 10).1 - (1. - 0.05f64.powf(0.1))).abs() < 1e-9 && bounds(0, 10).0 == 0.);
        assert!((bounds(9, 10).0 - 0.6058).abs() < 1e-3, "{:?}", bounds(9, 10));
        let (low, high) = bounds(4900, 5000);
        assert!(low > 0.975 && low < 0.98 && high > 0.98 && high < 0.985, "{low} {high}");
    }
}
