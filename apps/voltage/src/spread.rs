//! Worst case: do the limits of a drawing still hold when its resistors, capacitors and inductors are off by their
//! tolerance? The drawing is copied and worked out many times, each time with other values, and every limit is held in every
//! run. The drawing itself is never changed.
//!
//! The runs, in this order: as drawn; each part alone at both of its ends, which says what moves a limit; every corner of
//! the parts that move the limits most; with more parts than that, all of them at the ends that push a limit up, and at those
//! that push it down; and random values of all parts from a fixed seed.
//!
//! One run in which a limit fails makes it FAIL. A run that was not worked out, was stopped, or has no value for the limit
//! makes it Not checked: "Held in all runs" is said only of a limit that held in every one.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use quarter_report::limits::{Answer as Held, Limit, Limits, Verdict, range};
use quarter_schematic::{Item, Placed, Sheet, netlist_with, symbol};
use quarter_spice::{is_unit, meas, parse_number, step};

use crate::desk::spice_number_to;
use crate::sim_check;
use crate::work::{files, work};

/// The random runs come from this number, which is said with the result, so they are the same each time.
pub const SEED: u64 = 1;
/// How many random runs there are.
pub const RANDOM: usize = 32;
/// Every corner is run for this many parts: 64 runs.
pub const CORNER_PARTS: usize = 6;
/// With more parts, the runs with all of them pushed one way, at most.
const PUSHED: usize = 40;

/// The tolerance used for a part that has none of its own, as a part of one: 0.01 is 1 %.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Usual {
    pub r: f64,
    pub c: f64,
    pub l: f64,
}

impl Default for Usual {
    fn default() -> Self {
        Usual { r: 0.01, c: 0.1, l: 0.2 }
    }
}

/// A tolerance as a person types it: "5" and "5 %" are 0.05. None for what is no percentage from 0 to under 100.
pub fn percent(text: &str) -> Option<f64> {
    let t = text.trim().trim_end_matches('%').trim_end();
    t.parse::<f64>().ok().filter(|v| *v >= 0. && *v < 100.).map(|v| v / 100.)
}

/// "5 %", "0.1 %", without zeros that say nothing.
pub fn percent_text(part: f64) -> String {
    let t = format!("{:.3}", part * 100.);
    format!("{} %", t.trim_end_matches('0').trim_end_matches('.'))
}

/// All that a part says after its nodes, in the order of the netlist.
pub(crate) fn said(p: &Placed) -> String {
    ["Value", "Value2", "SpiceLine", "SpiceLine2"].map(|k| p.get(k)).join(" ")
}

/// The tolerance that a part has in the drawing: LTspice's `tol=5`, or a bare `5%` behind its value. None when it has none,
/// and the words when they are no percentage.
pub fn own(p: &Placed) -> Option<Result<f64, String>> {
    own_in(&said(p))
}

/// The same of what stands behind the nodes of a part.
fn own_in(said: &str) -> Option<Result<f64, String>> {
    let text = said.replace('=', " = ");
    let w: Vec<&str> = text.split_whitespace().collect();
    let mut all: Vec<&str> = vec![];
    for (i, x) in w.iter().enumerate() {
        if x.eq_ignore_ascii_case("tol") && w.get(i + 1) == Some(&"=") {
            all.push(w.get(i + 2).copied().unwrap_or_default());
        } else if i > 0 && x.len() > 1 && x.ends_with('%') && w[i - 1] != "=" {
            all.push(x.trim_start_matches(['±', '+', '-']));
        }
    }
    let first = percent(all.first()?);
    // Two that differ leave open which one is meant.
    Some(first.filter(|f| all.iter().all(|x| percent(x) == Some(*f))).ok_or_else(|| all.join(" and ")))
}

/// Writes a tolerance into a part as LTspice does, `tol=5` in its line of ratings, or takes it out. Everything else that
/// the part says stays as it is. `text` is in percent.
pub fn set_own(p: &mut Placed, text: &str) {
    set_pair(p, "tol", text.trim().trim_end_matches('%').trim_end());
}

/// Sets `key=value` in the lines of a part that hold such pairs, or takes it out with an empty value. Capitals do not count.
pub(crate) fn set_pair(p: &mut Placed, key: &str, value: &str) {
    let mut done = value.is_empty();
    let low = key.to_ascii_lowercase();
    for line in ["Value", "Value2", "SpiceLine", "SpiceLine2"] {
        let was = p.get(line).to_string();
        let Some(rest) = without_pair(&was, &low) else { continue };
        let new = if done { rest } else { format!("{rest} {key}={value}") };
        done = true;
        p.set(line, new.trim());
    }
    if !done {
        let was = p.get("SpiceLine").to_string();
        p.set("SpiceLine", format!("{was} {key}={value}").trim());
    }
}

/// A line without its `key=value`, or None when it has none. Spaces around the sign are read, as the simulator reads them.
/// `key` is in lower case. Of `tol= pwr=0.1` only `tol=` is taken: the word behind it is another key.
pub(crate) fn without_pair(line: &str, key: &str) -> Option<String> {
    let low = line.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = low[from..].find(key).map(|i| i + from) {
        let end = at + key.len();
        let begins = at == 0 || low[..at].ends_with(|c: char| c.is_whitespace() || c == ',');
        let after = &low[end..];
        let sign = end + (after.len() - after.trim_start().len());
        if begins && low[sign..].starts_with('=') {
            let value = &low[sign + 1..];
            let first = sign + 1 + (value.len() - value.trim_start().len());
            let stop = low[first..].find(char::is_whitespace).map_or(low.len(), |i| i + first);
            let another = low[first..stop].contains('=') || low[stop..].trim_start().starts_with('=');
            let stop = if another { first } else { stop };
            return Some(format!("{} {}", line[..at].trim_end(), line[stop..].trim_start()).trim().to_string());
        }
        from = end;
    }
    None
}

/// The number of a part and how many words of its Value it takes, read as the simulator reads it: "4.7k", "10 uF". None for a
/// formula, a parameter, a model before the value, or anything that would be read in another way once the number is changed.
fn nominal(p: &Placed) -> Option<(f64, usize)> {
    let whole = said(p);
    let w: Vec<&str> = whole.split_whitespace().collect();
    let first = *w.first()?;
    let v = parse_number(first)?;
    let bare = first.ends_with(|c: char| c.is_ascii_digit() || c == '.');
    let (v, used) = match w.get(1).filter(|u| bare && is_unit(u)) {
        Some(u) => (parse_number(&format!("{first}{u}"))?, 2),
        None => (v, 1),
    };
    // The new number has no unit, so a word that could be one must not follow it.
    (used <= p.value().split_whitespace().count() && !w.get(used).is_some_and(|u| is_unit(u))).then_some((v, used))
}

/// The value of a resistor, a capacitor or an inductor on a line of a netlist: where it stands in the line, and its number. None
/// for one that is no plain number, such as `{R1}` or a model.
fn nominal_on(line: &str) -> Option<(std::ops::Range<usize>, f64)> {
    let plain = line.split(';').next().unwrap_or_default();
    let mut words: Vec<(usize, &str)> = vec![];
    let mut at = 0;
    for w in plain.split_whitespace() {
        let from = at + plain[at..].find(w)?;
        at = from + w.len();
        words.push((from, w));
    }
    let (from, first) = *words.get(3)?;
    let (from, first) = match first.split_once('=') {
        // `R1 a b R=10k`
        Some((k, v)) if k.len() == 1 && !v.is_empty() && words[0].1.get(..1).is_some_and(|c| c.eq_ignore_ascii_case(k)) => (from + 2, v),
        Some(_) => return None,
        None => (from, first),
    };
    let to = from + first.len();
    let bare = first.ends_with(|c: char| c.is_ascii_digit() || c == '.');
    let (to, v) = match words.get(4).filter(|u| bare && is_unit(u.1)) {
        Some((at, u)) => (at + u.len(), parse_number(&format!("{first}{u}"))?),
        None => (to, parse_number(first)?),
    };
    Some((from..to, v))
}

/// The parts of a netlist with their tolerances. What stands inside a subcircuit is its maker's and is not varied.
fn parts_of_deck(text: &str, usual: Usual) -> Parts {
    let mut out = Parts::default();
    let mut depth = 0usize;
    let mut inside = false;
    let lines: Vec<&str> = text.split('\n').collect();
    // The first line is the title.
    for (i, l) in lines.iter().enumerate().skip(1) {
        let Some(name) = l.split_whitespace().next() else { continue };
        match name.to_ascii_lowercase().as_str() {
            ".subckt" => depth += 1,
            ".ends" => depth = depth.saturating_sub(1),
            ".end" => break,
            _ => {}
        }
        let Some(letter) = name.chars().next().filter(char::is_ascii_alphabetic).map(|c| c.to_ascii_uppercase()) else { continue };
        let (usual, unit) = match letter {
            'R' => (usual.r, "\u{3a9}"),
            'C' => (usual.c, "F"),
            'L' => (usual.l, "H"),
            _ if depth > 0 => continue,
            other => {
                let why = match other {
                    'V' | 'I' => "a source",
                    'D' => "a diode",
                    'Q' | 'M' | 'J' => "a transistor",
                    'X' => "a subcircuit",
                    _ => "a controlled source or a switch",
                };
                out.still.push(Still { name: name.into(), why });
                continue;
            }
        };
        if depth > 0 {
            inside = true;
            continue;
        }
        let name = name.to_string();
        // What stands on the `+` lines below belongs to it.
        let more: Vec<&str> = lines[i + 1..].iter().map(|l| l.trim()).take_while(|l| l.starts_with('+')).map(|l| l.trim_start_matches('+')).collect();
        let whole = format!("{} {}", l.split(';').next().unwrap_or_default(), more.join(" "));
        let said = whole.split_whitespace().skip(3).collect::<Vec<_>>().join(" ");
        let (tol, mine) = match own_in(&said) {
            None => (usual, false),
            Some(Ok(t)) => (t, true),
            Some(Err(text)) => {
                out.unread.push(format!("The tolerance of {name} is \"{text}\", which is no percentage under 100. Write it as in LTspice, such as tol=5"));
                continue;
            }
        };
        match nominal_on(l) {
            None => out.still.push(Still { name, why: "its value is not one plain number" }),
            Some((_, v)) if !(v.is_finite() && v != 0.) => out.still.push(Still { name, why: "its value is 0" }),
            Some(_) if tol == 0. => out.still.push(Still { name, why: "its tolerance is 0 %" }),
            Some((_, value)) => out.vary.push(Vary { part: i, name, value, unit, tol, own: mine }),
        }
    }
    if inside {
        out.still.push(Still { name: "The parts inside a .subckt".into(), why: "they belong to its model" });
    }
    out
}

/// A part whose value is varied.
#[derive(Debug, Clone, PartialEq)]
pub struct Vary {
    /// Its place in the items of the sheet. In a netlist, its line there, from 0.
    pub part: usize,
    pub name: String,
    pub value: f64,
    pub unit: &'static str,
    /// As a part of one.
    pub tol: f64,
    /// The tolerance stands in the drawing.
    pub own: bool,
}

/// What is not varied, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Still {
    pub name: String,
    pub why: &'static str,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parts {
    pub vary: Vec<Vary>,
    pub still: Vec<Still>,
    /// Tolerances in the drawing that are no percentage, in words. Nothing is worked out until they are.
    pub unread: Vec<String>,
}

impl Parts {
    /// "Not varied: V1 (a source), D1 (a diode)." Empty when every part is varied.
    pub fn still_words(&self) -> String {
        if self.still.is_empty() {
            return String::new();
        }
        format!("Not varied: {}.", self.still.iter().map(|s| format!("{} ({})", s.name, s.why)).collect::<Vec<_>>().join(", "))
    }
}

/// The parts of a drawing with the tolerance of each, and those that are left as they are.
pub fn parts(s: &Sheet, usual: Usual) -> Parts {
    if let Some(text) = s.deck_text() {
        return parts_of_deck(text, usual);
    }
    let mut out = Parts::default();
    for (i, p) in s.parts() {
        let name = p.name().to_string();
        let Some(sym) = symbol(&p.symbol) else {
            out.still.push(Still { name, why: "a part that Voltage does not know" });
            continue;
        };
        let prefix = p.get("Prefix").chars().next().filter(char::is_ascii_alphabetic).or(sym.prefix.chars().next()).unwrap_or(' ').to_ascii_uppercase();
        let usual = match prefix {
            'R' => usual.r,
            'C' => usual.c,
            'L' => usual.l,
            other => {
                let why = match other {
                    'V' | 'I' => "a source",
                    'D' => "a diode",
                    'Q' | 'M' | 'J' => "a transistor",
                    'X' => "a subcircuit",
                    _ => "a controlled source or a switch",
                };
                out.still.push(Still { name, why });
                continue;
            }
        };
        let (tol, mine) = match own(p) {
            None => (usual, false),
            Some(Ok(t)) => (t, true),
            Some(Err(text)) => {
                out.unread.push(format!("The tolerance of {name} is \"{text}\", which is no percentage under 100. Write it as in LTspice, such as tol=5"));
                continue;
            }
        };
        match nominal(p) {
            None => out.still.push(Still { name, why: "its value is not one plain number" }),
            Some((v, _)) if !(v.is_finite() && v != 0.) => out.still.push(Still { name, why: "its value is 0" }),
            Some(_) if tol == 0. => out.still.push(Still { name, why: "its tolerance is 0 %" }),
            Some((value, _)) => out.vary.push(Vary { part: i, name, value, unit: sym.unit, tol, own: mine }),
        }
    }
    // Parts written as lines of a command, outside a subcircuit, are in the circuit and not on the sheet.
    for i in &s.items {
        let Item::Text { text, command: true, .. } = i else { continue };
        let mut inside = false;
        for l in text.lines() {
            let first = l.split_whitespace().next().unwrap_or_default();
            if first.eq_ignore_ascii_case(".subckt") {
                inside = true;
            } else if first.eq_ignore_ascii_case(".ends") {
                inside = false;
            } else if !inside && first.starts_with(|c: char| c.is_ascii_alphabetic()) {
                out.still.push(Still { name: first.to_string(), why: "written in a command" });
            }
        }
    }
    out
}

/// The limits written in a drawing itself, and those of them that cannot be read, without working it out. A text that only looks
/// like a limit is one of those that cannot be read. `others` is how many limits were read elsewhere.
pub fn limits_of(s: &Sheet, others: usize) -> (Vec<Limit>, Vec<(String, String)>) {
    let lines: Vec<&str> = s.items.iter().filter_map(|i| if let Item::Text { text, command: true, .. } = i { Some(text.as_str()) } else { None }).collect();
    let (all, mut bad) = sim_check::in_drawing(&lines.join("\n"));
    bad.extend(sim_check::unsaid(s, others).into_iter().map(|v| (v.place.join(" "), v.answer.why().to_string())));
    (all, bad)
}

/// A copy of the drawing with each part at its place between its ends: −1 is the low end of its tolerance, 0 its value and 1
/// the high end.
fn at_ends(s: &Sheet, vary: &[Vary], ends: &[f64], number: impl Fn(f64) -> String) -> Sheet {
    if let Some(text) = s.deck_text() {
        let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
        for (v, e) in vary.iter().zip(ends).filter(|(_, e)| **e != 0.) {
            let Some(l) = lines.get_mut(v.part) else { continue };
            let Some((at, _)) = nominal_on(l) else { continue };
            l.replace_range(at, &number(v.value * (1. + e * v.tol)));
        }
        return s.with_deck_text(&lines.join("\n"));
    }
    let mut out = s.clone();
    for (v, e) in vary.iter().zip(ends).filter(|(_, e)| **e != 0.) {
        let Some(Item::Part(p)) = out.items.get_mut(v.part) else { continue };
        let Some((_, used)) = nominal(p) else { continue };
        let rest: Vec<String> = p.value().split_whitespace().skip(used).map(String::from).collect();
        let value = std::iter::once(number(v.value * (1. + e * v.tol))).chain(rest).collect::<Vec<_>>().join(" ");
        p.set("Value", &value);
    }
    out
}

/// The drawing that one run worked out.
pub fn copy(s: &Sheet, vary: &[Vary], ends: &[f64]) -> Sheet {
    at_ends(s, vary, ends, |v| format!("{v:e}"))
}

/// The same with the values as a person writes them, to put on the sheet.
pub fn keep(s: &Sheet, vary: &[Vary], ends: &[f64]) -> Sheet {
    at_ends(s, vary, ends, |v| spice_number_to(v, 6))
}

/// "R1 +1 %, C1 −10 %", in the order of the drawing. Of more than five, the five that `first` names, and how many more.
fn ends_words(vary: &[Vary], ends: &[f64], first: &[usize]) -> String {
    let off: Vec<usize> = (0..vary.len()).filter(|i| ends.get(*i).is_some_and(|e| *e != 0.)).collect();
    if off.is_empty() {
        return "the values as drawn".into();
    }
    let mut show: Vec<usize> = if off.len() <= 5 { off.clone() } else { first.iter().copied().filter(|i| off.contains(i)).chain(off.iter().copied().filter(|i| !first.contains(i))).take(5).collect() };
    show.sort_unstable();
    let one = |i: &usize| {
        let by = ends[*i] * vary[*i].tol;
        format!("{} {}{}", vary[*i].name, if by < 0. { "\u{2212}" } else { "+" }, percent_text(by.abs()))
    };
    let mut t = show.iter().map(one).collect::<Vec<_>>().join(", ");
    if off.len() > show.len() {
        let more = off.len() - show.len();
        t += &format!(" and {more} more part{}", if more == 1 { "" } else { "s" });
    }
    t
}

/// One limit held in every run, for one curve or one step that it names.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Which of the limits.
    pub limit: usize,
    /// "t63", "V(out) [temp=85]".
    pub place: String,
    /// "Value", "Max".
    pub what: String,
    pub unit: String,
    pub least: Option<f64>,
    pub most: Option<f64>,
    pub answer: Held,
    /// The value with the parts as drawn, and what became of the limit there.
    pub drawn: Option<f64>,
    pub drawn_answer: Option<Held>,
    /// The lowest and the highest value of all runs, each with the ends of the parts there.
    pub lowest: Option<(f64, Vec<f64>)>,
    pub highest: Option<(f64, Vec<f64>)>,
    /// The run that is worst for the limit: the furthest over it, or else the closest to it.
    pub worst: Option<(f64, Vec<f64>)>,
    /// The parts of that run in words: "R1 +1 %, C1 +10 %".
    pub worst_with: String,
    /// In how many runs it failed.
    pub failed: usize,
    /// Which part moves it, each moved alone: its place in the varied parts, and its share of all that they move, the largest
    /// first. Empty when nothing moves it, or when it had no value in one of those runs.
    pub moved_by: Vec<(usize, f64)>,
    held: usize,
    last: usize,
    open: Option<String>,
    alone: Vec<[Option<f64>; 2]>,
}

impl Row {
    /// What it is of, as the page names it: a `.meas` by itself, a curve with what is measured of it.
    pub fn of(&self) -> String {
        if self.what == sim_check::VALUE { self.place.clone() } else { format!("{} {}", self.place, self.what.to_lowercase()) }
    }

    pub fn range(&self) -> String {
        range(self.least, self.most, &self.unit)
    }

    /// A value of it with its unit, with as many digits as it needs to differ from the limit.
    pub fn number(&self, v: f64) -> String {
        quarter_report::beside(v, &self.least.iter().chain(&self.most).copied().collect::<Vec<_>>(), &self.unit)
    }

    /// How far a value is inside the limit: under 0 it is over.
    fn room(&self, v: f64) -> f64 {
        self.most.map_or(f64::INFINITY, |m| m - v).min(self.least.map_or(f64::INFINITY, |l| v - l))
    }

    /// "C1 91 %, R1 9 %": the parts that move it, those under half a percent left out.
    pub fn moved_words(&self, vary: &[Vary]) -> String {
        let mut shown: Vec<String> = self.moved_by.iter().filter(|m| m.1 >= 0.005).take(6).map(|(i, s)| format!("{} {:.0} %", vary[*i].name, s * 100.)).collect();
        let more = self.moved_by.iter().filter(|m| m.1 >= 0.005).count().saturating_sub(6);
        if more > 0 {
            shown.push(format!("{more} more"));
        }
        shown.join(", ")
    }
}

/// What the runs gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Worst {
    /// Failures first, then what was not checked.
    pub rows: Vec<Row>,
    pub parts: Parts,
    pub usual: Usual,
    /// The limits, those of the box and those of the drawing, and how many lines could not be read.
    pub limits: usize,
    pub unread: usize,
    /// The runs that were worked out, and those that were meant to be.
    pub runs: usize,
    pub planned: usize,
    pub stopped: bool,
    /// For how many parts every corner was run.
    pub corner_parts: usize,
    /// Every run that was planned was made.
    pub finished: bool,
    /// All parts were pushed the way that raises and that lowers each limit, and not only for some of many limits.
    pub pushed: bool,
    /// Of the random runs: in how many every limit held, and how many were made.
    pub random: (usize, usize),
}

impl Worst {
    /// How many of a lot would hold every limit, as far as the random runs tell. None before they were all made.
    pub fn yield_words(&self) -> Option<String> {
        let (good, all) = self.random;
        (self.finished && all > 0).then(|| format!("Of {all} random runs, {good} held every limit: a yield of {:.0} % if the values lie evenly inside their tolerances. With so few runs that is a rough number.", good as f64 / all as f64 * 100.))
    }

    pub fn failed(&self) -> usize {
        self.rows.iter().filter(|r| r.answer == Held::Crossed).count()
    }

    fn open(&self) -> usize {
        self.rows.iter().filter(|r| matches!(r.answer, Held::NotChecked(_))).count()
    }

    /// The first line: what failed, or what was not checked, and only then that all of it held.
    pub fn headline(&self) -> String {
        let (n, failed, open) = (self.rows.len(), self.failed(), self.open());
        let checks = if n == 1 { "check" } else { "checks" };
        let unread = match self.unread { 0 => String::new(), 1 => " 1 limit could not be read.".into(), k => format!(" {k} limits could not be read.") };
        let stopped = if self.stopped { format!(" Stopped after {} of {} runs.", self.runs, self.planned) } else { String::new() };
        if failed > 0 {
            let also = if open > 0 { format!(", {open} not checked") } else { String::new() };
            return format!("{failed} of {n} {checks} failed in the worst case{also}.{unread}{stopped}");
        }
        if n == 0 || open > 0 || self.unread > 0 || self.stopped {
            return format!("Not everything was checked: {} of {n} {checks} held.{unread}{stopped}", n - open);
        }
        format!("Held in all {} runs", self.runs)
    }

    /// What was run and what was not, for under the first line.
    pub fn how(&self) -> String {
        if !self.finished {
            return "The runs were not finished, so the combinations of values were not all tried.".into();
        }
        let n = self.parts.vary.len();
        let corners = if n <= self.corner_parts {
            format!("Every combination of the ends of the {}", if n == 1 { "part".to_string() } else { format!("{n} parts") })
        } else {
            format!("Every combination of the ends of the {} parts that move the limits most, and all {n} parts pushed the same way for {}. Not every combination of {n} parts was run", self.corner_parts, if self.pushed { "each limit" } else { "some of the limits only" })
        };
        format!("{corners}. Values between the corners were tried at random only: {RANDOM} runs from seed {SEED}.")
    }

    /// The rows as verdicts of a report, each with its worst value and where that is.
    pub fn verdicts(&self) -> Vec<Verdict> {
        self.rows.iter().map(|r| Verdict {
            place: vec![format!("{}, worst case", r.place)],
            what: r.what.clone(),
            value: r.worst.as_ref().map(|w| w.0),
            found: r.worst.as_ref().map_or_else(String::new, |w| format!("{}, at {}", r.number(w.0), r.worst_with)),
            least: r.least,
            most: r.most,
            unit: r.unit.clone(),
            answer: r.answer.clone(),
        }).collect()
    }
}

/// The runs, one after the other. Each is a whole simulation, so it is not for the thread of a window.
pub struct Check {
    sheet: Sheet,
    title: String,
    beside: Option<PathBuf>,
    limits: Vec<Limit>,
    unread: usize,
    parts: Parts,
    usual: Usual,
    /// The ends of the parts in every run so far planned.
    plan: Vec<Vec<f64>>,
    /// The corners and what follows them are in the plan.
    whole: bool,
    at: usize,
    stopped: bool,
    corner_parts: usize,
    /// Every limit had its two runs with all parts pushed one way.
    pushed: bool,
    broken: Option<String>,
    rows: Vec<Row>,
    /// See [`Worst::random`].
    random: (usize, usize),
}

impl Check {
    /// Begins the check of a drawing against the limits of the box and those written in it. `unread` is how many lines of the
    /// box could not be read. Refused, with what to do, when it could give no answer.
    pub fn new(sheet: Sheet, title: String, beside: Option<&Path>, boxed: Vec<Limit>, unread: usize, usual: Usual) -> Result<Check, String> {
        let (written, bad) = limits_of(&sheet, boxed.len());
        let limits: Vec<Limit> = boxed.into_iter().chain(written).collect();
        let unread = unread + bad.len();
        if limits.is_empty() {
            return Err(if unread > 0 { "No limit could be read, so there is nothing to hold. As drawn says what is wrong with each line.".into() } else { NO_LIMIT.into() });
        }
        if own_draws(&sheet, beside) {
            return Err("The drawing has values with a tolerance of its own: mc(), gauss() or the like, DEV or LOT, or .options worst. Run it as drawn: its limits are held in each of those runs.".into());
        }
        let parts = parts(&sheet, usual);
        if !parts.unread.is_empty() {
            return Err(format!("{}.", parts.unread.join(". ")));
        }
        let n = parts.vary.len();
        if n == 0 {
            return Err("No part of this drawing can be varied: it has no resistor, capacitor or inductor with one plain number and a tolerance over 0 %.".into());
        }
        let mut plan = vec![vec![0.; n]];
        for i in 0..n {
            for e in [-1., 1.] {
                let mut ends = vec![0.; n];
                ends[i] = e;
                plan.push(ends);
            }
        }
        Ok(Check { sheet, title, beside: beside.map(Path::to_path_buf), limits, unread, parts, usual, plan, whole: false, at: 0, stopped: false, corner_parts: n.min(CORNER_PARTS), pushed: true, broken: None, rows: vec![], random: (0, 0) })
    }

    /// How many runs are done, and how many there will be. Before the parts are ranked the second is an estimate.
    pub fn progress(&self) -> (usize, usize) {
        if self.whole {
            return (self.at, self.plan.len());
        }
        // One part alone has its corners already.
        let corners: usize = if self.corner_parts > 1 { 1 << self.corner_parts } else { 0 };
        let pushed: usize = if self.parts.vary.len() > CORNER_PARTS { (2 * self.rows.len()).min(PUSHED) } else { 0 };
        (self.at, self.plan.len() + corners + pushed + RANDOM)
    }

    /// Makes one run. False when that was the last one, or the check was stopped, or the drawing cannot be worked out.
    pub fn next(&mut self, stop: &AtomicBool) -> bool {
        if self.at >= self.plan.len() && !self.whole {
            self.plan_the_rest();
        }
        let Some(ends) = self.plan.get(self.at).cloned() else { return false };
        if stop.load(Ordering::Relaxed) {
            self.stopped = true;
            return false;
        }
        let a = work(&copy(&self.sheet, &self.parts.vary, &ends), &self.title, self.beside.as_deref(), stop);
        // Stopped in the middle: what came out is no answer of this run.
        if stop.load(Ordering::Relaxed) {
            self.stopped = true;
            return false;
        }
        let run = self.at;
        self.at += 1;
        // The random runs are the last ones of the plan.
        let drawn = self.whole && run >= self.plan.len().saturating_sub(RANDOM) && self.plan.len() > RANDOM;
        self.random.1 += usize::from(drawn);
        if let Some(f) = a.faults.first() {
            let said = if run == 0 { format!("The drawing was not worked out: {}", f.text) } else { format!("With {} the drawing was not worked out: {}", ends_words(&self.parts.vary, &ends, &[]), f.text) };
            self.broken.get_or_insert(said);
            // Without the values as drawn there is nothing to compare with. Another run may still show a failure.
            if run == 0 {
                self.whole = true;
                self.plan.truncate(1);
                for (i, l) in self.limits.iter().enumerate() {
                    self.rows.push(row(i, l.of.clone(), l.what.to_string(), l, self.parts.vary.len()));
                }
                return false;
            }
            return true;
        }
        let mut good = true;
        for (i, l) in self.limits.iter().enumerate() {
            for v in sim_check::check(&a, &Limits { title: String::new(), all: vec![l.clone()] }) {
                good &= v.answer == Held::Held;
                let place = v.place.join(" ");
                let at = self.rows.iter().position(|r| r.limit == i && r.place == place).unwrap_or_else(|| {
                    self.rows.push(row(i, place, v.what.clone(), l, self.parts.vary.len()));
                    self.rows.len() - 1
                });
                self.rows[at].take(&v, run, &ends, &self.parts.vary);
            }
        }
        // A limit that could not be read holds in no run.
        self.random.0 += usize::from(drawn && good && self.unread == 0);
        true
    }

    /// The corners, the pushed runs and the random ones, once it is known which parts move the limits most.
    fn plan_the_rest(&mut self) {
        self.whole = true;
        let n = self.parts.vary.len();
        // The largest share that a part has in any limit.
        let shares: Vec<Vec<(usize, f64)>> = self.rows.iter().map(Row::shares).collect();
        let most = |i: usize| shares.iter().flatten().filter(|s| s.0 == i).map(|s| s.1).fold(0., f64::max);
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|a, b| most(*b).total_cmp(&most(*a)));
        let first = &order[..self.corner_parts];
        let mut more: Vec<Vec<f64>> = vec![];
        // With parts left over, all of them to the ends that push a limit up, and to those that push it down.
        if n > CORNER_PARTS {
            for r in &self.rows {
                let up: Vec<f64> = r.alone.iter().map(|a| match a { [Some(low), Some(high)] if low > high => -1., _ => 1. }).collect();
                let down: Vec<f64> = up.iter().map(|e| -e).collect();
                for ends in [up, down] {
                    if more.contains(&ends) {
                        continue;
                    }
                    if more.len() < PUSHED {
                        more.push(ends);
                    } else {
                        self.pushed = false;
                    }
                }
            }
        }
        for bits in 0..1u32 << first.len() {
            let mut ends = vec![0.; n];
            for (k, i) in first.iter().enumerate() {
                ends[*i] = if bits >> k & 1 == 1 { 1. } else { -1. };
            }
            if !self.plan.contains(&ends) {
                more.push(ends);
            }
        }
        let mut state = SEED;
        for _ in 0..RANDOM {
            more.push((0..n).map(|_| 2. * random(&mut state) - 1.).collect());
        }
        self.plan.extend(more);
    }

    /// What the runs that were made say.
    pub fn finish(self) -> Worst {
        let planned = self.progress().1;
        // A drawing that does not work out as drawn has one run, and no other was tried.
        let finished = !self.stopped && self.whole && self.plan.len() > 1 && self.at >= self.plan.len();
        let (runs, vary) = (self.at, &self.parts.vary);
        let mut rows = self.rows;
        for r in &mut rows {
            r.moved_by = r.shares();
            r.answer = if r.failed > 0 {
                Held::Crossed
            } else if let Some(why) = &r.open {
                Held::NotChecked(why.clone())
            } else if let Some(why) = &self.broken {
                Held::NotChecked(why.clone())
            } else if self.stopped {
                Held::NotChecked(format!("Stopped after {runs} of {planned} runs."))
            } else if r.held < runs {
                Held::NotChecked(format!("{} of the {runs} runs gave no value for it.", runs - r.held))
            } else {
                Held::Held
            };
            let order: Vec<usize> = r.moved_by.iter().map(|m| m.0).collect();
            r.worst_with = r.worst.as_ref().map_or_else(String::new, |w| ends_words(vary, &w.1, &order));
        }
        rows.sort_by_key(|r| sim_check::rank(&r.answer));
        Worst { rows, parts: self.parts, usual: self.usual, limits: self.limits.len(), unread: self.unread, runs, planned, stopped: self.stopped, corner_parts: self.corner_parts, finished, pushed: self.pushed, random: self.random }
    }
}

/// What is said of a drawing without a limit.
pub const NO_LIMIT: &str = "There is no limit to hold yet. Under As drawn, type one at the left, such as V(out) max <= 3.6 V.";

fn row(limit: usize, place: String, what: String, l: &Limit, parts: usize) -> Row {
    Row { limit, place, what, unit: l.unit.clone(), least: l.least, most: l.most, answer: Held::NotChecked(String::new()), drawn: None, drawn_answer: None, lowest: None, highest: None, worst: None, worst_with: String::new(), failed: 0, moved_by: vec![], held: 0, last: usize::MAX, open: None, alone: vec![[None; 2]; parts] }
}

impl Row {
    /// Takes in what one run gave.
    fn take(&mut self, v: &Verdict, run: usize, ends: &[f64], vary: &[Vary]) {
        match &v.answer {
            Held::Crossed => self.failed += 1,
            Held::NotChecked(why) => _ = self.open.get_or_insert_with(|| if run == 0 { why.clone() } else { format!("With {}: {why}", ends_words(vary, ends, &[])) }),
            // Two curves may have one name. It held in this run only when both did, and the other one says so itself.
            Held::Held if self.last != run => self.held += 1,
            Held::Held => {}
        }
        self.last = run;
        if run == 0 {
            (self.drawn, self.drawn_answer) = (v.value, Some(v.answer.clone()));
        }
        let Some(x) = v.value.filter(|x| x.is_finite()) else { return };
        // The runs with one part moved alone come right after the one as drawn: low, then high, for each.
        if let Some(k) = run.checked_sub(1).filter(|k| k / 2 < self.alone.len()) {
            self.alone[k / 2][k % 2] = Some(x);
        }
        if self.lowest.as_ref().is_none_or(|l| x < l.0) {
            self.lowest = Some((x, ends.to_vec()));
        }
        if self.highest.as_ref().is_none_or(|h| x > h.0) {
            self.highest = Some((x, ends.to_vec()));
        }
        if self.worst.as_ref().is_none_or(|w| self.room(x) < self.room(w.0)) {
            self.worst = Some((x, ends.to_vec()));
        }
    }

    /// How much of all that the parts move, each alone, is moved by each: the largest first.
    fn shares(&self) -> Vec<(usize, f64)> {
        let Some(drawn) = self.drawn else { return vec![] };
        let moves: Option<Vec<f64>> = self.alone.iter().map(|a| Some((a[0]? - drawn).abs() + (a[1]? - drawn).abs())).collect();
        let Some(moves) = moves else { return vec![] };
        let all: f64 = moves.iter().sum();
        // The rounding of the simulator moves nothing.
        if !(all > 1e-9 * drawn.abs().max(1e-15)) {
            return vec![];
        }
        let mut out: Vec<(usize, f64)> = moves.iter().map(|m| m / all).enumerate().collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out
    }
}

/// Whether the drawing varies values itself: with mc(), gauss() and the like, or with `.options worst`.
fn own_draws(s: &Sheet, beside: Option<&Path>) -> bool {
    let read = files(beside);
    let (text, _) = netlist_with(s, "", &read);
    let (_, plain, _) = meas::read(&text);
    let (_, plain, _) = step::read(&plain);
    step::random(&plain).worst || step::draws_in(&plain, &read) > 0
}

/// An even random number from 0 to 1 (SplitMix64).
fn random(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

/// The curves that a limit is about, for a picture of it: V(out) itself, or those that its `.meas` reads.
pub fn curves_for(netlist: &str, of: &str) -> Vec<String> {
    let of = of.split(" [").next().unwrap_or(of);
    let texts = if of.contains('(') { vec![of.to_string()] } else {
        match meas::read(netlist).0.into_iter().find(|m| m.name.eq_ignore_ascii_case(of)).map(|m| m.kind) {
            Some(meas::Kind::FindAt(e, _) | meas::Kind::Stat(_, e, ..)) => vec![e],
            Some(meas::Kind::FindWhen(e, c)) => vec![e, c.left, c.right],
            Some(meas::Kind::When(c)) => vec![c.left, c.right],
            Some(meas::Kind::Between(a, b)) => vec![a.left, b.left],
            _ => vec![],
        }
    };
    let mut out: Vec<String> = vec![];
    for t in &texts {
        for (i, _) in t.match_indices('(') {
            let word = t[..i].rfind(|c: char| !c.is_ascii_alphanumeric()).map_or(&t[..i], |j| &t[j + 1..i]);
            let word = if word.eq_ignore_ascii_case("vdb") { "V" } else { word };
            let inside = t[i + 1..].split(')').next().unwrap_or_default();
            if !matches!(word.to_ascii_lowercase().as_str(), "v" | "i" | "ic" | "ib" | "ie" | "id" | "ig" | "is") || inside.contains('(') {
                continue;
            }
            for name in inside.split(',') {
                let name = format!("{word}({})", name.trim());
                if !out.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                    out.push(name);
                }
            }
        }
    }
    out
}
