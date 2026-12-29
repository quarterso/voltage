//! Holds a network against a mask.
//!
//! The measured points in a band are judged, and the straight line between two points where a band begins or ends between
//! them. What lies between the points inside the band is not known, so a band needs enough of them. A band that the file
//! does not cover never passes. But a point that is beyond its limit fails, however little of the band is there.

use quarter_report::Answer;

use super::mask::{hz, s_name, Band, Line, Mask, What};
use super::touchstone::{Network, C};

/// A value on the way to a verdict.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub v: f64,
    /// How far the value may be off. Closer to a limit than this, nobody can say.
    pub doubt: f64,
    /// False on the straight line at the end of a band.
    pub measured: bool,
}

/// One line of the mask in one band.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub line: usize,
    pub band: Band,
    pub answer: Answer,
    /// The worst value and where it is.
    pub value: Option<f64>,
    pub at: Option<f64>,
    /// Measured points in the band.
    pub points: usize,
    /// How far from the limit: above 0 when it holds.
    pub margin: Option<f64>,
    /// What else there is to say of the value.
    pub more: String,
}

/// A value, with how far it may be off, or why there is none.
pub type Value = Result<(f64, f64), String>;

pub fn db(m: f64) -> f64 {
    20. * m.max(1e-20).log10()
}

/// |S| in dB. A value that is lost in the last digit of the file is given as the most it can be.
fn s_db(n: &Network, v: C, accuracy: f64) -> (f64, f64) {
    let (dm, _) = n.doubt(v);
    let m = v.abs();
    if m <= dm || m == 0. {
        return (db(m + dm), accuracy);
    }
    (db(m), db((m + dm) / m) + accuracy)
}

fn not_measured(n: &Network, i: usize, j: usize) -> Option<String> {
    if i > n.ports || j > n.ports {
        return Some(format!("The file has {} port{}, so it has no {}.", n.ports, if n.ports == 1 { "" } else { "s" }, s_name(i, j)));
    }
    n.is_empty_at(i, j).then(|| format!("{} is exactly 0 at every frequency of the file. An analyser writes that for what it did not measure.", s_name(i, j)))
}

/// K, |delta| and mu of a 2-port.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stability {
    pub k: f64,
    pub delta: f64,
    pub mu: f64,
}

/// Rollett's K with |delta|, and mu by Edwards and Sinsky, which alone says it all: unconditionally stable is mu > 1.
pub fn stability(s: [C; 4]) -> Stability {
    let [s11, s12, s21, s22] = s;
    let d = s11 * s22 - s12 * s21;
    let loop_ = (s12 * s21).abs();
    let sq = |c: C| c.re * c.re + c.im * c.im;
    let k = (1. - sq(s11) - sq(s22) + sq(d)) / (2. * loop_);
    let below = (s22 - d * s11.conj()).abs() + loop_;
    let up = 1. - sq(s11);
    // Nothing is reflected at the output and nothing comes back: mu has no end.
    let mu = if below < 1e-12 { if up > 0. { 1e12 } else { -1e12 } } else { up / below };
    Stability { k, delta: d.abs(), mu }
}

fn matrix(n: &Network, k: usize) -> [C; 4] {
    [n.at(k, 1, 1), n.at(k, 1, 2), n.at(k, 2, 1), n.at(k, 2, 2)]
}

/// Why a file has no K, |delta| and mu.
pub fn no_stability(n: &Network) -> Option<String> {
    if n.ports != 2 {
        return Some(format!("Stability is worked out for 2 ports, and the file has {}.", n.ports));
    }
    [(1, 1), (1, 2), (2, 1), (2, 2)].into_iter().find_map(|(i, j)| not_measured(n, i, j))
}

/// One quantity at the `k`th frequency.
pub fn value(n: &Network, what: What, k: usize, accuracy: f64) -> Value {
    if let Some((i, j)) = what.parameter() {
        if let Some(why) = not_measured(n, i, j) {
            return Err(why);
        }
        let v = n.at(k, i, j);
        let (l, d) = s_db(n, v, accuracy);
        return Ok(match what {
            What::ReturnLoss(_) | What::Loss(..) | What::Isolation(..) => (-l, d),
            What::WithinPhase(..) => {
                let m = v.abs();
                (v.deg(), if m > 0. { (n.doubt(v).1 / m).min(1.).asin().to_degrees() } else { 180. })
            }
            What::Vswr(_) => {
                let of = |m: f64| if m < 1. { (1. + m) / (1. - m) } else { f64::INFINITY };
                let m = v.abs();
                // Near a full reflection it has no end upwards. What it can be off downwards still tells a failure.
                let k = 10f64.powf(d / 20.);
                (of(m), if m >= 1. { 0. } else if m * k < 1. { of(m * k) - of(m) } else { of(m) - of(m / k) })
            }
            _ => (l, d),
        });
    }
    if let Some(why) = no_stability(n) {
        return Err(why);
    }
    let s = matrix(n, k);
    let of = |s: [C; 4]| { let x = stability(s); match what { What::K => x.k, What::Delta => x.delta, _ => x.mu } };
    let v = of(s);
    if !v.is_finite() {
        return Err(format!("{} has no value at {}, because S12 × S21 is 0 there. mu can still be asked for.", what.name(), hz(n.freq[k])));
    }
    // Each of the four parameters moved as far as it may be off, in four directions. The changes are added up.
    let mut doubt = 0.;
    for i in 0..4 {
        let r = n.doubt(s[i]).1 + s[i].abs() * (10f64.powf(accuracy / 20.) - 1.);
        let far = [C::new(r, 0.), C::new(-r, 0.), C::new(0., r), C::new(0., -r)].into_iter().map(|d| { let mut t = s; t[i] = t[i] + d; (of(t) - v).abs() }).fold(0., f64::max);
        doubt += far;
    }
    Ok((v, if doubt.is_nan() { f64::INFINITY } else { doubt }))
}

/// Where a line is held: the points of the band, and why it is not all of it.
pub struct Gathered {
    pub points: Vec<Point>,
    pub measured: usize,
    pub why: Option<String>,
}

/// The points of a band out of a rising row of them. `log` measures gaps as a phase noise plot shows them.
pub fn gather(x: &[f64], of: &dyn Fn(usize) -> Value, band: Band, need: usize, log: bool) -> Gathered {
    let mut g = Gathered { points: vec![], measured: 0, why: None };
    let add = |g: &mut Gathered, at: f64, v: Value, measured: bool| match v {
        Ok((v, doubt)) if !v.is_nan() => g.points.push(Point { x: at, v, doubt, measured }),
        Ok(_) => { g.why.get_or_insert_with(|| "A value is not a number.".into()); }
        Err(e) => { g.why.get_or_insert(e); }
    };
    let (Some(first), Some(last)) = (x.first().copied(), x.last().copied()) else {
        g.why = Some("There are no points.".into());
        return g;
    };
    let line = |a: usize, b: usize, at: f64| -> Value {
        let (p, q) = (of(a)?, of(b)?);
        let t = if log { (at / x[a]).ln() / (x[b] / x[a]).ln() } else { (at - x[a]) / (x[b] - x[a]) };
        Ok((p.0 + (q.0 - p.0) * t, p.1.max(q.1)))
    };
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(b.abs());
    let (lo, hi) = match band {
        Band::All => (first, last),
        Band::From(a, b) => (a, b),
        Band::At(f) => {
            let at = x.partition_point(|v| *v < f * (1. - 1e-9));
            if at < x.len() && near(x[at], f) {
                g.measured = 1;
                add(&mut g, x[at], of(at), true);
            } else if at == 0 || at == x.len() {
                g.why = Some(format!("The file goes from {} to {}, so it does not have {}.", hz(first), hz(last), hz(f)));
            } else if log {
                add(&mut g, f, line(at - 1, at, f), false);
                if g.why.is_none() {
                    g.why = lost(x, f, f);
                }
            } else {
                g.why = Some(format!("There is no measured point at {}. The nearest are {} and {}.", hz(f), hz(x[at - 1]), hz(x[at])));
            }
            return g;
        }
    };
    let a = x.partition_point(|v| *v < lo && !near(*v, lo));
    let b = x.partition_point(|v| *v < hi || near(*v, hi));
    g.measured = b.saturating_sub(a);
    // The ends come first and last, so that the points stay in order.
    let covered = (first < lo || near(first, lo), last > hi || near(last, hi));
    if covered.0 && a > 0 && a < x.len() && !(a < b && near(x[a], lo)) {
        add(&mut g, lo, line(a - 1, a, lo), false);
    }
    for k in a..b {
        add(&mut g, x[k], of(k), true);
    }
    if covered.1 && b > 0 && b < x.len() && !(a < b && near(x[b - 1], hi)) {
        add(&mut g, hi, line(b - 1, b, hi), false);
    }
    if g.why.is_some() {
        return g;
    }
    if !(covered.0 && covered.1) {
        g.why = Some(format!("The file goes from {} to {}, so it does not cover {}.", hz(first), hz(last), band.text()));
    } else if g.measured < need {
        g.why = Some(format!("The band has {} measured point{}, and {need} are needed.", g.measured, if g.measured == 1 { "" } else { "s" }));
    } else if band != Band::All {
        let on = |v: f64| if log { v.ln() } else { v };
        let ends: Vec<f64> = std::iter::once(lo).chain(x[a..b].iter().copied()).chain([hi]).collect();
        if let Some(w) = ends.windows(2).find(|w| on(w[1]) - on(w[0]) > (on(hi) - on(lo)) * 0.5 * (1. + 1e-9)) {
            g.why = Some(format!("There is no measured point from {} to {}, more than half of the band.", hz(w[0]), hz(w[1])));
        }
    }
    // Finer than half of the band is not enough where all of the other points are much closer.
    if g.why.is_none() {
        g.why = lost(x, lo, hi);
    }
    g
}

/// Why a sweep that lost points between two frequencies says nothing there: a resonance in the hole is not seen.
fn lost(x: &[f64], lo: f64, hi: f64) -> Option<String> {
    quarter_report::gaps::in_frequency(x, lo, hi).map(|h| format!("There is no measured point from {} to {}, where one comes every {}.", hz(h.from), hz(h.to), hz(h.usual)))
}

/// How far a value is beyond its limits: above 0 when it is.
pub fn over(v: f64, least: Option<f64>, most: Option<f64>) -> f64 {
    most.map(|m| v - m).into_iter().chain(least.map(|l| l - v)).fold(f64::NEG_INFINITY, f64::max)
}

/// The verdict on some points.
pub fn decide(g: &Gathered, l: &Line, line: usize, band: Band) -> Found {
    let of = |p: &Point| over(p.v, l.least, l.most);
    let beyond = |p: &Point| { let o = of(p); if p.doubt > 0. { o >= p.doubt } else { o > 0. || (l.strict && o == 0.) } };
    let worst = |it: &mut dyn Iterator<Item = &Point>| it.max_by(|a, b| of(a).total_cmp(&of(b))).copied();
    // The line to the end of a band stands on two points. Where the band itself has too few, it does not fail anything.
    let failed = worst(&mut g.points.iter().filter(|p| (p.measured || g.why.is_none()) && beyond(p)));
    let close = worst(&mut g.points.iter().filter(|p| of(p).abs() < p.doubt));
    let (p, answer) = match (failed, &g.why, close) {
        (Some(p), ..) => (Some(p), Answer::Crossed),
        (None, Some(why), _) => (worst(&mut g.points.iter()), Answer::NotChecked(why.clone())),
        (None, None, Some(p)) => (Some(p), Answer::NotChecked("Too close to the limit to call: the value may be off by its last digit and the accuracy in the mask.".into())),
        (None, None, None) => match worst(&mut g.points.iter()) {
            Some(p) => (Some(p), Answer::Held),
            None => (None, Answer::NotChecked("There is nothing to judge.".into())),
        },
    };
    let mut more = vec![];
    if let Some(p) = p.filter(|p| !p.measured) {
        more.push(format!("on the straight line between two measured points at {}", hz(p.x)));
    }
    if let (Answer::Crossed, Some(why)) = (&answer, &g.why) {
        more.push(format!("and the rest was not judged: {}", why.trim_end_matches('.')));
    }
    let finite = p.filter(|p| p.v.is_finite());
    Found { line, band, answer, value: finite.map(|p| p.v), at: p.map(|p| p.x), points: g.measured, margin: finite.map(|p| -of(&p)), more: more.join(", ") }
}

/// The highest less the lowest of the points, as one point where the highest is.
fn flat(g: &mut Gathered) -> String {
    let up = g.points.iter().max_by(|a, b| a.v.total_cmp(&b.v)).copied();
    let down = g.points.iter().min_by(|a, b| a.v.total_cmp(&b.v)).copied();
    let (Some(up), Some(down)) = (up, down) else { return String::new() };
    // The accuracy of the analyser moves both the same way, but the digits do not. Both are counted: nobody measured which.
    g.points = vec![Point { x: up.x, v: up.v - down.v, doubt: up.doubt + down.doubt, measured: up.measured && down.measured }];
    format!("from {:.2} dB at {} to {:.2} dB at {}", down.v, hz(down.x), up.v, hz(up.x))
}

/// The shortest way from one angle to another.
fn turn(d: f64) -> f64 {
    (d + 180.).rem_euclid(360.) - 180.
}

/// The value of a file between its points, on the straight line. For an angle, on the shorter way round.
pub fn between(n: &Network, what: What, f: f64, accuracy: f64) -> Value {
    let x = &n.freq;
    let k = x.partition_point(|v| *v < f);
    for i in [k, k.wrapping_sub(1)] {
        if i < x.len() && (x[i] - f).abs() <= 1e-9 * f.abs() {
            return value(n, what, i, accuracy);
        }
    }
    if k == 0 || k == x.len() {
        return Err(format!("One file does not reach {}.", hz(f)));
    }
    let (p, q) = (value(n, what, k - 1, accuracy)?, value(n, what, k, accuracy)?);
    let t = (f - x[k - 1]) / (x[k] - x[k - 1]);
    let step = if matches!(what, What::WithinPhase(..)) { turn(q.0 - p.0) } else { q.0 - p.0 };
    Ok((p.0 + step * t, p.1.max(q.1)))
}

/// How far two files are apart at one frequency: the first less the second.
pub fn apart(a: &Network, b: &Network, what: What, f: f64, accuracy: f64) -> Value {
    let (p, q) = (between(a, what, f, accuracy)?, between(b, what, f, accuracy)?);
    let d = p.0 - q.0;
    Ok((if matches!(what, What::WithinPhase(..)) { turn(d) } else { d }, p.1 + q.1))
}

/// The points of a band where one of two files has one, with how far they are apart there. The accuracy counts once: one of
/// the files is a measurement.
pub fn compare(a: &Network, b: &Network, what: What, band: Band, need: usize, accuracy: f64) -> Gathered {
    if a.reference.first() != b.reference.first() || a.reference.iter().any(|r| *r != a.reference[0]) || b.reference.iter().any(|r| *r != b.reference[0]) {
        return Gathered { points: vec![], measured: 0, why: Some("The two files have different reference resistances, so their S-parameters do not compare.".into()) };
    }
    let band = match band {
        // All of both: a sweep that ends before the other one is not all.
        Band::All => Band::From(a.freq[0].min(b.freq[0]), a.freq[a.freq.len() - 1].max(b.freq[b.freq.len() - 1])),
        b => b,
    };
    let diff = |f: f64| apart(a, b, what, f, accuracy / 2.).map(|v| (v.0.abs(), v.1));
    let mut one = gather(&a.freq, &|k| diff(a.freq[k]), band, need, false);
    let two = gather(&b.freq, &|k| diff(b.freq[k]), band, need, false);
    one.measured = one.measured.min(two.measured);
    one.why = one.why.or(two.why);
    // The ends of the band are worked out in both, and count as measured where one of them is.
    one.points.extend(two.points);
    one.points.sort_by(|p, q| p.x.total_cmp(&q.x).then(q.measured.cmp(&p.measured)));
    one.points.dedup_by(|q, p| (p.x - q.x).abs() <= 1e-9 * p.x.abs());
    one
}

/// Every line of the mask in every band of it.
pub fn judge(n: &Network, other: Option<&Network>, mask: &Mask) -> Vec<Found> {
    let mut all = vec![];
    for (i, l) in mask.lines.iter().enumerate() {
        for band in l.bands.iter().copied() {
            if l.what.of_noise() {
                all.push(nothing(i, band, format!("{} is asked of a phase noise file, and this file has S-parameters.", l.what.name())));
                continue;
            }
            if matches!(l.what, What::Within(..) | What::WithinPhase(..)) {
                let Some(o) = other else {
                    all.push(nothing(i, band, "There is no second file. Name it with --against.".into()));
                    continue;
                };
                let mut f = decide(&compare(n, o, l.what, band, mask.points, mask.accuracy), l, i, band);
                if let Some(Ok((d, _))) = f.at.map(|x| apart(n, o, l.what, x, 0.)) {
                    let side = if d >= 0. { "the first file is above the second" } else { "the first file is below the second" };
                    f.more = [side, f.more.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
                }
                all.push(f);
                continue;
            }
            let mut g = gather(&n.freq, &|k| value(n, l.what, k, mask.accuracy), band, mask.points, false);
            let said = if matches!(l.what, What::Flatness(..)) { flat(&mut g) } else { String::new() };
            let mut f = decide(&g, l, i, band);
            if !said.is_empty() {
                f.more = [said, f.more].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
            }
            if matches!(l.what, What::Vswr(_)) && f.value.is_none() && f.answer == Answer::Crossed {
                f.more = "the port reflects all it gets, or more".into();
            }
            all.push(f);
        }
    }
    all
}

pub fn nothing(line: usize, band: Band, why: String) -> Found {
    Found { line, band, answer: Answer::NotChecked(why), value: None, at: None, points: 0, margin: None, more: String::new() }
}

/// The points where mu is 1 as far as the digits of the file can tell, as in a part that loses nothing.
pub fn on_the_edge(n: &Network) -> usize {
    (0..n.freq.len()).filter(|k| value(n, What::Mu, *k, 0.).is_ok_and(|(v, doubt)| (v - 1.).abs() <= doubt)).count()
}

/// The measured points where a 2-port is not unconditionally stable, as ranges: from, to, and how many points. Those on
/// the edge are not among them.
pub fn unstable(n: &Network) -> Vec<(f64, f64, usize)> {
    let mut out: Vec<(f64, f64, usize)> = vec![];
    let mut open = false;
    for (k, f) in n.freq.iter().enumerate() {
        let bad = value(n, What::Mu, k, 0.).map_or(true, |(v, doubt)| 1. - v > doubt || (v == 1. && doubt == 0.));
        if bad && open {
            if let Some(l) = out.last_mut() {
                (l.1, l.2) = (*f, l.2 + 1);
            }
        } else if bad {
            out.push((*f, *f, 1));
        }
        open = bad;
    }
    out
}

/// The lowest K, the highest |delta| and the lowest mu, each with its frequency.
pub fn extremes(n: &Network) -> [(f64, f64); 3] {
    let all: Vec<(f64, Stability)> = n.freq.iter().enumerate().map(|(k, f)| (*f, stability(matrix(n, k)))).collect();
    let pick = |of: fn(&Stability) -> f64, sign: f64| all.iter().map(|(f, s)| (of(s), *f)).filter(|v| !v.0.is_nan()).min_by(|a, b| (a.0 * sign).total_cmp(&(b.0 * sign))).unwrap_or((f64::NAN, 0.));
    [pick(|s| s.k, 1.), pick(|s| s.delta, -1.), pick(|s| s.mu, 1.)]
}
