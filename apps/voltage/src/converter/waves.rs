//! What a scope says of a converter: how it starts, how much its output ripples, and what the switch node does.

use quarter_report::limits::Answer;
use quarter_report::{exact, gaps, text};

use super::spec::{Bandwidth, Channel, File, Spec, Want, What, SPEC};
use super::Found;
use crate::bench::edge_time::{self, Crossing, Crossings};
use crate::{bench, measure, scope};

/// One channel of a capture, with what its file can tell of the converter behind it.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    pub name: String,
    pub unit: String,
    pub y: Vec<f64>,
    /// The step of the converter, 0 when the values are not in steps.
    pub step: f64,
    /// Why nobody can tell the step.
    pub unsure: &'static str,
    /// Whether it reaches the lowest and the highest value of the converter.
    pub ends: (bool, bool),
    /// Why it cannot be measured.
    pub holes: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Capture {
    pub time: Vec<f64>,
    pub traces: Vec<Trace>,
    pub notes: Vec<String>,
    /// Why nothing in it can pass: the file was cut off, or samples are missing in it.
    pub cut: Option<String>,
    /// Why no time can be measured in it.
    pub untimed: Option<String>,
}

/// Reads a capture as `voltage bench` does: .isf and .bin, else a table.
pub fn read(bytes: &[u8], name: &str) -> Result<Capture, String> {
    let mut out = Capture::default();
    let (c, rows, at_ends) = if crate::isf::is_picture(name) {
        return Err(crate::isf::PICTURE.into());
    } else if let Some(why) = crate::sealed::why(name, bytes) {
        return Err(why);
    } else if crate::wfm::is_wfm(bytes) {
        let (c, at_ends) = crate::wfm::read(name, bytes)?;
        (c, vec![], at_ends)
    } else if crate::isf::is_isf(name) {
        let (c, at_ends) = crate::isf::read_ends(bytes)?;
        (c, vec![], at_ends)
    } else if crate::binwave::is_bin(name) {
        (crate::binwave::read(bytes)?, vec![], (false, false))
    } else {
        let rows = crate::csv::read_table(&String::from_utf8_lossy(bytes));
        let mut c = scope::read(&rows, None).map_err(|e| e.message)?;
        out.cut = scope::last_row_open(&mut c, &rows, quarter_report::ends_its_line(bytes)).map(String::from);
        (c, rows, (false, false))
    };
    if !c.whole && out.cut.is_none() {
        out.cut = Some(scope::swallowed(&c.notes).unwrap_or("The file was cut off.").into());
    }
    if c.time.len() < 16 || c.channels.is_empty() {
        return Err("it has no channel, or fewer than 16 samples".into());
    }
    if c.time.iter().any(|t| !t.is_finite()) || c.time.windows(2).any(|w| w[1] <= w[0]) {
        return Err(format!("its time does not go forward on every row{}", scope::torn(&c.notes).map_or(String::new(), |why| format!(". {}", why.trim_end_matches('.')))));
    }
    if c.time_unit.as_deref() != Some("s") {
        out.untimed = Some("The file gives no time for its samples.".into());
    } else if c.notes.iter().any(|n| n == scope::SECONDS_ASSUMED) {
        out.untimed = Some("The file gives no unit for its time. Name it in the time column, such as Time (s).".into());
    } else {
        out.untimed = scope::time_differs(&c.notes).map(String::from);
    }
    // An inrush, a ringing or an edge in a hole is not in the file.
    if let Some(h) = gaps::first(&c.time).filter(|_| out.cut.is_none()) {
        out.cut = Some(format!("{}.", h.words(if c.time_unit.as_deref() == Some("s") { "s" } else { "" })));
    }
    let torn = scope::torn(&c.notes).map(String::from);
    for ch in c.channels {
        let lost = ch.samples.iter().filter(|v| !v.is_finite()).count();
        let repeats = measure::capture(&c.time, &ch.samples).is_some_and(|m| m.periods >= 5);
        let (step, unsure, seen) = bench::grain(&ch.samples, scope::division(&rows, &ch.name), repeats);
        let ends = (seen.0 || at_ends.0, seen.1 || at_ends.1);
        out.traces.push(Trace { unit: ch.unit.as_deref().and_then(scope::unit).map_or(String::new(), |u| u.1.into()), name: ch.name, y: ch.samples, step, unsure, ends, holes: if lost > 0 { torn.clone().unwrap_or_else(|| format!("{lost} samples have no number: empty, or beyond the screen.")) } else { String::new() } });
    }
    (out.time, out.notes) = (c.time, c.notes);
    Ok(out)
}

impl Capture {
    /// The time from one sample to the next.
    pub fn every(&self) -> f64 {
        let n = self.time.len();
        if n > 1 { (self.time[n - 1] - self.time[0]) / (n - 1) as f64 } else { 0. }
    }

    /// The channel that the specification names, or the only one in its unit.
    pub fn pick(&self, named: Option<&Channel>, unit: &str, word: &str) -> Result<&Trace, String> {
        let list = || self.traces.iter().take(8).map(|t| if t.unit.is_empty() { t.name.clone() } else { format!("{} ({})", t.name, t.unit) }).collect::<Vec<_>>().join(", ");
        let t = match named {
            Some(c) => {
                let all: Vec<&Trace> = self.traces.iter().filter(|t| bench::same_name(&c.name, &t.name)).collect();
                let [t] = all[..] else { return Err(format!("{} channel of the file is called {}. It has {}.", if all.is_empty() { "No" } else { "More than one" }, c.name, list())) };
                let is = if t.unit.is_empty() { c.unit.unwrap_or("") } else { t.unit.as_str() };
                if c.unit.is_some_and(|u| u != is) {
                    return Err(format!("{SPEC} says that {} is in {}, and the file says {}.", t.name, c.unit.unwrap_or(""), t.unit));
                }
                if let Some(why) = scope::unit_differs(&self.notes, &t.name).filter(|_| is.is_empty()) {
                    return Err(format!("{why} If the numbers in the file are in {unit}, write it behind the name: {word} {} in {unit}.", t.name));
                }
                if is.is_empty() {
                    return Err(format!("The file gives no unit for {}. If you know it, write it behind the name: {word} {} in {unit}.", t.name, t.name));
                }
                if is != unit {
                    return Err(format!("{} is in {is}, and it has to be in {unit}.", t.name));
                }
                t
            }
            None => {
                let all: Vec<&Trace> = self.traces.iter().filter(|t| t.unit == unit).collect();
                let [t] = all[..] else { return Err(format!("{} channel of the file is in {unit}, so name the one that is meant: {word} CH1. It has {}.", if all.is_empty() { "No" } else { "More than one" }, list())) };
                t
            }
        };
        if t.holes.is_empty() { Ok(t) } else { Err(format!("{}: {}", t.name, t.holes)) }
    }
}

fn middle(v: &[f64]) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.)
}

fn span(v: &[f64]) -> (f64, f64) {
    v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(*v), a.1.max(*v)))
}

/// How far a value of a trace may be off: two steps of the converter, and the accuracy of the scope when it is given.
fn room(t: &Trace, s: &Spec, of: f64) -> f64 {
    2. * t.step + s.scope.unwrap_or(0.) * of.abs()
}

fn why(t: &Trace, s: &Spec) -> String {
    let step = format!("two ADC steps of {}", text(t.step, &t.unit));
    s.scope.map_or(format!("from {step}"), |a| format!("from {step} and the scope accuracy of {} %", (a * 1e8).round() / 1e6))
}

/// Why a trace can only fail: it may be clipped at its top or its bottom, its step is not known, the file was cut off, or samples are missing in it.
fn doubted(c: &Capture, t: &Trace, low: bool, high: bool) -> Option<String> {
    if low && t.ends.0 || high && t.ends.1 {
        return Some(format!("{} reaches the ADC full scale, so it may be clipped, and what lies beyond is not in the file.", t.name));
    }
    if !t.unsure.is_empty() {
        return Some(format!("{}.", t.unsure));
    }
    c.cut.clone()
}

/// How a converter started: its settled output, and when it began and came to 90 % of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Rise {
    pub settled: f64,
    pub began: f64,
    pub at_90: f64,
    pub time: f64,
    /// How far the time may be off when 90 % of the output lies two steps of the converter higher or lower.
    pub doubt: f64,
    /// How many times longer the start may be, when the output still goes up at the end of the capture: see `may_last`.
    pub longer: f64,
    /// What the time is counted from.
    pub from: String,
    pub highest: f64,
}

pub fn rise(c: &Capture, f: &File, s: &Spec) -> Result<Rise, String> {
    let t = c.pick(f.channel.as_ref(), "V", "output")?;
    let (x, y, n) = (&c.time, &t.y, t.y.len());
    let tail = (n / 10).max(8).min(n);
    let end = &y[n - tail..];
    let settled = middle(end);
    // Still moving: the two halves of the end are apart. Ripple moves both the same way.
    if (middle(&end[tail / 2..]) - middle(&end[..tail / 2])).abs() > 0.01 * settled.abs() + 2. * t.step {
        return Err(format!("{} is still moving at the end of the capture, so its settled value is not known. Record longer.", t.name));
    }
    if (settled - s.vout).abs() > 0.1 * s.vout {
        return Err(format!("{} settles at {}, more than 10 % from the {} asked for. It may be another channel, or the probe setting is wrong.", t.name, text(settled, "V"), exact(s.vout, "V")));
    }
    let start = middle(&y[..(n / 50).max(4)]);
    if start.abs() > 0.1 * settled {
        return Err(format!("{} is at {} at the start of the capture and not at 0, so its start is not all there.", t.name, text(start, "V")));
    }
    let i = y.iter().position(|v| *v >= 0.9 * settled).filter(|i| *i > 0).ok_or("The output never comes to 90 %.")?;
    let cross = |y: &[f64], k: usize, level: f64| if y[k] == y[k - 1] { x[k] } else { x[k - 1] + (x[k] - x[k - 1]) * (level - y[k - 1]) / (y[k] - y[k - 1]) };
    let at_90 = cross(y, i, 0.9 * settled);
    let (began, from) = match &f.from {
        Some(ch) => {
            let e = c.pick(Some(ch), "V", "from")?;
            let (lo, hi) = span(&e.y);
            let half = (lo + hi) / 2.;
            let ups: Vec<usize> = (1..n).filter(|k| e.y[k - 1] < half && e.y[*k] >= half).collect();
            let [k] = ups[..] else { return Err(format!("{} goes up {} times, so it is not known from when the start counts.", e.name, ups.len())) };
            if k > i || hi - lo < 8. * e.step.max(1e-9) {
                return Err(format!("{} has no clear rise before the output comes up.", e.name));
            }
            (cross(&e.y, k, half), format!("from {} at half its height", e.name))
        }
        None => {
            // The last sample before the rise that is still at the start level, within 1 % or two steps of the converter.
            let near = start + (0.01 * settled).max(2. * t.step);
            let k = (0..i).rev().find(|k| y[*k] <= near).ok_or("The output has no start level before it rises.")?;
            (cross(y, k + 1, near), format!("from the first {} of the output", text((near - start) / settled * 100., "%")))
        }
    };
    let when = |level: f64| { let k = y.iter().position(|v| *v >= level).unwrap_or(n - 1); if k > 0 { cross(y, k, level) } else { x[0] } };
    let doubt = (when((0.9 * settled + 2. * t.step).min(settled)) - at_90).max(at_90 - when(0.9 * settled - 2. * t.step));
    // An output that still goes up by less than a step looks still. So with steps over 1 / 400 of it, it has to stay within a step
    // of its end for half as long as it took to come there.
    let there = x[y.iter().position(|v| *v >= settled - t.step).unwrap_or(n - 1)];
    let short = t.step > 0.0025 * settled && x[n - 1] - there < 0.5 * (there - began);
    let longer = if short { f64::INFINITY } else { bench::cycles::may_last(bench::cycles::still_going(y, i, true, settled)) };
    Ok(Rise { settled, began, at_90, time: at_90 - began, doubt, longer, from, highest: span(&y[i..]).1 })
}

pub fn judge_start(w: &Want, c: &Capture, f: &File, s: &Spec) -> Found {
    match w.what {
        What::Inrush => inrush(w, c, f, s),
        What::SoftStart => soft_start(w, c, f, s),
        _ => overshoot(w, c, f, s),
    }
    .unwrap_or_else(Found::no)
}

fn inrush(w: &Want, c: &Capture, f: &File, s: &Spec) -> Result<Found, String> {
    let t = c.pick(f.input.as_ref(), "A", "input")?;
    let (low, top) = span(&t.y);
    let at = t.y.iter().position(|v| *v == top).unwrap_or(0);
    let start = middle(&t.y[..(t.y.len() / 50).max(4)]);
    // An inrush rises to its peak from what the converter drew before it started. When the current before the highest sample
    // never lay below half of it, that rise is not in the capture: it began on the way down (with ripple the highest sample
    // can be the second or the third), and the real peak was before it. Nobody knows how high.
    let before = span(&t.y[..=at]).0;
    let late = if before > 0.5 * top {
        Some(format!("{} is never below {} before its highest sample, {}, so the rise of the inrush is not in the capture and its peak may have been before it. Trigger earlier.", t.name, text(before, "A"), text(top, "A")))
    } else {
        (start > 0.25 * top).then(|| format!("{} is already at {} at the start of the capture, so the start of the inrush may not be in it.", t.name, text(start, "A")))
    };
    let when = if c.untimed.is_none() { format!(", at {} in the capture", text(c.time[at], "s")) } else { String::new() };
    let found = Found::hold(w, top, room(t, s, top), &format!("highest of {}{when}", t.name), &why(t, s)).only_seen(doubted(c, t, false, true)).only_seen(late);
    // The highest sample of a current that flows the other way is 0 A, and that would pass every limit.
    Ok(if -low > top { found.open(format!("{} goes further below zero ({}) than above it ({}), so the probe may be turned round and its highest sample is no inrush. Turn the probe or invert the channel, and save it again.", t.name, text(low, "A"), text(top, "A"))) } else { found })
}

fn soft_start(w: &Want, c: &Capture, f: &File, s: &Spec) -> Result<Found, String> {
    if let Some(why) = &c.untimed {
        return Err(why.clone());
    }
    let (r, t) = (rise(c, f, s)?, c.pick(f.channel.as_ref(), "V", "output")?);
    let dt = c.every();
    let found = Found::hold(w, r.time, 2. * dt + r.doubt, &format!("to 90 % of {}, {}", text(r.settled, "V"), r.from), &format!("two samples of {}, and two ADC steps of {} at 90 %", text(dt, "s"), text(t.step, "V"))).only_seen(doubted(c, t, false, true));
    // It is not shorter than what was read.
    let longest = r.longer * r.time;
    let open = r.longer > 1. && match &found.answer {
        Answer::Held => w.most.is_some_and(|m| longest > m),
        Answer::Crossed => w.least.is_some_and(|l| r.time < l && longest >= l),
        Answer::NotChecked(_) => false,
    };
    Ok(if open { found.open(format!("{} still goes up where the capture ends, or its ADC steps are too coarse to tell. So the value it settles at is not known and the start may take longer. Record longer.", t.name)) } else { found })
}

fn overshoot(w: &Want, c: &Capture, f: &File, s: &Spec) -> Result<Found, String> {
    let (r, t) = (rise(c, f, s)?, c.pick(f.channel.as_ref(), "V", "output")?);
    let over = (r.highest - r.settled).max(0.);
    let unit = |v: f64| if w.unit == "%" { v / r.settled * 100. } else { v };
    Ok(Found::hold(w, unit(over), unit(room(t, s, over)), &format!("{} over the settled {}", text(over, "V"), text(r.settled, "V")), &why(t, s)).only_seen(doubted(c, t, false, true)))
}

pub fn bandwidth_words(b: Option<Bandwidth>) -> String {
    match b { Some(Bandwidth::Full) => "full bandwidth".into(), Some(Bandwidth::Hertz(h)) => format!("{} bandwidth limit", exact(h, "Hz")), None => "bandwidth not said".into() }
}

/// Whether a curve goes through the middle half of its swing three times, so twice the same way. With less, a whole period of it
/// may not be there.
fn comes_back(y: &[f64], lo: f64, hi: f64) -> bool {
    let (mut side, mut ways): (Option<bool>, usize) = (None, 0);
    for v in y {
        let now = if *v < lo + (hi - lo) / 4. { false } else if *v > hi - (hi - lo) / 4. { true } else { continue };
        ways += usize::from(side.is_some_and(|was| was != now));
        side = Some(now);
    }
    ways >= 3
}

pub fn judge_ripple(w: &Want, c: &Capture, f: &File, s: &Spec) -> Found {
    let t = match c.pick(f.channel.as_ref(), "V", "output") { Ok(t) => t, Err(e) => return Found::no(e) };
    let (lo, hi) = span(&t.y);
    let repeats = measure::capture(&c.time, &t.y).and_then(|m| m.frequency);
    let hz = repeats.filter(|_| c.untimed.is_none());
    let part = (repeats.is_none() && !comes_back(&t.y, lo, hi)).then(|| format!("{} does not go twice from near its lowest to near its highest sample and back. The capture is too short, or a spike or a burst is in it only once, so its full swing may not be in it. Record several periods of the switching, and such a spike or burst more than once.", t.name));
    let tail = format!("{}, {}", bandwidth_words(f.bandwidth), hz.map_or("no steady frequency in it".into(), |h| format!("repeats at {}", text(h, "Hz"))));
    let dt = c.every();
    let out = Found::hold(w, hi - lo, room(t, s, hi - lo), &tail, &why(t, s)).only_seen(doubted(c, t, true, true)).only_seen(part);
    match f.bandwidth {
        // Of an unknown bandwidth it can neither pass nor fail: the same output reads low with 20 MHz and high without.
        None => out.open(format!("Nobody said with which bandwidth it was measured, and a ripple means nothing without it. Add it to the line: file ripple {} bandwidth 20 MHz, or bandwidth full.", f.name)),
        // How many samples lie in a period of it is not known either.
        Some(Bandwidth::Hertz(_)) if scope::time_differs(&c.notes).is_some() => out.only_seen(c.untimed.clone()),
        Some(Bandwidth::Hertz(h)) if c.untimed.is_none() && 2. * h * dt > 1. => out.only_seen(Some(format!("One sample every {} is too few for {}: a peak between two samples would not be seen. It takes at least two in each period of the highest frequency.", text(dt, "s"), exact(h, "Hz")))),
        _ => out,
    }
}

/// The ringing after an edge: its period, how many swings it has, and whether a whole cycle of it was seen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ring {
    pub period: f64,
    /// How often it goes through the settled level behind its first peak.
    pub swings: usize,
}

/// What a switch node does.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub low: f64,
    pub high: f64,
    pub peak: f64,
    /// At the edge that goes highest.
    pub ring: Option<Ring>,
    /// The samples on the steepest rise.
    pub on_edge: usize,
    /// Every stretch below the low level right before a rise, when it can be seen: the shortest and the longest.
    pub dead: Result<(f64, f64, usize), String>,
    /// Why the highest sample may not be the peak: the capture begins above all that is behind its rises, or an end of it is far
    /// from the rest.
    pub apart: Option<String>,
}

/// Why nothing passes on a channel with samples at an end that its levels leave out: see [`measure::LeftOut`]. A ringing in which
/// the capture begins was higher before it, and a gate may have switched there.
fn apart(m: &measure::Measured, name: &str) -> Option<String> {
    m.left_out.map(|o| format!("{} The capture may begin or end in the middle of an edge or a ringing. Record it again so that it begins and ends between two edges.", o.unknown(name)))
}

/// Less than this many samples in a period of the ringing, and its peak is not known.
pub const PER_CYCLE: f64 = 5.;

pub fn node(c: &Capture, f: &File) -> Result<Node, String> {
    let t = c.pick(f.channel.as_ref(), "V", "node")?;
    let m = measure::capture(&c.time, &t.y).ok_or("There are too few samples.")?;
    let (Some(low), Some(high)) = m.settled else { return Err(format!("{} does not stay at a low and at a high level, so there is nothing to measure an overshoot from. Record a few whole periods.", t.name)) };
    let (x, y, n) = (&c.time, &t.y, t.y.len());
    let swing = high - low;
    if swing <= 8. * t.step || swing <= 0. {
        return Err(format!("{} has no clear edges.", t.name));
    }
    // A node goes to about 0 V, or a diode drop below it. One that stays far below was measured the wrong way round or without
    // its mean, and its highest sample is too low: it would pass every rating.
    if low < -(1. + 0.05 * swing) {
        return Err(format!("{} stays at {} when it is low, and a switch node goes to about 0 V. The probe may be turned round or AC coupled, so its highest sample is not the voltage over the switch.", t.name, text(low, "V")));
    }
    let half = low + swing / 2.;
    let ups: Vec<usize> = (1..n).filter(|k| y[k - 1] < half && y[*k] >= half).collect();
    if ups.is_empty() {
        return Err(format!("{} has no rise in this capture.", t.name));
    }
    let on_edge = measure::rises(x, y, low, high).iter().map(|e| e.on).min().unwrap_or(0);
    // Each stretch at the high level, and the one that goes highest.
    let stretch = |k: usize| k..(k..n).find(|j| y[*j] < half).unwrap_or(n);
    let top = |k: usize| span(&y[stretch(k)]).1;
    let first = ups.iter().copied().max_by(|a, b| top(*a).total_cmp(&top(*b)).then(b.cmp(a))).unwrap_or(ups[0]);
    let ring = ringing(x, y, stretch(first), high, (0.02 * swing).max(3. * t.step));
    let a = noise(y, low, swing);
    // The stretch with which the capture begins has no rise in it. When it goes clearly higher than every other one, the capture
    // begins behind a peak, and nobody knows how high that was.
    let (begin, seen) = (span(&y[..y.iter().position(|v| *v < half).unwrap_or(n)]).1, top(first).max(high));
    let late = (begin > seen + (0.02 * swing).max(3. * t.step).max(a)).then(|| format!("{} is at {} where the capture begins, and at most at {} behind the rises in it. So the capture may begin after a peak that was higher. Trigger earlier.", t.name, text(begin, "V"), text(seen, "V")));
    Ok(Node { low, high, peak: m.max, ring, on_edge, dead: dead_time(x, y, &ups, low, t.step, a), apart: apart(&m, &t.name).or(late) })
}

/// The times at which it goes through its settled level, counted only when it swings beyond `band` on the other side: half
/// a period apart, as of any damped sine.
fn ringing(x: &[f64], y: &[f64], at: std::ops::Range<usize>, level: f64, band: f64) -> Option<Ring> {
    let (mut above, mut last, mut times) = (None, None, vec![]);
    // The way down at the end of the stretch is the next edge, and no swing.
    let end = (at.start..at.end).rev().find(|k| y[*k] >= level - band).map_or(at.start, |k| k + 1);
    for k in at.start.max(1)..end {
        let (a, b) = (y[k - 1] - level, y[k] - level);
        if (a < 0.) != (b < 0.) {
            last = Some(x[k - 1] + (x[k] - x[k - 1]) * a / (a - b));
        }
        let side = if b > band { true } else if b < -band { false } else { continue };
        if above.is_none() && !side {
            continue; // still on its way up
        }
        if above != Some(side) {
            above = Some(side);
            times.extend(last);
        }
    }
    // The first is the edge itself. It is left out as soon as there are others: an edge is no sine.
    let behind = times.len().checked_sub(1).filter(|n| *n > 0)?;
    let period = if behind >= 2 { 2. * (times[behind] - times[1]) / (behind - 1) as f64 } else { 2. * (times[1] - times[0]) };
    (period > 0.).then_some(Ring { period, swings: behind })
}

/// While both switches are off, the current goes through the diode of the lower one, and the node lies a diode drop below
/// the level it has with that switch on. Right before a rise, that stretch begins when the lower switch opens and ends when
/// the upper one closes: both of its edges have to be there.
fn dead_time(x: &[f64], y: &[f64], ups: &[usize], low: f64, step: f64, noise: f64) -> Result<(f64, f64, usize), String> {
    if 2. * step > DROP {
        return Err(format!("One step of the converter is {}, too coarse to see a diode drop below the low level.", text(step, "V")));
    }
    // Where the node is quiet, a diode drop is anything 0.2 V below the low level and the low level is within half of that.
    // With noise on the low level, both lines move out to halfway between the low level and the diode, and the noise has to
    // stay clear of that line on both sides, or a sample of noise is taken for the diode and a rest for a dead time.
    let drop = if noise < DROP / 4. {
        DROP
    } else {
        let Some(d) = diode(y, ups, low, DROP.max(2. * noise)) else {
            return Err(format!("The low level of the node has noise of about ±{}, and no diode drop clear of it can be seen before a rise, so the dead time is not judged.", text(noise, "V")));
        };
        if noise >= d / 2. - 0.05 {
            return Err(format!("The low level of the node has noise of about ±{}, too much to tell the diode drop {} below it from the low level, so the dead time is not judged. Filter less noise in, or use a probe with a short ground spring.", text(noise, "V"), text(d, "V")));
        }
        d / 2.
    };
    // Noise on the low level is taken off with a running middle over a few samples: it keeps the edges of a rest where they are
    // and its level, and leaves a dome a dome. The shape of each stretch is still judged on the samples as they were.
    let sigma = noise / 1.9;
    let raw = y;
    let noisy = noise >= DROP / 4.;
    let calm = if noisy { calm(y, sigma) } else { y.to_vec() };
    let y = &calm[..];
    let level = low - drop;
    let (mut all, mut none, mut spikes, mut short) = (vec![], 0, 0, 0);
    let band = if drop > DROP { drop } else { DROP / 2. };
    // A stretch counts only when the node rests at the diode in it; a spike or a ringing that dips below the line does not.
    // The room for noise shrinks with the running middle that took most of it off.
    let room = if noisy { 2. * noise / (window(sigma) as f64).sqrt() } else { 2. * noise }.max(2. * step);
    let mut take = |s: Option<Seen>| match s {
        Some(Seen::Rest(t)) => all.push(t),
        Some(Seen::Spike) => spikes += 1,
        Some(Seen::Short) => short += 1,
        None => {}
    };
    let at_low = |j: usize| (y[j] - low).abs() < band;
    for (i, k) in ups.iter().enumerate() {
        // Only back to the rise before it: over a long capture of noise that is the difference between a moment and hours.
        let from = if i > 0 { ups[i - 1] } else { 0 };
        // The last stretch below the low level before this rise, and the foot of the rise: its last sample at the low level.
        let below = (from..*k).rev().find(|j| y[*j] < level);
        let Some(foot) = (from..*k).rev().find(|j| at_low(*j)) else {
            // Straight from the diode into the rise, or no low level seen at all: nothing to say of an overlap.
            if let Some(z) = below {
                take(stretch(x, y, raw, from, z, level, low, room, sigma));
            }
            continue;
        };
        // No dead time is an overlap: the lower switch still holds the node at the low level when the upper one closes, so
        // the node rests there right up to the rise and never goes down to the diode. The rest is told from the edge by time
        // and not by a count of samples: a fast edge passes the low level in a moment, a rest lasts longer than the whole
        // edge from its foot to half way up. A stretch on the diode after the falling edge, followed by such a rest, is the
        // dead time of the other edge, and this rise still had none.
        let rested = (below.map_or(from, |z| z + 1)..=foot).find(|j| at_low(*j)).is_some_and(|r| x[foot] - x[r] > x[*k] - x[foot]);
        if rested {
            // Counted as 0 once a stretch is seen before another rise, so the probe can show one.
            none += 1;
            continue;
        }
        if let Some(z) = below {
            take(stretch(x, y, raw, from, z, level, low, room, sigma));
        }
    }
    if spikes > 0 {
        return Err(format!("Before {spikes} of the rises the node dips below the low level without resting at a diode drop: a spike or a ringing, and no dead time can be told from it, nor that there is none. The dead time is not judged. Look at the node with a short ground spring, or at a slower time base."));
    }
    if short > 0 {
        return Err(format!("Before {short} of the rises the node is below the low level for fewer than three samples, too few to tell a dead time from a spike. The dead time is not judged. Record at a faster sample rate."));
    }
    if all.is_empty() {
        return Err("No stretch of a diode drop below the low level can be seen before a rise, so the edges of the dead time are not both in this capture.".into());
    }
    all.extend(std::iter::repeat_n(0., none));
    let (a, b) = span(&all);
    Ok((a, b, all.len()))
}

/// Below this, a stretch under the low level of a quiet node is the diode of the lower switch.
const DROP: f64 = 0.2;

/// About how far the noise of the node takes it from its low level, either way: from one sample to the next where it is low.
/// For noise spread evenly over plus or minus a, half of those steps are under 0.59 a; twice the middle one is a little over a.
fn noise(y: &[f64], low: f64, swing: f64) -> f64 {
    let near = low + swing / 4.;
    let steps: Vec<f64> = y.windows(2).filter(|w| w[0] < near && w[1] < near).map(|w| (w[1] - w[0]).abs()).collect();
    if steps.len() < 16 { 0. } else { 2. * middle(&steps) }
}

/// How far below the low level the node rests in the stretch right before each rise, taken over the stretches that go further
/// down than `under`: the middle of their middle levels. A stretch may have up to two samples of noise above that line in a
/// row; it ends right before the edge, and a rest at the low level between the two is no such stretch. None when no stretch of
/// three samples or more is seen.
fn diode(y: &[f64], ups: &[usize], low: f64, under: f64) -> Option<f64> {
    let level = low - under;
    let mut depths = vec![];
    for (i, k) in ups.iter().enumerate() {
        let from = if i > 0 { ups[i - 1] } else { 0 };
        let Some(z) = (from..*k).rev().find(|j| y[*j] < level) else { continue };
        let resting = (z + 1..*k).filter(|j| (y[*j] - low).abs() < under).count();
        if 2 * resting > k - z {
            continue;
        }
        let mut a = z;
        while a > from && (a.saturating_sub(3).max(from)..a).any(|j| y[j] < level) {
            a -= 1;
        }
        while y[a] >= level {
            a += 1;
        }
        if z + 1 - a >= 3 {
            depths.push(low - middle(&y[a..=z]));
        }
    }
    (!depths.is_empty()).then(|| middle(&depths))
}

/// What the stretch below the line before a rise is.
enum Seen {
    /// The node rests at the diode, for this long.
    Rest(f64),
    /// It dips below the line without resting: a spike or a ringing, whose time is no dead time.
    Spike,
    /// Fewer than three samples below the line: nothing can be told of its shape.
    Short,
}

/// The stretch below `level` that ends at sample `z` of the calmed node `y`, when both of its edges are in the capture.
///
/// A diode holds the node at about one level while both switches are off. That level may droop a little as the current
/// falls, but it does so in one direction, and the node gets there and leaves it with an edge. A spike or a ringing that dips
/// below the line is a dome: it goes down and comes back up again all the way through. Three things are asked of a rest, and
/// anything else is a spike:
/// - it is as wide at half the depth of the line as at the line: a dome is wider there, its sides are slow;
/// - three in five of its samples lie near a straight line through them, within 15 % of its middle depth or `room` for
///   the noise and the steps of the scope;
/// - on the samples as they were (`raw`), it bends less than 10 % of its depth and less than three times what the noise
///   (`sigma` on each sample) can make of a bend over so many samples.
#[allow(clippy::too_many_arguments)]
fn stretch(x: &[f64], y: &[f64], raw: &[f64], from: usize, z: usize, level: f64, low: f64, room: f64, sigma: f64) -> Option<Seen> {
    let a = (from..z).rev().find(|j| y[*j] >= level)?;
    if z - a < 3 {
        return Some(Seen::Short);
    }
    let cross = |i: usize, v: f64| x[i] + (x[i + 1] - x[i]) * (v - y[i]) / (y[i + 1] - y[i]);
    let time = cross(z, level) - cross(a, level);
    // As wide at half the depth of the line.
    let half = low - (low - level) / 2.;
    let mut b0 = a;
    while b0 > from && y[b0] < half {
        b0 -= 1;
    }
    let mut b1 = z + 1;
    while b1 + 1 < y.len() && y[b1] < half {
        b1 += 1;
    }
    if y[b0] < half || y[b1] < half {
        return Some(Seen::Spike);
    }
    let wide = cross(b1 - 1, half) - cross(b0, half);
    if wide - time > 0.15 * wide + (x[z + 1] - x[z]) {
        return Some(Seen::Spike);
    }
    // Near a straight line: a rest may droop.
    let depths: Vec<f64> = y[a + 1..=z].iter().map(|v| low - v).collect();
    let mid = middle(&depths);
    let near = (0.15 * mid).max(room);
    let (k, m) = line(&depths);
    let rests = depths.iter().enumerate().filter(|(i, d)| (*d - (k + m * *i as f64)).abs() <= near).count();
    if 5 * rests < 3 * depths.len() {
        return Some(Seen::Spike);
    }
    // No bend.
    let depths: Vec<f64> = raw[a + 1..=z].iter().map(|v| low - v).collect();
    if bend(&depths).abs() > (0.1 * mid).max(3. * sigma * (45. / (4. * depths.len() as f64)).sqrt()) {
        return Some(Seen::Spike);
    }
    Some(Seen::Rest(time))
}

/// The straight line through `v` against its index, least squares: where it starts and how much it goes up each sample.
fn line(v: &[f64]) -> (f64, f64) {
    let n = v.len() as f64;
    let (tm, vm) = ((n - 1.) / 2., v.iter().sum::<f64>() / n);
    let sxx: f64 = (0..v.len()).map(|i| (i as f64 - tm).powi(2)).sum();
    let m = if sxx > 0. { v.iter().enumerate().map(|(i, x)| (i as f64 - tm) * (x - vm)).sum::<f64>() / sxx } else { 0. };
    (vm - m * tm, m)
}

/// How far the middle of `v` lies off the straight line between its ends, from a least squares fit of a parabola over the
/// stretch taken from -1 to 1: the coefficient of its square. 0 for a straight line, however steep.
fn bend(v: &[f64]) -> f64 {
    let n = v.len();
    if n < 5 {
        return 0.;
    }
    let u: Vec<f64> = (0..n).map(|i| -1. + 2. * i as f64 / (n - 1) as f64).collect();
    let q: Vec<f64> = u.iter().map(|u| u * u).collect();
    let qm = q.iter().sum::<f64>() / n as f64;
    let vm = v.iter().sum::<f64>() / n as f64;
    // u is centred, and so is u squared after taking off its mean; the two are at right angles on a symmetric grid.
    let (sq, sqv): (f64, f64) = q.iter().zip(v).fold((0., 0.), |a, (q, v)| (a.0 + (q - qm).powi(2), a.1 + (q - qm) * (v - vm)));
    if sq > 0. { sqv / sq } else { 0. }
}

/// How many samples the running middle takes for noise of `sigma` on each sample: enough to bring it to about 30 mV, odd,
/// and never more than nine, so a short dome is not made flat by it.
fn window(sigma: f64) -> usize {
    let w = ((sigma / 0.03).powi(2).ceil() as usize).clamp(1, 9);
    w | 1
}

/// The node with each sample replaced by the middle of the samples around it.
fn calm(y: &[f64], sigma: f64) -> Vec<f64> {
    let h = window(sigma) / 2;
    let mut buf = Vec::with_capacity(2 * h + 1);
    (0..y.len())
        .map(|i| {
            buf.clear();
            buf.extend_from_slice(&y[i.saturating_sub(h)..(i + h + 1).min(y.len())]);
            buf.sort_by(f64::total_cmp);
            buf[buf.len() / 2]
        })
        .collect()
}

/// The levels a switch node can have when it is high, for the input range and the output of the specification.
///
/// What is known: the input range, the output, and the rating. The topology is not written anywhere, and the bench may have
/// run at any input in the range. The rating is no help either, since a node over its rating has to fail and not be put
/// aside. So the band takes every topology that the numbers allow:
/// - a buck is high at its input, and its input is above its output;
/// - a boost is high at its output and a diode, and its output is above its input;
/// - a SEPIC or an inverting buck-boost is high at its input and its output together;
/// - a flyback is high at its input and the reflected voltage. That is not in the specification; a flyback runs at a duty of
///   at most about two thirds, so its reflected voltage is at most twice its input, and the node at most three times it.
///
/// Every one of them is high at least at its input, less the drop of its switch, and at most at the higher of three times the
/// input and the input with the output on top, with a diode and room for the scope. A reading out of that band is off by a
/// probe setting (10:1 read as 1:1 is a tenth, the other way ten times), so it is not checked.
fn high_band(vin: (f64, f64), vout: f64) -> (f64, f64) {
    (0.8 * vin.0 - 0.5, 1.2 * (3. * vin.1).max(vin.1 + vout) + 1.)
}

/// The same band when the input of this capture is known.
fn known_band(vin: f64, vout: f64) -> (f64, f64) {
    (0.85 * vin - 0.5, 1.2 * (3. * vin).max(vin + vout) + 1.)
}

/// A range of input wider than this, and a tenth of a node at its top looks like a real node at its bottom.
const WIDE: f64 = 3.;

/// How far an input of a capture may lie outside the input range of the specification, either way, and still be believed.
const INPUT_ROOM: f64 = 0.15;

/// The input voltage while this capture was taken, and where that comes from: the input channel of the capture (its mean),
/// `vin 24 V` on the `file switch` line, or the specification when its input is one voltage. None when only a range is known.
/// An input of the capture outside the range of the specification is not believed: it may be read through the same wrong
/// probe as the node, and then it would vouch for a node a tenth or ten times its real level.
fn input_of(c: &Capture, f: &File, s: &Spec) -> Result<Option<(f64, String)>, String> {
    let given = if let Some(ch) = f.input.as_ref() {
        let t = c.pick(Some(ch), "V", "input")?;
        let v: Vec<f64> = t.y.iter().copied().filter(|v| v.is_finite()).collect();
        let mean = if v.is_empty() { f64::NAN } else { v.iter().sum::<f64>() / v.len() as f64 };
        if !(mean > 0.) {
            return Err(format!("{} is no input: its mean in this capture is not above 0 V.", t.name));
        }
        (mean, format!("{} in (the mean of {} in this capture)", text(mean, "V"), t.name))
    } else if let Some(v) = f.vin {
        (v, format!("{} in (as the file switch line says)", exact(v, "V")))
    } else {
        return Ok((s.vin.0 == s.vin.1).then(|| (s.vin.0, format!("{} in", exact(s.vin.0, "V")))));
    };
    if s.vin.0 > 0. && !((1. - INPUT_ROOM) * s.vin.0..=(1. + INPUT_ROOM) * s.vin.1).contains(&given.0) {
        return Err(format!(
            "Input voltage outside the specified range, probe scale? The capture says {}, and the specification gives {} in. A probe of 10:1 on a channel set to 1:1 reads a tenth, and one of 1:1 on a channel set to 10:1 ten times, on the input as well as on the node, so the node is not judged against it. Check the probe settings, or the input range of the specification.",
            given.1,
            exact_range(s.vin)
        ));
    }
    Ok(Some(given))
}

/// Why the high level of the node cannot be taken as the voltage over the switch: the probe setting may be wrong. For the
/// rating, a reading that a probe of ten could also have made out of another level in the band is not judged either; and with
/// only a range wider than 3 to 1 the input of the capture is asked for. A diode drop before a rise shows no scale: it is read
/// through the same probe as the node, so it is off by the same factor.
fn scaled(n: &Node, t: &Trace, s: &Spec, vin: Option<&(f64, String)>, rating: bool) -> Option<String> {
    let vout = s.vout;
    if !(s.vin.0 > 0. && vout > 0.) {
        return None;
    }
    let (least, most) = match vin { Some((v, _)) => known_band(*v, vout), None => high_band(s.vin, vout) };
    let given = vin.map_or_else(|| format!("{} in", exact_range(s.vin)), |v| v.1.clone());
    if !(least..=most).contains(&n.high) {
        let way = if n.high < least { "a probe of 10:1 on a channel set to 1:1 reads a tenth" } else { "a probe of 1:1 on a channel set to 10:1 reads ten times" };
        return Some(format!(
            "Probe scale? {} is at {} when it is high. With {given} and {} out, the high level of a switch node lies between about {} and {}: the input of a buck, the output and a diode of a boost, the input and the reflected voltage of a flyback. The probe setting may be wrong ({way}), so its highest sample is not the voltage over the switch.",
            t.name,
            text(n.high, "V"),
            exact(vout, "V"),
            text(least.max(0.), "V"),
            text(most, "V")
        ));
    }
    if !rating {
        return None;
    }
    if vin.is_none() && s.vin.1 > WIDE * s.vin.0 {
        return Some(format!(
            "Give the input voltage of this capture. {} is at {} when it is high, and the input range of {} is wider than {WIDE} to 1: a tenth of a node at the top of it (a probe of 10:1 on a channel set to 1:1) looks like a real node at the bottom. Write it on the line, such as file switch NAME node {} vin 24 V, or name the input channel of the capture: input VIN.",
            t.name,
            text(n.high, "V"),
            exact_range(s.vin),
            t.name
        ));
    }
    let inside = |v: f64| (least..=most).contains(&v);
    (inside(10. * n.high) || inside(n.high / 10.)).then(|| format!(
        "Probe scale? {} is at {} when it is high. With {given} and {} out, both that and {} (a probe of {}) are levels a switch node can have, so its highest sample is not judged.",
        t.name,
        text(n.high, "V"),
        exact(vout, "V"),
        text(if inside(10. * n.high) { 10. * n.high } else { n.high / 10. }, "V"),
        if inside(10. * n.high) { "10:1 read as 1:1" } else { "1:1 read as 10:1" }
    ))
}

fn exact_range(v: (f64, f64)) -> String {
    if v.0 == v.1 { exact(v.0, "V") } else { format!("{} to {}", exact(v.0, "V"), exact(v.1, "V")) }
}

/// Why a switch rating is not judged: a channel on the `file switch` line has no probe setting. A probe of 10:1 on a channel
/// set to 1:1 reads a tenth, and nothing in the file shows it. Interim rule until a final rule is chosen how that is caught: the
/// rating is judged only when the node, and the input channel when one is named, each say `probe x10` (or their setting).
fn probe_unstated(f: &File) -> Option<String> {
    let mut missing = vec![];
    match &f.channel {
        None => missing.push("the node, which is not named (write node SW probe x10)".to_string()),
        Some(c) if c.probe.is_none() => missing.push(c.name.clone()),
        Some(_) => {}
    }
    if let Some(c) = f.input.as_ref().filter(|c| c.probe.is_none()) {
        missing.push(c.name.clone());
    }
    (!missing.is_empty()).then(|| format!(
        "Probe scale not stated: state the probe setting of each channel on the file switch line, such as file switch NAME node SW probe x10 input VIN probe x10. It is missing for {}. A probe of 10:1 on a channel set to 1:1 reads a tenth and the file cannot show it, so for now the rating is judged only with the probe settings written down.",
        missing.join(" and ")
    ))
}

/// What is asked of a person who wants the dead time judged.
const ADD_GATES: &str = "add the gate channels to the file switch line, the upper switch first, such as file switch NAME node SW gate HS LS";

/// Where a gate signal crosses the middle of its own swing, and which way: true when it rises. A crossing counts once the
/// signal is a tenth of its swing beyond the middle, so noise near the middle does not make edges; its time is the last
/// pass through the middle before that, read between the two samples around it, and it may be off by `doubt`. A capture that
/// begins or ends within that tenth is in the middle of an edge, and which way it goes is not in the file.
fn crossings(x: &[f64], y: &[f64], middle: f64, band: f64, doubt: f64) -> Crossings {
    let n = y.len().min(x.len());
    let (mut state, mut last) = (None, None);
    let mut out = Crossings { all: vec![], above: false, clear: (0., 0.), unclear: None };
    for k in 0..n {
        let b = y[k] - middle;
        if k > 0 {
            let a = y[k - 1] - middle;
            if (a < 0.) != (b < 0.) {
                last = Some(x[k - 1] + (x[k] - x[k - 1]) * a / (a - b));
            }
        }
        let up = if b > band { true } else if b < -band { false } else { continue };
        match state {
            None => {
                (out.above, out.clear.0) = (up, x[k]);
                if k > 0 {
                    out.unclear = Some(x[0]);
                }
            }
            Some(s) if s != up => out.all.push(Crossing { up, time: last.unwrap_or(x[k]), doubt }),
            Some(_) => {}
        }
        state = Some(up);
        out.clear.1 = x[k];
    }
    if n > 0 && state.is_some() && out.clear.1 < x[n - 1] && out.unclear.is_none() {
        out.unclear = Some(x[n - 1]);
    }
    out
}

/// The drive of one switch.
struct Gate {
    name: String,
    /// It is on above its level.
    seen: Crossings,
    /// Why nothing passes: it comes to its level and does not clearly go through.
    unclear: Option<String>,
}

/// The time from one gate turning off to the other turning on, below zero when both are on.
struct Dead {
    time: f64,
    doubt: f64,
    /// When the second one turns on.
    at: f64,
    /// Whether it is the first gate of the line that turns on.
    first: bool,
}

/// For each rise of gate `a`, the time since gate `b` fell: the dead time of that edge. A rise while `b` is still on is an
/// overlap, see [`edge_time::both_on`]. A rise of `a` with no fall of `b` since the last fall of `a` (the lower switch did not
/// conduct in that period), or whose other edge is outside the capture, gives nothing.
fn edges(a: &Gate, b: &Gate, first: bool) -> Vec<Dead> {
    let (a, b) = (&a.seen.all, &b.seen.all);
    let mut out = vec![];
    for (i, r) in a.iter().enumerate().filter(|(_, r)| r.up) {
        let k = b.partition_point(|e| e.time <= r.time);
        if let Some(f) = k.checked_sub(1).map(|k| &b[k]).filter(|f| !f.up) {
            if i.checked_sub(1).is_none_or(|j| f.time > a[j].time) {
                out.push(Dead { time: r.time - f.time, doubt: r.doubt + f.doubt, at: r.time, first });
            }
        }
    }
    out
}

/// The gate of one switch, timed at the level `at`, or at the middle of its own swing.
fn gate(c: &Capture, ch: &Channel, at: Option<f64>, s: &Spec) -> Result<Gate, String> {
    let t = c.pick(Some(ch), "V", "gate")?;
    let m = measure::capture(&c.time, &t.y).ok_or("There are too few samples.")?;
    let (Some(low), Some(high)) = m.settled else { return Err(format!("The gate {} does not stay at a low and at a high level, so it has no edges to time. Record a few whole periods.", t.name)) };
    let swing = high - low;
    if !(swing > 8. * t.step && swing > 0.) {
        return Err(format!("The gate {} has no clear edges.", t.name));
    }
    let dt = c.every();
    let mut gate = match at {
        None => {
            let seen = crossings(&c.time, &t.y, low + swing / 2., 0.1 * swing, dt);
            let unclear = seen.unclear.map(|x| format!("The capture {} in the middle of an edge of the gate {}, so that edge cannot be timed. Record it again so that it begins and ends between two edges.", if x > c.time[0] { "ends" } else { "begins" }, t.name));
            Gate { name: t.name.clone(), seen, unclear }
        }
        Some(level) => {
            if !(low + 0.05 * swing..=high - 0.05 * swing).contains(&level) {
                return Err(format!("The gate {} goes from {} to {}, and {} is not clearly between the two. Name a different level, or check the probe setting and that the gate is measured from its own source.", t.name, text(low, "V"), text(high, "V"), exact(level, "V")));
            }
            // As far as the volts may be off, and at least the noise: the edge counts from one side of that to the other.
            let largest = t.y.iter().fold(0., |m: f64, v| m.max(v.abs()));
            let volts = if !t.unsure.is_empty() && s.scope.is_none() { 0.02 * largest } else { 2. * t.step + s.scope.unwrap_or(0.) * largest };
            let mut seen = edge_time::crossings(&c.time, &t.y, level, volts.max(noise(&t.y, low, swing))).ok_or_else(|| format!("The gate {} stays too close to {} to tell on which side it is.", t.name, exact(level, "V")))?;
            seen.all.iter_mut().for_each(|e| e.doubt += dt);
            let unclear = seen.unclear.map(|x| format!("The gate {} comes to {} at {} and does not clearly go through it, so there may be an edge or none.", t.name, exact(level, "V"), when(x, dt)));
            Gate { name: t.name.clone(), seen, unclear }
        }
    };
    if gate.seen.all.is_empty() {
        return Err(format!("The gate {} does not switch in this capture.", t.name));
    }
    gate.unclear = gate.unclear.or_else(|| apart(&m, &t.name));
    Ok(gate)
}

/// A time in the capture, with as many digits as the samples have.
fn when(t: f64, dt: f64) -> String {
    exact(if dt > 0. { (t / dt).round() * dt } else { t }, "s")
}

/// The dead time from the two gate drives: on each edge, from one gate going below its level to the other going above it. The
/// worst edge is the answer, by its name, and the shortest of the edges the other way stands beside it.
fn judge_gates(w: &Want, c: &Capture, high: &Channel, low: &Channel, s: &Spec) -> Found {
    if let Some(why) = &c.untimed {
        return Found::no(why.clone());
    }
    let (hs, ls) = match (gate(c, high, w.at, s), gate(c, low, w.at, s)) {
        (Ok(h), Ok(l)) => (h, l),
        (Err(e), _) | (_, Err(e)) => return Found::no(e),
    };
    let (begin, end) = (c.time[0], c.time[c.time.len() - 1]);
    let mut all = edges(&hs, &ls, true);
    all.extend(edges(&ls, &hs, false));
    all.extend(edge_time::both_on(&hs.seen, &ls.seen, true, begin, end).into_iter().map(|o| Dead { time: o.time, doubt: o.doubt, at: o.at, first: o.turned.is_none_or(|t| t.0) }));
    // Below zero both switches are on at once: that fails every dead time, also one with only an upper limit.
    let mut held = w.clone();
    held.least = Some(w.least.unwrap_or(0.).max(0.));
    let rank = |d: &Dead| match quarter_report::limits::hold(d.time, d.doubt, held.least, held.most, "") { Answer::Crossed => 0, Answer::NotChecked(_) => 1, Answer::Held => 2 };
    let room = |d: &Dead| held.least.map_or(f64::INFINITY, |l| d.time - l).min(held.most.map_or(f64::INFINITY, |m| m - d.time));
    let Some(worst) = all.iter().min_by(|a, b| rank(*a).cmp(&rank(*b)).then(room(*a).total_cmp(&room(*b)))) else {
        return Found::no(format!("No edge on which one gate turns off and the other turns on is whole in this capture, so the dead time is not judged. Record a few whole periods of {} and {}.", high.name, low.name));
    };
    let dt = c.every();
    let (least, most) = all.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |m, d| (m.0.min(d.time), m.1.max(d.time)));
    let word = if worst.time <= least { "shortest" } else if worst.time >= most { "longest" } else { "one" };
    let turns = |first: bool| if first { format!("{} off to {} on", ls.name, hs.name) } else { format!("{} off to {} on", hs.name, ls.name) };
    let through = w.at.map_or("from one gate below the middle of its swing to the other above it".to_string(), |v| format!("from one gate falling through {} to the other rising through it", exact(v, "V")));
    let overlap = if worst.time < 0. { format!(", the gates overlap by {}", text(-worst.time, "s")) } else { String::new() };
    let back = all.iter().filter(|d| d.first != worst.first).map(|d| d.time).min_by(f64::total_cmp);
    // The limit is for both edges, so one of them alone does not pass it.
    let half = back.is_none().then(|| format!("The capture has no whole edge of {}, so only one of the two edges was timed. Record a whole period of both gates.", turns(!worst.first)));
    let back = back.map_or(String::new(), |t| format!("; {} is at least {}", turns(!worst.first), text(t, "s")));
    let tail = format!("{word} of {} edges, {through}{overlap}, {} at {}{back}", all.len(), turns(worst.first), when(worst.at, dt));
    let why = format!("two samples of {}{}", text(dt, "s"), if w.at.is_some() { ", and the time that each edge takes to go clearly through its level" } else { "" });
    let mut out = Found::hold(&held, worst.time, worst.doubt, &tail, &why).only_seen(c.cut.clone()).only_seen(half);
    for g in [hs, ls] {
        out = out.only_seen(g.unclear);
    }
    out
}

pub fn judge_switch(w: &Want, c: &Capture, f: &File, s: &Spec) -> Found {
    if w.what == What::DeadTime {
        if let Some((high, low)) = &f.gates {
            return judge_gates(w, c, high, low, s);
        }
    }
    let t = match c.pick(f.channel.as_ref(), "V", "node") { Ok(t) => t, Err(e) => return Found::no(e) };
    let n = match node(c, f) { Ok(n) => n, Err(e) => return Found::no(e) };
    let vin = match input_of(c, f, s) { Ok(v) => v, Err(e) => return Found::no(e) };
    if let Some(why) = scaled(&n, t, s, vin.as_ref(), w.what != What::DeadTime) {
        return Found::no(why);
    }
    if w.what != What::DeadTime {
        if let Some(why) = probe_unstated(f) {
            return Found::no(why);
        }
    }
    // The peak of the node is volts. Beside a header that contradicts the times, a peak over the rating has still failed.
    if let Some(why) = c.untimed.as_ref().filter(|_| w.what == What::DeadTime || scope::time_differs(&c.notes).is_none()) {
        return Found::no(why.clone());
    }
    let dt = c.every();
    if w.what == What::DeadTime {
        // From the node alone a dip before a rise may be a dead time, a ringing or a spike, and no rule tells them apart for
        // sure. Interim rule until a final rule is chosen: the node gives an estimate, shown, and the limit is not judged from it.
        let why = format!("Estimate only: the dead time is not judged from the switch node alone, since a dip of the node before a rise can also be a ringing or a spike. To judge it, {ADD_GATES}.");
        let (short, long, count) = match n.dead { Ok(d) => d, Err(e) => return Found::no(format!("{e} {why}")) };
        let one = |v: f64, word: &str| Found::hold(w, v, 2. * dt, &format!("estimate from the node, {word} of {count}, a diode drop below the low level"), &format!("two samples of {}", text(dt, "s")));
        let (a, b) = (one(short, "shortest"), one(long, "longest"));
        // The end that is worse for its limit.
        let worse = match (w.least, w.most) { (None, _) => b, (_, None) => a, _ if a.rank() <= b.rank() => a, _ => b };
        return worse.open(why);
    }
    let over = (n.peak - n.high).max(0.);
    let mut tail = format!("{} over the settled {}", text(over, "V"), text(n.high, "V"));
    // Between two samples a sine can go higher than either: of n samples in a period, the peak seen is at least cos(180°/n)
    // of the real one.
    let (mut hidden, mut open) = (0., None);
    match n.ring {
        Some(r) => {
            let per = r.period / dt;
            if c.untimed.is_none() {
                tail += &format!(", rings at {}", text(1. / r.period, "Hz"));
            }
            if per < PER_CYCLE {
                open = Some(format!("The node rings at about {} and the file has {per:.1} samples in a period of it, so its real peak is not known. It takes at least {PER_CYCLE}, and 10 are better: sample faster.", text(1. / r.period, "Hz")));
            } else {
                hidden = over * (1. / (std::f64::consts::PI / per).cos() - 1.);
            }
        }
        None if n.on_edge < 2 => open = Some(format!("The edge lies between two samples of {}, so a ringing behind it would not be seen. Sample faster.", text(dt, "s"))),
        None => tail += ", no ringing seen",
    }
    let because = if hidden > 0. { format!("{}, and what the peak can be between two samples", why(t, s)) } else { why(t, s) };
    Found::hold(w, n.peak, room(t, s, n.peak) + hidden, &tail, &because).only_seen(c.untimed.clone()).only_seen(open).only_seen(n.apart).only_seen(doubted(c, t, false, true))
}
