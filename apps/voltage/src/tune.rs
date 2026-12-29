//! Tuning a circuit: a curve that is worked out from others, such as `V(in,out)*I(R1)`, what is different between the run that
//! was kept and the one now, and the next value of a part in its series.

use std::collections::HashSet;

use quarter_schematic::{Item, Placed, Sheet};
use quarter_spice::{Plot, Series, parse_number};

use crate::calc::{above, below};
use crate::desk::{plain_number, spice_number};
use crate::work::{Answer, plain_name};

/// The analysis that the curves show: the last one that has an axis.
pub fn front(a: &Answer) -> Option<&Plot> {
    a.plots.iter().rev().find(|p| p.x.len() > 1)
}

/// "I(X§U1)" of the simulator is "I(U1)" for a person.
fn plain(name: &str) -> String {
    name.split_once('(').map_or_else(|| name.to_string(), |(word, rest)| format!("{word}({}", plain_name(rest)))
}

/// A formula of a curve without its spaces, which mean nothing in it.
pub fn formula(text: &str) -> String {
    text.split_whitespace().collect()
}

/// The curve of a run that a formula is the plain name of, as the run calls it: "v(OUT)" is "V(out)".
pub fn same_as(p: &Plot, formula: &str) -> Option<String> {
    let names = || p.series.iter().map(|s| s.name.split(" [").next().unwrap_or(&s.name));
    names().find(|n| n.eq_ignore_ascii_case(formula)).or_else(|| names().find(|n| plain(n).eq_ignore_ascii_case(formula))).map(String::from)
}

/// The names that are there, for somebody who wrote one that is not.
fn there(p: &Plot) -> String {
    const MOST: usize = 8;
    let mut seen = HashSet::new();
    let all: Vec<String> = p.series.iter().filter(|s| !s.inner).map(|s| plain(s.name.split(" [").next().unwrap_or(&s.name))).filter(|n| seen.insert(n.to_ascii_lowercase())).collect();
    let more = all.len().saturating_sub(MOST);
    format!("{}{}", all[..all.len().min(MOST)].join(", "), if more > 0 { format!(" and {more} more") } else { String::new() })
}

/// The curve of a formula in the analysis in front: one for each run of a `.step`, on the points of that run and with its name
/// behind it, as the simulator's own curves have it. Each comes as a plot with this one curve. It goes over every point, so it
/// is not for the thread of a window.
pub fn added(a: &Answer, formula: &str) -> Result<Vec<(String, Plot)>, String> {
    let p = front(a).ok_or("This drawing was worked out at rest, and has no curves")?;
    let all = a.curves_of(p);
    // The curves of each run, without its name.
    let mut runs: Vec<(Option<&str>, &Plot, Vec<(&str, &Series)>)> = vec![];
    for (name, own, s) in &all {
        let (bare, step) = name.split_once(" [").map_or((name.as_str(), None), |(b, s)| (b, Some(s)));
        match runs.iter_mut().find(|r| r.0 == step && std::ptr::eq(r.1, *own)) {
            Some(r) => r.2.push((bare, *s)),
            None => runs.push((step, *own, vec![(bare, *s)])),
        }
    }
    if runs.is_empty() {
        return Err("This run has no curves".into());
    }
    let mut out = vec![];
    for (step, own, curves) in runs {
        let get = |n: &str| curves.iter().find(|c| c.0.eq_ignore_ascii_case(n)).or_else(|| curves.iter().find(|c| plain(c.0).eq_ignore_ascii_case(n))).map(|c| c.1);
        let mut s = quarter_spice::meas::trace(formula, &own.x, own.title == "Transient", &get).map_err(|w| {
            if w.ends_with(" is not in this run") { format!("{w}. It has {}", there(p)) } else { w }
        })?;
        if let Some(step) = step {
            s.name = format!("{formula} [{step}");
        }
        let name = s.name.clone();
        out.push((name, Plot { title: own.title, axis: own.axis.clone(), axis_unit: own.axis_unit, log: own.log, x: own.x.clone(), series: vec![s], curve: own.curve, outer: own.outer.clone() }));
    }
    Ok(out)
}

/// The next value of a series above or below one that is written as `4.7k` or `150n`: E24 with 24, E96 with 96. It keeps the
/// letter it is written with as long as a number from 1 to 1000 stands before it. An error says why there is none, as words
/// behind the name of the part.
pub fn stepped(text: &str, up: bool, series: usize) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("has no value to step yet".into());
    }
    if t.contains(['{', '(', '=']) {
        return Err(format!("has a formula or a waveform, {t}: only a plain number is stepped"));
    }
    if !plain_number(t) {
        return Err(format!("has {t}, which is no plain number such as 4.7k"));
    }
    let end = t.find(|ch: char| !(ch.is_ascii_digit() || matches!(ch, '.' | '+' | '-'))).unwrap_or(t.len());
    // "1e3" has no letter to keep.
    let power = t[end..].starts_with(['e', 'E']) && t[end + 1..].starts_with(|ch: char| ch.is_ascii_digit() || matches!(ch, '+' | '-'));
    let (number, letter) = if power { (t, "") } else { t.split_at(end) };
    let read = |s: &str| if power { s.parse::<f64>().ok() } else { parse_number(s) };
    let of = |v: f64| if up { above(v * (1. + 1e-6), series) } else { below(v * (1. - 1e-6), series) };
    let Some(now) = number.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0. && read(t).is_some_and(|v| v.is_finite() && v > 0.)) else {
        return Err(format!("has {t}, and only a value over 0 is stepped"));
    };
    let next = of(now);
    let short = 1.0..1000.;
    if !power && (short.contains(&next) || !short.contains(&now)) {
        return Ok(format!("{next}{letter}"));
    }
    let v = if power { Some(next) } else { parse_number(&format!("{next}{letter}")) };
    let new = v.filter(|v| v.is_finite()).map(spice_number).unwrap_or_default();
    // What is too small or too large to be written is not written as something else.
    match (parse_number(&new), v) {
        (Some(a), Some(b)) if (a / b - 1.).abs() < 1e-3 => Ok(new),
        _ => Err(format!("has {t}, and there is no next value that can be written")),
    }
}

/// What a part is, for the line of what changed: its value, and what stands behind it. Its ratings and its tolerance change no
/// curve.
fn says(p: &Placed) -> String {
    let mut p = p.clone();
    crate::stress::bare_of_ratings(&mut p);
    crate::spread::set_own(&mut p, "");
    crate::spread::said(&p).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The command lines of a drawing, without comments.
fn commands(s: &Sheet) -> Vec<String> {
    let texts = s.items.iter().filter_map(|x| if let Item::Text { text, command: true, .. } = x { Some(text) } else { None });
    texts.flat_map(|t| t.lines()).map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty() && !l.starts_with(['*', ';'])).collect()
}

/// "Before: R1 100. Now: R1 150." for two drawings: the values and commands that are different between them.
pub fn difference(before: &Sheet, now: &Sheet) -> String {
    const MOST: usize = 6;
    let (mut was, mut is) = (vec![], vec![]);
    let find = |s: &Sheet, name: &str| s.parts().find(|(_, p)| p.name().eq_ignore_ascii_case(name)).map(|(_, p)| says(p));
    for (_, p) in before.parts() {
        let old = says(p);
        match find(now, p.name()) {
            Some(new) if new == old => {}
            Some(new) => {
                was.push(format!("{} {old}", p.name()).trim_end().to_string());
                is.push(if new.is_empty() { format!("{} without a value", p.name()) } else { format!("{} {new}", p.name()) });
            }
            None => {
                was.push(format!("{} {old}", p.name()).trim_end().to_string());
                is.push(format!("no {}", p.name()));
            }
        }
    }
    for (_, p) in now.parts().filter(|(_, p)| find(before, p.name()).is_none()) {
        was.push(format!("no {}", p.name()));
        is.push(format!("{} {}", p.name(), says(p)).trim_end().to_string());
    }
    let (old, new) = (commands(before), commands(now));
    was.extend(old.iter().filter(|l| !new.contains(l)).cloned());
    is.extend(new.iter().filter(|l| !old.contains(l)).cloned());
    if was.is_empty() && is.is_empty() {
        return "This run is kept as 'before'. No value is different now.".into();
    }
    let list = |all: &[String]| match all.len() {
        0 => "nothing".to_string(),
        n if n > MOST => format!("{} and {} more", all[..MOST].join(", "), n - MOST),
        _ => all.join(", "),
    };
    format!("Before: {}. Now: {}.", list(&was), list(&is))
}
