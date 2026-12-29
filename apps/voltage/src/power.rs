//! The power budget of a board: each rail at its planned voltage, drawing its planned current, and the total within the
//! supply. The plan stands in `rails.txt` beside the captures, one line for each rail and each supply:
//!
//! ```text
//! rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0
//! rail 1V2  1.2 V ±2 %  max 300 mA  from 3V3  efficiency 85 %
//! supply 5V0  5.0 V  max 1.5 A
//! ```
//!
//! What was measured comes from the captures that Voltage reads already (a channel named like the rail, its mean level; a
//! channel `I(3V3)` or `3V3 current`, its mean current) or else from a meter row of the same name in the lab table
//! (`*.lab.csv`) beside them. Each answer says which of the two its number came from.
//!
//! The current of a rail is its own (what the loads on that rail draw, measured) plus its downstream (the power that the
//! rails fed from it take in, over its voltage). The power that a rail takes from its source is
//! `(V x own I of the rail + what the rails fed from it take) / efficiency`. A rail without an
//! efficiency has no known input power, so the total of its supply is Not checked: 100 % is never assumed. Nothing here
//! measures, reads a schematic or changes `limits.txt`. What cannot be judged is Not checked, with the reason, and is never
//! a pass.

use quarter_report::gaps;
use quarter_report::limits::{hold, Answer, Limit};

use crate::bench::{near_zero, same_name, Bench, Verdict};
use crate::lab;

/// The file beside the captures that keeps the plan.
pub const RAILS: &str = "rails.txt";

/// How far a rail may be from its planned voltage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tol {
    /// A part of the planned voltage, in percent.
    Percent(f64),
    /// Volts.
    Volts(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rail {
    /// Its line in the file, from 1.
    pub line: usize,
    pub text: String,
    pub name: String,
    pub volts: f64,
    pub tol: Tol,
    pub max_amps: f64,
    pub from: String,
    /// A part of 1, as 85 % is 0.85.
    pub efficiency: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Supply {
    pub text: String,
    pub name: String,
    pub volts: f64,
    pub max_amps: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Budget {
    pub rails: Vec<Rail>,
    pub supplies: Vec<Supply>,
}

/// The current of one rail as the table shows it: what its own loads draw, what the rails fed from it take from it, and both.
#[derive(Debug, Clone, PartialEq)]
pub struct CurrentRow {
    pub rail: String,
    pub own: Option<f64>,
    pub downstream: Option<f64>,
    pub total: Option<f64>,
    pub max: f64,
    /// Why there is no total, or what to know about the one that is there.
    pub note: String,
}

enum Item {
    Rail(Rail),
    Supply(Supply),
}

/// Reads the plan. One line that cannot be read refuses all, and names its number.
pub fn parse(text: &str) -> Result<Budget, String> {
    let (mut budget, mut bad) = (Budget::default(), vec![]);
    for (n, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let said = |why: &str| format!("{RAILS} line {}, \"{t}\": {why}", n + 1);
        match line(t) {
            Err(e) => bad.push(said(&e)),
            Ok(item) => {
                let name = match &item { Item::Rail(r) => &r.name, Item::Supply(s) => &s.name };
                if budget.rails.iter().map(|r| &r.name).chain(budget.supplies.iter().map(|s| &s.name)).any(|o| o.eq_ignore_ascii_case(name)) {
                    bad.push(said(&format!("{name} is named twice")));
                    continue;
                }
                match item {
                    Item::Rail(mut r) => {
                        r.line = n + 1;
                        budget.rails.push(r);
                    }
                    Item::Supply(s) => budget.supplies.push(s),
                }
            }
        }
    }
    // A circle of `from` is refused, with the line where it closes: no total can come of it.
    if bad.is_empty() {
        let rails = &budget.rails;
        for k in 0..rails.len() {
            let (mut seen, mut at) = (vec![k], k);
            while let Some(p) = rails.iter().position(|r| r.name.eq_ignore_ascii_case(&rails[at].from)) {
                if let Some(start) = seen.iter().position(|s| *s == p) {
                    let ring: Vec<&str> = seen[start..].iter().chain([&p]).map(|i| rails[*i].name.as_str()).collect();
                    bad.push(format!("{RAILS} line {}, \"{}\": the feeds of the rails go round in a circle: {}", rails[at].line, rails[at].text, ring.join(" from ")));
                    break;
                }
                seen.push(p);
                at = p;
            }
            if !bad.is_empty() {
                break;
            }
        }
    }
    if bad.is_empty() { Ok(budget) } else { Err(bad.join("\n")) }
}

/// A number and its unit from one token (`450mA`) or two (`450`, `mA`). The unit has to be `want`, and the number above 0.
fn qty(tok: &[&str], i: &mut usize, want: &str, what: &str) -> Result<f64, String> {
    let a = *tok.get(*i).ok_or_else(|| format!("{what} is missing"))?;
    let (text, used) = match (lab::unit_name(a), tok.get(*i + 1)) {
        (None, Some(b)) => (format!("{a}{b}"), 2),
        _ => (a.to_string(), 1),
    };
    match lab::unit_name(&text) {
        Some(u) if u == want => {}
        Some(u) => return Err(format!("{what} has to be in {want}, not {u}")),
        None => return Err(format!("{what} has no unit: write it with its unit, such as {}", if want == "V" { "3.3 V" } else { "450 mA" })),
    }
    let v = lab::number(&text).filter(|v| v.is_finite() && *v > 0.).ok_or_else(|| format!("{what} is not a number above 0"))?;
    *i += used;
    Ok(v)
}

/// A percent: `85 %`.
fn percent(tok: &[&str], i: &mut usize, what: &str) -> Result<f64, String> {
    let v = tok.get(*i).and_then(|t| t.parse::<f64>().ok()).filter(|v| *v > 0. && *v <= 100.);
    match (v, tok.get(*i + 1)) {
        (Some(v), Some(&"%")) => {
            *i += 2;
            Ok(v)
        }
        _ => Err(format!("{what} is a percent above 0 and up to 100, written as 85 %")),
    }
}

fn line(t: &str) -> Result<Item, String> {
    let spaced = t.replace("+/-", "±").replace("+-", "±").replace('±', " ± ").replace('%', " % ");
    let tok: Vec<&str> = spaced.split_whitespace().collect();
    let supply = match tok.first().map(|k| k.to_lowercase()).as_deref() {
        Some("rail") => false,
        Some("supply") => true,
        _ => return Err("a line starts with rail or supply, such as: rail 3V3 3.3 V ±3 % max 450 mA from 5V0".into()),
    };
    let name = tok.get(1).ok_or("the name is missing after rail or supply")?.to_string();
    let mut i = 2;
    let volts = qty(&tok, &mut i, "V", "the voltage")?;
    let (mut tol, mut max, mut from, mut eff) = (None, None, None, None);
    while i < tok.len() {
        let key = tok[i].to_lowercase();
        i += 1;
        let twice = || format!("\"{key}\" is written twice");
        match key.as_str() {
            "±" if tol.is_none() => {
                tol = Some(if tok.get(i + 1) == Some(&"%") { Tol::Percent(percent(&tok, &mut i, "the tolerance")?) } else { Tol::Volts(qty(&tok, &mut i, "V", "the tolerance")?) });
            }
            "max" if max.is_none() => max = Some(qty(&tok, &mut i, "A", "the current after max")?),
            "from" if from.is_none() => {
                from = Some(tok.get(i).ok_or("a name is missing after from")?.to_string());
                i += 1;
            }
            "efficiency" if eff.is_none() => eff = Some(percent(&tok, &mut i, "the efficiency")? / 100.),
            "±" | "max" | "from" | "efficiency" => return Err(twice()),
            _ => return Err(format!("\"{}\" is not understood here. A line has ±, max, from and efficiency", tok[i - 1])),
        }
    }
    let max_amps = max.ok_or("max is missing: write the current, such as max 450 mA")?;
    if supply {
        if tol.is_some() || from.is_some() || eff.is_some() {
            return Err("a supply has a voltage and max only".into());
        }
        return Ok(Item::Supply(Supply { text: t.into(), name, volts, max_amps }));
    }
    Ok(Item::Rail(Rail {
        line: 0,
        text: t.into(),
        name,
        volts,
        tol: tol.ok_or("the tolerance is missing: write it as ±3 % or ±0.1 V")?,
        max_amps,
        from: from.ok_or("from is missing: name the rail or supply that feeds it")?,
        efficiency: eff,
    }))
}

/// What the plan beside the captures says, empty when there is none. A file that is there and cannot be read is no empty one.
pub fn read(folder: &std::path::Path) -> Result<String, String> {
    match quarter_report::read_file(folder.join(RAILS), crate::csv::LARGEST_CAPTURE) {
        Ok(b) => String::from_utf8(b).map_err(|_| format!("{RAILS} is not a UTF-8 file, so it was not read. Save it as UTF-8 in your editor and open the folder again")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("Could not open {RAILS}: {e}")),
    }
}

/// A number that was measured, and where it came from.
#[derive(Clone)]
struct Got {
    value: f64,
    source: String,
    doubt: f64,
    /// Why the doubt is there.
    why: String,
    /// How much further up than its doubt a current may be: another capture of it had more, or its reading is below zero.
    more: f64,
    /// A meter reading without its error: how far it may be off is not known.
    bare: bool,
    /// How far below zero a capture may read and still count as near zero, whatever its doubt: see [`near_zero`]. 0 for a meter.
    /// Up to [`ZERO`] of the max of its rail counts too.
    near: f64,
    /// It rests on a current that reads below zero, so what it adds to a total is not known. `unsure` says why.
    back: bool,
    /// How much higher and lower a voltage another capture of it had: the one adds to a power, the other to a current.
    above: f64,
    below: f64,
    /// The converter's top cut the curve: the mean is at least this, and only that it is over a limit can be told.
    clipped: Option<String>,
    /// Why another capture of it could not be used, or that this one has too few samples. A value that holds is then not all.
    unsure: Option<String>,
    /// The row of the capture that it was read in. None for a meter.
    row: Option<usize>,
}

impl Got {
    /// What a current counts for in a total. A rail gives none back, so it is never less than nothing: a reading below zero counts
    /// as 0 A, and only the upper end tells how much it may be.
    fn counted(&self) -> Span {
        let at = self.value.max(0.);
        Span { at, up: (self.doubt + self.more + self.value.min(0.)).max(0.), down: self.doubt.min(at) }
    }
}

/// A current or a power, with how much more and how much less it may be.
#[derive(Clone, Copy, Default)]
struct Span {
    at: f64,
    up: f64,
    down: f64,
}

impl Span {
    fn plus(self, o: Span) -> Span {
        Span { at: self.at + o.at, up: self.up + o.up, down: self.down + o.down }
    }

    /// Held against a max. It fails when even its lower end is over, and passes when even its upper end is under.
    fn held(self, most: f64, why: &str) -> Answer {
        let over = hold(self.at, self.down, None, Some(most), why);
        if over == Answer::Crossed { over } else { hold(self.at, self.up, None, Some(most), why) }
    }
}

const SET: &str = "The accuracy was set in limits.txt.";

fn flat(s: &str) -> String {
    s.to_lowercase().split_whitespace().collect()
}

/// The names that a current goes by: `I(3V3)` and `3V3 current`.
fn is_current_of(name: &str, written: &str) -> bool {
    let (n, w) = (flat(name), flat(written));
    w == format!("i({n})") || w == format!("{n}current")
}

fn is_voltage_of(name: &str, written: &str) -> bool {
    let (n, w) = (flat(name), flat(written));
    w == n || w == format!("v({n})")
}

fn wanted(current: bool) -> (&'static str, &'static str) {
    if current { ("A", "current") } else { ("V", "voltage") }
}

/// One capture of a rail's voltage or current.
fn from_row(b: &Bench, r: &crate::bench::Row, current: bool) -> Result<Got, String> {
    let f = &b.files[r.file];
    let (unit, kind) = wanted(current);
    if let Some(why) = f.broken() {
        return Err(format!("{} in {} is not whole: {why}", r.channel, f.name));
    }
    if let Some(Err(why)) = &r.probe {
        return Err(why.clone());
    }
    let Some(m) = &r.measured else { return Err(format!("{} in {}: {}", r.channel, f.name, r.why)) };
    if r.unit != unit {
        return Err(if let Some(why) = crate::scope::unit_differs(&f.notes, &r.channel).filter(|_| r.unit.is_empty()) {
            format!("{} in {}: {why} If the numbers in the file are in {unit}, add a line to limits.txt: {} unit {unit}", r.channel, f.name, r.channel)
        } else if r.unit.is_empty() {
            format!("{} in {} has no unit, so it is not known to be a {kind}. If you know it, add a line to limits.txt: {} unit {unit}", r.channel, f.name, r.channel)
        } else {
            format!("{} in {} is in {}, and a {kind} is in {unit}", r.channel, f.name, r.unit)
        });
    }
    let cut = (r.ends != (false, false)).then(|| format!("{} in {} reaches the ADC full scale, so it may be clipped and its mean is not known", r.channel, f.name));
    // Only a current cut at the top alone says something: the true mean is no smaller.
    if let Some(why) = cut.as_ref().filter(|_| !current || r.ends != (false, true)) {
        return Err(why.clone());
    }
    let why = if r.step > 0. { "It is within the accuracy of limits.txt and two ADC steps of the limit." } else { SET };
    // Samples that a mean leaves out may have been real, such as the current when it was switched on. The supply gave them.
    let mean = m.left_out.map_or(m.mean, |o| o.mean);
    // As with a limit of limits.txt: a FAIL stands, and a few samples pass nothing.
    let count = r.samples.iter().filter(|v| v.is_finite()).count();
    let few = (count < gaps::FEW).then(|| format!("{} has {count} samples of {}, too few to show what it did between them. It takes {} or more", f.name, r.channel, gaps::FEW));
    Ok(Got { value: mean, source: format!("mean of {} in {}", r.channel, f.name), doubt: b.accuracy * mean.abs() + 2. * r.step + b.by().amount(r), why: why.into(), more: 0., bare: false, near: near_zero(m.max.abs().max(m.min.abs()), r, &b.by()), back: false, above: 0., below: 0., clipped: cut, unsure: few, row: None })
}

/// Why a capture of a rail's voltage shows no level of it: ripple with AC coupling, or the rail starting. A rail that
/// falls, or that reads a steady value, is a level.
fn no_level(b: &Bench, r: &crate::bench::Row, (lo, hi): (f64, f64)) -> Option<&'static str> {
    let m = r.measured.as_ref()?;
    let half = (lo + hi) / 4.;
    if m.min < 0. && m.max > 0. && m.max < half && m.mean.abs() <= 0.1 * (m.max - m.min) {
        return Some("it reads as ripple with AC coupling");
    }
    let tail = &r.samples[r.samples.len() - (r.samples.len() / 10).max(1).min(r.samples.len())..];
    let end = tail.iter().sum::<f64>() / tail.len() as f64;
    (b.files[r.file].broken().is_none() && r.samples.first().is_some_and(|v| *v < half) && (lo..=hi).contains(&end)).then_some("it reads as the rail starting")
}

/// From the captures: None when no channel is named so. Every capture of it is given, and each is judged. A capture of a
/// voltage that shows no level of the rail (`tolerance` is its lowest and highest allowed value) is left out, and `left`
/// names it: what it shows may also be a rail that is dead or that fell, so then nothing passes.
fn from_captures(b: &Bench, name: &str, current: bool, tolerance: (f64, f64), left: &mut Vec<String>) -> Option<Result<Vec<Got>, String>> {
    let (mut good, mut unsure) = (vec![], None);
    for (k, r) in b.rows.iter().enumerate().filter(|(_, r)| if current { is_current_of(name, &r.channel) } else { same_name(name, &r.channel) }) {
        if let Some(why) = (!current && r.unit == "V").then(|| no_level(b, r, tolerance)).flatten() {
            left.push(format!("{} in {} was left out: {why}", r.channel, b.files[r.file].name));
            continue;
        }
        match from_row(b, r, current) {
            Ok(g) => good.push(Got { row: Some(k), ..g }),
            Err(e) => unsure = unsure.or(Some(e)),
        }
    }
    if good.is_empty() {
        return unsure.or_else(|| (!left.is_empty()).then(|| left.join(". "))).map(Err);
    }
    for g in &mut good {
        g.unsure = unsure.clone().or_else(|| (!left.is_empty()).then(|| left.join(". "))).or(g.unsure.take());
    }
    Some(Ok(good))
}

/// How bad a value is: a current by its size, a voltage by how far it is from the rail's.
fn badness(g: &Got, current: bool, nominal: f64) -> f64 {
    if current { g.value } else { (g.value - nominal).abs() }
}

/// The captures of one quantity as one, for a power: the worst value, with what the others may add to it in its doubt.
fn summary(list: &[Got], current: bool, nominal: f64) -> Result<Got, String> {
    let whole = list.iter().filter(|g| g.clipped.is_none());
    let w = whole.clone().max_by(|a, b| badness(a, current, nominal).total_cmp(&badness(b, current, nominal)));
    let cut = list.iter().find_map(|g| g.clipped.clone());
    let Some(w) = w else { return Err(cut.unwrap_or_default()) };
    let high = whole.clone().map(|g| g.value + g.doubt + g.more).fold(f64::NEG_INFINITY, f64::max);
    let low = whole.map(|g| g.value - g.doubt).fold(f64::INFINITY, f64::min);
    // What another capture may add moves the upper end only: the current of this one was drawn all the same.
    let (more, above, below) = if current { ((high - w.value - w.doubt).max(0.), 0., 0.) } else { (0., (high - w.value - w.doubt).max(0.), (w.value - w.doubt - low).max(0.)) };
    Ok(Got { value: w.value, source: w.source.clone(), doubt: w.doubt, why: w.why.clone(), more, bare: w.bare, near: w.near, back: w.back, above, below, clipped: None, unsure: w.unsure.clone().or(cut).or_else(|| list.iter().find_map(|g| g.unsure.clone())), row: w.row })
}

/// The worst of what the captures say: a FAIL before Not checked before PASS.
fn worst<'a>(list: &'a [Got], current: bool, nominal: f64, judge: impl Fn(&Got) -> Answer) -> Option<(&'a Got, Answer)> {
    let rank = |a: &Answer| match a {
        Answer::Crossed => 2,
        Answer::NotChecked(_) => 1,
        Answer::Held => 0,
    };
    list.iter()
        .map(|g| {
            let answer = judge(g);
            let answer = match &g.clipped {
                Some(why) if answer != Answer::Crossed => Answer::NotChecked(why.clone()),
                _ => answer,
            };
            (g, whole(answer, g.unsure.as_deref()))
        })
        .max_by(|a, b| rank(&a.1).cmp(&rank(&b.1)).then(badness(a.0, current, nominal).total_cmp(&badness(b.0, current, nominal))))
}

/// From a meter row of the lab table.
fn from_lab(b: &Bench, name: &str, current: bool) -> Option<Result<Got, String>> {
    let (file, table) = b.power_lab.as_ref()?;
    if let Some((what, why)) = table.torn.iter().find(|t| if current { is_current_of(name, &t.0) } else { is_voltage_of(name, &t.0) }) {
        return Some(Err(format!("meter row {what} in {file} was not read. {}", why.trim_end_matches('.'))));
    }
    let mine: Vec<_> = table.rows.iter().filter(|r| if current { is_current_of(name, &r.what) } else { is_voltage_of(name, &r.what) }).collect();
    let r = *mine.iter().find(|r| !r.measured.trim().is_empty()).or(mine.first())?;
    let (unit, kind) = wanted(current);
    // A second reading that says another thing is not passed over: it may be the one that is out of its limit.
    // 3300 mV and 3.3 V are one reading, whatever the last digit of the sum.
    let same = |a: &str, b: &str| match (lab::number(a), lab::number(b)) {
        (Some(a), Some(b)) => (a - b).abs() <= 1e-9 * a.abs().max(b.abs()),
        _ => a.trim() == b.trim(),
    };
    if let Some(o) = mine.iter().find(|o| !o.measured.trim().is_empty() && !same(&o.measured, &r.measured)) {
        return Some(Err(format!("{file} has more than one meter row for the {kind} of {name}, {} and {}, and which of them counts is not known", r.measured, o.measured)));
    }
    let at = format!("meter row {} in {file}", r.what);
    let Some(v) = lab::number(&r.measured) else { return Some(Err(format!("{at} has no measured value"))) };
    // How far the meter may be off stands beside its reading. Without it the reading is taken as it is, and the row says so.
    let meter = r.meter.trim();
    let (doubt, source) = match lab::plus_minus(meter, &r.measured) {
        Some(d) => (d, at.clone()),
        None if meter.is_empty() => (0., format!("{at}, its meter error not given")),
        None => return Some(Err(format!("{at}: its meter error \"{meter}\" is not understood. Write it as on the data sheet, such as 0.5 % + 2 d"))),
    };
    Some(match lab::unit_name(&r.measured) {
        Some(u) if u == unit => Ok(Got { value: v, source, doubt, why: format!("The meter may be off by {} ({meter}).", quarter_report::text(doubt, unit)), more: 0., bare: meter.is_empty(), near: 0., back: false, above: 0., below: 0., clipped: None, unsure: None, row: None }),
        Some(u) => Err(format!("{at} is in {u}, and a {kind} is in {unit}")),
        None => Err(format!("{at} has no unit, so \"{}\" is not known to be a {kind}", r.measured)),
    })
}

/// The mean of the captures, else the meter. What exists but cannot be used says why, and the other source is tried. `most` is the
/// max of the rail.
fn get(b: &Bench, name: &str, current: bool, tolerance: (f64, f64), most: f64) -> Result<Vec<Got>, String> {
    let mut left = vec![];
    match (from_captures(b, name, current, tolerance, &mut left), from_lab(b, name, current)) {
        (Some(Ok(g)), _) => Ok(g),
        (_, Some(Ok(mut g))) => {
            // The meter does not speak against a capture that shows the current the wrong way round.
            let below = if current { below_zero(b, name, most) } else { None };
            g.back = below.is_some();
            g.unsure = below.or_else(|| (!left.is_empty()).then(|| left.join(". ")));
            Ok(vec![g])
        }
        (Some(Err(e)), _) | (None, Some(Err(e))) => Err(e),
        (None, None) => {
            let (_, kind) = wanted(current);
            let names = if current { format!("I({name}) or {name} current") } else { name.to_string() };
            Err(format!("No {kind} of {name} was measured: no channel named {names} in the captures, and no meter row of that name in a lab table (.lab.csv)."))
        }
    }
}

/// What is said of a current that reads below zero.
fn wrong_way(what: &str) -> String {
    format!("{what}, and a rail does not give current back. The probe may be the wrong way round, or its zero is off. Turn it or invert the channel, and measure again")
}

/// Whether a capture of this current reads below zero, asked when none of them can be used: one that has no sample at or above zero,
/// one whose mean is below zero by more than its doubt and what counts as near zero in [`right_way`], or one that is cut at its lower
/// end with a mean below zero. With a mean above zero the cut is an undershoot. Where the lower end of the screen is zero itself, within
/// two ADC steps, the cut says nothing.
fn below_zero(b: &Bench, name: &str, most: f64) -> Option<String> {
    b.rows.iter().filter(|r| is_current_of(name, &r.channel)).find_map(|r| {
        let there: Vec<f64> = r.samples.iter().copied().filter(|v| v.is_finite()).collect();
        let (low, high) = there.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| (low.min(*v), high.max(*v)));
        // The mean as in `from_row`. With samples missing nothing was measured, and it is that of the samples that are there.
        let mean = r.measured.map_or(there.iter().sum::<f64>() / there.len().max(1) as f64, |m| m.left_out.map_or(m.mean, |o| o.mean));
        let doubt = b.accuracy * mean.abs() + 2. * r.step + b.by().amount(r);
        let zero = near_zero(low.abs().max(high.abs()), r, &b.by()).max(offset(most));
        let below = low.is_finite() && (high < 0. || -mean > doubt.max(zero) || r.ends.0 && low < -2. * r.step && mean < 0.);
        below.then(|| wrong_way(&format!("{} in {} reads below zero", r.channel, b.files[r.file].name)))
    })
}

/// The part of the max of a rail that the zero of a clamp may be off, or that of a meter when nobody wrote down its error.
const ZERO: f64 = 0.01;

/// The same in amperes, with the dust of a product: 4 mA are 1 % of 400 mA.
fn offset(most: f64) -> f64 {
    ZERO * most * (1. + 1e-9)
}

/// A rail draws a current and never gives one back, so a current below zero says that the probe is the wrong way round or
/// that its zero is off. It would be under every max, and it would take load off each rail above it. So then nothing that
/// it is part of passes. Within its doubt it is not known to be below zero: there it may be as much above zero as it reads
/// below, which moves its upper end up and never its lower end down. `most` is the max of the rail.
fn right_way(mut all: Vec<Got>, most: f64) -> Vec<Got> {
    for g in all.iter_mut().filter(|g| g.value < 0.) {
        // A capture has a row. A meter whose error is written down is held to that alone.
        let zero = if g.bare || g.row.is_some() { g.near.max(offset(most)) } else { g.near };
        if -g.value <= g.doubt.max(zero) {
            g.more = -2. * g.value;
            g.why = format!("It reads {} below zero, within its doubt, so it may be as much above zero.", quarter_report::text(-g.value, "A"));
        }
    }
    if let Some(g) = all.iter().find(|g| g.value < 0. && g.more <= 0.) {
        let why = wrong_way(&format!("{} is {}", g.source, quarter_report::text(g.value, "A")));
        for g in &mut all {
            g.back = true;
            g.unsure = Some(g.unsure.take().map_or(why.clone(), |other| format!("{why}. {other}")));
        }
    }
    all
}

/// The supply that a rail is fed from, through the rails between, or why that cannot be said.
fn root(bud: &Budget, k: usize) -> Result<usize, String> {
    let (mut seen, mut at) = (vec![k], k);
    loop {
        let from = &bud.rails[at].from;
        if let Some(s) = bud.supplies.iter().position(|s| s.name.eq_ignore_ascii_case(from)) {
            return Ok(s);
        }
        match bud.rails.iter().position(|r| r.name.eq_ignore_ascii_case(from)) {
            None => return Err(format!("{} is fed from {from}, which is no rail or supply in {RAILS}.", bud.rails[at].name)),
            Some(p) if seen.contains(&p) => {
                let ring: Vec<&str> = seen.iter().chain([&p]).map(|i| bud.rails[*i].name.as_str()).collect();
                return Err(format!("The feeds of the rails go round in a circle: {}.", ring.join(" from ")));
            }
            Some(p) => {
                seen.push(p);
                at = p;
            }
        }
    }
}

struct Measured<'a> {
    bud: &'a Budget,
    volts: &'a [Result<Got, String>],
    amps: &'a [Result<Got, String>],
}

impl Measured<'_> {
    /// The rails that are fed from rail `k`.
    fn fed(&self, k: usize) -> Vec<usize> {
        (0..self.bud.rails.len()).filter(|c| self.bud.rails[*c].from.eq_ignore_ascii_case(&self.bud.rails[k].name)).collect()
    }

    /// Why a capture of rail `k`, or of a rail fed from it, could not be used.
    fn unsure(&self, k: usize) -> Option<String> {
        let own = [&self.volts[k], &self.amps[k]].into_iter().find_map(|g| g.as_ref().ok().and_then(|g| g.unsure.clone()));
        own.or_else(|| self.fed(k).into_iter().find_map(|c| self.unsure(c)))
    }

    /// Why the current of rail `k`, or of a rail fed from it, is not known: it reads below zero. A total with it is too small.
    fn back(&self, k: usize) -> Option<String> {
        let own = self.amps[k].as_ref().ok().filter(|g| g.back).and_then(|g| g.unsure.clone());
        own.or_else(|| self.fed(k).into_iter().find_map(|c| self.back(c)))
    }

    /// Why nothing passes that these rails are part of. A current below zero is said first.
    fn open(&self, rails: &[usize]) -> Option<String> {
        rails.iter().find_map(|k| self.back(*k)).or_else(|| rails.iter().find_map(|k| self.unsure(*k)))
    }

    /// Rail `k` and those fed from it whose current reads below zero within its doubt. In a total they count as 0 A.
    fn nothing(&self, k: usize) -> Vec<&str> {
        let own = self.amps[k].as_ref().is_ok_and(|g| g.value < 0. && !g.back).then_some(self.bud.rails[k].name.as_str());
        own.into_iter().chain(self.fed(k).into_iter().flat_map(|c| self.nothing(c))).collect()
    }

    /// The power that rail `k` takes in, with the rails fed from it: (its own load + theirs) / efficiency. Watts, and the terms
    /// as words.
    fn takes(&self, k: usize) -> Result<(Span, String), String> {
        let r = &self.bud.rails[k];
        let (v, i) = (self.volts[k].as_ref().map_err(|e| format!("{}: {e}", r.name))?, self.amps[k].as_ref().map_err(|e| format!("{}: {e}", r.name))?);
        let eff = r.efficiency.ok_or_else(|| format!("{} has no efficiency in {RAILS}, so the power it takes in is not known. 100 % is never assumed. Add `efficiency 85 %` (or what its data sheet gives) to its line.", r.name))?;
        let (amps, off) = (i.counted(), v.doubt + v.above);
        let mut load = Span { at: v.value * amps.at, up: off * i.value.abs() + amps.up * v.value.abs(), down: off * amps.at + amps.down * v.value.abs() };
        let mut terms = format!("{} {}", r.name, quarter_report::text(load.at, "W"));
        for c in self.fed(k) {
            let (p, t) = self.takes(c)?;
            load = load.plus(p);
            terms += &format!(" + {t}");
        }
        Ok((Span { at: load.at / eff, up: load.up / eff, down: load.down / eff }, format!("({terms}) / {}", quarter_report::text(eff * 100., "%"))))
    }
}

/// These sentences as one text, without the empty ones.
fn joined(all: &[&str]) -> String {
    all.iter().copied().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(". ")
}

/// Said of a sum that has a current below zero in it and is over its limit all the same.
const LEAST: &str = "The total is no less than this";

/// What was done with the readings of these rails, as a sentence. Empty when there is none.
fn as_nothing(rails: &[&str]) -> String {
    match rails {
        [] => String::new(),
        [one] => format!("The current of {one} reads below zero, within its doubt, and counts as 0 A"),
        _ => format!("The currents of {} read below zero, within their doubt, and count as 0 A", rails.join(", ")),
    }
}

/// A FAIL stands. Anything else is Not checked when a capture of it could not be used.
fn whole(answer: Answer, unsure: Option<&str>) -> Answer {
    match unsure {
        Some(why) if answer != Answer::Crossed => Answer::NotChecked(why.into()),
        _ => answer,
    }
}

fn limit(text: &str, what: &'static str, of: &str, least: Option<f64>, most: Option<f64>, unit: &str) -> Limit {
    Limit { text: text.into(), file: Some(RAILS.into()), of: of.into(), what, least, most, unit: unit.into(), requirement: None }
}

/// When the sample was that is furthest from this value: the first one when several are. Empty when all are as far.
fn furthest(b: &Bench, row: usize, from: f64) -> Vec<f64> {
    let r = &b.rows[row];
    let (mut best, mut least): (Option<(f64, f64)>, f64) = (None, f64::INFINITY);
    for (t, v) in b.files[r.file].time.iter().zip(&r.samples).filter(|(_, v)| v.is_finite()) {
        let far = (v - from).abs();
        least = least.min(far);
        if best.is_none_or(|(most, _)| far > most) {
            best = Some((far, *t));
        }
    }
    best.filter(|(most, _)| *most > least).map(|(_, t)| t).into_iter().collect()
}

/// Holds the plan against what was measured, and adds its answers after those of the limits, in the order of the plan.
pub fn add(b: &mut Bench) {
    b.power_from = None;
    b.power_current.clear();
    let Ok(bud) = parse(&b.power_text) else { return };
    if bud.rails.is_empty() && bud.supplies.is_empty() {
        return;
    }
    let tolerance = |r: &Rail| match r.tol {
        Tol::Percent(p) => (r.volts * (1. - p / 100.), r.volts * (1. + p / 100.)),
        Tol::Volts(d) => (r.volts - d, r.volts + d),
    };
    let each_volts: Vec<_> = bud.rails.iter().map(|r| get(b, &r.name, false, tolerance(r), r.max_amps)).collect();
    let each_amps: Vec<_> = bud.rails.iter().map(|r| get(b, &r.name, true, tolerance(r), r.max_amps).map(|l| right_way(l, r.max_amps))).collect();
    let volts: Vec<_> = bud.rails.iter().zip(&each_volts).map(|(r, l)| l.clone().and_then(|l| summary(&l, false, r.volts))).collect();
    let amps: Vec<_> = each_amps.iter().map(|l| l.clone().and_then(|l| summary(&l, true, 0.))).collect();
    let roots: Vec<_> = (0..bud.rails.len()).map(|k| root(&bud, k)).collect();
    // With the row that the value was read in and the place in it.
    let mut out = vec![];
    let m = Measured { bud: &bud, volts: &volts, amps: &amps };
    let mut b_rows: Vec<CurrentRow> = vec![];
    let no = |why: &str| (None, String::new(), Answer::NotChecked(why.into()), None);
    for (k, r) in bud.rails.iter().enumerate() {
        let (lo, hi) = tolerance(r);
        let l = limit(&r.text, "Rail voltage", &r.name, Some(lo), Some(hi), "V");
        let held = each_volts[k].as_ref().map(|l| worst(l, false, r.volts, |g| hold(g.value, g.doubt, Some(lo), Some(hi), &g.why)));
        let read_in = held.as_ref().ok().and_then(|h| h.as_ref()).and_then(|h| h.0.row);
        let (value, found, answer, doubt) = match held {
            Err(e) => no(e),
            Ok(None) => no("No voltage was measured."),
            Ok(Some((g, answer))) => (Some(g.value), format!("{}, {}", quarter_report::beside(g.value, &[lo, hi], "V"), g.source), answer, Some(g.doubt)),
        };
        let at = read_in.map_or_else(Vec::new, |k| furthest(b, k, r.volts));
        out.push((l, value, found, answer, doubt, read_in, at));
        let l = limit(&r.text, "Rail current", &r.name, None, Some(r.max_amps), "A");
        // What its own loads draw, and what the rails fed from it draw from it: their power in, over this rail's voltage. The
        // doubt of that is the doubt of their power and of this rail's voltage.
        let kids = m.fed(k);
        let down: Result<Span, String> = if kids.is_empty() {
            Ok(Span::default())
        } else {
            volts[k].as_ref().map_err(|e| format!("{}: {e}", r.name)).and_then(|v| {
                let w = kids.iter().try_fold(Span::default(), |w, c| m.takes(*c).map(|t| w.plus(t.0))).map_err(|e| format!("The current that the rails fed from {} draw from it is not known. {e}", r.name))?;
                if v.value - v.doubt - v.below <= 0. {
                    return Err(format!("{} reads {}, so the current that it feeds on cannot be told.", r.name, quarter_report::text(v.value, "V")));
                }
                let at = w.at / v.value;
                let off = at.abs() * (v.doubt + v.below);
                Ok(Span { at, up: (w.up + off) / v.value, down: (w.down + off) / v.value })
            })
        };
        let below = kids.iter().any(|c| m.back(*c).is_some());
        let under = m.open(&kids).or_else(|| volts[k].as_ref().ok().filter(|_| !kids.is_empty()).and_then(|v| v.unsure.clone()));
        let held = match (&each_amps[k], &down) {
            (Err(e), _) | (_, Err(e)) => Err(e),
            (Ok(l), Ok(d)) => worst(l, true, 0., |g| {
                let own = g.counted();
                // The larger doubt is named: a meter whose error was not given is not "off by 0 A".
                let fed = format!("What the rails fed from {} draw from it may be off by {}.", r.name, quarter_report::text(d.up, "A"));
                own.plus(*d).held(r.max_amps, if d.up > own.up { &fed } else { &g.why })
            }).map(|x| (x, *d)).ok_or(&r.text),
        };
        let read_in = held.as_ref().ok().and_then(|h| h.0.0.row);
        let (value, found, answer, doubt, row) = match held {
            Err(e) => {
                let (v, f, a, d) = no(e);
                (v, f, a, d, CurrentRow { rail: r.name.clone(), own: amps[k].as_ref().ok().map(|g| g.value), downstream: None, total: None, max: r.max_amps, note: e.clone() })
            }
            Ok(((g, answer), d)) => {
                let why = if g.back { g.unsure.clone() } else { under.or_else(|| g.unsure.clone()) };
                let answer = whole(answer, why.as_deref());
                let total = g.counted().plus(d);
                // A rail that feeds nothing shows what was read, also a little below zero.
                let shown = if kids.is_empty() { g.value } else { total.at };
                let zero = as_nothing(&m.nothing(k));
                // With a current that reads below zero in it the sum is too small. Only that it is over the max can be told.
                let short = g.back || below;
                let known = !short || answer == Answer::Crossed;
                let least = if short && known { LEAST } else { "" };
                let note = joined(&[least, why.as_deref().unwrap_or_default(), zero.as_str()]);
                let more = if least.is_empty() { zero } else { note.clone() };
                let row = CurrentRow { rail: r.name.clone(), own: Some(g.value), downstream: Some(d.at).filter(|_| known || !below), total: Some(total.at).filter(|_| known), max: r.max_amps, note };
                if known || kids.is_empty() {
                    let split = if kids.is_empty() { String::new() } else { format!("Own {}, downstream {}", quarter_report::text(g.value, "A"), quarter_report::text(d.at, "A")) };
                    let power = volts[k].as_ref().ok().filter(|_| shown >= 0.).map_or(String::new(), |v| format!("Power {} ({} x {})", quarter_report::text(v.value * shown, "W"), quarter_report::text(v.value, "V"), quarter_report::text(shown, "A")));
                    let value = format!("{}, {}", quarter_report::beside(shown, &[r.max_amps], "A"), g.source);
                    (Some(shown), joined(&[value.as_str(), split.as_str(), power.as_str(), more.as_str()]), answer, Some(total.up.max(if kids.is_empty() { g.doubt } else { 0. })), row)
                } else {
                    (None, String::new(), answer, None, row)
                }
            }
        };
        b_rows.push(row);
        out.push((l, value, found, answer, doubt, read_in, vec![]));
        if let Err(e) = &roots[k] {
            let (value, found, answer, doubt) = no(e);
            out.push((limit(&r.text, "Rail input", &r.name, None, None, "W"), value, found, answer, doubt, None, vec![]));
        }
    }
    let broken = roots.iter().find_map(|r| r.as_ref().err());
    for (s, sup) in bud.supplies.iter().enumerate() {
        let most = sup.volts * sup.max_amps;
        let l = limit(&sup.text, "Supply load", &sup.name, None, Some(most), "W");
        let fed: Vec<usize> = (0..bud.rails.len()).filter(|k| roots[*k].as_ref().is_ok_and(|r| *r == s) && bud.rails[*k].from.eq_ignore_ascii_case(&sup.name)).collect();
        let total = match (broken, fed.is_empty()) {
            (Some(why), _) => Err(format!("Which supply feeds every rail is not known, so the load of {} is not known. {why}", sup.name)),
            (None, true) => Err(format!("No rail is fed from {} in {RAILS}, so there is no load to add up.", sup.name)),
            (None, false) => fed.iter().try_fold((Span::default(), vec![]), |(w, mut t), k| {
                let (p, text) = m.takes(*k)?;
                t.push(text);
                Ok::<_, String>((w.plus(p), t))
            }),
        };
        let (value, found, answer, doubt) = match total {
            Err(e) => no(&e),
            Ok((w, terms)) => {
                let why = m.open(&fed);
                let short = fed.iter().any(|k| m.back(*k).is_some());
                let answer = whole(w.held(most, "The loads are within their accuracy and two ADC steps of the limit."), why.as_deref());
                if short && answer != Answer::Crossed {
                    // The sum is too small, so it is not given.
                    no(answer.why())
                } else {
                    let zero = as_nothing(&fed.iter().flat_map(|k| m.nothing(*k)).collect::<Vec<_>>());
                    let least = if short { joined(&[LEAST, why.as_deref().unwrap_or_default()]) } else { String::new() };
                    let sum = format!("{}, {} at {}: {}", quarter_report::beside(w.at, &[most], "W"), quarter_report::text(w.at / sup.volts, "A"), quarter_report::text(sup.volts, "V"), terms.join(" + "));
                    (Some(w.at), joined(&[sum.as_str(), least.as_str(), zero.as_str()]), answer, Some(w.up))
                }
            }
        };
        out.push((l, value, found, answer, doubt, None, vec![]));
    }
    b.power_current = b_rows;
    b.power_from = Some(b.limits.all.len());
    for (l, value, found, answer, doubt, other, at) in out {
        b.limits.all.push(l);
        b.verdicts.push(Verdict { limit: b.limits.all.len() - 1, file: None, row: None, value, found, answer, doubt, seen: false, at, other });
    }
}
