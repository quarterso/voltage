//! `voltage feasible REQUIREMENTS.csv CONCEPTS.csv COSTS.csv` (row 150): can a project be done, and for what. Every requirement is
//! held against what each concept is expected to reach, with how sure that is, and the cost of a unit and of the project against
//! what may be spent.

use std::collections::BTreeSet;

use quarter_report::limits::hold;
use quarter_report::{Answer, Cell, Part, Table, Verdict};

use crate::cmd::{number, verdict};
use crate::rows_b::{needed, positive};

pub const USAGE: &str = "usage: voltage feasible REQUIREMENTS.csv CONCEPTS.csv COSTS.csv --units N --unit-cost MOST --budget MOST [--price P] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         holds the concepts of a project against its requirements and its cost, before anybody designs. REQUIREMENTS.csv: ID,Requirement,Least,Most,Unit. CONCEPTS.csv: Concept,ID,Value,Off by,Basis: what the concept is expected to reach, how far that may be off in the same unit, and what it rests on: measured, simulated, calculated, data sheet or guess. A guess is never a pass. COSTS.csv: Concept,Item,Kind,Low,High: Kind is unit (for each piece) or once (tools, tests, engineering). --unit-cost is the most a unit may cost without the costs that come once, --budget the most these may be, --price what a unit is sold for, for the number of units that pay the project back; exit codes: 0 a concept meets everything, 2 could not run, 3 none can, 5 it cannot be told yet";

struct Need<'a> {
    id: &'a str,
    text: &'a str,
    least: Option<f64>,
    most: Option<f64>,
    unit: &'a str,
}

/// A cost that lies between two numbers against the most that it may be.
fn within(low: f64, high: f64, most: f64) -> Answer {
    if high <= most * (1. + 1e-12) {
        Answer::Held
    } else if low > most * (1. + 1e-12) {
        Answer::Crossed
    } else {
        Answer::NotChecked("It is inside at its low end and over at its high end.".into())
    }
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args.into_iter(), USAGE, &["--units", "--unit-cost", "--budget", "--price"])?;
    let [needs_file, concepts_file, costs_file] = files.as_slice() else { return Err(USAGE.into()) };
    let above = |k: &str| positive(&own, k)?.ok_or_else(|| format!("{k} is needed"));
    let (units, unit_cost, budget) = (above("--units")?, above("--unit-cost")?, above("--budget")?);
    let price = positive(&own, "--price")?;
    if units.fract() != 0. {
        return Err("--units is a whole number".into());
    }
    let known = ["id", "requirement", "least", "most", "unit"];
    let t = crate::table::read(needs_file, &known, &known)?;
    let mut needs: Vec<Need> = vec![];
    for r in &t.rows {
        let id = t.get(r, "id");
        if id.is_empty() || needs.iter().any(|n| n.id.eq_ignore_ascii_case(id)) {
            return Err(format!("{needs_file}: a row has no ID, or {id} has two rows"));
        }
        let n = Need { id, text: t.get(r, "requirement"), least: number(needs_file, id, "Least", t.get(r, "least"))?, most: number(needs_file, id, "Most", t.get(r, "most"))?, unit: t.get(r, "unit") };
        if n.least.is_none() && n.most.is_none() || n.least.zip(n.most).is_some_and(|(a, b)| a > b) {
            return Err(format!("{needs_file}: {id} needs Least or Most, and Least is not above Most"));
        }
        needs.push(n);
    }
    let known = ["concept", "id", "value", "off by", "basis"];
    let c = crate::table::read(concepts_file, &known, &known)?;
    let known = ["concept", "item", "kind", "low", "high"];
    let k = crate::table::read(costs_file, &known, &known)?;
    let mut names: Vec<&str> = vec![];
    for r in &c.rows {
        let name = c.get(r, "concept");
        if name.is_empty() {
            return Err(format!("{concepts_file}: a row has no Concept"));
        }
        if !needs.iter().any(|n| n.id.eq_ignore_ascii_case(c.get(r, "id"))) {
            return Err(format!("{concepts_file}: {name}: {needs_file} has no requirement \"{}\"", c.get(r, "id")));
        }
        if !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            names.push(name);
        }
    }
    if let Some(r) = k.rows.iter().find(|r| !names.iter().any(|n| n.eq_ignore_ascii_case(k.get(r, "concept")))) {
        return Err(format!("{costs_file}: the concept \"{}\" is not in {concepts_file}", k.get(r, "concept")));
    }
    let mut all: Vec<Vec<Verdict>> = vec![];
    let mut table = vec![];
    let mut more = String::new();
    for name in &names {
        let mut mine: Vec<Verdict> = vec![];
        for n in &needs {
            let rows: Vec<_> = c.rows.iter().filter(|r| c.get(r, "concept").eq_ignore_ascii_case(name) && c.get(r, "id").eq_ignore_ascii_case(n.id)).collect();
            let what = format!("{} {}", n.id, n.text);
            let r = match rows.as_slice() {
                [one] => *one,
                [] => {
                    mine.push(verdict(name, what, "", Answer::NotChecked("The concept says nothing about it.".into())));
                    continue;
                }
                _ => return Err(format!("{concepts_file}: {name} has {} rows for {}", rows.len(), n.id)),
            };
            let at = format!("{name} {}", n.id);
            let (v, off) = (needed(concepts_file, &at, "Value", c.get(r, "value"))?, needed(concepts_file, &at, "Off by", c.get(r, "off by"))?);
            if off < 0. {
                return Err(format!("{concepts_file}: {at}: Off by is 0 or more"));
            }
            let basis = c.get(r, "basis").to_lowercase();
            let sure = match basis.as_str() {
                "measured" | "simulated" | "calculated" | "data sheet" => off > 0.,
                "guess" | "" => false,
                b => return Err(format!("{concepts_file}: {at}: the Basis \"{b}\" is not measured, simulated, calculated, data sheet or guess")),
            };
            let answer = match hold(v, off, n.least, n.most, &format!("It may be off by {}.", quarter_report::exact(off, n.unit))) {
                Answer::NotChecked(w) => Answer::NotChecked(w),
                // Far off is far off, also for a guess that says how far it may be wrong.
                a if sure || a == Answer::Crossed && off > 0. => a,
                _ if off == 0. => Answer::NotChecked("Off by is 0, and nothing that is not built yet is known so well.".into()),
                _ => Answer::NotChecked("It is a guess. Calculate, simulate or measure it.".into()),
            };
            mine.push(Verdict { place: vec![(*name).into()], what, value: Some(v), found: format!("{}, {}", quarter_report::exact(v, n.unit), if basis.is_empty() { "no basis" } else { basis.as_str() }), least: n.least, most: n.most, unit: n.unit.into(), answer });
        }
        // Low and high, for a piece and once.
        let (mut each, mut once, mut items) = ((0., 0.), (0., 0.), BTreeSet::new());
        for r in k.rows.iter().filter(|r| k.get(r, "concept").eq_ignore_ascii_case(name)) {
            let item = k.get(r, "item");
            let at = format!("{name} {item}");
            if item.is_empty() || !items.insert(item.to_lowercase()) {
                return Err(format!("{costs_file}: {name} has a row without an Item, or {item} twice"));
            }
            let (low, high) = (needed(costs_file, &at, "Low", k.get(r, "low"))?, needed(costs_file, &at, "High", k.get(r, "high"))?);
            if !(low >= 0. && high >= low) {
                return Err(format!("{costs_file}: {at}: Low is 0 or more, and High not below it"));
            }
            let sum = match k.get(r, "kind").to_lowercase().as_str() {
                "unit" => &mut each,
                "once" => &mut once,
                w => return Err(format!("{costs_file}: {at}: Kind is unit or once, not \"{w}\"")),
            };
            *sum = (sum.0 + low, sum.1 + high);
        }
        let none = |v: (f64, f64)| (v.1 <= 0.).then(|| Answer::NotChecked("Nothing in the table of costs is of this kind.".into()));
        mine.push(verdict(name, format!("a unit costs at most {unit_cost}"), format!("{:.2} to {:.2}", each.0, each.1), none(each).unwrap_or_else(|| within(each.0, each.1, unit_cost))));
        mine.push(verdict(name, format!("what is paid once is at most {budget}"), format!("{:.2} to {:.2}", once.0, once.1), none(once).unwrap_or_else(|| within(once.0, once.1, budget))));
        let whole = (each.0 + once.0 / units, each.1 + once.1 / units);
        more += &format!("{name}: {:.2} to {:.2} for each of {units} units with everything in it.", whole.0, whole.1);
        if let Some(p) = price {
            // The worst case: the high costs. A price below the cost of a unit never pays anything back.
            more += &if p > each.1 { format!(" Paid back after {} units at the high costs.", (once.1 / (p - each.1)).ceil()) } else { " At the high costs a unit costs as much as it is sold for, so nothing is paid back.".to_string() };
        }
        more.push('\n');
        let count = |f: fn(&Answer) -> bool| mine.iter().filter(|v| f(&v.answer)).count();
        let (bad, open) = (count(|a| *a == Answer::Crossed), count(|a| matches!(a, Answer::NotChecked(_))));
        let word = if bad > 0 { "cannot" } else if open > 0 { "not known yet" } else { "can" };
        more += &format!("{name}: {word}, {bad} of {} points are not met and {open} are open.\n", mine.len());
        table.push(vec![Cell::from(*name), Cell::from(word), Cell::from(bad.to_string()), Cell::from(open.to_string()), Cell::from(format!("{:.2} to {:.2}", whole.0, whole.1))]);
        all.push(mine);
    }
    // One concept that meets everything is enough: the others are told in the table and do not fail the project.
    let rank = |v: &[Verdict]| if v.iter().any(|v| v.answer == Answer::Crossed) { 2 } else { u8::from(v.iter().any(|v| matches!(v.answer, Answer::NotChecked(_)))) };
    let best = (0..all.len()).min_by_key(|i| rank(&all[*i])).ok_or("there is no concept")?;
    let mut others = String::new();
    for (i, v) in all.iter().enumerate().filter(|(i, _)| *i != best) {
        for x in v.iter().filter(|x| x.answer != Answer::Held) {
            others += &format!("{}, not the best: {}: {}. {} {}\n", names[i], x.what, x.found, x.answer.word(), x.answer.why());
        }
    }
    let verdicts = all.swap_remove(best);
    let mut r = crate::rows_b::report("Feasibility of a project", &opts, format!("{} concepts against {} requirements. The checks are of the best one, {}.", names.len(), needs.len(), names[best]), "Concept", verdicts);
    r.parts = vec![Part::Table(Table { title: "The concepts".into(), head: ["Concept", "Can it be done", "Not met", "Open", "Cost of a unit with everything"].map(String::from).into(), rows: table })];
    r.sources = vec![crate::cmd::source(needs_file, &t.bytes), crate::cmd::source(concepts_file, &c.bytes), crate::cmd::source(costs_file, &k.bytes)];
    r.last_word = "This is as good as the numbers that went in. Time, people, the market and the risk of a supplier are not in it.".into();
    crate::cmd::finish(&opts, &r, &(more + &others))
}
