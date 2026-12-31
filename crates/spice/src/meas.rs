//! `.meas`: numbers from a worked-out curve, as LTspice writes them.
//!
//! `.meas tran t63 WHEN V(out)=0.632*5`, `.meas tran v1 FIND V(out) AT=1m`, `.meas tran v2 FIND I(R1) WHEN V(out)=2.5`,
//! `.meas tran tr TRIG V(out) VAL=0.5 RISE=1 TARG V(out) VAL=4.5 RISE=1`, `.meas tran a AVG V(out) FROM=1m TO=2m`
//! (and MAX, MIN, PP, RMS, INTEG), `.meas ac fc WHEN vdb(out)=-3`, `.meas tau PARAM t63/1`.
//!
//! A condition that never happens gives no number and says "not found": never 0. In AC a voltage or current keeps its
//! angle through sums, differences, products and quotients, and what is measured is the size at the end: `V(a,b)` is
//! the size of the difference. `vdb(out)` is in dB.

use std::collections::HashMap;

use crate::expr::{Expr, Inputs, Op, constant, eval};
use crate::netlist::Fault;
use crate::num::C64;
use crate::sim::{Plot, Series};

#[derive(Debug, Clone, PartialEq)]
pub enum Dir {
    Rise,
    Fall,
    Cross,
}

/// `lhs=rhs`, the nth time it happens (0 is the last), after `td`.
#[derive(Debug, Clone, PartialEq)]
pub struct Cond {
    pub left: String,
    pub right: String,
    pub dir: Dir,
    pub nth: usize,
    pub td: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stat {
    Avg,
    Max,
    Min,
    Pp,
    Rms,
    Integ,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    FindAt(String, f64),
    FindWhen(String, Cond),
    When(Cond),
    Between(Cond, Cond),
    Stat(Stat, String, Option<f64>, Option<f64>),
    Param(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Meas {
    pub name: String,
    /// The plot it reads: "Transient", "AC", "DC sweep", "Operating point". None: the last with an axis.
    pub on: Option<&'static str>,
    pub kind: Kind,
    pub line: usize,
    /// Numbers that are written as a parameter or a formula, such as `AT={T1}`: worked out with the parameters of each run.
    late: Vec<(Place, String)>,
}

/// Which number of a `.meas` is worked out late.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    At,
    From,
    To,
    /// `TD` of the condition, or of the TRIG, and of the TARG.
    Td,
    TargTd,
}

/// What one `.meas` gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    pub name: String,
    pub value: Option<f64>,
    pub unit: &'static str,
    /// Why there is no number, in words.
    pub why: Option<String>,
    /// The curve it was read on, "V2=10", in a sweep of two sources. None otherwise.
    pub curve: Option<String>,
}

/// The `.meas` lines, and the text with them made comments (line numbers stay). Lines that cannot be read are faults.
pub fn read(text: &str) -> (Vec<Meas>, String, Vec<Fault>) {
    let (mut all, mut faults, mut out) = (vec![], vec![], String::with_capacity(text.len()));
    let text = &crate::netlist::unfold(text, &[".meas", ".measure"]);
    for (i, l) in text.lines().enumerate() {
        let first = l.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
        if i == 0 || !(first == ".meas" || first == ".measure") {
            out.push_str(l);
            out.push('\n');
            continue;
        }
        out.push_str("* ");
        out.push_str(l);
        out.push('\n');
        match one(l, i + 1) {
            Ok(m) => all.push(m),
            Err(e) => faults.push(Fault::new(i + 1, ".meas", e)),
        }
    }
    (all, out, faults)
}

/// Words at depth 0, with `a = b` joined into `a=b`.
fn words(line: &str) -> Vec<String> {
    let mut joined = String::new();
    let mut depth = 0i32;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '(' | '{' => depth += 1,
            ')' | '}' => depth -= 1,
            _ => {}
        }
        if c == '=' && depth == 0 {
            while joined.ends_with(' ') {
                joined.pop();
            }
            joined.push('=');
            i += 1;
            while i < chars.len() && chars[i] == ' ' {
                i += 1;
            }
            continue;
        }
        // Inside brackets a space is part of the word.
        joined.push(if depth > 0 && c.is_whitespace() { '\u{1}' } else { c });
        i += 1;
    }
    joined.split_whitespace().map(|w| w.replace('\u{1}', " ").trim_matches(['\'', '"']).to_string()).collect()
}

/// A number, or a formula that is kept in `late` and stands as no number until the run is known.
fn number(s: &str, place: Place, late: &mut Vec<(Place, String)>) -> Result<f64, String> {
    if let Some(v) = crate::units::parse_number(s) {
        return Ok(v);
    }
    Expr::parse(s).map_err(|_| format!("\"{s}\" is not a number"))?;
    late.push((place, s.to_string()));
    Ok(f64::NAN)
}

fn key<'a>(w: &'a str, k: &str) -> Option<&'a str> {
    let (a, b) = w.split_once('=')?;
    a.eq_ignore_ascii_case(k).then_some(b)
}

fn one(line: &str, n: usize) -> Result<Meas, String> {
    let w = words(line);
    let mut at = 1;
    let on = match w.get(at).map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("tran") => Some("Transient"),
        Some("ac") => Some("AC"),
        Some("dc") => Some("DC sweep"),
        Some("op") => Some("Operating point"),
        _ => None,
    };
    if on.is_some() {
        at += 1;
    }
    let name = w.get(at).ok_or("a .meas needs a name")?.to_ascii_lowercase();
    at += 1;
    let what = w.get(at).ok_or_else(|| format!("{name}: a .meas needs FIND, WHEN, TRIG, AVG, MAX, MIN, PP, RMS, INTEG or PARAM"))?.to_ascii_uppercase();
    let rest = &w[at + 1..];
    let mut late = vec![];
    // `PARAM='a-b'`, as PSpice and HSPICE write it.
    if let Some(e) = key(&w[at], "param") {
        let e = std::iter::once(e).chain(rest.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
        return Ok(Meas { name, on, kind: Kind::Param(e.trim_matches(['{', '}', '\'']).to_string()), line: n, late });
    }
    let kind = match what.as_str() {
        "FIND" => {
            let expr = rest.first().ok_or("FIND needs what it finds")?.clone();
            if let Some(x) = rest.get(1).and_then(|r| key(r, "at")) {
                Kind::FindAt(expr, number(x, Place::At, &mut late)?)
            } else if rest.get(1).is_some_and(|r| r.eq_ignore_ascii_case("when")) {
                Kind::FindWhen(expr, cond(&rest[2..], Place::Td, &mut late)?.0)
            } else {
                return Err(format!("{name}: FIND needs AT=, or WHEN and a condition"));
            }
        }
        "WHEN" => Kind::When(cond(rest, Place::Td, &mut late)?.0),
        "TRIG" => {
            let (trig, used) = cond(rest, Place::Td, &mut late)?;
            let targ_at = rest[used..].iter().position(|r| r.eq_ignore_ascii_case("targ")).ok_or_else(|| format!("{name}: TRIG needs a TARG"))? + used;
            Kind::Between(trig, cond(&rest[targ_at + 1..], Place::TargTd, &mut late)?.0)
        }
        "AVG" | "MAX" | "MIN" | "PP" | "RMS" | "INTEG" | "INTEGRAL" => {
            let how = match what.as_str() {
                "AVG" => Stat::Avg,
                "MAX" => Stat::Max,
                "MIN" => Stat::Min,
                "PP" => Stat::Pp,
                "RMS" => Stat::Rms,
                _ => Stat::Integ,
            };
            let expr = rest.first().ok_or_else(|| format!("{name}: {what} needs a curve"))?.clone();
            let mut range = (None, None);
            for r in &rest[1..] {
                if let Some(v) = key(r, "from") {
                    range.0 = Some(number(v, Place::From, &mut late)?);
                } else if let Some(v) = key(r, "to") {
                    range.1 = Some(number(v, Place::To, &mut late)?);
                } else {
                    return Err(format!("{name}: \"{r}\" is not read"));
                }
            }
            Kind::Stat(how, expr, range.0, range.1)
        }
        "PARAM" => Kind::Param(rest.join(" ").trim_matches(['{', '}', '\'']).to_string()),
        other => return Err(format!("{name}: {other} is not a kind of .meas that Voltage knows. FIND, WHEN, TRIG and TARG, AVG, MAX, MIN, PP, RMS, INTEG and PARAM are")),
    };
    Ok(Meas { name, on, kind, line: n, late })
}

/// A condition from its words: `V(out)=2.5 RISE=1 TD=1m`, or `V(out) VAL=2.5 RISE=1`. Gives how many words it took.
fn cond(w: &[String], td: Place, late: &mut Vec<(Place, String)>) -> Result<(Cond, usize), String> {
    let first = w.first().ok_or("a condition is missing")?;
    // `TRIG AT=1m`: a moment by itself.
    if let Some(t) = key(first, "at") {
        return Ok((Cond { left: "time".into(), right: t.to_string(), dir: Dir::Cross, nth: 1, td: 0. }, 1));
    }
    let (left, right, mut used) = match first.split_once('=') {
        Some((a, b)) if !a.is_empty() && !b.is_empty() => (a.to_string(), b.to_string(), 1),
        _ => {
            let v = w.get(1).and_then(|r| key(r, "val")).ok_or_else(|| format!("{first} needs a value: {first}=2.5, or VAL=2.5"))?;
            (first.clone(), v.to_string(), 2)
        }
    };
    let mut c = Cond { left, right, dir: Dir::Cross, nth: 1, td: 0. };
    for r in &w[used..] {
        let nth = |v: &str| if v.eq_ignore_ascii_case("last") { Ok(0) } else { v.parse::<usize>().map_err(|_| format!("\"{v}\" is not a count")).and_then(|n| if n == 0 { Err("counts begin at 1".to_string()) } else { Ok(n) }) };
        if let Some(v) = key(r, "rise") {
            (c.dir, c.nth) = (Dir::Rise, nth(v)?);
        } else if let Some(v) = key(r, "fall") {
            (c.dir, c.nth) = (Dir::Fall, nth(v)?);
        } else if let Some(v) = key(r, "cross") {
            (c.dir, c.nth) = (Dir::Cross, nth(v)?);
        } else if let Some(v) = key(r, "td") {
            c.td = number(v, td, late)?;
        } else {
            break;
        }
        used += 1;
    }
    Ok((c, used))
}

/// Works every `.meas` out on the plots of one run. PARAM may use the ones above it. In a sweep of two sources each curve is
/// read on its own and gives a result of its own.
pub fn work(all: &[Meas], plots: &[Plot]) -> Vec<Measured> {
    work_with(all, plots, &[])
}

/// The same, with the parameters of the run, which a `.meas` may name: `WHEN V(out)={Vref/2}`.
pub fn work_with(all: &[Meas], plots: &[Plot], params: &[(String, f64)]) -> Vec<Measured> {
    let mut done: Vec<Measured> = vec![];
    for m in all {
        let plot = match m.kind {
            Kind::Param(_) => None,
            _ => pick(plots, m.on),
        };
        let curves: Vec<Option<String>> = match &m.kind {
            // A PARAM has a result for each curve of what it names. Curves are matched by their place, not by their label:
            // a label keeps 3 digits, so V2=4.999, 5 and 5.001 are all "V2=5". Names from different sweeps do not match.
            Kind::Param(e) => {
                let mut lists = names_of(e).into_iter().map(|n| done.iter().filter(|d| d.name == n && d.curve.is_some()).map(|d| d.curve.clone()).collect::<Vec<_>>()).filter(|l| !l.is_empty());
                let first = lists.next().unwrap_or_default();
                if lists.all(|l| l == first) { first } else { vec![] }
            }
            _ => plot.map(|p| p.curve_names().into_iter().map(Some).collect()).unwrap_or_default(),
        };
        let curves = if curves.is_empty() { vec![None] } else { curves };
        for (k, curve) in curves.into_iter().enumerate() {
            // Of a name that was read on each curve, the result of curve `k`.
            let mut seen: HashMap<&str, usize> = HashMap::new();
            let named: Vec<(String, f64)> = done
                .iter()
                .filter(|d| {
                    d.curve.is_none() || {
                        let at = seen.entry(&d.name).or_insert(0);
                        *at += 1;
                        curve.is_some() && *at == k + 1
                    }
                })
                .filter_map(|d| Some((d.name.clone(), d.value?)))
                // A `.meas` counts before a parameter of the same name.
                .chain(params.iter().filter(|p| !done.iter().any(|d| d.name == p.0)).cloned())
                .collect();
            let kind = match in_time(m, &named) {
                Ok(k) => k,
                Err(why) => {
                    done.push(Measured { name: m.name.clone(), value: None, unit: "", why: Some(why), curve });
                    continue;
                }
            };
            let r = match (&kind, plot) {
                (Kind::Param(e), _) => param(e, &named).map(|v| (v, "")),
                (_, None) => Err(format!("there is no {} in this run", m.on.unwrap_or("curve"))),
                (_, Some(p)) if curve.is_some() => on_plot(&kind, &one_curve(p, k), &named),
                (_, Some(p)) => on_plot(&kind, p, &named),
            };
            done.push(match r {
                Ok((v, unit)) => Measured { name: m.name.clone(), value: Some(v), unit, why: None, curve },
                Err(why) => Measured { name: m.name.clone(), value: None, unit: "", why: Some(why), curve },
            });
        }
    }
    done
}

/// What a `.meas` asks for, with the numbers that are formulas worked out.
fn in_time(m: &Meas, named: &[(String, f64)]) -> Result<Kind, String> {
    let mut kind = m.kind.clone();
    for (place, text) in &m.late {
        let v = param(text, named)?;
        if !v.is_finite() {
            return Err(format!("{text} is no number here"));
        }
        match (&mut kind, place) {
            (Kind::FindAt(_, at), Place::At) => *at = v,
            (Kind::Stat(_, _, from, _), Place::From) => *from = Some(v),
            (Kind::Stat(_, _, _, to), Place::To) => *to = Some(v),
            (Kind::FindWhen(_, c) | Kind::When(c) | Kind::Between(c, _), Place::Td) | (Kind::Between(_, c), Place::TargTd) => c.td = v,
            _ => {}
        }
    }
    Ok(kind)
}

/// Curve `k` of a sweep of two sources, as a plot of its own.
fn one_curve(p: &Plot, k: usize) -> Plot {
    let part = k * p.curve..(k + 1) * p.curve;
    let cut = |v: &[f64]| v.get(part.clone()).unwrap_or_default().to_vec();
    let series = p.series.iter().map(|s| Series { name: s.name.clone(), unit: s.unit, values: cut(&s.values), imag: cut(&s.imag), inner: s.inner }).collect();
    Plot { title: p.title, axis: p.axis.clone(), axis_unit: p.axis_unit, log: p.log, x: cut(&p.x), series, curve: p.curve, outer: None }
}

/// The names that the expression of a PARAM reads.
fn names_of(e: &str) -> Vec<String> {
    let mut names = vec![];
    if let Ok(ex) = Expr::parse(e) {
        let _ = ex.rewrite(&mut |x| -> Result<Option<Expr>, String> {
            if let Expr::Name(n) = x {
                names.push(n.clone());
            }
            Ok(None)
        });
    }
    names
}

/// An axis and the values on it, turned round where the sweep went down, as `along` and the statistics read them.
fn rising(x: &[f64], mut y: Vec<f64>) -> (Vec<f64>, Vec<f64>) {
    let mut x = x.to_vec();
    if x.first() > x.last() {
        x.reverse();
        y.reverse();
    }
    (x, y)
}

fn pick<'a>(plots: &'a [Plot], on: Option<&str>) -> Option<&'a Plot> {
    match on {
        Some(t) => plots.iter().find(|p| p.title == t),
        None => plots.iter().rev().find(|p| p.x.len() > 1).or(plots.first()),
    }
}

fn param(e: &str, named: &[(String, f64)]) -> Result<f64, String> {
    let ex = Expr::parse(e).map_err(|w| format!("\"{e}\": {w}"))?;
    let ex = ex.rewrite(&mut |x| -> Result<Option<Expr>, String> {
        Ok(match x {
            Expr::Name(n) => match named.iter().find(|(m, _)| m == n) {
                Some((_, v)) => Some(Expr::Num(*v)),
                None if matches!(n.as_str(), "pi" | "e" | "time" | "temp") => None,
                None => return Err(format!("{n} has no number: it is no parameter and no .meas above, or it was not found")),
            },
            _ => None,
        })
    })?;
    eval(&ex, &Inputs { vars: &[], seed: None, time: 0., temp_c: 27. }).map(|s| s.v)
}

/// An expression with its curves put in.
struct Bound {
    /// Each curve stands in it as a [`Expr::Var`].
    ex: Expr,
    /// Each curve, and whether it has an angle: a voltage or current over frequency.
    cols: Vec<(Vec<C64>, bool)>,
    units: Vec<&'static str>,
}

/// Puts the curves into an expression. `get` finds one by its name, `place` says in words where it was looked for, and `name`
/// says what a word such as `pi` or the name of a `.meas` is.
fn bind<'a>(e: &str, points: usize, place: &str, get: &dyn Fn(&str) -> Option<&'a Series>, name: &dyn Fn(&str) -> Result<Option<Expr>, String>) -> Result<Bound, String> {
    let ex = Expr::parse_trace(e).map_err(|w| format!("\"{e}\": {w}"))?;
    let mut cols: Vec<(Vec<C64>, bool)> = vec![];
    let mut units: Vec<&'static str> = vec![];
    let curve = |name: &str| -> Result<(Vec<C64>, bool, &'static str), String> {
        let s = get(name).ok_or_else(|| format!("{name} is not in {place}"))?;
        let v = s.values.iter().enumerate().map(|(i, re)| C64::new(*re, s.imag.get(i).copied().unwrap_or(0.))).collect();
        Ok((v, !s.imag.is_empty(), s.unit))
    };
    // Ground is no curve of a run: it is 0 V.
    let volt = |net: &str| match curve(&format!("V({net})")) {
        Err(_) if net == "0" => Ok((vec![C64::real(0.); points], false, "V")),
        found => found,
    };
    let ex = ex.rewrite(&mut |x| -> Result<Option<Expr>, String> {
        let (v, angle, u) = match x {
            Expr::Volt(a, None) => volt(a)?,
            Expr::Volt(a, Some(b)) => {
                let (va, one, u) = volt(a)?;
                let (vb, two, _) = volt(b)?;
                (va.iter().zip(&vb).map(|(a, b)| *a - *b).collect(), one || two, u)
            }
            Expr::Cur(part) => curve(&format!("I({part})"))?,
            Expr::Probe(f, args) if f == "vdb" && args.len() == 1 => {
                let (v, angle, _) = curve(&format!("V({})", args[0]))?;
                (v.iter().map(|z| C64::real(20. * size((*z, angle)).max(1e-30).log10())).collect(), false, "dB")
            }
            Expr::Probe(f, args) if f == "vm" && args.len() == 1 => {
                let (v, angle, u) = volt(&args[0])?;
                (v.iter().map(|z| C64::real(size((*z, angle)))).collect(), false, u)
            }
            Expr::Probe(f, args) if f == "vp" && args.len() == 1 => {
                let (v, _, _) = volt(&args[0])?;
                (v.iter().map(|z| C64::real(z.degrees())).collect(), false, "°")
            }
            // The current into one pin of a transistor: Ic(Q1), Id(M1).
            Expr::Probe(f, args) if args.len() == 1 && matches!(f.as_str(), "ic" | "ib" | "ie" | "id" | "ig" | "is") => {
                let mut word = f.clone();
                word[..1].make_ascii_uppercase();
                curve(&format!("{word}({})", args[0]))?
            }
            Expr::Probe(f, _) => return Err(format!("{f}() is not read here")),
            Expr::Name(n) => return name(n),
            _ => return Ok(None),
        };
        units.push(u);
        cols.push((v, angle));
        Ok(Some(Expr::Var(cols.len() - 1)))
    })?;
    Ok(Bound { ex, cols, units })
}

impl Bound {
    /// Its value at every point, and whether it has an angle there.
    fn values(&self, e: &str, x: &[f64]) -> Result<Vec<(C64, bool)>, String> {
        let points = x.len().max(1);
        let mut out = Vec::with_capacity(points);
        let mut row = vec![(C64::real(0.), false); self.cols.len()];
        for i in 0..points {
            for (k, c) in self.cols.iter().enumerate() {
                row[k] = (c.0.get(i).copied().unwrap_or(C64::real(f64::NAN)), c.1);
            }
            out.push(at_point(&self.ex, &row, x.get(i).copied().unwrap_or(0.)).map_err(|w| format!("\"{e}\": {w}"))?);
        }
        Ok(out)
    }
}

/// The values of an expression at every point of a plot, and its unit when it is one curve.
fn column(e: &str, p: &Plot, named: &[(String, f64)]) -> Result<(Vec<f64>, &'static str), String> {
    let b = bind(e, p.x.len().max(1), &format!("the {}", p.title), &|n| p.get(n), &|n| Ok(named.iter().find(|(m, _)| m == n).map(|(_, v)| Expr::Num(*v))))?;
    let unit = if matches!(b.ex, Expr::Var(_)) { b.units.first().copied().unwrap_or_default() } else { "" };
    Ok((b.values(e, &p.x)?.into_iter().map(size).collect(), unit))
}

/// The functions that draw a number at random. A curve that is worked out afterwards knows nothing of the draws of the run.
const DRAWS: [&str; 10] = ["rand", "random", "white", "mc", "unif", "aunif", "flat", "gauss", "agauss", "ugauss"];

/// A curve that is worked out from the curves of a run, such as `V(in,out)*I(R1)`: at each point of the run, with its unit
/// where it has one. Over frequency it keeps its angle. `get` finds a curve of the run by its name. An error is words for a
/// person, and there is no curve then.
pub fn trace<'a>(e: &str, x: &[f64], over_time: bool, get: &dyn Fn(&str) -> Option<&'a Series>) -> Result<Series, String> {
    let b = bind(e, x.len(), "this run", get, &|n| match n {
        "time" if over_time => Ok(None),
        "time" => Err("time is only known in a run over time".into()),
        _ if constant(n).is_some() => Ok(None),
        _ => Err(format!("{n} is not in this run")),
    })?;
    if b.cols.is_empty() {
        return Err("there is no curve in it, such as V(out) or I(R1)".into());
    }
    b.ex.rewrite::<String>(&mut |x| match x {
        Expr::Call(n, _) if DRAWS.contains(&n.as_str()) => Err(format!("{n}() draws a number at random, and that is not known after a run")),
        _ => Ok(None),
    })?;
    let unit = unit_of(&b.ex, &b.units).unwrap_or_default();
    let angle = b.cols.iter().any(|c| c.1);
    if unit == "W" && angle {
        return Err("over frequency a voltage times a current is not the power. Look at it in a run over time".into());
    }
    let all = b.values(e, x)?;
    let imag = if all.iter().any(|v| v.1) { all.iter().map(|v| v.0.im).collect() } else { vec![] };
    Ok(Series { name: e.into(), unit, values: all.iter().map(|v| v.0.re).collect(), imag, inner: false })
}

/// The unit of an expression: "" for a plain number, and None where it has none that is known here.
fn unit_of(ex: &Expr, units: &[&'static str]) -> Option<&'static str> {
    match ex {
        Expr::Num(_) => Some(""),
        Expr::Name(n) => match n.as_str() { "pi" | "e" => Some(""), "time" => Some("s"), _ => None },
        Expr::Var(k) => units.get(*k).copied(),
        Expr::Neg(a) => unit_of(a, units),
        Expr::Bin(op, a, b) => {
            let (a, b) = (unit_of(a, units)?, unit_of(b, units)?);
            match op {
                // V(out)-2.5 is a voltage.
                Op::Add | Op::Sub if a == b || b.is_empty() => Some(a),
                Op::Add | Op::Sub if a.is_empty() => Some(b),
                Op::Mul | Op::Div if b.is_empty() => Some(a),
                Op::Mul if a.is_empty() => Some(b),
                Op::Mul if matches!((a, b), ("V", "A") | ("A", "V")) => Some("W"),
                Op::Div if a == b => Some(""),
                Op::Div if (a, b) == ("V", "A") => Some("Ω"),
                _ => None,
            }
        }
        Expr::If(_, a, b) => unit_of(a, units).filter(|u| unit_of(b, units) == Some(*u)),
        Expr::Call(n, args) if matches!(n.as_str(), "abs" | "mag" | "re" | "im") => unit_of(args.first()?, units),
        Expr::Call(n, _) if n == "db" => Some("dB"),
        Expr::Call(n, _) if matches!(n.as_str(), "ph" | "phase") => Some("°"),
        _ => None,
    }
}

/// What is measured of a value: its size when it has an angle.
fn size((z, angle): (C64, bool)) -> f64 {
    if angle { z.abs() } else { z.re }
}

/// An expression at one point. Sums, differences, products and quotients keep the angle of what they are made of.
/// Anything else takes the size first.
fn at_point(ex: &Expr, row: &[(C64, bool)], x: f64) -> Result<(C64, bool), String> {
    let sized = |e: &Expr| -> Result<Box<Expr>, String> { Ok(Box::new(Expr::Num(size(at_point(e, row, x)?)))) };
    let plain = match ex {
        Expr::Var(k) => return Ok(row[*k]),
        Expr::Neg(a) => {
            let (z, angle) = at_point(a, row, x)?;
            return Ok((-z, angle));
        }
        Expr::Bin(op @ (Op::Add | Op::Sub | Op::Mul | Op::Div), a, b) => {
            let (a, b) = (at_point(a, row, x)?, at_point(b, row, x)?);
            if a.1 || b.1 {
                let z = match op {
                    Op::Add => a.0 + b.0,
                    Op::Sub => a.0 - b.0,
                    Op::Mul => a.0 * b.0,
                    _ => a.0 / b.0,
                };
                return Ok((z, true));
            }
            Expr::Bin(*op, Box::new(Expr::Num(a.0.re)), Box::new(Expr::Num(b.0.re)))
        }
        // LTspice's words for the parts of a number over frequency.
        Expr::Call(n, args) if args.len() == 1 && matches!(n.as_str(), "mag" | "ph" | "phase" | "re" | "im") => {
            let v = at_point(&args[0], row, x)?;
            let part = match n.as_str() {
                "mag" => v.0.abs(),
                "re" => v.0.re,
                "im" => v.0.im,
                _ => v.0.degrees(),
            };
            return Ok((C64::real(part), false));
        }
        Expr::Not(a) => Expr::Not(sized(a)?),
        Expr::Bin(op, a, b) => Expr::Bin(*op, sized(a)?, sized(b)?),
        Expr::If(a, b, c) => Expr::If(sized(a)?, sized(b)?, sized(c)?),
        Expr::Call(n, args) => Expr::Call(n.clone(), args.iter().map(|a| sized(a).map(|a| *a)).collect::<Result<_, _>>()?),
        leaf => leaf.clone(),
    };
    eval(&plain, &Inputs { vars: &[], seed: None, time: x, temp_c: 27. }).map(|s| (C64::real(s.v), false))
}

/// Where `y` crosses 0 as the condition asks, on a straight line between points.
fn crossing(x: &[f64], y: &[f64], c: &Cond) -> Option<f64> {
    let mut found = vec![];
    for i in 1..y.len().min(x.len()) {
        let (a, b) = (y[i - 1], y[i]);
        let up = a < 0. && b >= 0.;
        let down = a > 0. && b <= 0.;
        let ok = match c.dir {
            Dir::Rise => up,
            Dir::Fall => down,
            Dir::Cross => up || down,
        };
        if ok {
            let t = x[i - 1] + (x[i] - x[i - 1]) * (-a) / (b - a);
            if t >= c.td {
                found.push(t);
            }
        }
    }
    if c.nth == 0 { found.last().copied() } else { found.get(c.nth - 1).copied() }
}

fn when(c: &Cond, p: &Plot, named: &[(String, f64)]) -> Result<f64, String> {
    // A moment by itself, `TRIG AT=0`: nothing has to cross anything there.
    if c.left == "time" && c.dir == Dir::Cross && c.nth == 1 {
        return param(&c.right, named);
    }
    let (l, _) = column(&c.left, p, named)?;
    let (r, _) = column(&c.right, p, named)?;
    let d: Vec<f64> = l.iter().zip(r.iter().cycle()).map(|(a, b)| a - b).collect();
    let which = match (&c.dir, c.nth) {
        (_, 0) => "the last time".to_string(),
        (Dir::Rise, n) => format!("rising, time {n}"),
        (Dir::Fall, n) => format!("falling, time {n}"),
        (Dir::Cross, n) => format!("time {n}"),
    };
    crossing(&p.x, &d, c).ok_or_else(|| format!("not found: {} never reaches {} ({which})", c.left, c.right))
}

fn along(x: &[f64], y: &[f64], t: f64) -> Option<f64> {
    if x.is_empty() || t < x[0] || t > *x.last()? {
        return None;
    }
    let i = x.partition_point(|v| *v < t).max(1).min(x.len() - 1);
    let (a, b) = (x[i - 1], x[i]);
    Some(if b == a { y[i] } else { y[i - 1] + (y[i] - y[i - 1]) * (t - a) / (b - a) })
}

fn on_plot(k: &Kind, p: &Plot, named: &[(String, f64)]) -> Result<(f64, &'static str), String> {
    let outside = |t: f64| format!("not found: {t} is outside the {} ({} to {})", p.title, p.x.first().copied().unwrap_or(0.), p.x.last().copied().unwrap_or(0.));
    match k {
        Kind::FindAt(e, t) => {
            let (y, u) = column(e, p, named)?;
            if p.x.len() < 2 {
                return Ok((y[0], u));
            }
            let (x, y) = rising(&p.x, y);
            along(&x, &y, *t).map(|v| (v, u)).ok_or_else(|| outside(*t))
        }
        Kind::FindWhen(e, c) => {
            let t = when(c, p, named)?;
            let (y, u) = column(e, p, named)?;
            let (x, y) = rising(&p.x, y);
            along(&x, &y, t).map(|v| (v, u)).ok_or_else(|| outside(t))
        }
        Kind::When(c) => when(c, p, named).map(|t| (t, p.axis_unit)),
        Kind::Between(a, b) => Ok((when(b, p, named)? - when(a, p, named)?, p.axis_unit)),
        Kind::Stat(how, e, from, to) => {
            let (y, u) = column(e, p, named)?;
            if p.x.len() < 2 {
                return Ok((y[0], u));
            }
            let (x, y) = rising(&p.x, y);
            let (lo, hi) = (from.unwrap_or(x[0]), to.unwrap_or(*x.last().expect("two points")));
            if hi <= lo {
                return Err(format!("FROM {lo} is not before TO {hi}"));
            }
            let (Some(ylo), Some(yhi)) = (along(&x, &y, lo), along(&x, &y, hi)) else { return Err(outside(if along(&x, &y, lo).is_none() { lo } else { hi })) };
            let mut pts: Vec<(f64, f64)> = vec![(lo, ylo)];
            pts.extend(x.iter().zip(&y).filter(|(x, _)| **x > lo && **x < hi).map(|(x, y)| (*x, *y)));
            pts.push((hi, yhi));
            let area = |f: &dyn Fn(f64) -> f64| pts.windows(2).map(|w| (w[1].0 - w[0].0) * (f(w[0].1) + f(w[1].1)) / 2.).sum::<f64>();
            let span = hi - lo;
            let max = pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
            let min = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
            Ok(match how {
                Stat::Avg => (area(&|v| v) / span, u),
                Stat::Rms => ((area(&|v| v * v) / span).sqrt(), u),
                Stat::Integ => (area(&|v| v), ""),
                Stat::Max => (max, u),
                Stat::Min => (min, u),
                Stat::Pp => (max - min, u),
            })
        }
        Kind::Param(_) => unreachable!("worked out without a plot"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Circuit, run};
    use std::sync::atomic::AtomicBool;

    fn measured(text: &str) -> Vec<Measured> {
        let (m, plain, f) = read(text);
        assert!(f.is_empty(), "{f:?}");
        let c = Circuit::parse(&plain, &|_| None).unwrap_or_else(|f| panic!("{f:?}"));
        assert!(c.notes.is_empty(), "the .meas lines are no notes any more: {:?}", c.notes);
        work(&m, &run(&c, &AtomicBool::new(false)).unwrap())
    }

    fn value(all: &[Measured], name: &str) -> f64 {
        all.iter().find(|m| m.name == name).and_then(|m| m.value).unwrap_or_else(|| panic!("{name}: {all:?}"))
    }

    const RC: &str = "rc\nV1 in 0 PULSE(0 5 0 1n 1n 1 2)\nR1 in out 1k\nC1 out 0 1u\n.tran 0 5m 0 5u\n";

    #[test]
    fn t63_of_an_rc_step_is_its_time_constant() {
        let m = measured(&format!("{RC}.meas tran t63 WHEN V(out)=0.632*5\n.meas tran tau PARAM t63*1\n.meas tran v1 FIND V(out) AT=1m\n.meas tran tr TRIG V(out) VAL=0.5 RISE=1 TARG V(out) VAL=4.5 RISE=1\n"));
        assert!((value(&m, "t63") - 1e-3).abs() < 1e-5, "{m:?}");
        assert_eq!(m.iter().find(|x| x.name == "t63").unwrap().unit, "s");
        assert!((value(&m, "tau") - value(&m, "t63")).abs() < 1e-12);
        assert!((value(&m, "v1") - 5. * (1. - (-1f64).exp())).abs() < 0.01, "{m:?}");
        // From 10 % to 90 %: tau ln 9.
        assert!((value(&m, "tr") - 1e-3 * 9f64.ln()).abs() < 2e-5, "{m:?}");
    }

    #[test]
    fn a_condition_that_never_happens_is_not_found_and_not_zero() {
        let m = measured(&format!("{RC}.meas tran never WHEN V(out)=6\n.meas tran late FIND V(out) AT=9m\n.meas tran after PARAM never*2\n"));
        for name in ["never", "late", "after"] {
            let x = m.iter().find(|x| x.name == name).unwrap();
            assert_eq!(x.value, None, "{x:?}");
            assert!(x.why.as_ref().unwrap().contains("not found") || name == "after", "{x:?}");
        }
    }

    #[test]
    fn averages_peaks_and_areas_over_a_window() {
        let m = measured(&format!("{RC}.meas tran top MAX V(out)\n.meas tran low MIN V(out) FROM=1m TO=5m\n.meas tran pp PP V(out)\n.meas tran avg AVG V(in) FROM=1m TO=2m\n.meas tran q INTEG I(C1)\n.meas tran r RMS V(in) FROM=1m TO=2m\n"));
        assert!((value(&m, "top") - 5. * (1. - (-5f64).exp())).abs() < 0.01);
        assert!((value(&m, "low") - 5. * (1. - (-1f64).exp())).abs() < 0.01);
        assert!((value(&m, "avg") - 5.).abs() < 1e-6 && (value(&m, "r") - 5.).abs() < 1e-6);
        // The charge into C1 is C times its voltage.
        assert!((value(&m, "q").abs() - 1e-6 * value(&m, "top")).abs() < 1e-8, "{m:?}");
    }

    fn all(m: &[Measured], name: &str) -> Vec<Option<f64>> {
        m.iter().filter(|x| x.name == name).map(|x| x.value).collect()
    }

    fn near(m: &[Measured], name: &str, want: &[f64]) {
        let got = all(m, name);
        assert!(got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g.is_some_and(|g| (g - w).abs() < 1e-3)), "{name}: {got:?}, by hand {want:?}: {m:?}");
    }

    #[test]
    fn each_curve_of_a_two_source_sweep_is_measured_on_its_own() {
        // V(out) = V1 + V2: 0 to 5 V with V2 = 0, and 10 to 15 V with V2 = 10. The RMS is of the trapezoid on the squares of
        // the six points: sqrt(42.5 / 5) and sqrt(792.5 / 5).
        let m = measured("two\nV1 a 0 0\nV2 out a 0\nR1 out 0 1k\n.dc V1 0 5 1 V2 0 10 10\n.meas dc avg AVG V(out)\n.meas dc r RMS V(out)\n.meas dc q INTEG V(out)\n.meas dc v FIND V(out) AT=2\n.meas dc w WHEN V(out)=12\n.meas dc twice PARAM avg*2\n");
        near(&m, "avg", &[2.5, 12.5]);
        near(&m, "r", &[2.91548, 12.58968]);
        near(&m, "q", &[12.5, 62.5]);
        near(&m, "v", &[2., 12.]);
        near(&m, "twice", &[5., 25.]);
        // 12 V is on the second curve only, at V1 = 2. The first one never gets there.
        let w = all(&m, "w");
        assert!(w.len() == 2 && w[0].is_none() && w[1].is_some_and(|w| (w - 2.).abs() < 1e-9), "{m:?}");
    }

    #[test]
    fn a_param_follows_each_curve_when_the_labels_are_the_same() {
        // V2 = 4.999, 5 and 5.001 are each "V2=5" in three digits. The largest V(out) is 9.999, 10 and 10.001.
        let m = measured("close\nV1 a 0 0\nV2 out a 0\nR1 out 0 1k\n.dc V1 0 5 1 V2 4.999 5.001 0.001\n.meas dc a MAX V(out)\n.meas dc b PARAM a\n");
        let b = all(&m, "b");
        assert!(b.len() == 3 && b.iter().zip([9.999, 10., 10.001]).all(|(g, w)| g.is_some_and(|g| (g - w).abs() < 1e-6)), "{m:?}");
    }

    #[test]
    fn a_sweep_that_goes_down_is_read_as_one_that_goes_up() {
        let m = measured("down\nV1 a 0 0\nV2 out a 0\nR1 out 0 1k\n.dc V1 5 0 -1\n.meas dc v FIND V(out) AT=2\n.meas dc avg AVG V(out)\n.meas dc q INTEG V(out)\n.meas dc top MAX V(out) FROM=1 TO=3\n.meas dc at FIND V(out) WHEN V(out)=2\n");
        near(&m, "v", &[2.]);
        near(&m, "avg", &[2.5]);
        near(&m, "q", &[12.5]);
        near(&m, "top", &[3.]);
        near(&m, "at", &[2.]);
    }

    #[test]
    fn the_corner_of_a_low_pass_from_ac() {
        let m = measured("lp\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 159n\n.ac dec 100 10 100k\n.meas ac fc WHEN vdb(out)=-3.0103\n.meas ac g FIND V(out) AT=1k\n");
        assert!((value(&m, "fc") / 1000. - 1.).abs() < 0.01, "{m:?}");
        assert!((value(&m, "g") - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.01, "{m:?}");
    }

    #[test]
    fn lines_that_cannot_be_read_are_faults_with_their_line() {
        let (_, _, f) = read("t\n.meas tran x FOO V(a)\n.meas tran y FIND V(a)\n.meas tran z WHEN V(a) RISE=1\n");
        assert_eq!(f.iter().map(|f| f.line).collect::<Vec<_>>(), [2, 3, 4], "{f:?}");
        assert_eq!(words(".meas tran t WHEN V(out) = 0.632*5 RISE = 2"), [".meas", "tran", "t", "WHEN", "V(out)=0.632*5", "RISE=2"]);
    }

    /// Across the resistor of a low-pass at its corner, 1/(2 pi R C), the voltage is |j / (1 + j)| = 0.7071. It is not the
    /// size at the input less the size at the output, 1 - 0.7071.
    #[test]
    fn a_difference_over_frequency_is_worked_out_before_its_size() {
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let m = measured("lp\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 1u\n.ac dec 100 10 10k\n.meas ac vr FIND V(in,out) AT=159.155\n.meas ac vd FIND V(in)-V(out) AT=159.155\n.meas ac vi FIND I(R1)*1k AT=159.155\n.meas ac vg FIND V(in,out)/V(in) AT=159.155\n.meas ac o FIND V(out) AT=159.155\n.meas ac db FIND vdb(out) AT=159.155\n.meas ac f WHEN V(in,out)=0.70711\n");
        for name in ["vr", "vd", "vi", "vg", "o"] {
            assert!((value(&m, name) - half).abs() < 2e-3, "{name}: {m:?}");
        }
        assert!((value(&m, "db") + 3.0103).abs() < 0.02, "{m:?}");
        assert!((value(&m, "f") - 159.155).abs() < 0.5, "{m:?}");
        // Two halves of a differential pair, equal and opposite: 2 V between them, not 0.
        let m = measured("d\nV1 p 0 AC 1\nV2 n 0 AC 1 180\nR1 p 0 1k\nR2 n 0 1k\n.ac dec 10 10 1k\n.meas ac d FIND V(p,n) AT=100\n");
        assert!((value(&m, "d") - 2.).abs() < 1e-9, "{m:?}");
    }
    fn plots(text: &str) -> Vec<Plot> {
        run(&Circuit::parse(text, &|_| None).unwrap_or_else(|f| panic!("{f:?}")), &AtomicBool::new(false)).unwrap()
    }

    fn drawn(p: &Plot, e: &str) -> Result<Series, String> {
        trace(e, &p.x, p.title == "Transient", &|n| p.get(n))
    }

    /// 6 V over 1k and 2k: 2 mA, 2 V over R1 and 4 V over R2. R1 takes 4 mW.
    #[test]
    fn an_added_curve_has_its_value_and_its_unit_at_every_point() {
        let all = plots("t\nV1 in 0 6\nR1 in out 1k\nR2 out 0 2k\n.tran 0 1m 0 10u\n");
        let p = all.iter().find(|p| p.title == "Transient").unwrap();
        for (e, value, unit) in [("V(in,out)", 2., "V"), ("V(in)-V(out)", 2., "V"), ("V(in,out)*I(R1)", 4e-3, "W"), ("V(out,0)", 4., "V"), ("V(in,out)/I(R1)", 1000., "Ω"), ("V(out)-2.5", 1.5, "V"), ("V(out)/V(in)", 2. / 3., ""), ("abs(-V(out))", 4., "V"), ("V(out)+I(R1)", 4.002, ""), ("-2*I(R1)", -4e-3, "A")] {
            let s = drawn(p, e).unwrap_or_else(|w| panic!("{e}: {w}"));
            assert_eq!((s.unit, s.values.len(), s.imag.len()), (unit, p.x.len(), 0), "{e}");
            assert!(s.values.iter().all(|v| (v - value).abs() < 1e-4 * value.abs()), "{e}: {:?}", &s.values[..3]);
        }
        assert_eq!(drawn(p, "V(in,out)*I(R9)").unwrap_err(), "I(R9) is not in this run");
        for (e, word) in [("5", "no curve"), ("V(out)*rand(1)", "at random"), ("V(out)*foo", "foo is not in this run"), ("V(out)*", "ends too early"), ("V(out)*temp", "temp is not in this run")] {
            assert!(drawn(p, e).unwrap_err().contains(word), "{e}: {:?}", drawn(p, e));
        }
    }

    /// Over frequency a difference is that of two numbers with an angle, and a voltage times a current is no power.
    #[test]
    fn an_added_curve_over_frequency_keeps_its_angle() {
        let all = plots("lp\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 1u\n.ac dec 10 10 10k\n");
        let p = all.iter().find(|p| p.title == "AC").unwrap();
        let s = drawn(p, "V(in,out)").unwrap();
        for (i, f) in p.x.iter().enumerate() {
            // R / (R + 1 / jwC) = jwRC / (1 + jwRC)
            let w = std::f64::consts::TAU * f * 1e-3;
            assert!((s.values[i].hypot(s.imag[i]) - w / w.hypot(1.)).abs() < 1e-6, "{f}");
        }
        assert!(drawn(p, "V(in,out)*I(R1)").unwrap_err().contains("not the power"));
        assert!(drawn(p, "V(out)*time").unwrap_err().contains("over time"));
    }
}
