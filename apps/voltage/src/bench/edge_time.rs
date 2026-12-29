//! The time between two edges, each at its own level, as a limit:
//! `time from IN falling through 1.65 V to OUT rising through 1.65 V <= 20 ns`. That is a delay, or the width of a pulse, when
//! both edges are of one channel. `dead time from CH6 falling through 2.0 V to CH5 rising through 2.0 V >= 200 ns` is the dead
//! time of a bridge. The person says which of the two it is: the curves of a good inverter can look like those of two gates.
//!
//! Every edge of the first kind goes with the first edge of the second kind after it. All pairs are held, and the worst one is
//! the answer, with the time where it was. Edges of two channels that lie closer together than their doubt are one pair, whichever
//! stands first in the file.
//!
//! Of a dead time, a time in which both channels are on is below zero and fails, wherever it is: also from the start of the
//! capture, and up to its end, and also when the line says only how long it may be. See [`both_on`], which the gate drives of a
//! converter use too. Of a delay, both high says nothing: IN and OUT are both high until OUT follows, and the select and the
//! clock of a bus may both rest high. Only a second edge that comes before its first one is below zero there.
//!
//! A level can be a part of the way between the two levels where the channel stays: `rising through 50 %`. So
//! `time from CH1 rising through 50 % to CH2 rising through 50 % <= 20 ns` is the delay from one to the other.
//!
//! An edge counts when the curve goes clearly from one side of the level to the other: further from it than the doubt of its
//! volts. How long it takes for that is a doubt of its time, and one sample interval is added. A curve that comes to the level and
//! does not clearly pass it may or may not have an edge there, so nothing passes.

use quarter_report::limits::Limit;
use quarter_report::{text, Answer};

use super::{clipped, every, named, no_unit, scope, shown, By, File, Judged, Row, What, ONE_STEP};

/// The name of this limit, for the list of the measurements. The page says the two edges: see [`words`].
pub const NAME: &str = "Time between edges";
const EXAMPLE: &str = "write it as: time from CH6 falling through 2.0 V to CH5 rising through 2.0 V >= 200 ns, or as dead time from ... for the two gates of a bridge";
/// So many edges of the second channel, after one edge of the first and before that one comes back, are those of a clock.
const CLOCK: usize = 4;

/// One channel that goes through a level. The unit is V or A, or % of the way between the levels of the channel.
#[derive(Debug, Clone, PartialEq)]
pub struct End {
    pub of: String,
    pub up: bool,
    pub level: f64,
    pub unit: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EdgeTime {
    /// Index in `Limits::all`. The limit is of the channel of the second edge.
    pub limit: usize,
    pub from: End,
    pub to: End,
}

/// A line without its requirement: the file in front, if any, whether it is a dead time, and what comes after "time from".
fn split(line: &str) -> Option<(Option<&str>, bool, &str)> {
    // A line that somebody took out with # stays out, also one that names its file.
    if line.trim_start().starts_with('#') {
        return None;
    }
    let (file, body) = line.split_once(':').map_or((None, line), |(f, r)| (Some(f.trim()), r.trim()));
    let small = body.to_ascii_lowercase();
    [("time from ", false), ("dead time from ", true)].iter().find(|(p, _)| small.starts_with(*p)).map(|(p, dead)| (file, *dead, &body[p.len()..]))
}

/// Where the limit begins behind the second level, "2.0 V >= 200 ns" or "2.0 V 200..500 ns".
fn spec_at(tail: &str) -> Option<usize> {
    if let Some(i) = tail.find(['<', '>', '≤', '≥']) {
        return Some(i);
    }
    tail.find("..")?;
    // The level is a number and its unit, with or without a space between.
    let one = tail.find(char::is_whitespace)?;
    if tail[..one].ends_with(|c: char| c.is_alphabetic() || c == '%') {
        return Some(one);
    }
    let two = tail[one..].trim_start();
    let start = tail.len() - two.len();
    two.find(char::is_whitespace).map(|k| start + k)
}

/// "CH6 falling through 2.0 V ..." as the channel, which way it goes, and the rest.
fn end(s: &str) -> Option<(&str, bool, &str)> {
    let small = s.to_ascii_lowercase();
    [(" rising through ", true), (" falling through ", false)].iter().find_map(|(w, up)| small.find(*w).map(|i| (s[..i].trim(), *up, s[i + w.len()..].trim())))
}

/// The two edges of a line as they were written, for the table and the page.
pub(crate) fn words(line: &str) -> Option<String> {
    let (line, _) = quarter_report::limits::requirement_of(line.trim()).ok()?;
    let (_, dead, body) = split(line)?;
    let (_, _, tail) = end(&body[body.to_ascii_lowercase().find(" to ")? + 4..])?;
    let spec = &tail[spec_at(tail)?..];
    Some(format!("{} from {}", if dead { "Dead time" } else { "Time" }, body[..body.len() - spec.len()].trim()))
}

fn level(s: &str) -> Result<(f64, &'static str), String> {
    let s = s.trim();
    if let Some(p) = s.strip_suffix('%') {
        return p.trim().parse::<f64>().ok().filter(|v| (10. ..=90.).contains(v)).map(|v| (v, "%")).ok_or_else(|| format!("the level \"{s}\" is not from 10 % to 90 % of the way"));
    }
    let at = s.find(|c: char| c.is_whitespace() || c.is_alphabetic() || c == 'µ' || c == 'μ').unwrap_or(s.len());
    let v = s[..at].parse::<f64>().ok().filter(|v| v.is_finite());
    match (v, scope::unit(&s[at..])) {
        (Some(v), Some((k, unit))) if unit == "V" || unit == "A" => Ok((v * k, unit)),
        _ => Err(format!("the level \"{s}\" is not in volts, amperes or percent, {EXAMPLE}")),
    }
}

/// None when the line is no such line.
pub(super) fn line(written: &str) -> Option<Result<(Limit, End, End), String>> {
    let written = written.trim();
    let line = quarter_report::limits::requirement_of(written).map_or(written, |x| x.0);
    split(line).map(|_| read(written))
}

fn read(written: &str) -> Result<(Limit, End, End), String> {
    let (line, requirement) = quarter_report::limits::requirement_of(written)?;
    let (file, dead, body) = split(line).ok_or(EXAMPLE)?;
    let k = body.to_ascii_lowercase().find(" to ").ok_or(EXAMPLE)?;
    let (a, a_up, a_level) = end(&body[..k]).ok_or(EXAMPLE)?;
    let (b, b_up, tail) = end(&body[k + 4..]).ok_or(EXAMPLE)?;
    if a.is_empty() || b.is_empty() || a.contains('*') || b.contains('*') {
        return Err(format!("name one channel for each edge, {EXAMPLE}"));
    }
    // Whether both are on can only be asked of two channels, of which one goes and the other comes.
    if dead && (a_up == b_up || super::same_name(a, b)) {
        return Err("a dead time goes from one channel that falls to another that rises, or the other way round. For other edges write time from, without dead".into());
    }
    let i = spec_at(tail).ok_or_else(|| format!("give the limit of the time, {EXAMPLE}"))?;
    let (from, to) = (level(a_level)?, level(&tail[..i])?);
    // Read as the limit of a period, which has a unit of time.
    let all = quarter_report::limits::Limits::read(&format!("CH1 Period {}", tail[i..].trim()), &super::known(), scope::unit).map_err(|e| e.split_once("\": ").map_or(e.clone(), |x| x.1.to_string()))?.all;
    let mut l = all.into_iter().next().ok_or(EXAMPLE)?;
    if l.unit != "s" {
        return Err(format!("the limit has to be a time, {EXAMPLE}"));
    }
    // No dead time is below zero, also when the line says only how long it may be. It is part of the limit, so that every margin
    // is taken from it.
    if dead && l.least.is_none() {
        l.least = Some(0.);
    }
    l.text = written.into();
    l.file = file.map(String::from);
    l.of = b.into();
    l.what = NAME;
    l.requirement = requirement;
    Ok((l, End { of: a.into(), up: a_up, level: from.0, unit: from.1 }, End { of: b.into(), up: b_up, level: to.0, unit: to.1 }))
}

/// One clear way through a level.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Crossing {
    pub(crate) up: bool,
    pub(crate) time: f64,
    /// How far the time may be off for the doubt of the volts.
    pub(crate) doubt: f64,
}

#[derive(Debug, Clone)]
pub(crate) struct Crossings {
    pub(crate) all: Vec<Crossing>,
    /// Whether the curve is above the level where it is first clearly on one side.
    pub(crate) above: bool,
    /// The first and the last time at which it is clearly on one side.
    pub(crate) clear: (f64, f64),
    /// Where it comes to the level and does not clearly pass it.
    pub(crate) unclear: Option<f64>,
}

/// Where the line between two samples is at `v`.
fn between(x: &[f64], y: &[f64], i: usize, v: f64) -> f64 {
    let (a, b) = (y[i], y[i + 1]);
    if a == b { x[i] } else { x[i] + (x[i + 1] - x[i]) * ((v - a) / (b - a)).clamp(0., 1.) }
}

/// None when the curve is never clearly on one side.
pub(crate) fn crossings(x: &[f64], y: &[f64], level: f64, room: f64) -> Option<Crossings> {
    let side = |v: f64| if v > level + room { Some(true) } else if v < level - room { Some(false) } else { None };
    let mut last: Option<(usize, bool)> = None;
    let mut out = Crossings { all: vec![], above: false, clear: (0., 0.), unclear: None };
    for i in 0..y.len() {
        let Some(now) = side(y[i]) else { continue };
        match last {
            None => {
                out.above = now;
                out.clear.0 = x[i];
                if i > 0 {
                    out.unclear = Some(x[0]);
                }
            }
            Some((k, was)) if was != now => {
                let sign = if now { 1. } else { -1. };
                let early = between(x, y, k, level - sign * room);
                let late = between(x, y, i - 1, level + sign * room);
                let j = (k..i).find(|j| (y[j + 1] - level) * sign >= 0.).unwrap_or(k);
                let time = between(x, y, j, level);
                out.all.push(Crossing { up: now, time, doubt: (time - early).max(late - time) });
            }
            Some((k, _)) if i > k + 1 && out.unclear.is_none() => out.unclear = Some(x[k + 1]),
            Some(_) => {}
        }
        last = Some((i, now));
    }
    let (k, _) = last?;
    out.clear.1 = x[k];
    if k + 1 < y.len() && out.unclear.is_none() {
        out.unclear = Some(x[k + 1]);
    }
    Some(out)
}

/// A time in which two switches are on together.
pub(crate) struct Both {
    /// As a dead time, below zero: from where both are on to where the first of them turns off, or to the end of the capture.
    pub(crate) time: f64,
    pub(crate) doubt: f64,
    /// When it begins.
    pub(crate) at: f64,
    /// Which one turned on while the other was on, true for the first of the two, and when. None when both are on where the
    /// capture begins.
    pub(crate) turned: Option<(bool, Crossing)>,
}

/// Every time in which two switches are on together. `above` says that a switch is on above its level. Both may be on from the
/// `begin` of the capture, and still at its `end`. A channel that never goes through its level is no drive of a switch, so it
/// gives nothing. One that begins between the two sides is on from where it is clearly there; [`Crossings::unclear`] says so.
pub(crate) fn both_on(a: &Crossings, b: &Crossings, above: bool, begin: f64, end: f64) -> Vec<Both> {
    let mut out = vec![];
    if a.all.is_empty() || b.all.is_empty() {
        return out;
    }
    // Of two edges at the same time the one that turns off comes first.
    let mut turns: Vec<(bool, Crossing)> = a.all.iter().map(|c| (true, *c)).chain(b.all.iter().map(|c| (false, *c))).collect();
    turns.sort_by(|x, y| x.1.time.total_cmp(&y.1.time).then((x.1.up == above).cmp(&(y.1.up == above))));
    let start = a.clear.0.max(b.clear.0);
    let (mut a_on, mut b_on) = (a.above == above, b.above == above);
    let mut since: Option<Option<(bool, Crossing)>> = (a_on && b_on).then_some(None);
    let from = |turned: &Option<(bool, Crossing)>| turned.map_or((start, 0.), |(_, c)| (c.time.max(start), c.doubt));
    for (first, c) in turns {
        if first {
            a_on = c.up == above;
        } else {
            b_on = c.up == above;
        }
        if a_on && b_on {
            since = Some(Some((first, c)));
        } else if let Some(turned) = since.take() {
            let (at, doubt) = from(&turned);
            // Before `start` one of them was not clearly on a side, so nobody can say that both were on.
            if start <= begin || turned.is_some_and(|t| t.1.time >= start) || c.time - c.doubt >= start {
                out.push(Both { time: at - c.time, doubt: doubt + c.doubt, at, turned });
            }
        }
    }
    if let Some(turned) = since {
        let (at, doubt) = from(&turned);
        // One that ends between the two sides may have turned off since it was last clearly on.
        out.push(Both { time: at - end, doubt: doubt + end - a.clear.1.min(b.clear.1), at, turned });
    }
    out
}

/// Whether the line of a limit is written as "dead time from ...".
fn says_dead(written: &str) -> bool {
    quarter_report::limits::requirement_of(written.trim()).ok().and_then(|x| split(x.0)).is_some_and(|x| x.1)
}

/// A pair of edges: the time between them, its doubt, and when the second one was. Or a time in which both channels are on,
/// and when it began.
struct Pair {
    time: f64,
    doubt: f64,
    at: f64,
    /// The two edges, or from when to when both are on.
    places: [f64; 2],
    both: bool,
}

pub(super) fn judge(l: &Limit, e: &EdgeTime, rows: &[Row], files: &[File], file: usize, row: usize, by: &By) -> Judged {
    let no = Judged::open;
    let f = &files[file];
    if let Some(why) = f.broken() {
        return no(why.clone());
    }
    if !f.timed || f.assumed {
        return no("The file gives no time, or no unit for it, so a time between edges cannot be held. Name the unit in the time column, such as Time (s).".into());
    }
    if let Some(why) = f.time_differs() {
        return no(why.into());
    }
    let first = match named(rows, f, file, &e.from.of).as_slice() {
        [k] => *k,
        [] => return no(format!("This file has no {}. The two edges have to be in one file: two files have clocks of their own.", e.from.of)),
        _ => return no(format!("{} names more than one channel of this file.", e.from.of)),
    };
    let mut found = vec![];
    for (r, end) in [(&rows[first], &e.from), (&rows[row], &e.to)] {
        if let Some(Err(why)) = &r.probe {
            return no(why.clone());
        }
        let of_way = end.unit == "%";
        if r.unit != end.unit && !of_way {
            return no(if r.unit.is_empty() { no_unit(r, f, end.unit) } else { format!("{} is in {}, and its level in {}.", r.channel, r.unit, end.unit) });
        }
        if r.samples.len() != f.time.len() || r.samples.iter().any(|v| !v.is_finite()) {
            return no(format!("{} has samples without a number: empty, or beyond the screen. An edge may be hidden there.", r.channel));
        }
        if r.unsure == ONE_STEP {
            return no(format!("{} has only a few values, and they may be ADC steps and not a signal.", r.channel));
        }
        let largest = r.samples.iter().fold(r.range, |m, v| m.max(v.abs()));
        let (mut level, mut words) = (end.level, text(end.level, end.unit));
        // How far a level may still be off at the end of the capture.
        let mut open = 0.;
        if of_way {
            // Of a clipped curve the levels are not known.
            if let Some(why) = clipped(What::Duty, r) {
                return no(format!("{}: {why}", r.channel));
            }
            let Some((base, top)) = r.measured.as_ref().and_then(|m| m.settled.0.zip(m.settled.1)).filter(|_| !r.cycles.edges.is_empty()) else {
                return no(format!("{} does not go from a level where it stays to another one, so {words} of the way is not known. Name the level in volts, or ask for the phase.", r.channel));
            };
            // A level that is of a wrong number, or that the capture does not show, has no part of its way.
            let cut = r.cycles.begins.map(|_| super::cycles::BEGINS.to_string());
            let going = r.cycles.going.and_then(|g| super::cycles::unsettled(&r.cycles, g.0));
            if let Some(why) = super::lone_words(r).or(cut).or_else(|| going.as_ref().filter(|g| g.0.is_infinite()).map(|g| g.1.clone())) {
                return no(format!("{}: {why}", r.channel));
            }
            if going.is_some() {
                open = 0.02 * (top - base);
            }
            level = base + end.level / 100. * (top - base);
            words = format!("{words} of the way ({})", text(level, &r.unit));
        }
        // A part of the way is not moved by a gain or an offset that is off: only the steps of the converter are left.
        let room = open + if !r.unsure.is_empty() && (by.accuracy == 0. || of_way) { 0.02 * largest } else if of_way { 2. * r.step } else { 2. * r.step + by.accuracy * largest + by.amount(r) };
        match crossings(&f.time, &r.samples, level, room) {
            Some(c) => found.push(c),
            None => return no(format!("{} stays too close to {words} to tell on which side it is.", r.channel)),
        }
    }
    let (Some(second), Some(one)) = (found.pop(), found.pop()) else { return no("There is nothing to compare.".into()) };
    let (a_name, b_name) = (&rows[first].channel, &rows[row].channel);
    let way = |up: bool| if up { "rises" } else { "falls" };
    let dt = every(f);
    let (begin, finish) = (f.time[0], f.time[f.time.len() - 1]);
    // A time with as many digits as the samples have.
    let when = |t: f64| quarter_report::exact(if dt > 0. { (t / dt).round() * dt } else { t }, "s");
    let starts: Vec<&Crossing> = one.all.iter().filter(|c| c.up == e.from.up).collect();
    let stops: Vec<&Crossing> = second.all.iter().filter(|c| c.up == e.to.up).collect();
    let mut open: Option<String> = one.unclear.map(|t| (a_name, &e.from, t)).or(second.unclear.map(|t| (b_name, &e.to, t))).map(|(n, end, t)| format!("{n} comes to {} at {} and does not clearly pass it, so there may be an edge or none.", text(end.level, end.unit), when(t)));
    let spare = |s: &Crossing, p: &Crossing| dt + s.doubt + p.doubt;
    // Two channels that switch together: a hair before is not a whole cycle after.
    let together = |s: &Crossing, p: &Crossing| first != row && (p.time - s.time).abs() <= spare(s, p);
    let least = l.least;
    let dead = says_dead(&l.text);
    if dead && first == row {
        return no(format!("Both edges are of {a_name}, and a dead time is between two channels."));
    }
    // A delay whose second edge can come too early.
    let early = !dead && e.from.up != e.to.up && first != row && least.is_some();
    let mut pairs = vec![];
    // An edge without its own answer, when the limit is longer than the time to the next edge.
    let mut missed: Option<String> = None;
    for (i, s) in starts.iter().enumerate() {
        let after = starts.get(i + 1);
        let next = after.map_or(f64::INFINITY, |n| n.time);
        // The one that belongs to the next edge is not the one that this edge waits for.
        match stops.iter().find(|p| together(s, p) || p.time > s.time && p.time <= next && !after.is_some_and(|n| together(n, p))) {
            Some(p) => pairs.push(Pair { time: p.time - s.time, doubt: spare(s, p), at: p.time, places: [s.time, p.time], both: false }),
            // An edge that never comes is only a matter of a limit for the longest time. At the end of the file it may still come.
            None => if let Some(most) = l.most {
                if next.min(finish) - s.time > most {
                    open.get_or_insert(format!("{a_name} {} at {}, and {b_name} never {} in the {} after it.", way(e.from.up), when(s.time), way(e.to.up), text(most, "s")));
                } else if after.is_some() && stops.iter().find(|p| p.time > s.time).map(|p| by.rule.hold(p.time - s.time, spare(s, p), None, l.most, "")) != Some(Answer::Held) {
                    // The first second edge after it, whichever edge that one belongs to, is not surely inside the limit either.
                    missed.get_or_insert(format!("{a_name} {} at {} and again at {}, and {b_name} has no edge of its own between them. The next one is not clearly within {} of the first.", way(e.from.up), when(s.time), when(next), text(most, "s")));
                }
            },
        }
    }
    // The second channel goes on within one stay of the first, as the clock of a bus does beside its select.
    let clock = starts.iter().any(|s| {
        let back = one.all.iter().find(|c| c.time > s.time).map_or(f64::INFINITY, |c| c.time);
        stops.iter().filter(|p| p.time > s.time && p.time < back).count() >= CLOCK
    });
    for p in stops.iter().filter(|_| early) {
        let gone = one.all.iter().rfind(|c| c.time < p.time).map_or(one.above == e.from.up, |c| c.up == e.from.up);
        if gone || starts.iter().any(|s| together(s, p)) {
            continue;
        }
        let before = starts.iter().rfind(|s| s.time < p.time).map_or(begin, |s| s.time);
        let next = starts.iter().find(|s| s.time >= p.time).filter(|s| s.time - p.time < p.time - before);
        // The first channel came back before the second one answered: a delay that is longer than the pulse.
        let late = pairs.iter().any(|x| x.at == p.time && x.time > 0.);
        let seen = format!("{b_name} {} at {}", way(e.to.up), when(p.time));
        match next {
            None if late => {}
            Some(_) if late => { open.get_or_insert(format!("{seen}, nearer to the next edge of {a_name} than to the one before it, so nobody can say which of the two it goes with.")); }
            Some(s) if !clock => pairs.push(Pair { time: p.time - s.time, doubt: spare(s, p), at: p.time, places: [s.time, p.time], both: false }),
            _ => { open.get_or_insert(format!("{seen}, and {a_name} has not {} before it.{}", if e.from.up { "risen" } else { "fallen" }, if clock { " It may be an edge of something else, or one that came too early. Take a capture without it." } else { "" })); }
        }
    }
    // Both channels on at once, of a dead time.
    if dead {
        for o in both_on(&one, &second, e.to.up, begin, finish) {
            // One turns on and the other off right after it, within the doubt: nobody can say which came first. When it is the
            // first channel that turns off, that is a pair already, and otherwise it is no edge of this line. The capture may also
            // end between the two.
            let change = |c: &Crossing, other: &Crossings| other.all.iter().any(|x| x.up == e.from.up && x.time >= c.time && together(x, c));
            if o.turned.is_some_and(|(of_first, c)| change(&c, if of_first { &second } else { &one }) || of_first && finish - o.at <= dt + o.doubt) {
                continue;
            }
            pairs.push(Pair { time: o.time, doubt: dt + o.doubt, at: o.at, places: [o.at, o.at - o.time], both: true });
        }
    }
    let why = "The time is within the doubt of the two edges: one sample interval, and the time that each edge takes to go clearly past its level.";
    let rank = |a: &Answer| match a { Answer::Crossed => 0, Answer::NotChecked(_) => 1, Answer::Held => 2 };
    // Beside a limit on both sides the pair that is nearest to one of them, or furthest beyond.
    let room = |p: &Pair| least.map_or(f64::INFINITY, |x| p.time - x).min(l.most.map_or(f64::INFINITY, |x| x - p.time));
    let held: Vec<(&Pair, Answer)> = pairs.iter().map(|p| (p, by.rule.hold(p.time, p.doubt, least, l.most, why))).collect();
    let Some((worst, answer)) = held.into_iter().min_by(|a, b| rank(&a.1).cmp(&rank(&b.1)).then(room(a.0).total_cmp(&room(b.0)))) else {
        return no(open.or(missed).unwrap_or_else(|| format!("No pair of these edges is in this file: {a_name} {} through {} {} times, and {b_name} {} through {} {} times.", way(e.from.up), text(e.from.level, e.from.unit), starts.len(), way(e.to.up), text(e.to.level, e.to.unit), stops.len())));
    };
    let place = match pairs.len() {
        1 => String::new(),
        n if pairs.iter().all(|p| p.time >= worst.time) => format!(", shortest of {n}"),
        n if pairs.iter().all(|p| p.time <= worst.time) => format!(", longest of {n}"),
        n => format!(", one of {n}"),
    };
    let both = if worst.both { ", where both channels are on" } else { "" };
    // Somebody may have the gates of a bridge in mind, and then both on is what matters most. It says nothing of a delay.
    let hint = if early && !clock && answer != Answer::Crossed && both_on(&one, &second, e.to.up, begin, finish).iter().any(|o| o.turned.is_none()) {
        format!(" ({a_name} and {b_name} are both {} at the start. If they are the gates of a bridge, write dead time from, which fails when both are on)", if e.to.up { "high" } else { "low" })
    } else {
        String::new()
    };
    let said = format!("{}{place}, at {}{both}{hint}", shown(worst.time, l), when(worst.at));
    // An edge that was missed can make the shortest time only shorter, so a time that is too short stays so.
    let answer = match (open, missed) {
        (Some(why), _) if answer != Answer::Crossed || least.is_none_or(|x| worst.time >= x) => Answer::NotChecked(why),
        (_, Some(why)) if answer == Answer::Held => Answer::NotChecked(why),
        _ => answer,
    };
    let judged = Judged::new(worst.time, said, answer, worst.doubt).at(worst.places.to_vec());
    // Both edges can be of one channel: the width of a pulse.
    if first == row { judged } else { judged.beside(first) }
}
