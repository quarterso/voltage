//! The table of loads: input and output, voltage and current, at each point. Efficiency, its curve over the load, and the
//! regulation of the output against load and input.
//!
//! A load that was not measured is never made up: between two measured loads the value lies on a straight line and the row
//! says so, and beyond the last one it is Not checked.

use quarter_report::{exact, text};

use super::spec::{Loads as At, Spec, Want, What};
use super::{head, Found};

/// Two inputs this near are one input, and a load this near to the one that is asked is that load.
const SAME_INPUT: f64 = 0.02;
const SAME_LOAD: f64 = 0.01;
/// The smallest load of a load regulation is at most this part of the rated current, unless the line says `from`.
const LIGHT: f64 = 0.1;

#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// Vin, Iin, Vout, Iout.
    pub read: [f64; 4],
    pub power_in: f64,
    pub power_out: f64,
    /// In percent. None without a load.
    pub efficiency: Option<f64>,
    /// How far the efficiency may be off by the accuracies of the four meters at their worst, in points of percent.
    pub doubt: f64,
    /// The same for the output voltage, in volts.
    pub vout_doubt: f64,
}

impl Point {
    fn load(&self) -> f64 {
        self.read[3]
    }

    fn vout(&self) -> f64 {
        self.read[2]
    }
}

/// The points at one input voltage, from the smallest load.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub vin: f64,
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub groups: Vec<Group>,
    /// Rows that could not be used: which, and why.
    pub left: Vec<(String, String)>,
    pub notes: Vec<String>,
    /// Why nothing of it can pass: the file was cut off.
    pub cut: Option<String>,
}

const NAMES: [(&str, &str, &[&str]); 4] = [
    ("Vin", "V", &["vin", "vinput", "inputvoltage", "voltagein", "vi"]),
    ("Iin", "A", &["iin", "iinput", "inputcurrent", "currentin", "ii"]),
    ("Vout", "V", &["vout", "voutput", "outputvoltage", "voltageout", "vo"]),
    ("Iout", "A", &["iout", "ioutput", "outputcurrent", "currentout", "io", "iload", "loadcurrent", "load"]),
];

fn norm(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase()
}

/// What an efficiency may be off by, in points of percent, when each of the four readings is off by all its accuracy and to
/// the worse side: `(1 + a)(1 + b) / ((1 - c)(1 - d)) - 1` of it.
fn doubt(read: &[f64; 4], efficiency: f64, s: &Spec) -> f64 {
    let part = |i: usize| s.meters[i].map_or(0., |a| if read[i] == 0. { f64::INFINITY } else { a.of(read[i]) / read[i].abs() });
    let (up, down) = ((1. + part(2)) * (1. + part(3)), (1. - part(0)).max(0.) * (1. - part(1)).max(0.));
    if down > 0. && up.is_finite() { (efficiency * (up / down - 1.)).min(100.) } else { 100. }
}

pub fn read(bytes: &[u8], file: &str, s: &Spec) -> Result<Table, String> {
    let rows = crate::csv::read_table(&String::from_utf8_lossy(bytes));
    let columns = |r: &[String]| -> Vec<Vec<usize>> { NAMES.iter().map(|n| r.iter().enumerate().filter(|(_, c)| n.2.contains(&norm(&head(c).0).as_str())).map(|(i, _)| i).collect()).collect() };
    let at = rows.iter().take(60).position(|r| columns(r).iter().all(|c| !c.is_empty())).ok_or("it has no header with the four columns Vin (V), Iin (A), Vout (V) and Iout (A)")?;
    let found = columns(&rows[at]);
    let mut first = at + 1;
    // A row of units under the names.
    let below = rows.get(first).filter(|r| r.iter().any(|c| !c.trim().is_empty()) && r.iter().all(|c| c.trim().is_empty() || super::spec::unit(c.trim().trim_matches(['(', ')', '[', ']'])).is_some()));
    first += usize::from(below.is_some());
    let wide = crate::csv::width(&rows[at]).max(below.map_or(0, |r| crate::csv::width(r)));
    let kind = crate::csv::Last::of(Some(rows[at].as_slice()), wide, &rows[first..]);
    let mut take = [(0usize, 1f64); 4];
    for (k, (name, unit, _)) in NAMES.iter().enumerate() {
        let [i] = found[k][..] else { return Err(format!("{} columns are called {name}, so it is not known which one is meant", found[k].len())) };
        let u = head(&rows[at][i]).1.or_else(|| below.and_then(|r| r.get(i)).and_then(|c| super::spec::unit(c.trim().trim_matches(['(', ')', '[', ']']))));
        match u {
            Some((scale, u)) if u == *unit => take[k] = (i, scale),
            Some((_, u)) => return Err(format!("the column {name} is in {u}, and it has to be in {unit}")),
            None => return Err(format!("the column {name} has no unit. Name it in its header, such as {name} ({unit})")),
        }
    }
    let mut t = Table { cut: super::cut_off(bytes), ..Table::default() };
    t.notes.extend(t.cut.clone());
    let last = if t.cut.is_some() { (rows.len() - 1).max(first) } else { rows.len() };
    let mut all: Vec<Point> = vec![];
    for (n, r) in rows[first..last].iter().enumerate() {
        let cells = take.map(|(i, scale)| r.get(i).and_then(|c| c.trim().parse::<f64>().ok()).filter(|v| v.is_finite()).map(|v| v * scale));
        // A line of words under the table is no point that was lost.
        if cells.iter().all(Option::is_none) {
            if r.iter().any(|c| !c.trim().is_empty()) {
                t.notes.push(format!("Row {} of the data has no number in the four columns. It is taken for a remark.", n + 1));
            }
            continue;
        }
        let mut no = |why: String| t.left.push((format!("{file} row {} of the data", n + 1), why));
        if crate::csv::moved(r, wide, &kind) {
            no(format!("the row {}. {}", crate::csv::too_wide(r, wide), crate::csv::TORN));
            continue;
        }
        if let Some(k) = cells.iter().position(Option::is_none) {
            no(format!("{} is no number, so the point was not used", NAMES[k].0));
            continue;
        }
        let read = cells.map(Option::unwrap_or_default);
        if let Some(k) = (0..4).find(|k| read[*k] < 0.) {
            no(format!("{} is below 0: {}. The leads of a meter may be swapped, so the point was not used", NAMES[k].0, text(read[k], NAMES[k].1)));
            continue;
        }
        let (power_in, power_out) = (read[0] * read[1], read[2] * read[3]);
        if !power_in.is_finite() || !power_out.is_finite() || read[0] == 0. {
            no("the input voltage is 0, or a number is too large, so the point was not used".into());
            continue;
        }
        if read[3] > 0. && power_in == 0. {
            no("it has a load and no input current, so the point was not used".into());
            continue;
        }
        let efficiency = (read[3] > 0.).then(|| power_out / power_in * 100.);
        let d = efficiency.map_or(0., |e| doubt(&read, e, s));
        if let Some(e) = efficiency.filter(|e| !e.is_finite() || e - d > 100.) {
            no(format!("the efficiency comes to {}, over 100 %. A meter or a column is wrong, so the point was not used", text(e, "%")));
            continue;
        }
        let vout_doubt = s.meters[2].map_or(0., |a| a.of(read[2]));
        all.push(Point { read, power_in, power_out, efficiency, doubt: d, vout_doubt });
    }
    if all.is_empty() {
        return Err(t.left.first().map_or("it has a header and no row with numbers".into(), |l| format!("no row of it could be used. {}: {}", l.0, l.1)));
    }
    all.sort_by(|a, b| a.read[0].total_cmp(&b.read[0]));
    let mut groups: Vec<Vec<Point>> = vec![];
    for p in all {
        match groups.last_mut().filter(|g| p.read[0] <= g[0].read[0] * (1. + SAME_INPUT)) {
            Some(g) => g.push(p),
            None => groups.push(vec![p]),
        }
    }
    t.groups = groups.into_iter().map(|mut points| {
        points.sort_by(|a, b| a.load().total_cmp(&b.load()));
        Group { vin: points.iter().map(|p| p.read[0]).sum::<f64>() / points.len() as f64, points }
    }).collect();
    Ok(t)
}

/// A value at a load, how far it may be off, and where it is from.
struct Read {
    value: f64,
    doubt: f64,
    /// Empty when it was measured at that load, else the two loads it lies between.
    between: Option<(f64, f64)>,
}

impl Read {
    fn words(&self) -> String {
        self.between.map_or("measured".into(), |(a, b)| format!("interpolated between {} and {} (not measured there)", exact(a, "A"), exact(b, "A")))
    }
}

/// The value at a load, and of several readings there the lowest. What lies between two loads is on a straight line. Nothing beyond
/// the first and the last.
fn at(g: &Group, load: f64, of: impl Fn(&Point) -> Option<(f64, f64)>) -> Result<Read, String> {
    let all: Vec<(f64, f64, f64)> = g.points.iter().filter_map(|p| of(p).map(|(v, d)| (p.load(), v, d))).collect();
    if let Some(p) = all.iter().filter(|p| (p.0 - load).abs() <= SAME_LOAD * load).min_by(|a, b| a.1.total_cmp(&b.1)) {
        return Ok(Read { value: p.1, doubt: p.2, between: None });
    }
    let input = text(g.vin, "V");
    let lowest = |n: (f64, f64, f64)| all.iter().copied().filter(|p| (p.0 < load) == (n.0 < load) && (p.0 - n.0).abs() <= SAME_LOAD * n.0).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or(n);
    match (all.iter().rev().find(|p| p.0 < load), all.iter().find(|p| p.0 > load)) {
        (Some(a), Some(b)) => {
            let (a, b) = (lowest(*a), lowest(*b));
            Ok(Read { value: a.1 + (b.1 - a.1) * (load - a.0) / (b.0 - a.0), doubt: a.2.max(b.2), between: Some((a.0, b.0)) })
        }
        (Some(a), None) => Err(format!("{} was not measured with {input} in: the largest load there is {}. Nothing is worked out beyond it.", exact(load, "A"), exact(a.0, "A"))),
        (None, Some(b)) => Err(format!("{} was not measured with {input} in: the smallest load there is {}. Nothing is worked out below it.", exact(load, "A"), exact(b.0, "A"))),
        (None, None) => Err(format!("With {input} in there is no point with a load.")),
    }
}

impl Table {
    pub fn at_input(&self, vin: f64) -> Result<&Group, String> {
        self.groups.iter().filter(|g| (g.vin - vin).abs() <= SAME_INPUT * vin).min_by(|a, b| (a.vin - vin).abs().total_cmp(&(b.vin - vin).abs())).ok_or_else(|| {
            let has: Vec<String> = self.groups.iter().take(8).map(|g| text(g.vin, "V")).collect();
            format!("Nothing was measured with {} in. The table has {}.", exact(vin, "V"), has.join(", "))
        })
    }

    pub fn len(&self) -> usize {
        self.groups.iter().map(|g| g.points.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

const WHY: &str = "from the accuracies given for the meters, each at its worst";

/// Holds one line of the specification against the table.
pub fn judge(w: &Want, s: &Spec, t: &Table) -> Found {
    let r = match w.what {
        What::Efficiency { loads, vin } => t.at_input(vin.unwrap_or(s.nominal)).and_then(|g| match loads {
            At::At(load) => point(w, g, load),
            At::Over(a, b) => curve(w, g, a, b),
        }),
        What::LoadRegulation { vin, from } => t.at_input(vin.unwrap_or(s.nominal)).and_then(|g| load_regulation(w, s, g, from)),
        What::LineRegulation { load } => line_regulation(w, s, t, load.unwrap_or(s.rated)),
        What::Output => output(w, s, t),
        _ => Err("The table of loads does not say this.".into()),
    };
    r.unwrap_or_else(Found::no).only_seen(t.cut.clone())
}

fn eff(p: &Point) -> Option<(f64, f64)> {
    p.efficiency.map(|e| (e, p.doubt))
}

fn point(w: &Want, g: &Group, load: f64) -> Result<Found, String> {
    let r = at(g, load, eff)?;
    Ok(Found::hold(w, r.value, r.doubt, &format!("{} with {} in", r.words(), text(g.vin, "V")), WHY))
}

/// The curve between two loads: its worst point, and where it lies under the limit.
fn curve(w: &Want, g: &Group, from: f64, to: f64) -> Result<Found, String> {
    let (a, b) = (at(g, from, eff)?, at(g, to, eff)?);
    let inside = g.points.iter().filter(|p| p.load() > from && p.load() < to).filter_map(|p| eff(p).map(|(v, d)| (p.load(), v, d)));
    let all: Vec<(f64, f64, f64)> = std::iter::once((from, a.value, a.doubt)).chain(inside).chain([(to, b.value, b.doubt)]).collect();
    let least = w.least.unwrap_or(0.);
    let worst = all.iter().min_by(|x, y| x.1.total_cmp(&y.1)).copied().unwrap_or((from, a.value, a.doubt));
    // Where it dips under: each stretch from the load where it goes under to the one where it comes back.
    let cross = |x: &(f64, f64, f64), y: &(f64, f64, f64)| x.0 + (y.0 - x.0) * (least - x.1) / (y.1 - x.1);
    let (mut dips, mut open) = (vec![], None);
    for (i, p) in all.iter().enumerate() {
        if p.1 < least && open.is_none() {
            open = Some(if i == 0 { p.0 } else { cross(&all[i - 1], p) });
        } else if p.1 >= least {
            if let Some(o) = open.take() {
                dips.push((o, cross(&all[i - 1], p)));
            }
        }
    }
    dips.extend(open.map(|o| (o, to)));
    let under: Vec<String> = dips.iter().take(4).map(|(a, b)| if a == b { format!("at {}", text(*a, "A")) } else { format!("from {} to {}", text(*a, "A"), text(*b, "A")) }).collect();
    let mut tail = format!("lowest of {} points, at {} with {} in", all.len(), text(worst.0, "A"), text(g.vin, "V"));
    if !under.is_empty() {
        tail += &format!(". Under {} {}", exact(least, "%"), under.join(" and "));
    }
    let ends: Vec<String> = [(from, &a), (to, &b)].iter().filter(|e| e.1.between.is_some()).map(|(l, r)| format!("{} is {}", exact(*l, "A"), r.words())).collect();
    if !ends.is_empty() {
        tail += &format!(". {}", ends.join(", "));
    }
    // The worst point by its answer: one that lies higher can still be too near to its limit to call.
    let each = all.iter().map(|p| Found::hold(w, p.1, p.2, &tail, WHY));
    let mut out = Found::hold(w, worst.1, worst.2, &tail, WHY);
    if out.passed() {
        if let Some(open) = each.into_iter().find(|f| !f.passed()) {
            out.answer = open.answer;
        }
    }
    Ok(out)
}

/// A change of the output in the unit of its limit: volts, or percent of the output that is asked for.
fn change(w: &Want, s: &Spec, volts: f64) -> f64 {
    if w.unit == "%" { volts / s.vout * 100. } else { volts }
}

fn spread(all: &[(f64, f64)]) -> (f64, f64) {
    let (lo, hi) = all.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, p| (a.0.min(p.0), a.1.max(p.0)));
    (hi - lo, 2. * all.iter().map(|p| p.1).fold(0., f64::max))
}

const TWICE: &str = "from the accuracy given for the Vout meter, counted for both readings";

/// The lowest and the highest output at a load.
fn volts(g: &Group, load: f64) -> Result<[Read; 2], String> {
    let low = at(g, load, |p| Some((p.vout(), p.vout_doubt)))?;
    let high = at(g, load, |p| Some((-p.vout(), p.vout_doubt)))?;
    Ok([low, Read { value: -high.value, ..high }])
}

fn load_regulation(w: &Want, s: &Spec, g: &Group, from: Option<f64>) -> Result<Found, String> {
    let top = volts(g, s.rated)?;
    let low = match from {
        Some(a) => a,
        None => {
            let p = g.points.first().ok_or("There is no point.")?;
            if p.load() > LIGHT * s.rated {
                return Err(format!("The smallest load measured with {} in is {}, over 10 % of the rated {}. Measure a light load, or name where it starts: load regulation <= 1 % from {}.", text(g.vin, "V"), exact(p.load(), "A"), exact(s.rated, "A"), exact(p.load(), "A")));
            }
            p.load()
        }
    };
    let first = volts(g, low)?;
    if low >= s.rated {
        return Err("The smallest load is not under the rated current.".into());
    }
    // The points between count too: an output that sags in the middle is no better than one that sags at the end.
    let mut all: Vec<(f64, f64)> = first.iter().chain(&top).map(|r| (r.value, r.doubt)).collect();
    all.extend(g.points.iter().filter(|p| p.load() > low && p.load() < s.rated).map(|p| (p.vout(), p.vout_doubt)));
    let (dv, doubt) = spread(&all);
    let mut tail = format!("{} from {} to {} with {} in", text(dv, "V"), exact(low, "A"), exact(s.rated, "A"), text(g.vin, "V"));
    for (l, r) in [(low, &first[0]), (s.rated, &top[0])].iter().filter(|e| e.1.between.is_some()) {
        tail += &format!(". {} is {}", exact(*l, "A"), r.words());
    }
    Ok(Found::hold(w, change(w, s, dv), change(w, s, doubt), &tail, TWICE))
}

/// The inputs of the table that lie in the range asked for, and why they do not reach both of its ends.
fn inputs<'a>(s: &Spec, t: &'a Table) -> (Vec<&'a Group>, Option<String>) {
    let (lo, hi) = s.vin;
    let all: Vec<&Group> = t.groups.iter().filter(|g| g.vin >= lo * (1. - SAME_INPUT) && g.vin <= hi * (1. + SAME_INPUT)).collect();
    let short = match (all.first(), all.last()) {
        (Some(a), Some(b)) if a.vin <= lo * (1. + SAME_INPUT) && b.vin >= hi * (1. - SAME_INPUT) => None,
        (Some(a), Some(b)) => Some(format!("Measured with {} in, and the range is {}.", if all.len() == 1 { text(a.vin, "V") } else { quarter_report::both(a.vin, b.vin, "V") }, quarter_report::both(lo, hi, "V"))),
        _ => Some(format!("Nothing was measured inside the input range of {}.", quarter_report::both(lo, hi, "V"))),
    };
    (all, short)
}

fn line_regulation(w: &Want, s: &Spec, t: &Table, load: f64) -> Result<Found, String> {
    if s.vin.0 == s.vin.1 {
        return Err("The specification names one input voltage and no range, so there is nothing to regulate against.".into());
    }
    let (all, short) = inputs(s, t);
    let (mut got, mut count) = (vec![], 0);
    let mut why = short;
    let mut lines = false;
    for (i, g) in all.iter().enumerate() {
        match volts(g, load) {
            Ok(r) => {
                count += 1;
                lines |= r[0].between.is_some();
                got.extend(r.iter().map(|r| (r.value, r.doubt)));
            }
            // Both ends of the range have to have the load.
            Err(e) if i == 0 || i + 1 == all.len() => why = why.or(Some(e)),
            Err(_) => {}
        }
    }
    if count < 2 {
        return Err(why.unwrap_or_else(|| "It takes two input voltages, and the table has one.".into()));
    }
    let (dv, doubt) = spread(&got);
    let mut tail = format!("{} over {} inputs at {}", text(dv, "V"), count, exact(load, "A"));
    if lines {
        tail += ". Some of it is interpolated between two measured loads";
    }
    // What was seen can only grow with the rest of the range: it can fail, and it cannot pass.
    Ok(Found::hold(w, change(w, s, dv), change(w, s, doubt), &tail, TWICE).only_seen(why))
}

fn output(w: &Want, s: &Spec, t: &Table) -> Result<Found, String> {
    let (groups, short) = inputs(s, t);
    let all: Vec<(&Group, &Point)> = groups.iter().flat_map(|g| g.points.iter().map(move |p| (*g, p))).filter(|(_, p)| p.load() <= s.rated * (1. + SAME_LOAD)).collect();
    let room = |v: f64| (v - w.least.unwrap_or(f64::NEG_INFINITY)).min(w.most.unwrap_or(f64::INFINITY) - v);
    let Some((g, p)) = all.iter().min_by(|a, b| (room(a.1.vout()) - a.1.vout_doubt).total_cmp(&(room(b.1.vout()) - b.1.vout_doubt))) else { return Err(short.unwrap_or_else(|| "No point lies inside the input range and the rated current.".into())) };
    // Both ends of the input range have to have the rated current: the lowest input with the full load is the hardest point of a buck.
    let most = |end: &dyn Fn(f64) -> bool| all.iter().filter(|x| end(x.0.vin)).map(|x| x.1.load()).fold(0., f64::max);
    let ends = [(s.vin.0, most(&|v| v <= s.vin.0 * (1. + SAME_INPUT))), (s.vin.1, most(&|v| v >= s.vin.1 * (1. - SAME_INPUT)))];
    let short = short.or_else(|| ends.iter().find(|e| e.1 < s.rated * (1. - SAME_LOAD)).map(|e| format!("The largest load measured with {} in is {}, and the rated current is {}.", exact(e.0, "V"), exact(e.1, "A"), exact(s.rated, "A"))));
    let tail = format!("nearest to its limit of {} points, at {} with {} in", all.len(), exact(p.load(), "A"), text(g.vin, "V"));
    Ok(Found::hold(w, p.vout(), p.vout_doubt, &tail, "from the accuracy given for the Vout meter").only_seen(short))
}
