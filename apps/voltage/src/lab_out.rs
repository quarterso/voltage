//! A circuit lab as a page to hand in: the circuit, the working, the numbers worked out by hand, by the simulator and
//! read from the meter, with whether they agree within what the meter allows, the curves, and the files it came from.
//!
//! Nothing here works out new physics. It lays the drawing's own answers beside the person's numbers, and says "agrees"
//! only where an error of the meter was written down.

use quarter_report::{sha256, text, Answer, Cell, Code, Curve, Part, Report, Source, Table, Verdict};
use quarter_schematic::Sheet;

use crate::lab::{self, agrees, number, plus_minus, Row};
use crate::steps;
use crate::work::Answer as Worked;

/// Not more curves than a page can carry.
const CURVES: usize = 8;

/// "V(out)" is in volts and "I(R1)" in amperes. Anything else the simulator names carries its own unit.
fn unit_of(a: &Worked, what: &str) -> &'static str {
    let what = what.split('@').next().unwrap_or(what).trim();
    if let Some(s) = a.plots.iter().find_map(|p| p.get(what)) {
        return s.unit;
    }
    match what.trim().chars().next().map(|c| c.to_ascii_uppercase()) { Some('V') => "V", Some('I') => "A", _ => "" }
}

/// What the simulator says about a quantity, if the drawing has it: at rest for "V(out)", and at a time for
/// "V(b)@1ms", read from the transient run the drawing asks for. A time outside that run is no answer.
fn simulated(a: &Worked, what: &str) -> Option<f64> {
    match what.split_once('@') {
        None => a.plots.iter().find(|p| p.title == "Operating point")?.get(what)?.values.first().copied(),
        Some((name, at)) => {
            let t = crate::against::shift(at)?;
            let p = a.plots.iter().find(|p| p.axis_unit == "s" && p.get(name.trim()).is_some())?;
            let s = p.get(name.trim())?;
            (s.values.len() == p.x.len()).then(|| crate::measure::value_at(&p.x, &s.values, t)).flatten()
        }
    }
}

/// How far the nominal parts alone can move each quantity of a table, if every resistor, capacitor and coil is off by `tol`
/// (a fraction) in the worst way: each part is moved up and down alone, the simulator is run again, and the largest moves
/// add. To the first order, as a worst case. A value is read as the simulator reads it (M is milli, MEG is mega), since it is
/// the simulator that is run again with the moved value. `None` for a row the simulator has no number for.
#[derive(Debug, Clone, PartialEq)]
pub struct Spread {
    pub tol: f64,
    pub each: Vec<Option<f64>>,
}

pub fn spread(sheet: &Sheet, a: &Worked, lab: &lab::Table, beside: Option<&std::path::Path>, tol: f64) -> Spread {
    let base: Vec<Option<f64>> = lab.rows.iter().map(|r| simulated(a, &r.what)).collect();
    let mut each: Vec<Option<f64>> = base.iter().map(|b| b.map(|_| 0.)).collect();
    let stop = std::sync::atomic::AtomicBool::new(false);
    for (at, p) in sheet.parts() {
        let kind = quarter_schematic::symbol(&p.symbol).map_or("", |s| s.name);
        let Some(v) = (matches!(kind, "res" | "cap" | "ind")).then(|| quarter_spice::parse_number(p.value())).flatten() else { continue };
        let mut moved: Vec<f64> = vec![0.; lab.rows.len()];
        for sign in [1., -1.] {
            let mut s2 = sheet.clone();
            if let Some(quarter_schematic::Item::Part(q)) = s2.items.get_mut(at) {
                match q.attrs.iter_mut().find(|(k, _)| k == "Value") {
                    Some(slot) => slot.1 = format!("{:e}", v * (1. + sign * tol)),
                    None => continue,
                }
            }
            let b = crate::work::work(&s2, "lab", beside, &stop);
            for (k, r) in lab.rows.iter().enumerate() {
                match (base[k], simulated(&b, &r.what)) {
                    (Some(x), Some(y)) => moved[k] = moved[k].max((y - x).abs()),
                    _ => each[k] = None,
                }
            }
        }
        for (k, m) in moved.into_iter().enumerate() {
            if let Some(e) = each[k].as_mut() {
                *e += m;
            }
        }
    }
    Spread { tol, each }
}

/// One row of the lab table, held as far as the person gave it.
struct Line<'a> {
    row: &'a Row,
    unit: &'static str,
    hand: Option<f64>,
    sim: Option<f64>,
    meter: Option<f64>,
    err: Option<f64>,
    /// How far the nominal parts alone can move the simulated number, when the person said how good the parts are.
    parts: Option<f64>,
    /// How far the simulated number may be off by what its own run doubts, and that doubt.
    doubt: Option<(f64, String)>,
}

impl Line<'_> {
    /// What the meter is held against: the simulator, and the hand sum where the drawing has no such quantity.
    fn expected(&self) -> Option<f64> {
        self.sim.or(self.hand)
    }

    /// What the meter and the parts together allow: the parts count only against the simulated number, which is worked out
    /// from their nominal values.
    fn allowed(&self) -> Option<f64> {
        Some(self.err? + self.parts.unwrap_or(0.))
    }

    /// The unit of what the numbers of the person are held against, as far as somebody named it.
    fn expected_unit(&self) -> Option<&'static str> {
        if number(&self.row.simulated).is_some() {
            lab::unit_name(&self.row.simulated)
        } else if self.sim.is_some() {
            Some(self.unit).filter(|u| !u.is_empty())
        } else {
            lab::unit_name(&self.row.hand)
        }
    }

    /// Why a number that was typed is not held: 3.3 A is not 3.3 V.
    fn unlike(&self, typed: &str) -> Option<String> {
        let (is, expected) = (lab::unit_name(typed)?, self.expected_unit()?);
        (is != expected).then(|| format!("{typed} is in {is}, and it is held against a number in {expected}."))
    }

    /// [`agrees`] against the simulated number, unless the digits that its run doubts decide it.
    fn agrees_simulated(&self, found: f64, expected: f64, err: Option<f64>) -> Answer {
        match (&self.doubt, err) {
            (Some((slack, why)), Some(e)) if ((found - expected).abs() - e).abs() <= *slack => Answer::NotChecked(why.clone()),
            _ => agrees(found, expected, err),
        }
    }

    fn verdicts(&self) -> Vec<Verdict> {
        let place = vec![self.row.what.clone()];
        let shown = |v: f64| text(v, self.unit);
        let mut out = vec![];
        let allowed = self.allowed();
        let (least, most) = allowed.zip(self.expected()).map_or((None, None), |(e, x)| (Some(x - e), Some(x + e)));
        let against = if self.sim.is_some() { "Meter against simulated" } else { "Meter against by hand" };
        let answer = match (self.meter, self.expected()) {
            (None, _) => Answer::NotChecked("No meter reading was typed, so nothing was compared.".into()),
            (_, None) => Answer::NotChecked("Nothing was worked out for this, by hand or by the simulator.".into()),
            (Some(m), Some(x)) => self.unlike(&self.row.measured).map_or_else(|| self.agrees_simulated(m, x, allowed), Answer::NotChecked),
        };
        out.push(Verdict { place: place.clone(), what: against.into(), value: self.meter, found: self.meter.map_or(String::new(), shown), least, most, unit: self.unit.into(), answer });
        // The hand sum is held against the simulator within the rounding of what was typed.
        if let (Some(h), Some(s)) = (self.hand, self.sim) {
            let half = plus_minus("0.5 d", &self.row.hand);
            let answer = match half {
                _ if self.unlike(&self.row.hand).is_some() => Answer::NotChecked(self.unlike(&self.row.hand).unwrap_or_default()),
                Some(e) if e > 0. => self.agrees_simulated(h, s, Some(e)),
                _ => Answer::NotChecked("The hand value has no decimals to tell how far it was rounded.".into()),
            };
            let (least, most) = half.map_or((None, None), |e| (Some(s - e), Some(s + e)));
            out.push(Verdict { place, what: "By hand against simulated".into(), value: Some(h), found: shown(h), least, most, unit: self.unit.into(), answer });
        }
        out
    }
}

fn lines<'a>(a: &Worked, lab: &'a lab::Table, spread: Option<&Spread>) -> Vec<Line<'a>> {
    lab.rows.iter().enumerate().map(|(k, row)| {
        let typed = number(&row.simulated);
        let sim = typed.or_else(|| simulated(a, &row.what));
        let doubt = sim.filter(|_| typed.is_none() && a.rough.is_some()).map(|s| (a.slack(s), a.slack_why()));
        Line { doubt, row, unit: unit_of(a, &row.what), hand: number(&row.hand), sim, meter: number(&row.measured), err: plus_minus(&row.meter, &row.measured), parts: spread.and_then(|s| s.each.get(k).copied().flatten()) }
    }).collect()
}

fn cell(v: Option<f64>, unit: &'static str) -> Cell {
    v.map_or(Cell::Empty, |v| Cell::Value(v, unit))
}

fn percent(found: Option<f64>, expected: Option<f64>) -> Cell {
    lab::off(found, expected).map_or(Cell::Empty, |p| Cell::Shown(p, format!("{p:+.2} %")))
}

/// The numbers of the table, for the page and for Excel.
pub fn table(a: &Worked, lab: &lab::Table) -> Table {
    table_with(a, lab, None)
}

/// With `spread`, a column says how far the nominal parts alone can move the simulated number, and the meter is held against
/// the meter error and that together. Another says whether the meter alone would have agreed.
pub fn table_with(a: &Worked, lab: &lab::Table, spread: Option<&Spread>) -> Table {
    let mut head: Vec<String> = ["Quantity", "By hand", "Simulated", "Meter", "Meter ±", "Hand − simulated", "Meter − simulated", "Result"].map(String::from).into();
    if spread.is_some() {
        head.insert(5, "Parts ±".into());
        head.insert(9, "Within the meter alone".into());
    }
    let rows = lines(a, lab, spread).iter().map(|l| {
        let verdicts = l.verdicts();
        let result = if verdicts.iter().any(|v| v.answer == Answer::Crossed) { "disagree" } else if verdicts.iter().any(|v| matches!(v.answer, Answer::NotChecked(_))) { "not checked" } else { "agree" };
        let mut r = vec![Cell::from(l.row.what.as_str()), cell(l.hand, l.unit), cell(l.sim, l.unit), cell(l.meter, l.unit), cell(l.err, l.unit), percent(l.hand, l.sim), percent(l.meter, l.sim.or(l.hand)), result.into()];
        if spread.is_some() {
            r.insert(5, cell(l.parts, l.unit));
            let alone = match (l.meter, l.expected()) {
                (Some(m), Some(x)) if l.unlike(&l.row.measured).is_none() => match l.agrees_simulated(m, x, l.err) { Answer::Held => "yes", Answer::Crossed => "no", Answer::NotChecked(_) => "not checked" },
                _ => "not checked",
            };
            r.insert(9, alone.into());
        }
        r
    }).collect();
    Table { title: "By hand, simulated and measured".into(), head, rows }
}

pub fn verdicts(a: &Worked, lab: &lab::Table) -> Vec<Verdict> {
    verdicts_with(a, lab, None)
}

pub fn verdicts_with(a: &Worked, lab: &lab::Table, spread: Option<&Spread>) -> Vec<Verdict> {
    // A row that was not read is a quantity that somebody measured: it is said, and never left out.
    let torn = lab.torn.iter().map(|(what, why)| Verdict { place: vec![what.clone()], what: "Row of the table".into(), value: None, found: String::new(), least: None, most: None, unit: String::new(), answer: Answer::NotChecked(why.clone()) });
    lines(a, lab, spread).iter().flat_map(Line::verdicts).chain(torn).collect()
}

/// The page of a lab. `name` is the drawing's file name. The bytes are what was read, for the sums that say which files
/// the page is made of.
pub fn report(sheet: &Sheet, a: &Worked, lab: &lab::Table, name: &str, drawing: &[u8], lab_bytes: &[u8]) -> Report {
    report_with(sheet, a, lab, name, drawing, lab_bytes, None)
}

/// The page, with how far the nominal parts alone can move each number when `spread` is given.
pub fn report_with(sheet: &Sheet, a: &Worked, lab: &lab::Table, name: &str, drawing: &[u8], lab_bytes: &[u8], spread: Option<&Spread>) -> Report {
    let title = name.trim_end_matches(".asc").to_string();
    let n = lab.rows.len() + lab.torn.len();
    let metered = lab.rows.iter().filter(|r| number(&r.measured).is_some()).count();
    let mut r = Report {
        title: format!("{title}: lab"),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{n} quantit{} in the lab table, {metered} with a meter reading.", if n == 1 { "y" } else { "ies" }),
        places: vec!["Quantity".into()],
        verdicts: verdicts_with(a, lab, spread),
        how: vec![
            "The simulated numbers are the point of rest of the drawing, worked out by Voltage's simulator, unless the lab table keeps its own.".into(),
            "The meter is held against the simulated number, or against the hand sum where the drawing has no such quantity. The two agree when they are no further apart than the meter error that was written down: a percent of the reading, counts of its last digit, or a plain number. Without an error nothing is held.".into(),
            "The hand sum is held against the simulator within half a unit of its last digit, which is how far rounding alone can move it.".into(),
            match spread {
                Some(sp) => format!("The parts are taken to be off by {:.3} % at most. Each resistor, capacitor and coil was moved up and down by that alone, the circuit was worked out again, and the largest moves add: that is the Parts ± column, a worst case to the first order. The meter is held against the meter error and the parts together; the last column says whether the meter error alone would have been enough.", sp.tol * 100.),
                None => "The simulator uses the nominal values of the parts, and real resistors are off by their tolerance (5 % is common), which can move a number by more than the meter does. Either put the resistances you measured with the meter into the drawing, or run again with --parts-tol 5 to see how far the parts alone can move each row.".into(),
            },
            "A bare number after a percent in the meter error, as in 0.5 % + 2, is read as counts of the last digit of the reading. A bare number on its own is not read.".into(),
            "A row written V(b)@1ms is the simulator's number at that time of the transient run the drawing asks for. The time constant of a step is worked out from the capture by voltage fit.".into(),
        ],
        sources: vec![Source { name: name.into(), sha256: sha256(drawing) }, Source { name: lab::beside(std::path::Path::new(name)).to_string_lossy().into_owned(), sha256: sha256(lab_bytes) }],
        last_word: "This page shows what was worked out and what was measured, side by side. Whether they agree well enough, and why they differ, is for the student to judge.".into(),
        ..Report::default()
    };
    r.parts.push(Part::Table(table_with(a, lab, spread)));
    let working = steps::steps(sheet, a);
    if !working.is_empty() {
        r.parts.push(Part::Head("The working".into()));
        for b in working {
            r.parts.push(Part::Item { title: b.title, about: String::new(), notes: vec![] });
            r.parts.push(Part::List(b.lines));
        }
    }
    for p in a.plots.iter().filter(|p| p.title != "Operating point" && !p.log).take(1) {
        r.parts.push(Part::Head(p.title.into()));
        for s in p.series.iter().filter(|s| s.imag.is_empty()).take(CURVES) {
            r.parts.push(Part::Curve(Curve { title: s.name.clone(), aside: format!("{} against {}", s.unit, p.axis), x: p.x.clone(), y: s.values.clone(), lines: vec![], facts: vec![], note: String::new(), plot: None }));
        }
    }
    r.parts.push(Part::Code(Code { title: "Netlist".into(), first: 1, lines: a.netlist.lines().map(String::from).collect(), marked: None, note: "What the simulator was given.".into() }));
    r
}

/// Words for a terminal.
pub fn words(r: &Report) -> String {
    let mut s = format!("{}\n{}\n", r.headline(), r.summary);
    for v in r.sorted() {
        let tag = match v.answer { Answer::Crossed => "[DISAGREE]   ", Answer::NotChecked(_) => "[not checked]", Answer::Held => "[agree]      " };
        let limit = v.range();
        s += format!("{tag} {} {}: {} (expected {}). {}", v.place.join(" "), v.what.to_lowercase(), v.found, if limit.is_empty() { "–".into() } else { limit }, v.answer.why()).trim_end();
        s += "\n";
    }
    s
}
