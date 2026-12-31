//! `.step`: the circuit worked out again for each value of a parameter, the temperature or a source, as LTspice does.
//! Up to three levels, one inside the other. Each run gives its own curves, named with the values of its step:
//! `V(out) [C=10n]`. The operating points of all steps become one more plot, "Steps at rest", along the first level.
//!
//! The forms read are LTspice's:
//! `.step param C list 10n 100n 1u`, `.step param R 1k 10k 1k`, `.step oct param F 1k 16k 2`, `.step dec param R 1k 1Meg 3`,
//! `.step temp -40 85 25`, `.step V1 0 5 1`, and a parameter of a model, `.step NPN 2N2222(VAF) 50 100 25` or PSpice's
//! `.STEP RES RMOD(R) 0.9 1.1 0.1`. PSpice's `.MC 100 ...` is a hundred runs with random values, and `.WCASE` every corner.

use crate::netlist::{Circuit, Fault, Files};
use crate::sim::{Plot, Series};
use crate::units::{eng, parse_number};

/// More levels than this are refused, with the line of the first one too many.
pub const MOST_LEVELS: usize = 3;
/// More runs than this are refused: each is a whole simulation.
pub const MOST_RUNS: usize = 500;
/// Points of a curve that has to be put on shared points, at most.
const MOST_POINTS: usize = 20_000;

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    Param(String),
    Temp,
    /// A voltage or current source, by its name.
    Source(String),
}

impl What {
    pub fn name(&self) -> &str {
        match self {
            What::Param(n) | What::Source(n) => n,
            What::Temp => "temp",
        }
    }

    pub fn unit(&self) -> &'static str {
        match self {
            What::Temp => "°C",
            What::Source(n) if n.to_ascii_lowercase().starts_with('i') => "A",
            What::Source(_) => "V",
            What::Param(_) => "",
        }
    }
}

/// One `.step` line, or a `.temp` line with more than one temperature.
#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    pub what: What,
    pub values: Vec<f64>,
    pub line: usize,
}

/// One run: a value for each level, the first level changing fastest.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub set: Vec<(What, f64)>,
    /// "C=10n, temp=27"
    pub label: String,
}

/// The `.step` lines of a netlist, and its text with those lines made comments, so that it reads as before without
/// them. Line numbers stay. Anything that cannot be read is a fault with its line. `.temp 25 85` is a run at each of the
/// two, as `.step temp list 25 85`.
pub fn read(text: &str) -> (Vec<Level>, String, Vec<Fault>) {
    let (mut levels, mut faults, mut out) = (vec![], vec![], String::with_capacity(text.len()));
    // A `.temp` line gave the temperatures.
    let mut from_list = false;
    let text = &crate::netlist::unfold(text, &[".step"]);
    for (i, l) in text.lines().enumerate() {
        let words: Vec<&str> = l.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
        let written: Vec<&str> = l.split(';').next().unwrap_or_default().split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).take_while(|w| *w != "$").collect();
        let temps = written.len() > 2 && written[0].eq_ignore_ascii_case(".temp");
        if i == 0 || !temps && !words.first().is_some_and(|w| w.eq_ignore_ascii_case(".step")) {
            out.push_str(l);
            out.push('\n');
            continue;
        }
        out.push_str("* ");
        out.push_str(l);
        out.push('\n');
        let line = i + 1;
        let read = if temps { level(&[&["temp", "list"][..], &written[1..]].concat()) } else { level(&words[1..]) };
        let again = if temps { levels.iter().any(|l: &Level| l.what == What::Temp) } else { from_list && matches!(&read, Ok((What::Temp, _))) };
        if again {
            faults.push(Fault::new(line, words[0], "the temperature is stepped twice, by a .temp with more than one temperature and by another line. Keep one of them"));
            continue;
        }
        from_list |= temps;
        match read {
            Ok(_) if levels.len() == MOST_LEVELS => faults.push(Fault::new(line, ".step", format!("this is a fourth .step; Voltage works out up to {MOST_LEVELS}, one inside the other. Remove one of them"))),
            Ok(what_values) => levels.push(Level { what: what_values.0, values: what_values.1, line }),
            Err(e) => faults.push(Fault::new(line, if temps { ".temp" } else { ".step" }, e)),
        }
    }
    let n: usize = levels.iter().map(|l| l.values.len()).product();
    if !levels.is_empty() && n > MOST_RUNS {
        faults.push(Fault::new(levels[0].line, ".step", format!("the steps ask for {n} runs; Voltage works out up to {MOST_RUNS}")));
    }
    (levels, out, faults)
}

fn level(w: &[&str]) -> Result<(What, Vec<f64>), String> {
    let low: Vec<String> = w.iter().map(|w| w.to_ascii_lowercase()).collect();
    let mut at = 0;
    let mut scale = low.first().filter(|s| matches!(s.as_str(), "lin" | "oct" | "dec")).cloned();
    if scale.is_some() {
        at += 1;
    }
    let what = match low.get(at).map(String::as_str) {
        None => return Err("a .step needs what it turns and its values".into()),
        Some("param") => {
            let name = w.get(at + 1).ok_or("a .step param needs the name of the parameter")?;
            at += 2;
            What::Param(name.to_string())
        }
        Some("temp") => {
            at += 1;
            What::Temp
        }
        Some(_) if w.get(at + 1).is_some_and(|x| x.contains('(')) => {
            // `NPN 2N2222(VAF)`: the type says nothing that the model does not say itself.
            let name = w[at + 1];
            if !(name.ends_with(')') && name.split_once('(').is_some_and(|(m, k)| !m.is_empty() && k.len() > 1)) {
                return Err(format!("{name} was not understood. A parameter of a model is written as in .step NPN 2N2222(VAF) 50 100 25"));
            }
            at += 2;
            What::Param(name.to_string())
        }
        Some(_) => {
            let name = w[at];
            at += 1;
            What::Source(name.to_string())
        }
    };
    if scale.is_none() && low.get(at).is_some_and(|s| matches!(s.as_str(), "lin" | "oct" | "dec")) {
        scale = low.get(at).cloned();
        at += 1;
    }
    let number = |s: &str| parse_number(s).ok_or_else(|| format!("\"{s}\" is not a number"));
    if low.get(at).is_some_and(|s| s == "list") {
        let values = w[at + 1..].iter().map(|s| number(s)).collect::<Result<Vec<f64>, String>>()?;
        if values.is_empty() {
            return Err("the list of the .step has no values".into());
        }
        return Ok((what, values));
    }
    let [a, b, c] = w.get(at..at + 3).ok_or("a .step needs a start, an end and a step, or a list")? else { unreachable!() };
    if w.len() > at + 3 {
        return Err(format!("\"{}\" after the step is not read", w[at + 3]));
    }
    let (from, to, by) = (number(a)?, number(b)?, number(c)?);
    let values = match scale.as_deref() {
        Some("oct") | Some("dec") => {
            let base: f64 = if scale.as_deref() == Some("oct") { 2. } else { 10. };
            if from <= 0. || to <= 0. || by < 1. {
                return Err("a .step by octaves or decades needs a start and end above 0, and at least 1 point".into());
            }
            let n = ((to / from).log(base) * by).round();
            if !(0. ..=MOST_RUNS as f64).contains(&n) {
                return Err(format!("the .step gives more than {MOST_RUNS} values"));
            }
            (0..=n as usize).map(|k| from * base.powf(k as f64 / by)).collect()
        }
        _ => {
            if by == 0. || (to - from) * by < 0. {
                return Err("the step of the .step goes nowhere from its start to its end".into());
            }
            let n = ((to - from) / by + 1e-9).floor();
            if n > MOST_RUNS as f64 {
                return Err(format!("the .step gives more than {MOST_RUNS} values"));
            }
            (0..=n as usize).map(|k| from + k as f64 * by).collect()
        }
    };
    Ok((what, values))
}

/// Every run, the first level changing fastest.
pub fn runs(levels: &[Level]) -> Vec<Run> {
    let mut all: Vec<Vec<(What, f64)>> = vec![vec![]];
    for l in levels.iter().rev() {
        all = all.into_iter().flat_map(|done| l.values.iter().map(move |v| std::iter::once((l.what.clone(), *v)).chain(done.iter().cloned()).collect::<Vec<_>>()).collect::<Vec<_>>()).collect();
    }
    // Built from the last level out: put back the order where the first level changes fastest.
    let mut out: Vec<Run> = all.into_iter().map(|set| Run { label: label(&set), set }).collect();
    let len = levels.iter().map(|l| l.values.len()).collect::<Vec<_>>();
    out.sort_by_key(|r| {
        let mut key = vec![];
        for (k, l) in levels.iter().enumerate().rev() {
            key.push(l.values.iter().position(|v| *v == r.set[k].1).unwrap_or(len[k]));
        }
        key
    });
    out
}

/// "C=10n, temp=27": the values as people write them.
pub fn label(set: &[(What, f64)]) -> String {
    set.iter().map(|(w, v)| format!("{}={}", w.name(), short(*v))).collect::<Vec<_>>().join(", ")
}

fn short(v: f64) -> String {
    let e = eng(v, "").replace(' ', "");
    // "10.0n" is 10n, "4.70k" is 4.7k.
    let split = e.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(e.len());
    let (n, p) = e.split_at(split);
    let n = if n.contains('.') { n.trim_end_matches('0').trim_end_matches('.') } else { n };
    format!("{n}{p}")
}

/// The circuit of one run, from the text without its `.step` lines.
pub fn circuit(text: &str, files: Files, run: &Run) -> Result<Circuit, Vec<Fault>> {
    circuit_drawn(text, files, run, None)
}

/// What the netlist says of its random values: `.options seed=1234` and `.options worst`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Random {
    pub seed: Option<u64>,
    pub worst: bool,
}

pub fn random(text: &str) -> Random {
    let mut r = Random::default();
    for l in text.lines() {
        let low = l.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        let first = low.split_whitespace().next().unwrap_or_default();
        r.worst |= matches!(first, ".wcase" | ".wcas");
        if !(low.starts_with(".option") || low.starts_with(".opt ") || first == ".mc") {
            continue;
        }
        for w in low.split_whitespace().skip(1) {
            match w.split_once('=') {
                Some(("seed", v)) => r.seed = v.parse().ok(),
                None if w == "worst" || w == "worstcase" => r.worst = true,
                _ => {}
            }
        }
    }
    r
}

/// How many runs PSpice's `.MC 100 TRAN V(out) YMAX` asks for, the first with every value as it is written. What it would
/// compare, `YMAX` and the like, is not read: `.meas` lines and limits do that here. An error when it has no count.
pub fn mc_runs(text: &str) -> Result<Option<usize>, Fault> {
    for (i, l) in text.lines().enumerate().skip(1) {
        let mut w = l.split_whitespace();
        if !w.next().is_some_and(|k| k.eq_ignore_ascii_case(".mc")) {
            continue;
        }
        let n = w.next().and_then(parse_number).filter(|n| *n >= 1. && *n == n.trunc());
        return match n {
            Some(n) if n <= MOST_RUNS as f64 => Ok(Some(n as usize)),
            Some(n) => Err(Fault::new(i + 1, ".mc", format!(".MC asks for {n} runs; Voltage works out up to {MOST_RUNS}"))),
            None => Err(Fault::new(i + 1, ".mc", ".MC needs how many runs, such as .MC 100 TRAN V(out) YMAX")),
        };
    }
    Ok(None)
}

/// How many random values (`mc()`, `gauss()` and the others) reading the netlist draws.
pub fn draws_in(text: &str, files: Files) -> usize {
    crate::expr::with_draws(crate::expr::Draws::Count, || Circuit::parse(text, files).is_ok()).1
}

/// The draws of run `index` of a netlist with random values: random from the seed, or the corners of worst case, where
/// the run's number gives which end each value takes.
pub fn draws_for(random: &Random, seed: u64, index: usize) -> crate::expr::Draws {
    if random.worst { crate::expr::Draws::Corner(index as u64) } else { crate::expr::Draws::Random(seed.wrapping_add((index as u64).wrapping_mul(0x9E37_79B9))) }
}

/// The circuit of one run, with its random values drawn as `draws` says.
pub fn circuit_drawn(text: &str, files: Files, run: &Run, draws: Option<crate::expr::Draws>) -> Result<Circuit, Vec<Fault>> {
    let params: Vec<(String, f64)> = run.set.iter().filter_map(|(w, v)| if let What::Param(n) = w { Some((n.clone(), *v)) } else { None }).collect();
    let mut c = match draws {
        Some(d) => crate::expr::with_draws(d, || Circuit::parse_with(text, files, &params)).0?,
        None => Circuit::parse_with(text, files, &params)?,
    };
    for (w, v) in &run.set {
        match w {
            What::Temp => match c.not_at(*v) {
                Some(f) => return Err(vec![f]),
                None => c.temp_c = *v,
            },
            What::Source(n) if !c.set_source(n, *v) => return Err(vec![Fault::new(0, n, format!("the .step turns {n}, which is not a source in this circuit"))]),
            _ => {}
        }
    }
    Ok(c)
}

/// The plots of all runs as one list. A curve of each run is named with its step: `V(out) [C=10n]`. The operating point
/// is that of the first run, as the drawing shows it, and "Steps at rest" has the operating point of every run along the
/// first level. Gives also what a person should know of how it was put together.
pub fn merge(levels: &[Level], runs: Vec<(Run, Vec<Plot>)>) -> (Vec<Plot>, Vec<String>) {
    let mut notes = vec![];
    let Some((first_run, first)) = runs.first() else { return (vec![], notes) };
    notes.push(format!("{} runs of .step. Values at rest on the drawing are those of the first: {}.", runs.len(), first_run.label));
    let mut out = vec![];
    for (i, plot) in first.iter().enumerate() {
        let all: Vec<(&Run, &Plot)> = runs.iter().filter_map(|(r, p)| p.get(i).filter(|p| p.title == plot.title).map(|p| (r, p))).collect();
        if all.len() < runs.len() {
            notes.push(format!("{}: {} of the {} runs gave no answer and are not drawn.", plot.title, runs.len() - all.len(), runs.len()));
        }
        // A sweep whose first run has one point only is no value at rest when another run has more: taken as one, the limit
        // saw the first value of each run and nothing else.
        let longest = all.iter().map(|(_, p)| &p.x).max_by_key(|x| x.len()).filter(|x| x.len() > 1);
        if let Some(x) = longest.filter(|_| plot.x.len() < 2) {
            notes.push(format!("{}: the runs of .step did not cover the same range, so their curves are not drawn or checked. Run the steps one at a time.", plot.title));
            out.push(Plot { title: plot.title, axis: plot.axis.clone(), axis_unit: plot.axis_unit, log: plot.log, x: x.clone(), series: vec![], curve: x.len(), outer: None });
            continue;
        }
        if plot.x.len() < 2 {
            out.push(plot.clone());
            let rest = at_rest(levels, &all);
            // Over random runs, how far each voltage spreads.
            if levels.first().is_some_and(|l| matches!(l.what.name(), "run" | "corner")) {
                for s in rest.series.iter().filter(|s| s.name.starts_with("V(")).take(8) {
                    let lo = s.values.iter().copied().fold(f64::INFINITY, f64::min);
                    let hi = s.values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    notes.push(format!("{}: from {}V to {}V in {} runs.", s.name, short(lo), short(hi), s.values.len()));
                }
            }
            out.push(rest);
            continue;
        }
        let same = all.iter().all(|(_, p)| p.x.len() == plot.x.len() && p.x.iter().zip(&plot.x).all(|(a, b)| (a - b).abs() <= 1e-12 * a.abs().max(b.abs()).max(1e-30)));
        // Every run of a sweep of two sources, also when the first run has one value of the second source and so one curve.
        if !same && plot.outer.is_some() {
            out.push(two_sources(plot, &all, &mut notes));
            continue;
        }
        // The same for one source, or in time: a run that ends elsewhere would be held at its last value out to where the
        // others end, and its mean and RMS would not be its own.
        if !same && !all.iter().all(|(_, p)| same_range(plot, p)) {
            notes.push(format!("{}: the runs of .step did not cover the same range, so their curves are not drawn or checked. Run the steps one at a time.", plot.title));
            out.push(Plot { title: plot.title, axis: plot.axis.clone(), axis_unit: plot.axis_unit, log: plot.log, x: plot.x.clone(), series: vec![], curve: plot.x.len(), outer: None });
            continue;
        }
        let x: Vec<f64> = if same {
            plot.x.clone()
        } else {
            notes.push(format!("{}: each run took its own time steps, so each curve is drawn and checked on the points of its own run.", plot.title));
            shared(&all)
        };
        let mut series = vec![];
        for (r, p) in &all {
            for s in p.series.iter().filter(|s| !s.inner) {
                let put = |v: &[f64]| -> Vec<f64> {
                    if same || v.is_empty() {
                        return v.to_vec();
                    }
                    // `along` reads an axis that goes up: a sweep that goes down is turned round first.
                    let (mut px, mut v) = (p.x.clone(), v.to_vec());
                    if px.first() > px.last() {
                        px.reverse();
                        v.reverse();
                    }
                    x.iter().map(|t| along(&px, &v, *t)).collect()
                };
                series.push(Series { name: format!("{} [{}]", s.name, r.label), unit: s.unit, values: put(&s.values), imag: put(&s.imag), inner: false });
            }
        }
        let kept = same && plot.curve < plot.x.len();
        let (curve, outer) = if kept { (plot.curve, plot.outer.clone()) } else { (x.len(), None) };
        out.push(Plot { title: plot.title, axis: plot.axis.clone(), axis_unit: plot.axis_unit, log: plot.log, x, series, curve, outer });
    }
    (out, notes)
}

/// The curves of each run on the points that the run itself took, with the label of the run: of every plot with an axis whose
/// points differ from run to run, and of two with one title (two `.tran` lines) the last. Where all runs took the same points, [`merge`] has them unchanged. Points shared by all
/// runs are for reading a value at one place: between two of them a pulse of 100 ns can be gone.
pub fn own(runs: &[(Run, Vec<Plot>)]) -> Vec<(String, Plot)> {
    let Some((_, first)) = runs.first() else { return vec![] };
    let last = |i: usize| !first[i + 1..].iter().any(|p| p.title == first[i].title);
    let differs = |i: usize| first[i].x.len() > 1 && last(i) && !runs.iter().all(|(_, p)| p.get(i).is_some_and(|p| p.x == first[i].x));
    let of = |i: usize| runs.iter().filter_map(move |(r, p)| p.get(i).filter(|p| p.title == first[i].title).map(|p| (r.label.clone(), p.clone())));
    (0..first.len()).filter(|i| differs(*i)).flat_map(of).collect()
}

/// Whether two runs cover the same range of the axis. In time the first kept point of a run that starts after 0 falls
/// within one of its own steps of the start, so that much is allowed there, and no more than 2 % of the run.
fn same_range(a: &Plot, b: &Plot) -> bool {
    let (Some(&a0), Some(&a1), Some(&b0), Some(&b1)) = (a.x.first(), a.x.last(), b.x.first(), b.x.last()) else { return false };
    let near = 1e-9 * (a1 - a0).abs().max(a1.abs()).max(a0.abs());
    let start = if a.title == "Transient" {
        let widest = |p: &Plot| p.x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f64::max);
        widest(a).max(widest(b)).min(0.02 * (a1 - a0).abs()).max(near)
    } else {
        near
    };
    (a0 - b0).abs() <= start && (a1 - b1).abs() <= near
}

/// The operating point of each run, along the values of the first level; one curve for each value of the others.
fn at_rest(levels: &[Level], all: &[(&Run, &Plot)]) -> Plot {
    let (axis, unit) = levels.first().map_or(("step".to_string(), ""), |l| (l.what.name().to_string(), l.what.unit()));
    let x: Vec<f64> = all.iter().map(|(r, _)| r.set.first().map_or(0., |s| s.1)).collect();
    let names: Vec<(&str, &'static str)> = all.first().map(|(_, p)| p.series.iter().filter(|s| !s.inner).map(|s| (s.name.as_str(), s.unit)).collect()).unwrap_or_default();
    let series = names.iter().map(|(n, u)| Series { name: n.to_string(), unit: u, values: all.iter().map(|(_, p)| p.get(n).and_then(|s| s.values.first().copied()).unwrap_or(f64::NAN)).collect(), imag: vec![], inner: false }).collect();
    let curve = levels.first().map_or(x.len(), |l| l.values.len());
    Plot { title: "Steps at rest", axis, axis_unit: unit, log: false, x, series, curve, outer: None }
}

/// A sweep of two sources whose runs took other points: each curve is put on shared points by itself, so the curves stay
/// apart and a limit still holds for each one. Runs whose second source took other values give no curves at all.
fn two_sources(plot: &Plot, all: &[(&Run, &Plot)], notes: &mut Vec<String>) -> Plot {
    let curves = plot.x.len() / plot.curve;
    let empty = |x: Vec<f64>, series, curve, outer| Plot { title: plot.title, axis: plot.axis.clone(), axis_unit: plot.axis_unit, log: plot.log, x, series, curve, outer };
    // A run that ends earlier cannot be drawn out to where the others end: held at its last value it would change its mean.
    let ends = |p: &Plot| (p.x.first().copied(), p.x.get(p.curve.wrapping_sub(1)).copied());
    let near = |a: Option<f64>, b: Option<f64>| a.zip(b).is_some_and(|(a, b)| (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1e-30));
    if all.iter().any(|(_, p)| p.curve < 2 || p.x.len() / p.curve != curves || p.outer != plot.outer || !near(ends(p).0, ends(plot).0) || !near(ends(p).1, ends(plot).1)) {
        notes.push(format!("{}: the runs of .step did not sweep the same range, or not the same values of the second source, so their curves are not drawn or checked. Run the steps one at a time.", plot.title));
        return empty(plot.x.clone(), vec![], plot.curve, plot.outer.clone());
    }
    // The points of one curve, from all runs, in the direction the sweep goes.
    let n = all.iter().map(|(_, p)| p.curve).max().unwrap_or(2).clamp(2, MOST_POINTS);
    let ends = all.iter().flat_map(|(_, p)| p.x.iter().take(p.curve).copied());
    let (lo, hi) = ends.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
    let down = plot.x.first() > plot.x.get(plot.curve - 1);
    let (from, to) = if down { (hi, lo) } else { (lo, hi) };
    let one: Vec<f64> = (0..n).map(|k| from + (to - from) * k as f64 / (n - 1) as f64).collect();
    let mut series = vec![];
    for (r, p) in all {
        for s in p.series.iter().filter(|s| !s.inner) {
            let put = |v: &[f64]| -> Vec<f64> {
                if v.is_empty() {
                    return vec![];
                }
                (p.x.chunks(p.curve).zip(v.chunks(p.curve)))
                    .flat_map(|(x, y)| {
                        let (mut x, mut y) = (x.to_vec(), y.to_vec());
                        if down {
                            x.reverse();
                            y.reverse();
                        }
                        one.iter().map(|t| along(&x, &y, *t)).collect::<Vec<_>>()
                    })
                    .collect()
            };
            series.push(Series { name: format!("{} [{}]", s.name, r.label), unit: s.unit, values: put(&s.values), imag: put(&s.imag), inner: false });
        }
    }
    notes.push(format!("{}: each run swept its own points, and each curve is drawn and checked on those.", plot.title));
    empty(one.iter().copied().cycle().take(n * curves).collect(), series, n, plot.outer.clone())
}

/// Points shared by curves that each have their own: every point of every run, so that no edge is lost. Where that is more
/// than `MOST_POINTS`, as many as the longest has, evenly from the first start to the last end: what is drawn or measured is in [`own`].
fn shared(all: &[(&Run, &Plot)]) -> Vec<f64> {
    if all.iter().map(|(_, p)| p.x.len()).sum::<usize>() <= MOST_POINTS {
        let mut x: Vec<f64> = all.iter().flat_map(|(_, p)| p.x.iter().copied()).collect();
        x.sort_by(f64::total_cmp);
        x.dedup();
        return x;
    }
    let n = all.iter().map(|(_, p)| p.x.len()).max().unwrap_or(2).clamp(2, MOST_POINTS);
    let from = all.iter().filter_map(|(_, p)| p.x.first()).copied().fold(f64::INFINITY, f64::min);
    let to = all.iter().filter_map(|(_, p)| p.x.last()).copied().fold(f64::NEG_INFINITY, f64::max);
    (0..n).map(|k| from + (to - from) * k as f64 / (n - 1) as f64).collect()
}

/// The value of a curve at `t`, on a straight line between its points. Outside it, the nearest end.
fn along(x: &[f64], y: &[f64], t: f64) -> f64 {
    let i = x.partition_point(|v| *v < t);
    if i == 0 {
        return y.first().copied().unwrap_or(f64::NAN);
    }
    if i >= x.len() {
        return y.last().copied().unwrap_or(f64::NAN);
    }
    let (a, b) = (x[i - 1], x[i]);
    if b == a { y[i] } else { y[i - 1] + (y[i] - y[i - 1]) * (t - a) / (b - a) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn runs_cover_the_same_range() {
        let p = |title: &'static str, x: Vec<f64>| Plot { title, axis: String::new(), axis_unit: "", log: false, curve: x.len(), x, series: vec![], outer: None };
        let t = |x: &[f64]| p("Transient", x.to_vec());
        let d = |x: &[f64]| p("DC sweep", x.to_vec());
        // A transient kept from 5 ms: the first points differ by less than a step of 0.1 ms.
        assert!(same_range(&t(&[5.00e-3, 5.10e-3, 10e-3]), &t(&[5.04e-3, 5.11e-3, 10e-3])));
        // Another stop time, or a start far off, is another range.
        assert!(!same_range(&t(&[0., 5e-3, 10e-3]), &t(&[0., 5e-3, 12e-3])));
        assert!(!same_range(&t(&[0., 5e-3, 10e-3]), &t(&[5e-3, 7e-3, 10e-3])));
        assert!(same_range(&d(&[0., 1., 2.]), &d(&[0., 0.5, 1., 1.5, 2.])));
        assert!(!same_range(&d(&[0., 1., 2.]), &d(&[0., 1.])));
        assert!(same_range(&d(&[2., 1., 0.]), &d(&[2., 0.])));
        assert!(!same_range(&d(&[2., 1., 0.]), &d(&[2., 1.])));
    }

    fn levels(text: &str) -> (Vec<Level>, Vec<Fault>) {
        let (l, _, f) = read(text);
        (l, f)
    }

    #[test]
    fn the_forms_of_ltspice_are_read() {
        let (l, f) = levels("t\n.step param C list 10n 100n 1u\n.step temp -40 85 25\n.step oct param F 1k 4k 2\n");
        assert!(f.is_empty(), "{f:?}");
        assert_eq!((&l[0].what, l[0].line), (&What::Param("C".into()), 2));
        assert!(l[0].values.iter().zip([10e-9, 100e-9, 1e-6]).all(|(a, b)| (a - b).abs() < 1e-15), "{:?}", l[0].values);
        assert_eq!(l[1].values, [-40., -15., 10., 35., 60., 85.]);
        assert_eq!(l[2].values.len(), 5);
        assert!((l[2].values[4] - 4000.).abs() < 1e-6, "{:?}", l[2].values);
        let (l, f) = levels("t\n.step dec param R 1k 1Meg 1\n.step V1 0 5 1\n");
        assert!(f.is_empty(), "{f:?}");
        assert_eq!(l[0].values.len(), 4);
        assert_eq!((l[1].what.clone(), l[1].values.len(), l[1].what.unit()), (What::Source("V1".into()), 6, "V"));
        assert_eq!(levels("t\n.step param x lin 1 3 1\n").0[0].values, [1., 2., 3.]);
    }

    /// V(out) of each run of a divider of two 1k 5 % resistors, drawn as `random` says.
    fn divider(random: Random, seed: u64, runs: usize) -> Vec<f64> {
        let text = "div\nV1 in 0 10\nR1 in out {mc(1k,0.05)}\nR2 out 0 {mc(1k,0.05)}\n.op\n";
        assert_eq!(draws_in(text, &|_| None), 2);
        (0..runs).map(|i| {
            let r = Run { set: vec![(What::Param("run".into()), i as f64)], label: String::new() };
            let c = circuit_drawn(text, &|_| None, &r, Some(draws_for(&random, seed, i))).unwrap();
            crate::sim::run(&c, &AtomicBool::new(false)).unwrap()[0].get("V(out)").unwrap().values[0]
        }).collect()
    }

    #[test]
    fn monte_carlo_spreads_repeats_with_its_seed_and_stays_inside_the_worst_case() {
        let mc = divider(Random { seed: Some(7), worst: false }, 7, 200);
        let (lo, hi) = (mc.iter().copied().fold(f64::INFINITY, f64::min), mc.iter().copied().fold(f64::NEG_INFINITY, f64::max));
        assert!(lo < 4.95 && hi > 5.05, "it spreads: {lo} to {hi}");
        assert_eq!(mc, divider(Random { seed: Some(7), worst: false }, 7, 200), "the same seed gives the same runs");
        assert_ne!(mc, divider(Random { seed: Some(8), worst: false }, 8, 200));
        let wc = divider(Random { seed: None, worst: true }, 0, 4);
        let (wlo, whi) = (wc.iter().copied().fold(f64::INFINITY, f64::min), wc.iter().copied().fold(f64::NEG_INFINITY, f64::max));
        assert!((wlo - 10. * 0.95 / 2.).abs() < 1e-6 && (whi - 10. * 1.05 / 2.).abs() < 1e-6, "{wc:?}");
        assert!(mc.iter().all(|v| *v >= wlo - 1e-9 && *v <= whi + 1e-9), "the worst case holds every random run");
        assert_eq!(random("t\n.options seed=42 worst\n"), Random { seed: Some(42), worst: true });
        assert_eq!(draws_in("t\nV1 a 0 {mc(1,0.1)}\nR1 a 0 1k\n.op\n", &|_| None), 1, "a source's value is drawn too");
        // Without draws, the middle, as before.
        let c = Circuit::parse("div\nV1 in 0 10\nR1 in out {mc(1k,0.05)}\nR2 out 0 {mc(1k,0.05)}\n.op\n", &|_| None).unwrap();
        assert_eq!(crate::sim::run(&c, &AtomicBool::new(false)).unwrap()[0].get("V(out)").unwrap().values[0], 5.);
    }

    #[test]
    fn what_cannot_be_done_is_refused_with_its_line() {
        let (_, f) = levels("t\n.step temp 0 1 1\n.step temp 0 1 1\n.step temp 0 1 1\n.step param a list 1 2\n");
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].line, 5);
        assert!(f[0].message.contains("fourth .step"), "{}", f[0].message);
        let (l, f) = levels("t\n.step NPN 2N2222(VAF) 50 100 25\n");
        assert!(f.is_empty() && l[0].what == What::Param("2N2222(VAF)".into()) && l[0].values == [50., 75., 100.], "{l:?} {f:?}");
        assert!(levels("t\n.step NPN 2N2222() 50 100 25\n").1[0].message.contains("was not understood"));
        assert!(!levels("t\n.step param a 1 10 0\n").1.is_empty());
        assert!(!levels("t\n.step param a 1 1000 1\n").1.is_empty(), "more than 500 runs");
        let (l, text, f) = read("t\nV1 a 0 1\n.STEP param a list 1 2\n.end\n");
        assert!(f.is_empty() && l.len() == 1);
        assert_eq!(text, "t\nV1 a 0 1\n* .STEP param a list 1 2\n.end\n");
    }

    #[test]
    fn runs_change_the_first_level_fastest_and_are_named() {
        let (l, _) = levels("t\n.step param C list 10n 100n\n.step temp 0 50 50\n");
        let r = runs(&l);
        assert_eq!(r.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["C=10n, temp=0", "C=100n, temp=0", "C=10n, temp=50", "C=100n, temp=50"]);
        assert_eq!(short(4700.), "4.7k");
        assert_eq!(short(1e-6), "1u");
    }

    fn stepped(text: &str) -> (Vec<Plot>, Vec<String>) {
        let (l, plain, f) = read(text);
        assert!(f.is_empty(), "{f:?}");
        let per: Vec<(Run, Vec<Plot>)> = runs(&l).into_iter().map(|r| {
            let c = circuit(&plain, &|_| None, &r).unwrap_or_else(|f| panic!("{f:?}"));
            let p = crate::sim::run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:?}"));
            (r, p)
        }).collect();
        merge(&l, per)
    }

    #[test]
    fn three_capacitors_give_three_bode_curves_with_their_corners() {
        let (plots, notes) = stepped("rc\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 {C}\n.param C=1n\n.step param C list 10n 100n 1u\n.ac dec 50 1 10Meg\n.end\n");
        let ac = plots.iter().find(|p| p.title == "AC").expect("an AC plot");
        for (c, name) in [(10e-9, "V(out) [C=10n]"), (100e-9, "V(out) [C=100n]"), (1e-6, "V(out) [C=1u]")] {
            let s = ac.get(name).unwrap_or_else(|| panic!("{name}"));
            // At the corner 1/(2 pi R C) the size is 1/sqrt(2).
            let corner = 1. / (2. * std::f64::consts::PI * 1e3 * c);
            let i = ac.x.partition_point(|f| *f < corner);
            let size = s.values[i].hypot(s.imag[i]);
            assert!((size - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.03, "{name}: {size} at {}", ac.x[i]);
        }
        assert!(notes[0].starts_with("3 runs of .step"), "{notes:?}");
    }

    #[test]
    fn a_diode_over_six_temperatures_gives_six_values_along_temp() {
        let (plots, _) = stepped("diode\nV1 a 0 5\nR1 a k 1k\nD1 k 0 DX\n.model DX D(IS=1e-14)\n.step temp -40 85 25\n.op\n");
        let rest = plots.iter().find(|p| p.title == "Steps at rest").expect("steps at rest");
        assert_eq!((rest.axis.as_str(), rest.axis_unit, rest.x.clone()), ("temp", "°C", vec![-40., -15., 10., 35., 60., 85.]));
        let v = &rest.get("V(k)").unwrap().values;
        assert_eq!(v.len(), 6);
        // A diode's drop falls as it warms, about 2 mV for each degree.
        assert!(v.windows(2).all(|w| w[1] < w[0]), "{v:?}");
        assert!((v[0] - v[5]) / 125. > 1e-3, "{v:?}");
        assert_eq!(plots[0].title, "Operating point");
    }

    #[test]
    fn a_source_is_stepped_and_transients_share_their_points() {
        let (plots, notes) = stepped("rc\nV1 in 0 PULSE(0 1 0 1u 1u 1 2)\nR1 in out 1k\nC1 out 0 1u\n.step param R2 list 1k 2k\nR2 out 0 {R2}\n.param R2=1k\n.tran 5m\n");
        let tran = plots.iter().find(|p| p.title == "Transient").unwrap();
        let a = tran.get("V(out) [R2=1k]").unwrap();
        let b = tran.get("V(out) [R2=2k]").unwrap();
        assert_eq!((a.values.len(), b.values.len()), (tran.x.len(), tran.x.len()));
        // In the end: a divider, 1/2 and 2/3.
        assert!((a.values.last().unwrap() - 0.5).abs() < 0.01 && (b.values.last().unwrap() - 2. / 3.).abs() < 0.01);
        let _ = notes;
        let (plots, _) = stepped("div\nV1 in 0 1\nR1 in out 1k\nR2 out 0 1k\n.step V1 0 2 1\n.op\n");
        let rest = plots.iter().find(|p| p.title == "Steps at rest").unwrap();
        assert_eq!(rest.get("V(out)").unwrap().values, [0., 0.5, 1.]);
    }

    /// 5 V for 100 ns, 1 ms after the start of 10 ms. The runs take other steps, and on 470 even points of 21 us the pulse was
    /// gone: its highest was 0 V.
    #[test]
    fn a_short_pulse_is_kept_when_the_runs_take_other_points() {
        let text = "pulse\nV1 in 0 PULSE(0 5 1m 10n 10n 100n 10m)\nR1 in out {R}\nC1 out 0 1n\n.param R=1k\n.step param R list 1k 2k\n.tran 10m\n";
        let (l, plain, f) = read(text);
        assert!(f.is_empty(), "{f:?}");
        let per: Vec<(Run, Vec<Plot>)> = runs(&l).into_iter().map(|r| {
            let c = circuit(&plain, &|_| None, &r).unwrap_or_else(|f| panic!("{f:?}"));
            (r, crate::sim::run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:?}")))
        }).collect();
        let highest = |s: &Series| s.values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let raw = own(&per);
        assert_eq!(raw.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["R=1k", "R=2k"]);
        for (label, p) in &raw {
            assert!((highest(p.get("V(in)").unwrap()) - 5.).abs() < 1e-6, "{label}");
        }
        let (plots, _) = merge(&l, per);
        let tran = plots.iter().find(|p| p.title == "Transient").unwrap();
        for name in ["V(in) [R=1k]", "V(in) [R=2k]"] {
            assert!((highest(tran.get(name).unwrap()) - 5.).abs() < 1e-6, "{name}");
        }
    }

    /// A net named 3.3V or +1.8V is a net like any other. The nodes inside a subcircuit stay out.
    #[test]
    fn a_rail_named_with_a_point_keeps_its_curve() {
        let (plots, _) = stepped("rails\nV1 in 0 6.6\nR1 in 3.3V 1k\nR2 3.3V 0 {R}\nX1 in +1.8V half\nR3 +1.8V 0 1k\n.subckt half a b\nR1 a mid 1k\nR2 mid b 1k\n.ends\n.param R=1k\n.step param R list 1k 2k\n.op\n.tran 1m\n");
        let of = |title: &str, name: &str| plots.iter().find(|p| p.title == title).and_then(|p| p.get(name)).map(|s| s.values[0]);
        // Dividers: 6.6 x 1/2 and 6.6 x 2/3; 6.6 through 2 kohm into 1 kohm.
        for (name, want) in [("V(3.3V) [R=1k]", 3.3), ("V(3.3V) [R=2k]", 4.4), ("V(+1.8V) [R=1k]", 2.2)] {
            assert!((of("Transient", name).unwrap_or_else(|| panic!("no {name}")) - want).abs() < 1e-6, "{name}");
        }
        assert!((of("Steps at rest", "V(3.3V)").expect("at rest") - 3.3).abs() < 1e-6);
        assert!((of("Steps at rest", "V(+1.8V)").expect("at rest") - 2.2).abs() < 1e-6);
        for p in plots.iter().filter(|p| p.title != "Operating point") {
            assert!(p.series.iter().all(|s| !s.name.contains("X1.")), "{:?}", p.series.iter().map(|s| &s.name).collect::<Vec<_>>());
        }
    }
}
