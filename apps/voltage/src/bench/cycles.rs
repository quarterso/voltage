//! What a capture has many times: cycles, pulses and edges. Each one is measured, and a limit holds the worst of them, their
//! mean or their standard deviation: `CLK period std dev <= 50 ps`, `CLK positive width >= 2 us`, `CH1 overshoot <= 10 %`.
//!
//! The words are those of IEEE 181: the two levels are where the curve stays, a period and a width are taken at 50 % of the
//! way between them, and an overshoot is how far the curve goes past a level after an edge, in percent of the way between the
//! levels. An edge is complete when it goes from under 35 % to over 65 % of the way, so noise around the middle is none.
//!
//! Nothing passes over a cycle that nobody can count: a curve that goes past the middle and turns back (a runt), one that
//! stops repeating before the capture ends, or a pulse that the end of the capture cuts when it is over the limit already.
//! What was seen beyond a limit fails all the same. Two things are held without a stop: the bare rise and fall time, for each
//! edge that is there has its time whatever comes after it, and anything of a curve with fewer than three edges one way, such as
//! a single step or a double pulse, for that does not repeat in the first place. An edge that never goes from 10 % to 90 % has
//! no time, and then no rise or fall time passes. Nor does one when the curve still goes towards its level at the end of the capture,
//! unless that is so little that the edge would also pass when it took a quarter longer. The same goes for an edge that the
//! capture begins on, for one that has just come to its last level in coarse steps, and for one that the curve still rings after.
//! No overshoot is counted from a level that the curve has not come to rest at.

use quarter_report::gaps;
use quarter_report::limits::{Known, Limit};
use quarter_report::{text, Answer};

use super::{clipped, every, shown, untimed, File, Judged, Row, Rule, What, ONE_STEP};
use crate::measure::{self, Edge, Measured};

/// What is held of many values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stat {
    /// Each of them, and the worst is the answer.
    Worst,
    Mean,
    /// Of a sample: over n - 1.
    Deviation,
}

/// Fewer cycles than this say little about their spread: a standard deviation of 10 values is itself off by a quarter of
/// its size, 1 / sqrt(2 (n - 1)), as a standard deviation. With fewer it is shown and Not checked.
pub const FEWEST: usize = 10;

/// The names that a limit can ask for beside those of [`What`]: what is held of the cycles. The worst cycle of a rise, a
/// fall, a width or an overshoot is asked for with the bare name. Of a frequency, a period or a duty the bare name is the one
/// value over all whole periods, as a scope reads it.
static NAMES: [(What, Stat, &str, &[&str]); 21] = [
    (What::Frequency, Stat::Worst, "Frequency worst cycle", &["frequency worst", "freq worst"]),
    (What::Frequency, Stat::Mean, "Frequency mean", &["frequency average", "freq mean"]),
    (What::Frequency, Stat::Deviation, "Frequency std dev", &["frequency standard deviation", "frequency stddev", "freq std dev"]),
    (What::Period, Stat::Worst, "Period worst cycle", &["period worst"]),
    (What::Period, Stat::Mean, "Period mean", &["period average"]),
    (What::Period, Stat::Deviation, "Period std dev", &["period standard deviation", "period stddev"]),
    (What::Duty, Stat::Worst, "Duty cycle worst cycle", &["duty cycle worst", "duty worst", "duty worst cycle"]),
    (What::Duty, Stat::Mean, "Duty cycle mean", &["duty cycle average", "duty mean"]),
    (What::Duty, Stat::Deviation, "Duty cycle std dev", &["duty cycle standard deviation", "duty cycle stddev", "duty std dev"]),
    (What::Rise, Stat::Mean, "Rise time mean", &["rise time average", "rise mean"]),
    (What::Rise, Stat::Deviation, "Rise time std dev", &["rise time standard deviation", "rise time stddev", "rise std dev"]),
    (What::Fall, Stat::Mean, "Fall time mean", &["fall time average", "fall mean"]),
    (What::Fall, Stat::Deviation, "Fall time std dev", &["fall time standard deviation", "fall time stddev", "fall std dev"]),
    (What::PositiveWidth, Stat::Mean, "Positive width mean", &["positive width average"]),
    (What::PositiveWidth, Stat::Deviation, "Positive width std dev", &["positive width standard deviation", "positive width stddev"]),
    (What::NegativeWidth, Stat::Mean, "Negative width mean", &["negative width average"]),
    (What::NegativeWidth, Stat::Deviation, "Negative width std dev", &["negative width standard deviation", "negative width stddev"]),
    (What::Overshoot, Stat::Mean, "Overshoot mean", &["overshoot average"]),
    (What::Overshoot, Stat::Deviation, "Overshoot std dev", &["overshoot standard deviation", "overshoot stddev"]),
    (What::Undershoot, Stat::Mean, "Undershoot mean", &["undershoot average"]),
    (What::Undershoot, Stat::Deviation, "Undershoot std dev", &["undershoot standard deviation", "undershoot stddev"]),
];

/// The measurements that are taken of each cycle, pulse or edge.
pub const OF_CYCLES: [What; 9] = [What::Frequency, What::Period, What::Duty, What::Rise, What::Fall, What::PositiveWidth, What::NegativeWidth, What::Overshoot, What::Undershoot];

pub(super) fn known() -> impl Iterator<Item = Known> {
    NAMES.iter().map(|n| Known { name: n.2, also: n.3, unit: Some(n.0.unit("")) })
}

/// What a name from the list asks for. None for a bare measurement.
pub fn asked(name: &str) -> Option<(What, Stat)> {
    NAMES.iter().find(|n| n.2 == name).map(|n| (n.0, n.1))
}

/// A message with a list of all names, where `words` stand in place of these: 21 more names help nobody.
pub(crate) fn shorter(message: &str, words: &str) -> String {
    let all = NAMES.iter().map(|n| n.2.to_lowercase()).collect::<Vec<_>>().join(", ");
    message.replace(&format!(", {all}"), words)
}

/// What stands in place of them.
pub(super) const MORE: &str = ". Of what repeats also its mean, std dev or worst cycle, such as CLK period std dev <= 50 ps";

/// One way through the middle between the two levels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cross {
    pub up: bool,
    pub time: f64,
    /// How far its time may be off.
    pub doubt: f64,
    /// Whether the curve then goes on to 90 % of the way up, or 10 % of a way down, before the next edge.
    pub far: bool,
}

/// One value of many, and when it was.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Each {
    pub value: f64,
    pub doubt: f64,
    pub at: f64,
    /// Where the cycle, the pulse or the edge ends. None for a peak, which is one place.
    pub to: Option<f64>,
}

/// How far the curve goes past one of its levels after each edge to it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Peaks {
    pub all: Vec<Each>,
    /// The first edge with fewer than two samples on it: what rings after it can lie between two samples.
    pub blunt: Option<f64>,
    /// After the last edge, when the capture ends before the curve has turned back.
    pub tail: Option<Each>,
}

/// What repeats in one curve. Empty where the curve has no edge that is well above its noise.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cycles {
    /// Every complete edge, in their order: up and down take turns.
    pub edges: Vec<Cross>,
    pub falls: Vec<Edge>,
    /// Whether the curve stays at a low and at a high level. Without both there is nothing to count an overshoot from.
    pub levels: bool,
    /// How far these levels may be off, the larger of the two.
    pub level_doubt: f64,
    pub over: Peaks,
    pub under: Peaks,
    /// The first time at which the curve goes past the middle and does not reach the other level.
    pub runt: Option<f64>,
    /// The first of those that go up from the low level, and the first that go down from the high one. After an edge a curve can
    /// ring past the middle: that is one the other way, and takes nothing from how far it went over its level.
    pub runts: (Option<f64>, Option<f64>),
    /// Which way the curve still goes where the capture or the run ends, true for up, and how many times longer than what was
    /// read its edge may be: see `may_last`. Without an end when nobody knows its level: then the edge may be shorter too.
    pub going: Option<(bool, f64)>,
    /// Which way the first edge goes, true for up, when the capture begins on it: the level that it comes from is not in the file.
    pub begins: Option<bool>,
    /// Whether the curve still moves after its last edge up to the end of the capture, so that its level there is not known.
    pub moving: bool,
    /// From when to when the curve goes.
    pub span: (f64, f64),
}

/// Between two samples nothing is known, and a straight line is taken. For edges of a first-order and a Gaussian system and
/// for steps of second-order systems with a damping of 0.2, 0.46 and 1 the largest error of the time at 50 %, over 400 places
/// of the samples on the edge and from 1.5 to 60 samples in the rise time, was at most 0.67 times this (worked out in Python
/// with math.erf and math.exp, no code of this program). An edge that goes more than 0.3 of its way between two samples may be
/// anywhere between them.
fn between_samples(part: f64, dt: f64) -> f64 {
    if part >= 0.3 { dt } else { 0.375 * part * dt }
}

/// How far a level may be off: 8 of 10 samples near it, within 1.5 % of the height of the curve, are no further from it. On a
/// flat top that is the noise. After an edge that rings for long the level is the middle of what is left of the ringing, and
/// for a step of a system with a damping of 0.05 to 0.6 that is known, it lay at most a fifth of this beside the end value as
/// long as the capture went on until the ringing was under 0.5 % (worked out in Python from the closed form of the step).
fn level_doubt(y: &[f64], level: f64, height: f64) -> f64 {
    let mut near: Vec<f64> = y.iter().copied().filter(|v| (v - level).abs() <= 0.015 * height).collect();
    if near.is_empty() {
        return 0.;
    }
    near.sort_by(f64::total_cmp);
    let at = |part: f64| near[(part * (near.len() - 1) as f64) as usize];
    (level - at(0.1)).max(at(0.9) - level).max(0.)
}

/// What the overshoot of one curve is counted with.
struct Scale {
    base: f64,
    top: f64,
    /// Volts that a peak may be off, and each of the two levels.
    room: f64,
    base_doubt: f64,
    top_doubt: f64,
    /// The curve goes in a straight line between two points, as a simulator says it.
    exact: bool,
}

/// Finds them. `levels` are the low and the high level as [`super::swing`] gives them. A calculated curve is `exact`.
pub(crate) fn find(x: &[f64], y: &[f64], m: &Measured, levels: (f64, f64), step: f64, unsure: bool, exact: bool) -> Cycles {
    let (base, top) = levels;
    let (n, span) = (x.len().min(y.len()), top - base);
    if n < 2 || span.partial_cmp(&0.) != Some(std::cmp::Ordering::Greater) {
        return Cycles::default();
    }
    let at = |part: f64| base + part * span;
    let (low, middle, high) = (at(0.35), at(0.5), at(0.65));
    // When nobody can tell the step, 2 % of the way stands for two of them, as for the other measurements.
    let room = if unsure { 0.02 * span } else { 2. * step };
    // A file that cuts the digits of its times puts each sample somewhat beside its place.
    let usual = (x[n - 1] - x[0]) / (n - 1) as f64;
    let wobble = x[..n].windows(2).map(|w| (w[1] - w[0] - usual).abs()).fold(0., f64::max).min(usual);
    let height = m.max - m.min;
    let scale = Scale { base, top, room, base_doubt: level_doubt(&y[..n], base, height), top_doubt: level_doubt(&y[..n], top, height), exact };
    let mut c = Cycles { falls: measure::falls(&x[..n], &y[..n], base, top), levels: m.settled.0.is_some() && m.settled.1.is_some(), level_doubt: scale.base_doubt.max(scale.top_doubt), span: (x[0], x[n - 1]), ..Cycles::default() };
    // The side on which the curve is, the last sample that was clearly there, and where the last edge got there.
    let (mut side, mut clear): (Option<bool>, usize) = (None, 0);
    let mut began: Option<(usize, usize)> = None;
    // The last sample that was clearly on the other side, before the first edge and before the last one.
    let (mut first_left, mut last_left) = (0, 0);
    // The longest way through the middle that an edge takes.
    let mut way = 0f64;
    let past = |k: usize, high: bool| if high { y[k] < middle - room / 2. } else { y[k] > middle + room / 2. };
    for i in 0..n {
        let now = if y[i] > high { true } else if y[i] < low { false } else { continue };
        match side {
            Some(was) if was != now => {
                if let Some((from, on)) = began {
                    c.peak(x, y, (from, clear), was, &scale, on, false);
                }
                let (cross, on) = crossing(x, y, (clear, i), now, (middle, room / 2.), (at(0.1), at(0.9)));
                if c.edges.is_empty() {
                    first_left = clear;
                }
                last_left = clear;
                c.edges.push(Cross { doubt: cross.doubt + wobble, ..cross });
                began = Some((i, on));
                way = way.max(x[i] - x[clear]);
            }
            Some(_) => {
                let first = if now { &mut c.runts.1 } else { &mut c.runts.0 };
                if first.is_none() {
                    *first = (clear + 1..i).find(|k| past(*k, now)).map(|k| x[k]);
                }
            }
            None => {}
        }
        let far = if now { y[i] >= at(0.9) } else { y[i] <= at(0.1) };
        if let Some(e) = c.edges.last_mut() {
            e.far |= far;
        }
        (side, clear) = (Some(now), i);
    }
    if let (Some((from, on)), Some(was)) = (began, side) {
        c.peak(x, y, (from, n - 1), was, &scale, on, true);
    }
    c.going = began.zip(side).map(|((from, _), up)| {
        let far = if exact {
            let mut even = y[..from].to_vec();
            even.extend(evenly(&x[from..n], &y[from..n]));
            still_going(&even, from, up, span)
        } else {
            still_going(&y[..n], from, up, span)
        };
        (up, may_last(far))
    }).filter(|g| g.1 > 1.);
    // A curve that repeats was at its levels before. One with an edge or two may show too little of them.
    if let (Some((from, _)), false) = (began, exact || c.turns().len() >= 3) {
        c.cut_short(&x[..n], &y[..n], m, levels, first_left, (last_left, from));
    }
    // The capture can end within an edge. One that stays there far longer than any other edge took has stalled.
    if let Some(was) = side {
        let stalled = (clear + 1..n).find(|k| past(*k, was)).map(|k| x[k]).filter(|t| way > 0. && x[n - 1] - t > 2. * way);
        let first = if was { &mut c.runts.1 } else { &mut c.runts.0 };
        *first = first.or(stalled);
    }
    c.runt = [c.runts.0, c.runts.1].into_iter().flatten().reduce(f64::min);
    c
}

/// A calculated curve at a thousand even steps. Its own points lie closer together where it moves, so their mean is not that over time.
fn evenly(x: &[f64], y: &[f64]) -> Vec<f64> {
    let last = x.len() - 1;
    if last == 0 {
        return y.to_vec();
    }
    (0..=1000).map(|k| {
        let t = x[0] + (x[last] - x[0]) * f64::from(k) / 1000.;
        let i = x.partition_point(|v| *v <= t).clamp(1, last);
        let part = if x[i] > x[i - 1] { ((t - x[i - 1]) / (x[i] - x[i - 1])).clamp(0., 1.) } else { 1. };
        y[i - 1] + (y[i] - y[i - 1]) * part
    }).collect()
}

/// How far a curve still goes towards its level at the end, as a part of the way between the levels, when sample `from` is the
/// first one after its last edge: how much further the mean of the last tenth of what follows is than that of each tenth before it,
/// and than every sample before the edge. Of a curve that was there before, the level is in the file.
pub(crate) fn still_going(y: &[f64], from: usize, up: bool, span: f64) -> f64 {
    let sign = if up { 1. } else { -1. };
    let after = &y[from..];
    let tenth = (after.len() / 10).max(1);
    let (rest, last) = after.split_at(after.len() - tenth);
    let mean = |part: &[f64]| sign * part.iter().sum::<f64>() / part.len() as f64;
    let before = rest.rchunks(tenth).map(mean).chain(y[..from].iter().map(|v| sign * v)).fold(f64::NEG_INFINITY, f64::max);
    (mean(last) - before) / span
}

/// How many times longer an edge may be than what was read of it, when the curve still goes this far at the end. Up to a thousandth
/// it is there. Over five thousandths nobody knows. Between them the capture ends some 4.5 to 6.5 time constants after a step, or a
/// short one has noise. Cut there, the steps of six systems of the first and second order, with 20, 50 and 200 samples in a time
/// constant, read 0.87 of their time or more (worked out in Python from their closed forms), and 1 / 0.87 is 1.15.
pub(crate) fn may_last(far: f64) -> f64 {
    if far > 0.005 { f64::INFINITY } else if far > 0.001 { 1.25 } else { 1. }
}

/// Why the time of an edge that goes `up` or down is open, since its end is not in the capture, and how many times longer than what
/// was read it may be. It is not shorter, unless nobody knows how long it is.
pub(crate) fn unsettled(c: &Cycles, up: bool) -> Option<(f64, String)> {
    let (_, most) = c.going.filter(|g| g.0 == up)?;
    let longer = if most.is_finite() { format!("up to {:.0} % longer than what was read", 100. * (most - 1.)) } else { "another time than what was read".into() };
    Some((most, format!("The curve still goes {} where it ends, has just come to its last step, or has not come to rest, so the level it goes to is not known and the edge may take {longer}. Record it or run it until it stays at its level.", if up { "up" } else { "down" })))
}

/// The way through `middle.0` between two samples that are clearly on two sides of it, and the samples from 10 % to 90 %. The
/// curve may go through the middle more than once: the last time counts, as for the frequency, and the first is in its doubt.
fn crossing(x: &[f64], y: &[f64], (a, b): (usize, usize), up: bool, middle: (f64, f64), ends: (f64, f64)) -> (Cross, usize) {
    let sign = if up { 1. } else { -1. };
    let beyond = |k: usize, l: f64| (y[k] - l) * sign >= 0.;
    let line = |k: usize, l: f64| x[k - 1] + (x[k] - x[k - 1]) * ((l - y[k - 1]) / (y[k] - y[k - 1])).clamp(0., 1.);
    let last = |l: f64| (a + 1..=b).rev().find(|k| beyond(*k, l) && !beyond(*k - 1, l)).unwrap_or(b);
    let k = last(middle.0);
    let (before, after) = (middle.0 - sign * middle.1, middle.0 + sign * middle.1);
    let first = (a + 1..=b).find(|k| beyond(*k, before)).unwrap_or(b);
    let time = line(k, middle.0);
    let volts = (time - line(first, before)).max(line(last(after), after) - time).max(0.);
    let way = (ends.1 - ends.0) / 0.8;
    let doubt = volts + between_samples((y[k] - y[k - 1]).abs() / way, x[k] - x[k - 1]);
    // Two are enough to know, so nobody counts further than a few.
    let inside = |v: f64| v > ends.0 && v < ends.1;
    let before = y[..k].iter().rev().take(50).take_while(|v| inside(**v)).count();
    let after = y[k..].iter().take(50).take_while(|v| inside(**v)).count();
    (Cross { up, time, doubt, far: false }, before + after)
}

impl Cycles {
    /// How far the curve goes past the level that an edge brought it to, from sample `from` to sample `to`.
    #[allow(clippy::too_many_arguments)]
    fn peak(&mut self, x: &[f64], y: &[f64], (from, to): (usize, usize), high: bool, s: &Scale, on: usize, cut: bool) {
        let (base, top, room, span) = (s.base, s.top, s.room, s.top - s.base);
        let out = |v: f64| if high { v - top } else { base - v };
        let most = |a: usize, b: usize| (a..=b).fold((a, f64::NEG_INFINITY), |m, k| if out(y[k]) > m.1 { (k, out(y[k])) } else { m });
        let (k, far) = most(from, to);
        let value = 100. * far.max(0.) / span;
        // Of (peak - level) / (top - base), when the two levels are off: the near one is in both parts of it.
        let (near, other) = if high { (s.top_doubt, s.base_doubt) } else { (s.base_doubt, s.top_doubt) };
        let level = (100. * near + value * (near + other)) / span;
        // Two steps, since the peak and the level are both read; a gain that is off is in both parts of the ratio alike. The
        // top of a ring can lie between two samples: a ring is no faster than about 0.35 / its rise time (the rule for a
        // bandwidth), so with n samples on the edge it has (n + 1) / 0.35 samples a turn and the highest one is under its top by
        // at most 1 - cos(0.35 pi / (n + 1)), which is less than 0.61 / (n + 1)^2.
        let ring = if s.exact { 0. } else { value * 0.61 / ((on + 1) * (on + 1)) as f64 };
        let e = Each { value, doubt: 100. * room / span + level + ring, at: x[k], to: None };
        let p = if high { &mut self.over } else { &mut self.under };
        if on < 2 && !s.exact && p.blunt.is_none() {
            p.blunt = Some(x[from]);
        }
        // Still going up in the last tenth of what was seen: its top is not in the file.
        let late = to - (to - from) / 10;
        if cut && (to - from < 8 || late > from && most(late, to).1 > most(from, late - 1).1 + room + 0.005 * span) {
            p.tail = Some(e);
        } else {
            p.all.push(e);
        }
    }

    /// What a capture with an edge or two shows too little of, at its start and at its end. `first` is the last sample before the
    /// first edge, and `last` the one before the last edge and the first one after it.
    fn cut_short(&mut self, x: &[f64], y: &[f64], m: &Measured, (base, top): (f64, f64), first: usize, last: (usize, usize)) {
        let (n, span, (left, from)) = (y.len(), top - base, last);
        let (Some(rises), Some(up)) = (self.edges.first().map(|e| e.up), self.edges.last().map(|e| e.up)) else { return };
        // Read backwards, the curve still goes away from the first edge where the file begins, and it stays at no level there.
        let known = if rises { m.settled.0 } else { m.settled.1 };
        let back: Vec<f64> = y.iter().rev().copied().collect();
        if known.is_none() && still_going(&back, n - 1 - first, !rises, span) > 0.005 {
            self.begins = Some(rises);
        }
        let gap = super::levels(y).windows(2).map(|w| w[1] - w[0]).fold(f64::INFINITY, f64::min);
        let mut apart: Vec<f64> = y.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        apart.sort_by(f64::total_cmp);
        let noise = apart.get(apart.len() / 2).copied().unwrap_or(0.);
        let (end, start, sign) = if up { (top, base, 1.) } else { (base, top, -1.) };
        // The means of the last five tenths after the last edge lie at its level, but for a hundredth of the way, a step and noise.
        let after = &y[from..];
        let mean = |part: &[f64]| part.iter().sum::<f64>() / part.len() as f64;
        let tenths: Vec<f64> = after.rchunks((after.len() / 10).max(1)).take(5).map(mean).collect();
        let (low, high) = tenths.iter().fold((end, end), |(a, b), v| (a.min(*v), b.max(*v)));
        let room = 0.01 * span + gap + 2. * noise;
        self.moving = high - low > room;
        // A level that the curve was at before its last edge is in the file.
        if y[..=left].iter().any(|v| (end - v) * sign <= gap) {
            return;
        }
        let went = (0..=left).rev().find(|k| (y[*k] - start) * sign <= 0.1 * span).unwrap_or(0);
        // A ring that is cut can have its peak taken for its level. It has come back from it by the last tenth, or the file ends
        // sooner after the edge than the edge took.
        let back = (if up { high - tenths[0] } else { tenths[0] - low }) > room;
        let near = (from..n).find(|k| (y[*k] - start) * sign >= 0.9 * span).unwrap_or(n - 1);
        let short = x[n - 1] - x[near] < x[near] - x[went];
        // With steps over 1 / 400 of the way the slow end of an edge looks flat. So the curve has to stay on the highest step that it
        // comes to for at least half as long as it took to come there. Two samples that lie higher are noise.
        let mut out: Vec<f64> = after.iter().map(|v| v * sign).collect();
        out.sort_by(|a, b| b.total_cmp(a));
        let highest = out[2.min(out.len() - 1)];
        let came = (from..n).find(|k| y[*k] * sign >= highest - gap / 2.).unwrap_or(n - 1);
        let coarse = gap > span / 400. && x[n - 1] - x[came] < 0.5 * (x[came] - x[went]);
        if back || short || coarse {
            self.going = Some((up, f64::INFINITY));
        }
    }

    /// Those that go one way, and then the times from one to the next.
    fn turns(&self) -> Vec<&Cross> {
        let one = |up: bool| self.edges.iter().filter(|e| e.up == up).collect::<Vec<_>>();
        let (ups, downs) = (one(true), one(false));
        if ups.len() >= downs.len() { ups } else { downs }
    }
}

/// All values of one measurement.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Many {
    pub all: Vec<Each>,
    /// The doubt of the mean, where it is less than the mean of the doubts: a mean of periods is the time from the first edge
    /// to the last one over their number, and only those two are in it.
    pub mean_doubt: Option<f64>,
    /// Why nothing can pass here.
    pub open: Option<String>,
    /// With `open`: the values may read lower than they were, so one under a lower limit has not failed for sure.
    pub reads_low: bool,
    pub noun: &'static str,
}

/// Why an edge has no time that the capture begins on.
pub(super) const BEGINS: &str = "The capture begins on this edge, so the level that it comes from is not in the file and the edge may take longer. Record it from before the edge.";

const NO_EDGE: &str = "No complete edge found. An edge has to go from one level to the other and be well above the noise.";

/// What is said of a runt at this time.
pub(super) fn runt_words(at: f64) -> String {
    format!("At {} the curve goes past the middle and does not reach the other level (a runt)", text(at, "s"))
}

/// Why the cycles of a curve cannot be counted: it has a runt, or it stops repeating. None when they can.
pub(super) fn uncounted(c: &Cycles, longest: f64) -> Option<String> {
    c.runt.map(|at| format!("{}, so the cycles cannot be counted.", runt_words(at))).or_else(|| stopped(c, longest))
}

/// Why a curve does not repeat over the whole capture, when `longest` is its longest cycle.
fn stopped(c: &Cycles, longest: f64) -> Option<String> {
    let t = |v: f64| text(v, "s");
    let turns = c.turns();
    let (first, last) = (turns.first()?.time, turns.last()?.time);
    // The same room as for the frequency.
    if first - c.span.0 > 1.2 * longest {
        return Some(format!("The curve does not repeat before {}, and that takes longer than any cycle. To measure a part, name its time, such as: from 1 ms to 2 ms", t(first)));
    }
    (c.span.1 - last > 1.2 * longest).then(|| format!("The curve does not repeat after {}: nothing comes for {}, longer than any cycle. To measure a part, name its time, such as: from 1 ms to 2 ms", t(last), t(c.span.1 - last)))
}

/// The same for pulses and edges, which a curve can also have without a cycle: only one with three edges one way repeats. The end
/// of a calculated curve is where a person set it, and what comes after its last edge was worked out.
fn stops(c: &Cycles, exact: bool) -> Option<String> {
    let turns = c.turns();
    if exact || turns.len() < 3 {
        return None;
    }
    stopped(c, turns.windows(2).map(|p| p[1].time - p[0].time).fold(0., f64::max))
}

/// Why `edges`, the complete ones that go `up` or down, are not all that the curve has: it has a runt, or one that turned back
/// before it had gone from 10 % to 90 %. That one can be the slowest of all. The capture may cut its first and its last edge: the
/// first then goes on to its level, and the last came from one. Any other was seen whole and stalled.
/// A calculated curve can ring far after a step, and what does not come from below 10 % there is a part of the ringing.
pub(crate) fn unfinished(c: &Cycles, edges: &[Edge], up: bool, exact: bool) -> Option<String> {
    let runt = if exact { if up { c.runts.0 } else { c.runts.1 } } else { c.runt };
    if let Some(at) = runt {
        return Some(format!("{}. It is no complete edge, so nobody can say how long it takes.", runt_words(at)));
    }
    if let Some((_, why)) = unsettled(c, up).filter(|u| u.0.is_infinite()) {
        return Some(why);
    }
    if c.begins == Some(up) {
        return Some(BEGINS.into());
    }
    let slowest = edges.iter().map(|e| e.under).fold(0., f64::max);
    let last = c.edges.len().saturating_sub(1);
    let lost = c.edges.iter().enumerate().filter(|(_, e)| e.up == up).find(|(k, e)| {
        // They are in the order of their times.
        let i = edges.partition_point(|w| w.at <= e.time + e.doubt);
        let known = i > 0 && e.time - e.doubt <= edges[i - 1].at + edges[i - 1].time;
        let came = *k == 0 || c.edges[*k - 1].far;
        let cut = *k == 0 && e.far && e.time - c.span.0 <= 2. * slowest || *k == last && came && !e.far && c.span.1 - e.time <= 2. * slowest;
        !known && !cut && !(exact && e.far)
    });
    lost.map(|(_, e)| format!("The edge at {} does not go all of the way between 10 % and 90 %, so nobody can say how long it takes. To measure a part, name its time, such as: from 1 ms to 2 ms", text(e.time, "s")))
}

/// Every value of `w`. `dt` is the sample interval, `most` the upper limit, which a pulse can be over before it ends. A
/// calculated curve (`exact`) goes in a straight line between two points, so nothing hides between them.
pub(crate) fn gather(w: What, c: &Cycles, rises: &[Edge], dt: f64, most: Option<f64>, exact: bool) -> Result<Many, String> {
    if c.edges.is_empty() && rises.is_empty() && c.falls.is_empty() {
        return Err(NO_EDGE.into());
    }
    let mut m = Many { all: vec![], mean_doubt: None, open: None, reads_low: false, noun: "cycles" };
    match w {
        What::Frequency | What::Period => {
            let turns = c.turns();
            m.all = turns.windows(2).map(|p| Each { value: p[1].time - p[0].time, doubt: p[0].doubt + p[1].doubt, at: p[0].time, to: Some(p[1].time) }).collect();
            m.open = uncounted(c, m.all.iter().map(|e| e.value).fold(0., f64::max));
            if w == What::Period {
                m.mean_doubt = turns.first().zip(turns.last()).map(|(a, b)| (a.doubt + b.doubt) / m.all.len().max(1) as f64);
            } else {
                // 1 / (T - d) is further from 1 / T than 1 / (T + d).
                m.all.iter_mut().for_each(|e| *e = Each { value: 1. / e.value, doubt: if e.doubt < e.value { 1. / (e.value - e.doubt) - 1. / e.value } else { f64::INFINITY }, ..*e });
            }
        }
        What::Duty => {
            let up = c.turns().first().is_some_and(|e| e.up);
            let mut longest = 0f64;
            for p in c.edges.windows(3).filter(|p| p[0].up == up) {
                let (whole, first) = (p[2].time - p[0].time, p[1].time - p[0].time);
                let part = first / whole;
                longest = longest.max(whole);
                m.all.push(Each { value: 100. * if up { part } else { 1. - part }, doubt: 100. * (p[0].doubt + p[1].doubt + part * (p[0].doubt + p[2].doubt)) / whole, at: p[0].time, to: Some(p[2].time) });
            }
            m.open = uncounted(c, longest);
        }
        What::PositiveWidth | What::NegativeWidth => {
            let high = w == What::PositiveWidth;
            m.noun = "pulses";
            m.all = c.edges.windows(2).filter(|p| p[0].up == high).map(|p| Each { value: p[1].time - p[0].time, doubt: p[0].doubt + p[1].doubt, at: p[0].time, to: Some(p[1].time) }).collect();
            m.open = c.runt.map(|_| uncounted(c, f64::INFINITY).unwrap_or_default());
            // A pulse that the capture cuts, at its start or its end, is at least as long as what is seen of it.
            let parts = [c.edges.first().filter(|e| e.up != high).map(|e| (c.span.0, e.time)), c.edges.last().filter(|e| e.up == high).map(|e| (e.time, c.span.1))];
            if let Some((a, b)) = parts.into_iter().flatten().find(|(a, b)| most.is_some_and(|l| b - a > l)) {
                m.open.get_or_insert(format!("The pulse from {} to {} is cut by the end of the capture, and what is seen of it is over the limit already.", text(a, "s"), text(b, "s")));
            }
            m.open = m.open.or_else(|| stops(c, exact));
        }
        What::Rise | What::Fall => {
            m.noun = "edges";
            let edges: &[Edge] = if w == What::Rise { rises } else { &c.falls };
            // What a capture that ends a little early leaves open. When nobody knows how much that is, `unfinished` says so.
            let part = c.going.filter(|g| g.0 == (w == What::Rise) && g.1.is_finite()).map_or(0., |g| g.1 - 1.);
            m.all = edges.iter().filter(|e| exact || e.on >= 2).map(|e| Each { value: e.time, doubt: dt + part * e.time, at: e.at, to: Some(e.at + e.time) }).collect();
            if m.all.len() < edges.len() {
                m.open = Some(format!("{} of {} edges have fewer than two samples on them, so how long they take is not known. Capture them with a faster sample rate.", edges.len() - m.all.len(), edges.len()));
            }
            m.open = m.open.or_else(|| unfinished(c, edges, w == What::Rise, exact)).or_else(|| stops(c, exact));
        }
        What::Overshoot | What::Undershoot => {
            (m.noun, m.reads_low) = ("edges", true);
            if !c.levels {
                return Err("The curve does not stay at a low and at a high level, so there is no level to count from.".into());
            }
            let (p, runt) = if w == What::Overshoot { (&c.over, c.runts.0) } else { (&c.under, c.runts.1) };
            m.all = p.all.clone();
            if c.moving && runt.is_none() {
                return Err("The curve still moves after its last edge up to the end of the capture, so the level to count from is not known. Record it until it stays at its level.".into());
            }
            m.open = runt.map(|at| format!("{}, so there is no level that it could go past.", runt_words(at)));
            if let Some(at) = p.blunt {
                m.open.get_or_insert(format!("The edge at {} has fewer than two samples on it, so what the curve does right after it can lie between two samples. Capture it with a faster sample rate.", text(at, "s")));
            }
            let largest = m.all.iter().map(|e| e.value).fold(f64::NEG_INFINITY, f64::max);
            if let Some(t) = p.tail.filter(|t| t.value > largest.max(0.) + t.doubt || m.all.is_empty()) {
                m.all.push(t);
                m.open.get_or_insert("The capture ends before the curve has turned back after its last edge, so it may go further.".into());
            }
            m.open = m.open.or_else(|| stops(c, exact));
        }
        _ => return Err("This is one value of the whole capture and has no cycles.".into()),
    }
    if m.all.is_empty() {
        return Err(m.open.unwrap_or_else(|| format!("No complete one of these {} was found.", m.noun)));
    }
    Ok(m)
}

/// The same for a channel of a capture, or why there is none.
pub(super) fn many(w: What, r: &Row, f: &File, most: Option<f64>) -> Result<Many, String> {
    if r.measured.is_none() {
        return Err(r.why.clone());
    }
    if let Some(why) = untimed(w, f).or_else(|| clipped(w, r)) {
        return Err(why);
    }
    if r.unsure == ONE_STEP {
        return Err(format!("{ONE_STEP}, so there is no edge to measure."));
    }
    gather(w, &r.cycles, &r.rises, every(f), most, false)
}

/// Mean, lowest, highest and standard deviation of the values. The deviation is over n - 1 and needs two of them.
pub fn spread(all: &[f64]) -> Option<(f64, f64, f64, Option<f64>)> {
    let n = all.len();
    if n == 0 {
        return None;
    }
    let mean = all.iter().sum::<f64>() / n as f64;
    let (low, high) = all.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
    let square = all.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>();
    Some((mean, low, high, (n > 1).then(|| (square / (n - 1) as f64).sqrt())))
}

/// What the page says of all cycles of one channel: how many, their mean, lowest, highest and standard deviation. None when
/// they cannot be counted.
pub fn told(w: What, r: &Row, f: &File) -> Option<(usize, f64, f64, f64, Option<f64>)> {
    let m = many(w, r, f, None).ok().filter(|m| m.open.is_none())?;
    let v: Vec<f64> = m.all.iter().map(|e| e.value).collect();
    spread(&v).map(|(mean, low, high, dev)| (v.len(), mean, low, high, dev))
}

/// The one number that the table shows: the mean of the widths, the furthest of the overshoots.
pub(super) fn value(w: What, r: &Row, f: &File) -> Result<f64, String> {
    let m = many(w, r, f, None)?;
    if let Some(why) = m.open {
        return Err(why);
    }
    let v: Vec<f64> = m.all.iter().map(|e| e.value).collect();
    spread(&v).map(|s| if matches!(w, What::Overshoot | What::Undershoot) { s.2 } else { s.0 }).ok_or_else(|| NO_EDGE.into())
}

/// How far that number may be off: as far as the widths are on average, or as the overshoot that it is of.
pub(super) fn value_doubt(w: What, r: &Row, f: &File) -> f64 {
    let Ok(m) = many(w, r, f, None) else { return f64::INFINITY };
    if matches!(w, What::Overshoot | What::Undershoot) {
        return m.all.iter().max_by(|a, b| a.value.total_cmp(&b.value)).map_or(f64::INFINITY, |e| e.doubt);
    }
    m.all.iter().map(|e| e.doubt).sum::<f64>() / m.all.len() as f64
}

pub(super) fn judge(l: &Limit, w: What, stat: Stat, r: &Row, f: &File, rule: Rule) -> Judged {
    let m = match many(w, r, f, l.most) {
        Ok(m) => m,
        Err(why) => return Judged::open(why),
    };
    let mut said = answer(l, stat, &m, if f.timed && !f.assumed { every(f) } else { 0. }, rule);
    // As for the other measurements: a few samples show nothing of the time between them.
    let count = r.samples.len();
    if said.answer == Answer::Held && count < gaps::FEW {
        said.answer = Answer::NotChecked(format!("The capture has {count} samples, too few to show what {} did between them. It takes {} or more.", r.channel, gaps::FEW));
    }
    said
}

/// Holds many values against one limit. `dt` is the sample interval for the times that are said, 0 when there is no time.
pub(super) fn answer(l: &Limit, stat: Stat, m: &Many, dt: f64, rule: Rule) -> Judged {
    let n = m.all.len();
    let values: Vec<f64> = m.all.iter().map(|e| e.value).collect();
    let Some((mean, low, high, deviation)) = spread(&values) else { return Judged::open(NO_EDGE.into()) };
    let why = |doubt: f64| format!("The sample interval and the ADC step leave {} open.", text(doubt, &l.unit));
    let one = m.noun.strip_suffix('s').unwrap_or(m.noun);
    let of = if n == 1 { format!("1 {one}") } else { format!("{n} {}", m.noun) };
    match stat {
        Stat::Worst => {
            let rank = |a: &Answer| match a { Answer::Crossed => 0, Answer::NotChecked(_) => 1, Answer::Held => 2 };
            // Beside a limit on both sides the one that is nearest to one of them, or furthest beyond.
            let room = |v: f64| l.least.map_or(f64::INFINITY, |x| v - x).min(l.most.map_or(f64::INFINITY, |x| x - v));
            let held = m.all.iter().map(|e| (e, rule.hold(e.value, e.doubt, l.least, l.most, &why(e.doubt))));
            let Some((worst, answer)) = held.min_by(|a, b| rank(&a.1).cmp(&rank(&b.1)).then(room(a.0.value).total_cmp(&room(b.0.value)))) else {
                return Judged::open(NO_EDGE.into());
            };
            let place = if n == 1 { of } else if worst.value == high { format!("highest of {of}") } else if worst.value == low { format!("lowest of {of}") } else { format!("one of {of}") };
            // A time with as many digits as the samples have.
            let when = if dt > 0. { format!(", at {}", quarter_report::exact((worst.at / dt).round() * dt, "s")) } else { String::new() };
            let answer = match &m.open {
                // One that is beyond the limit was seen, and what was not seen does not change that.
                Some(why) if answer != Answer::Crossed || m.reads_low && l.most.is_none_or(|x| worst.value <= x) => Answer::NotChecked(why.clone()),
                _ => answer,
            };
            Judged::new(worst.value, format!("{}, {place}{when}", shown(worst.value, l)), answer, worst.doubt).at(std::iter::once(worst.at).chain(worst.to).collect())
        }
        Stat::Mean => {
            let doubt = m.mean_doubt.unwrap_or(m.all.iter().map(|e| e.doubt).sum::<f64>() / n as f64);
            let answer = m.open.clone().map_or_else(|| rule.hold(mean, doubt, l.least, l.most, &why(doubt)), Answer::NotChecked);
            Judged::new(mean, format!("{}, mean of {of}, {}", shown(mean, l), quarter_report::both(low, high, &l.unit)), answer, doubt)
        }
        Stat::Deviation => {
            let Some(v) = deviation else { return Judged::open(format!("Only {of} in this capture: a standard deviation needs at least {FEWEST}.")) };
            // The deviation is a length (of the values less their mean), so by the triangle inequality errors e of the values
            // move it by no more than their own length, sqrt(sum e^2 / (n - 1)).
            let doubt = (m.all.iter().map(|e| e.doubt * e.doubt).sum::<f64>() / (n - 1) as f64).sqrt();
            let answer = match &m.open {
                Some(why) => Answer::NotChecked(why.clone()),
                None if n < FEWEST => Answer::NotChecked(format!("Only {of} in this capture: a standard deviation needs at least {FEWEST}.")),
                None => rule.hold(v, doubt, l.least, l.most, &why(doubt)),
            };
            Judged::new(v, format!("{}, standard deviation of {of}, mean {}", shown(v, l), text(mean, &l.unit)), answer, doubt)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of 1 to 10 by hand: the mean is 5.5, the squares add up to 82.5, and sqrt(82.5 / 9) is 3.0276503540974917.
    #[test]
    fn the_spread_of_ten_numbers_is_that_of_the_hand() {
        let v: Vec<f64> = (1..=10).map(f64::from).collect();
        let (mean, low, high, dev) = spread(&v).unwrap();
        assert!(mean == 5.5 && low == 1. && high == 10. && (dev.unwrap() - 3.027_650_354_097_491_7).abs() < 1e-14, "{dev:?}");
        assert_eq!(spread(&[2.]).unwrap().3, None);
        assert_eq!(spread(&[]), None);
    }

    /// NumAcc1 of the reference sets of NIST for univariate statistics: 10000001, 10000003 and 10000002 have a certified mean
    /// of 10000002 and a standard deviation of 1. https://www.itl.nist.gov/div898/strd/univ/numacc1.html
    #[test]
    fn numacc1_of_nist_comes_out() {
        let (mean, _, _, dev) = spread(&[10_000_001., 10_000_003., 10_000_002.]).unwrap();
        assert_eq!((mean, dev), (10_000_002., Some(1.)));
    }

    #[test]
    fn the_long_list_of_names_is_one_sentence_in_a_message() {
        let all = super::super::known().iter().map(|k| k.name.to_lowercase()).collect::<Vec<_>>().join(", ");
        let s = shorter(&format!("The measurements are {all}"), MORE);
        assert!(s.contains("undershoot. Of what repeats") && !s.contains("rise time mean"), "{s}");
        assert!(shorter(&format!("{all}, value"), "").ends_with("undershoot, value"));
    }
}
