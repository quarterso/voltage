//! `voltage beside GOOD.csv THIS.csv`: a good capture laid under a second one, and where the two differ most and first. It judges
//! nothing: there is no limit in it, and no verdict of the bench changes.
//!
//! This capture keeps its own time, and the good one is moved onto it. There is one shift for the whole pair of files, never one
//! for each channel: a delay between two channels would be gone with that. The shift is part of every answer, because a rail that
//! is 1 ms late looks the same as the good one once its edge is moved over the other.
//!
//! The edge to line up on goes from under 35 % to over 65 % of the way between the two levels of the good one, the same volts
//! for both, so noise at the middle is no edge and 2.9 V in place of 3.3 V still has one. Its time is where the curve passes
//! 50 %, and the middle of those passes when noise takes it to and fro there.
//!
//! Two samples at the same moment say little on a steep edge: a few nanoseconds are the full swing. So each sample is compared
//! with the lowest and the highest that the other curve has within a small time around it ([`Laid::within`]), and how far it is
//! beyond them is the distance. That is done both ways, so a pulse that only the good one has is found too. A sample counts only
//! where the other curve covers all of that time, without a stretch that has no value.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use quarter_report::door::STOPPED;
use quarter_report::{exact, gaps, text};
use serde_json::{json, Value};

use crate::bench::{self, Bench, File, Row};
use crate::measure::{self, Measured};
use crate::scope;

pub const USAGE: &str = "usage: voltage beside GOOD.csv THIS.csv [--channel CH1] [--on EN] [--fall] [--as-triggered | --shift \"-1 ms\"] [--over \"50 mV\"] [--json]\n         lays a good capture under a second one and says where they differ most and where first, for each channel that both have. It judges nothing. THIS.csv keeps its time and GOOD.csv is moved, by one shift for all channels: onto the first rising edge (--fall: falling) of the first channel that has one in both, or of the channel named with --on; --as-triggered takes the times as they are in the files, and --shift moves GOOD.csv by a time that you type, later when it is positive. Only what is over a floor counts as a difference: 3 ADC steps, 6 times the noise of the good one, or 0.1 % of the peak to peak value, whichever is largest. Where a capture repeats with fewer than 50 samples in a period, noise cannot be told from the shape: it counts for a third of the peak to peak value of the good one at most. --over sets the floor, for a capture whose noise is slow, such as one with a bandwidth limit. Ringing with fewer than 20 samples in a period differs from the sampling alone, by up to 1.3 % of its amplitude at 20 samples and 30 % at 4. limits.txt is not read, so units and probe factors are those of the files; exit codes: 0 compared, 2 could not run, 5 something was not compared, or not lined up as asked";

/// How the good one is laid under this one.
#[derive(Debug, Clone, PartialEq)]
pub enum Lay {
    /// On the first edge of a channel. Without a name it is the first channel with such an edge in both files.
    Edge { on: Option<String>, fall: bool },
    /// By the times in the files.
    Times,
    /// The good one moved by so many seconds, later when it is positive.
    By(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct How {
    /// Only this channel. All that both files have when it is `None`. The channel to line up on does not follow from it.
    pub channel: Option<String>,
    pub lay: Lay,
    /// The floor that a person typed, with its plain unit. A channel in a different unit keeps the calculated one.
    pub over: Option<(f64, &'static str)>,
}

impl Default for How {
    fn default() -> How {
        How { channel: None, lay: Lay::Edge { on: None, fall: false }, over: None }
    }
}

/// The edge that the two were lined up on.
#[derive(Debug, Clone, PartialEq)]
pub struct On {
    pub channel: String,
    pub fall: bool,
    pub level: f64,
    pub unit: String,
    /// Its time in each file, by the file.
    pub here: f64,
    pub good: f64,
    /// How many such edges each file has.
    pub of: (usize, usize),
    /// The longest time for which noise takes one of the two to and fro at the level, 0 when it passes it once.
    pub spread: f64,
}

/// How the two lie on one time.
#[derive(Debug, Clone, PartialEq)]
pub struct Laid {
    /// What is added to the times of the good one, in seconds. This one is never moved.
    pub shift: f64,
    /// So far before and after a sample the other curve is looked at: two usual steps, or the time that a slow edge takes.
    pub within: f64,
    pub on: Option<On>,
    /// Why they are not lined up as asked. The times are those of the files then.
    pub not: Option<String>,
    /// The shift was typed.
    pub typed: bool,
    /// Channels that were tried first and have no edge to line up on, with the reason.
    pub passed: Vec<String>,
    /// The usual step of the finer one, for the digits of a time.
    step: f64,
    /// Two usual steps of the coarser one.
    steps: f64,
    /// Both files have the time 0, so it can be the moment at which each was triggered.
    zero: bool,
}

/// One place where the two differ. The time is that of this capture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub at: f64,
    /// A sample of the one, and the nearest value that the other has within [`Laid::within`]. The two are `apart` apart.
    pub here: f64,
    pub good: f64,
    pub apart: f64,
    /// Whether the sample is one of the good one. Else it is one of this.
    pub sample_of_good: bool,
}

/// A channel that was compared.
#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    pub channel: String,
    /// The rows in the two benches.
    pub good_row: usize,
    pub this_row: usize,
    pub unit: String,
    /// A distance up to this is no difference, and what it comes from.
    pub floor: f64,
    pub floor_is: &'static str,
    /// Where they differ most. `None` when nothing is over the floor.
    pub most: Option<Place>,
    /// The first moment over the floor.
    pub first: Option<f64>,
    /// How much of the compared time is over the floor, from 0 to 1.
    pub over: f64,
    /// The middle one of all differences, this minus good, when more than half of the time is over the floor and three quarters
    /// of the samples are over it to the same side as this one: the curve as a whole is higher or lower.
    pub middle: Option<f64>,
    /// The first and the last sample of this capture that was compared.
    pub span: (f64, f64),
    /// What was measured of each, in one line.
    pub here: String,
    pub good: String,
    /// What was not compared of it, each a sentence.
    pub open: Vec<String>,
    /// How much of the time of this capture was compared, from 0 to 1. A stretch without a value in either of the two does not
    /// count, and beside one in the good one the time within [`Laid::within`] does not either. The samples at the two
    /// ends that have too little beside them count as missing when they are over 1 % of it, but for the two at each end.
    pub compared: f64,
    /// Whether this capture and the good one reach the ADC full scale.
    pub clipped: (bool, bool),
}

/// The answer for one channel in parts, for a window: what a person reads first, what must not be missed, and the rest. Each is
/// made of the same facts as the full text of the command, see [`Beside::words`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Said {
    /// One short sentence. "No difference" says how much was compared when that is not all.
    pub answer: String,
    /// Anything that can change the answer, each a short sentence. The details have the reason.
    pub warnings: Vec<String>,
    pub details: Vec<String>,
}

/// The answer for two files.
#[derive(Debug, Clone, PartialEq)]
pub struct Beside {
    pub laid: Laid,
    pub pairs: Vec<Pair>,
    /// Channels that were not compared, and why.
    pub open: Vec<(String, String)>,
    /// What is different between the two files themselves.
    pub files: Vec<String>,
    /// Which of the two has a much longer sample interval than the other, and that interval.
    pub coarse: Option<(&'static str, f64)>,
}

/// One curve, with its times moved by `by`.
struct Side<'a> {
    t: &'a [f64],
    by: f64,
    y: &'a [f64],
    /// Whether nothing is known between a sample and the one before it: a cell without a number, or missing samples. True for
    /// the first sample.
    gap: Vec<bool>,
}

impl Side<'_> {
    fn at(&self, i: usize) -> f64 {
        self.t[i] + self.by
    }

    /// The straight line from sample `j - 1` to sample `j`.
    fn line(&self, j: usize, t: f64) -> f64 {
        let (a, b) = (self.at(j - 1), self.at(j));
        self.y[j - 1] + (self.y[j] - self.y[j - 1]) * ((t - a) / (b - a)).clamp(0., 1.)
    }

    /// How much time a sample stands for: half of the way to each neighbor.
    fn weight(&self, i: usize) -> f64 {
        let way = |j: usize| if j < self.y.len() && !self.gap[j] { (self.t[j] - self.t[j - 1]) / 2. } else { 0. };
        way(i) + way(i + 1)
    }

    /// The stretches in which nothing is known, in the moved time.
    fn lost(&self) -> Vec<(f64, f64)> {
        let mut out: Vec<(f64, f64)> = vec![];
        for i in (1..self.y.len()).filter(|i| self.gap[*i]) {
            let (from, to) = (self.at(i - 1), self.at(i));
            match out.last_mut() {
                Some(l) if l.1 == from => l.1 = to,
                _ => out.push((from, to)),
            }
        }
        out
    }
}

fn side(b: &Bench, row: usize) -> Side<'_> {
    let (f, y) = (&b.files[0], b.rows[row].samples.as_slice());
    let mut gap: Vec<bool> = (0..y.len()).map(|i| i == 0 || !y[i].is_finite() || !y[i - 1].is_finite()).collect();
    if f.missing.is_some() {
        for h in gaps::holes(&f.time) {
            let i = f.time.partition_point(|t| *t < h.to);
            if let Some(g) = gap.get_mut(i) {
                *g = true;
            }
        }
    }
    Side { t: &f.time, by: 0., y, gap }
}

/// Why nothing of a file can be compared.
pub fn usable(f: &File) -> Result<(), String> {
    let name = &f.name;
    if let Some(why) = &f.refused {
        return Err(format!("{name} was not read: {why}"));
    }
    if let Some(why) = &f.cut {
        return Err(format!("{name}: {why} Nothing was compared"));
    }
    if !f.timed {
        return Err(format!("{name} gives no times in seconds, so it cannot be laid beside a second capture. Export it with its time column"));
    }
    if f.assumed {
        return Err(format!("{name} gives no unit for its time. Name it in the heading, such as Time (s)"));
    }
    if let Some(why) = f.time_differs() {
        return Err(format!("{name}: {why}"));
    }
    match f.time.len() {
        n @ 0..=2 => Err(format!("{name} has {n} sample{}, too few to compare", if n == 1 { "" } else { "s" })),
        _ => Ok(()),
    }
}

/// Reads a capture as the bench does, measured, and refuses one that cannot be compared.
pub fn read(file: &Path, stop: &AtomicBool) -> Result<Bench, String> {
    let b = bench::read_one_with(file, stop)?;
    b.files.first().ok_or_else(|| format!("{} was not read", file.display())).and_then(usable)?;
    Ok(b)
}

/// The rows of a channel in both files, or why they are not compared.
fn pair(good: &Bench, this: &Bench, name: &str) -> Result<(usize, usize), String> {
    let row = |b: &Bench, who: &str| {
        let f = &b.files[0];
        match bench::named(&b.rows, f, 0, name).as_slice() {
            [k] => Ok(*k),
            [] if f.empty.iter().any(|e| bench::same_name(name, e)) => Err(format!("{who} has the column {name} without any value")),
            [] => Err(format!("{who} has no channel {name}. It has {}", b.rows.iter().map(|r| r.channel.as_str()).collect::<Vec<_>>().join(", "))),
            all => Err(format!("{who} has {} channels called {name}", all.len())),
        }
    };
    let (g, h) = (row(good, "the good one")?, row(this, "this capture")?);
    for (b, k, who) in [(good, g, "the good one"), (this, h, "this capture")] {
        if b.rows[k].unit.is_empty() {
            let why = scope::unit_differs(&b.files[0].notes, &b.rows[k].channel).map_or(String::new(), |w| format!(". {}", w.trim_end_matches('.')));
            return Err(format!("the unit of {name} is not known in {who}{why}"));
        }
    }
    let (a, b) = (&good.rows[g].unit, &this.rows[h].unit);
    if a != b {
        return Err(format!("{name} is in {a} on the good one and in {b} here"));
    }
    Ok((g, h))
}

/// Every channel that both files have, and those that only one has or that do not fit together.
fn shared(good: &Bench, this: &Bench) -> (Vec<(usize, usize)>, Vec<(String, String)>) {
    let (mut pairs, mut open): (Vec<(usize, usize)>, Vec<(String, String)>) = (vec![], vec![]);
    for (i, r) in good.rows.iter().enumerate() {
        match pair(good, this, &r.channel) {
            Ok((g, h)) if g == i && !pairs.iter().any(|p| p.1 == h) => pairs.push((g, h)),
            Ok(_) => open.push((r.channel.clone(), "it cannot be determined which channel of this capture goes with it".into())),
            Err(why) => open.push((r.channel.clone(), why)),
        }
    }
    // What only this capture has. The others have their reason already.
    for r in this.rows.iter().filter(|r| bench::named(&good.rows, &good.files[0], 0, &r.channel).is_empty()) {
        open.push((r.channel.clone(), pair(good, this, &r.channel).err().unwrap_or_default()));
    }
    (pairs, open)
}

/// The lowest and the highest value of a curve.
fn ends(y: &[f64]) -> (f64, f64) {
    y.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)))
}

/// The step of the converter, 0 when the curve does not show it. [`Row::step`] is worked out from the gaps between the values. In a
/// curve that is quiet at its levels, those are the few values on its edges, and three times that would hide a real difference. So
/// it counts only where the curve goes back and forth by one step, or has 32 of them. Where a curve has so few values that they may
/// be the last bit that flips, it is the least gap between two of them. A step of which the whole curve has fewer than 8, and
/// that is over a tenth of the largest value, is no step: those are the levels of a signal, such as a logic line with a glitch.
fn grain(r: &Row) -> f64 {
    let (low, high) = ends(&r.samples);
    let step = if r.step > 0. {
        if high - low >= 31.5 * r.step || flips(&r.samples, 1.5 * r.step) { r.step } else { 0. }
    } else if r.unsure == bench::ONE_STEP {
        let mut values: Vec<f64> = vec![];
        for v in r.samples.iter().filter(|v| v.is_finite()) {
            if values.len() < 64 && !values.contains(v) {
                values.push(*v);
            }
        }
        values.sort_by(f64::total_cmp);
        let least = values.windows(2).map(|w| w[1] - w[0]).fold(f64::INFINITY, f64::min);
        if least.is_finite() { least } else { 0. }
    } else {
        0.
    };
    if 8. * step > high - low && step > 0.1 * low.abs().max(high.abs()) { 0. } else { step }
}

/// Whether a curve goes up and down again, three times or more, by no more than this.
fn flips(y: &[f64], most: f64) -> bool {
    let mut all = y.iter().copied().filter(|v| v.is_finite());
    let Some(mut was) = all.next() else { return false };
    // The way it goes, and where it turned last.
    let (mut up, mut turn): (Option<bool>, Option<f64>) = (None, None);
    let mut found = 0;
    for v in all {
        if v == was {
            continue;
        }
        if up.is_some_and(|u| u != (v > was)) {
            found += usize::from(turn.is_some_and(|t| (t - was).abs() <= most));
            if found >= 3 {
                return true;
            }
            turn = Some(was);
        }
        up = Some(v > was);
        was = v;
    }
    false
}

fn middle(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.;
    }
    let k = v.len() / 2;
    *v.select_nth_unstable_by(k, f64::total_cmp).1
}

/// The noise of a curve as a standard deviation: the smallest of what its first, second and third differences give, so that a
/// slope is no noise. Of Gaussian noise the middle one of their absolute values is 0.6745 times √2, √6 and √20 of it.
fn noise(s: &Side) -> f64 {
    /// So many places of a long curve say it as well as all of them.
    const PLACES: usize = 200_000;
    let y = s.y;
    let every = (y.len() / PLACES).max(1);
    let (mut one, mut two, mut three) = (vec![], vec![], vec![]);
    for k in 0..y.len() / every {
        // Not always the same place in the period of a curve that repeats: 7919 is prime.
        let i = k * every + k.wrapping_mul(7919) % every;
        if i < 3 || s.gap[i] || s.gap[i - 1] || s.gap[i - 2] {
            continue;
        }
        let (a, b, c, d) = (y[i - 3], y[i - 2], y[i - 1], y[i]);
        one.push((d - c).abs());
        two.push((d - 2. * c + b).abs());
        three.push((d - 3. * c + 3. * b - a).abs());
    }
    let of = |v: &mut Vec<f64>, square: f64| middle(v) / (0.6745 * square.sqrt());
    of(&mut one, 2.).min(of(&mut two, 6.)).min(of(&mut three, 20.))
}

/// Whether a curve repeats with fewer than 50 samples in a period. What one sample of it differs from the next is then its
/// shape more than its noise.
fn coarse(m: Option<Measured>, s: &Side) -> bool {
    let span = s.t[s.t.len() - 1] - s.t[0];
    m.is_some_and(|m| m.periods >= 5 && m.frequency.is_some_and(|f| (s.y.len() as f64) < 50. * f * span))
}

/// The two levels of a curve that has edges. `None` for one that stays where it is: its noise goes up and down too.
fn levels(r: &Row, s: &Side) -> Option<(f64, f64)> {
    // One sample without a number is enough for the bench to measure nothing, and the levels are there all the same.
    let m: Measured = r.measured.or_else(|| {
        let (x, y): (Vec<f64>, Vec<f64>) = s.t.iter().zip(s.y).filter(|(_, v)| v.is_finite()).map(|(t, v)| (*t, *v)).unzip();
        measure::capture(&x, &y)
    })?;
    if m.settled == (None, None) && m.frequency.is_none() {
        return None;
    }
    let (low, high) = (m.settled.0.unwrap_or(m.min), m.settled.1.unwrap_or(m.max));
    // A clock of few samples in a period has edges, though each of its samples differs much from the next.
    (high - low > 0. && high - low >= 8. * grain(r) && (coarse(Some(m), s) || high - low >= 20. * noise(s))).then_some((low, high))
}

/// What a curve does between two levels.
struct Edges {
    /// Whether it is high where it is first clearly on one side.
    high: Option<bool>,
    /// The time of the first complete edge and how long noise takes it to and fro at the middle. The error is an edge with samples
    /// missing on it.
    first: Option<Result<(f64, f64), ()>>,
    of: usize,
}

fn edges(s: &Side, (low, level, high): (f64, f64, f64), fall: bool, jitter: f64) -> Edges {
    let mut out = Edges { high: None, first: None, of: 0 };
    let mut last: Option<(usize, bool)> = None;
    for (i, v) in s.y.iter().enumerate() {
        let now = if *v > high {
            true
        } else if *v < low {
            false
        } else {
            continue;
        };
        out.high.get_or_insert(now);
        if let Some((k, _)) = last.filter(|l| l.1 != now && now != fall) {
            out.of += 1;
            if out.first.is_none() {
                out.first = Some(if s.gap[k + 1..=i].contains(&true) { Err(()) } else { Ok(passes(s, k, i, level, fall, jitter)) });
            }
        }
        last = Some((i, now));
    }
    out
}

/// When a curve goes through a level from sample `k` to sample `i`, and for how long it goes to and fro there. Passes between
/// which it goes back by no more than `jitter` are one, taken in their middle: that is noise. A dip or a spike on the edge goes
/// back further. Then the passes nearest to the middle between `k` and `i` count, so that it moves no edge.
fn passes(s: &Side, k: usize, i: usize, level: f64, fall: bool, jitter: f64) -> (f64, f64) {
    let sign = if fall { -1. } else { 1. };
    // The first and the last pass of each run of them.
    let mut runs: Vec<(f64, f64)> = vec![];
    let mut open = false;
    for j in k + 1..=i {
        let (a, b) = ((s.y[j - 1] - level) * sign, (s.y[j] - level) * sign);
        open &= b >= -jitter;
        if a < 0. && b >= 0. {
            let at = s.at(j - 1) + (s.at(j) - s.at(j - 1)) * a / (a - b);
            match runs.last_mut().filter(|_| open) {
                Some(run) => run.1 = at,
                None => runs.push((at, at)),
            }
            open = true;
        }
    }
    let half = (s.at(k) + s.at(i)) / 2.;
    let far = |r: &(f64, f64)| ((r.0 + r.1) / 2. - half).abs();
    let (first, last) = runs.into_iter().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or((s.at(i), s.at(i)));
    ((first + last) / 2., last - first)
}

/// Both curves of one channel on the same edge, or why there is none.
fn line_up(good: &Bench, this: &Bench, (g, h): (usize, usize), fall: bool) -> Result<On, String> {
    let (gr, hr) = (&good.rows[g], &this.rows[h]);
    let name = &gr.channel;
    let (gs, hs) = (side(good, g), side(this, h));
    let Some((base, top)) = levels(gr, &gs) else { return Err(format!("the good one has no edge on {name}")) };
    let part = |p: f64| base + p * (top - base);
    let (low, level, high) = (part(0.35), part(0.5), part(0.65));
    // What a curve can go back at the level and still be on the same pass: its noise and its steps, and 2 % of the swing.
    let jitter = |r: &Row, s: &Side| (6. * noise(s) + grain(r)).max(0.02 * (top - base));
    let (a, b) = (edges(&gs, (low, level, high), fall, jitter(gr, &gs)), edges(&hs, (low, level, high), fall, jitter(hr, &hs)));
    let repeats = |r: &Row| r.measured.is_some_and(|m| m.frequency.is_some());
    if let (Some(x), Some(y)) = (a.high, b.high) {
        if x != y && !(repeats(gr) && repeats(hr)) {
            let word = |high: bool| if high { "high" } else { "low" };
            return Err(format!("this capture begins {} on {name} and the good one begins {}", word(y), word(x)));
        }
    }
    let way = if fall { "falling" } else { "rising" };
    let one = |e: &Edges, who: &str, none: String| match e.first {
        None => Err(none),
        Some(Err(())) => Err(format!("samples are missing on the first {way} edge of {name} {who}, so its time is not known")),
        Some(Ok(x)) => Ok(x),
    };
    let (gt, gw) = one(&a, "on the good one", format!("the good one has no complete {way} edge on {name}"))?;
    let (from, to) = if fall { (high, low) } else { (low, high) };
    let words = |v: f64, beyond: bool| format!("{} {}", if beyond { "over" } else { "under" }, text(v, &gr.unit));
    let (ht, hw) = one(&b, "here", format!("{name} does not go from {} to {} here", words(from, fall), words(to, !fall)))?;
    Ok(On { channel: name.clone(), fall, level, unit: gr.unit.clone(), here: ht, good: gt, of: (b.of, a.of), spread: gw.max(hw) })
}

/// So many samples are compared between two looks at the stop flag.
const LOOK: usize = 1 << 16;

/// How far each sample of `a` is beyond the lowest and the highest of `b` within `w` around it: above 0 over the highest, below 0
/// under the lowest, 0 between them. No number where `b` does not cover all of that time. Every sample of `b` is taken up and put
/// down once, so two long captures take no longer than reading them.
fn way(a: &Side, b: &Side, w: f64, stop: &AtomicBool) -> Result<Vec<f64>, String> {
    let m = b.y.len();
    let mut out = vec![f64::NAN; a.y.len()];
    // The first sample of `b` inside, the first after it, and the last gap before that one.
    let (mut p, mut q, mut gap) = (0, 0, 0);
    let (mut low, mut high): (VecDeque<usize>, VecDeque<usize>) = (VecDeque::new(), VecDeque::new());
    for (i, v) in a.y.iter().enumerate() {
        if i % LOOK == 0 && stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        let (from, to) = (a.at(i) - w, a.at(i) + w);
        while q < m && b.at(q) < to {
            let y = b.y[q];
            if y.is_finite() {
                while low.back().is_some_and(|k| b.y[*k] >= y) {
                    low.pop_back();
                }
                low.push_back(q);
                while high.back().is_some_and(|k| b.y[*k] <= y) {
                    high.pop_back();
                }
                high.push_back(q);
            }
            q += 1;
            if q < m && b.gap[q] {
                gap = q;
            }
        }
        while p < m && b.at(p) <= from {
            p += 1;
        }
        while low.front().is_some_and(|k| *k < p) {
            low.pop_front();
        }
        while high.front().is_some_and(|k| *k < p) {
            high.pop_front();
        }
        if !v.is_finite() || p == 0 || q >= m || gap >= p {
            continue;
        }
        let ends = (b.line(p, from), b.line(q, to));
        let least = low.front().map_or(f64::INFINITY, |k| b.y[*k]).min(ends.0).min(ends.1);
        let most = high.front().map_or(f64::NEG_INFINITY, |k| b.y[*k]).max(ends.0).max(ends.1);
        out[i] = if *v < least { v - least } else if *v > most { v - most } else { 0. };
    }
    Ok(out)
}

/// What the curves and their rows say of the smallest difference that counts. The noise is that of the good one only: more noise
/// on this capture is a difference. Of a curve with few samples in a period, noise cannot be told from the shape, so it counts
/// for a third of the good one's peak to peak value at most.
fn floor(good: (&Row, &Side), this: (&Row, &Side)) -> (f64, &'static str) {
    let (g, h) = (ends(good.1.y), ends(this.1.y));
    let largest = [g.0, g.1, h.0, h.1].iter().fold(0f64, |m, v| m.max(v.abs()));
    let mut loud = (6. * noise(good.1), "6 times the noise of the good one");
    // Of a clock with few samples in a period this would be more than the whole clock, and a dead line would be no difference.
    let third = (g.1 - g.0) / 3.;
    if coarse(good.0.measured, good.1) && loud.0 > third {
        loud = (third, "a third of the peak to peak value of the good one");
    }
    // The same clock sampled at other places of its period, when the good one by chance has few values.
    if coarse(this.0.measured, this.1) {
        let shape = (6. * noise(this.1)).min(third);
        if shape > loud.0 {
            loud = (shape, "the shape of this one, with few samples in a period");
        }
    }
    let all = [
        (3. * grain(good.0).max(grain(this.0)), "3 ADC steps"),
        loud,
        (1e-3 * (g.1 - g.0).max(h.1 - h.0), "0.1 % of the peak to peak value"),
        (1e-9 * largest, "the last digit of the values"),
    ];
    let best = all.into_iter().fold((0., ""), |m, x| if x.0 > m.0 { x } else { m });
    if best.0 > 0. { best } else { (1e-9, "the last digit of the values") }
}

fn compare_pair(good: &Bench, this: &Bench, (g, h): (usize, usize), laid: &Laid, over: Option<(f64, &'static str)>, stop: &AtomicBool) -> Result<Result<Pair, String>, String> {
    let (gr, hr) = (&good.rows[g], &this.rows[h]);
    let (mut gs, hs) = (side(good, g), side(this, h));
    let (mut fl, mut floor_is) = floor((gr, &gs), (hr, &hs));
    if let Some((v, _)) = over.filter(|o| o.1 == gr.unit) {
        (fl, floor_is) = (v, "as typed");
    }
    gs.by = laid.shift;
    let w = laid.within;
    let (here, there) = ((hs.at(0), hs.at(hs.y.len() - 1)), (gs.at(0), gs.at(gs.y.len() - 1)));
    let (from, to) = (here.0.max(there.0), here.1.min(there.1));
    if to <= from {
        return Ok(Err("the two have no time in common. Line them up on an edge, or type a shift".into()));
    }
    let ways = [(false, &hs, way(&hs, &gs, w, stop)?), (true, &gs, way(&gs, &hs, w, stop)?)];
    let compared = &ways[0].2;
    let Some((first_at, last_at)) = compared.iter().position(|d| d.is_finite()).zip(compared.iter().rposition(|d| d.is_finite())) else {
        return Ok(Err(format!("no sample has {} of the good one on both sides without a gap, and the two have {} in common", text(w, "s"), text(to - from, "s"))));
    };
    // How much of the time is over the floor: by the samples of the one or of the other, whichever finds more.
    let part = |s: &Side, d: &[f64]| {
        let (over, all) = d.iter().enumerate().filter(|(_, d)| d.is_finite()).fold((0., 0.), |(o, a), (i, d)| {
            let t = s.weight(i);
            (if d.abs() > fl { o + t } else { o }, a + t)
        });
        if all > 0. { over / all } else { 0. }
    };
    let share = ways.iter().map(|(_, s, d)| part(s, d)).fold(0., f64::max);
    let largest = ways.iter().flat_map(|x| &x.2).filter(|d| d.is_finite()).fold(0f64, |m, d| m.max(d.abs()));
    // The earliest place within one floor of the largest distance, and within a twentieth of it when the floor is more, so that
    // noise does not choose among the cycles of a clock. From there the furthest of that stretch.
    let near = largest - fl.min(largest / 20.);
    let mut most: Option<(f64, Place)> = None;
    let mut first: Option<f64> = None;
    for (of_good, s, d) in &ways {
        if let Some(i) = d.iter().position(|d| d.abs() > fl) {
            first = Some(first.map_or(s.at(i), |f: f64| f.min(s.at(i))));
        }
        let Some(k) = d.iter().position(|d| d.abs() > fl && d.abs() >= near) else { continue };
        if most.is_some_and(|m| m.0 <= s.at(k)) {
            continue;
        }
        let mut best = k;
        for i in (k..d.len()).take_while(|i| d[*i].abs() >= near) {
            if d[i].abs() > d[best].abs() {
                best = i;
            }
        }
        let (sample, other) = (s.y[best], s.y[best] - d[best]);
        let (here, good) = if *of_good { (other, sample) } else { (sample, other) };
        most = Some((s.at(k), Place { at: s.at(best), here, good, apart: d[best].abs(), sample_of_good: *of_good }));
    }
    let half = share > 0.5;
    let lower = if half {
        let mut all = vec![];
        let mut j = 0;
        for (i, _) in compared.iter().enumerate().filter(|(_, d)| d.is_finite()) {
            let t = hs.at(i);
            while j < gs.y.len() && gs.at(j) < t {
                j += 1;
            }
            if (1..gs.y.len()).contains(&j) {
                all.push(hs.y[i] - gs.line(j, t));
            }
        }
        // Half the time over and half under is no curve that is higher.
        Some(middle(&mut all)).filter(|m| m.abs() > fl && 4 * all.iter().filter(|d| **d * m.signum() > fl).count() >= 3 * all.len())
    } else {
        None
    };
    let mut open = vec![];
    let when = |t: f64| fine(t, tenth(laid.step), "s");
    let short = there.0 > here.0 + w || there.1 < here.1 - w;
    if short {
        open.push(format!("the good one covers this capture from {} to {} only, {} of it", when(from), when(to), percent((to - from) / (here.1 - here.0))));
    }
    // What was not compared of the time that both cover: the stretches of this one without a value, and those of the good one
    // with the time around them, as no sample of this one is compared there, see `way`.
    let mut nothing: Vec<(f64, f64)> = vec![];
    for (s, who, around) in [(&hs, "this capture", 0.), (&gs, "the good one", w)] {
        let lost: Vec<(f64, f64)> = s.lost().into_iter().filter(|l| l.1 > from && l.0 < to).collect();
        nothing.extend(lost.iter().map(|l| ((l.0 - around).max(from), (l.1 + around).min(to))));
        if let Some(l) = lost.first() {
            let more = if lost.len() > 1 { format!(", the first of {} such stretches", lost.len()) } else { String::new() };
            open.push(format!("{who} has no value from {} to {}{more}. The largest difference may be there", when(l.0), when(l.1)));
        }
    }
    // A sample needs [`Laid::within`] of the good one on both sides. Beside a much slower file, that leaves out most of a short capture.
    // The two samples at each end that every comparison leaves out are not said.
    let (starts, stops) = (hs.at(first_at), hs.at(last_at));
    if (starts - from).max(0.) + (to - stops).max(0.) - 4. * laid.step > 0.01 * (here.1 - here.0) {
        nothing.extend([(from, starts), (stops, to)]);
        open.push(format!("only the samples from {} to {} could be compared, as each needs {} of the good one on both sides. The largest difference may be outside of that", when(starts), when(stops), text(w, "s")));
    }
    for (r, who) in [(hr, "this capture"), (gr, "the good one")] {
        if r.ends.0 || r.ends.1 {
            open.push(format!("{who} reaches the ADC full scale, so it may be clipped. Anything beyond that is not in the file, and the difference there can be larger"));
        }
    }
    let covered = if short { to - from } else { here.1 - here.0 };
    let compared = (covered - together(nothing)) / (here.1 - here.0);
    Ok(Ok(Pair {
        channel: hr.channel.clone(),
        good_row: g,
        this_row: h,
        unit: gr.unit.clone(),
        floor: fl,
        floor_is,
        most: most.map(|m| m.1),
        first,
        over: share,
        middle: lower,
        span: (hs.at(first_at), hs.at(last_at)),
        here: facts(hr),
        good: facts(gr),
        open,
        compared,
        clipped: (hr.ends.0 || hr.ends.1, gr.ends.0 || gr.ends.1),
    }))
}

/// How long these stretches are together. Where two of them overlap, the time counts once.
fn together(mut all: Vec<(f64, f64)>) -> f64 {
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut sum, mut end) = (0., f64::NEG_INFINITY);
    for (from, to) in all {
        sum += (to - from.max(end)).max(0.);
        end = end.max(to);
    }
    sum
}

/// A part of the whole in percent. It is asked for only when it is not all of it, so it never reads as 100 %.
fn percent(part: f64) -> String {
    text((100. * part).min(99.9), "%")
}

/// What was measured of a curve, in one line: no judgement, only what a person looks at first when two curves differ.
fn facts(r: &Row) -> String {
    let Some(m) = &r.measured else { return format!("not measured. {}", r.why.trim_end_matches('.')) };
    let level = |v: f64| text(measure::shown_level(v, m.min, m.max), &r.unit);
    let mut out = match m.settled {
        (Some(a), Some(b)) => vec![format!("low level {}", level(a)), format!("high level {}", level(b))],
        _ => vec![format!("min {}", level(m.min)), format!("max {}", level(m.max))],
    };
    // Noise has rises too, and those are none.
    if !r.rises.is_empty() {
        out.extend(m.frequency.map(|f| format!("frequency {}", digits(f, 4, "Hz"))));
        out.extend(m.duty.map(|d| format!("duty cycle {}", text(100. * d, "%"))));
        out.extend(match (bench::rise_under(m), m.rise) {
            (Some(t), _) => Some(format!("first rise time under {}", text(t, "s"))),
            (None, t) => t.map(|t| format!("first rise time {}", text(t, "s"))),
        });
    }
    out.join(", ")
}

/// A number rounded to a power of ten.
fn rounded(v: f64, grid: f64) -> f64 {
    (v / grid).round() * grid
}

/// A number with as many digits as this power of ten needs. A time of day in seconds has more than nine: then without a prefix.
fn fine(v: f64, grid: f64, unit: &str) -> String {
    let v = rounded(v, grid);
    if v.abs() < 1e9 * grid || !v.is_finite() {
        return exact(v, unit);
    }
    let places = (-grid.log10().round()).clamp(0., 15.) as usize;
    let t = format!("{v:.places$}");
    let t = if t.contains('.') { t.trim_end_matches('0').trim_end_matches('.') } else { &t };
    format!("{t} {unit}")
}

/// The power of ten that is `n` digits below the first digit of this number.
fn below(v: f64, n: i32) -> f64 {
    if v > 0. && v.is_finite() { 10f64.powi(v.log10().floor() as i32 - n) } else { 1e-12 }
}

/// A tenth of a step, or less: a time between two samples is not known better.
fn tenth(step: f64) -> f64 {
    below(step, 1)
}

/// A number with so many digits, and without zeros at its end beyond three: 99.5 kHz beside 100 kHz.
fn digits(v: f64, n: i32, unit: &str) -> String {
    fine(v, below(v.abs(), n - 1), unit)
}

impl Laid {
    /// "moved 1.00 ms later", of the good one.
    pub fn moved(&self) -> String {
        if self.shift == 0. {
            return "not moved".into();
        }
        format!("moved {} {}", self.time(self.shift.abs()), if self.shift > 0. { "later" } else { "earlier" })
    }

    /// An amount of time. One that is less than a step has three digits.
    fn time(&self, t: f64) -> String {
        if t < self.step { text(t, "s") } else { fine(t, tenth(self.step), "s") }
    }

    /// How the two were laid on one time. The shift is always in it.
    pub fn words(&self) -> String {
        if let Some(why) = &self.not {
            return format!("Not lined up: {why}. The times are those in the files.");
        }
        let Some(on) = &self.on else {
            return if self.typed { format!("The good one was {}, as typed.", self.moved()) } else { "By the times in the files: the good one was not moved.".into() };
        };
        let mut out = format!("Lined up on the first {} edge of {} at {}: the good one was {}.", if on.fall { "falling" } else { "rising" }, on.channel, text(on.level, &on.unit), self.moved());
        if self.zero && self.shift.abs() > self.steps {
            out += &format!(" By the times in the files this edge is {} {} here.", self.time(self.shift.abs()), if self.shift > 0. { "later" } else { "earlier" });
        }
        if on.of.0 > 1 || on.of.1 > 1 {
            out += &format!(" It is the first of {} such edges here, and of {} on the good one.", on.of.0, on.of.1);
        }
        if self.within > self.steps {
            out += &format!(" The edge is slow, so times are known to {} only.", text(self.within, "s"));
        }
        out
    }
}

impl Pair {
    /// The time where they differ most, the two values there, and how far apart those are. Rounded first, so that the two values
    /// are as far apart as the third number says.
    fn numbers(&self, laid: &Laid) -> Option<[String; 4]> {
        let p = self.most.as_ref()?;
        let grid = below(p.apart, 2);
        let (here, good) = (rounded(p.here, grid), rounded(p.good, grid));
        let value = |v: f64| fine(v, grid, &self.unit);
        Some([fine(p.at, tenth(laid.step), "s"), value(here), value(good), value((here - good).abs())])
    }

    /// Where the two differ most, or that they do not. "No difference" is never said without the shift.
    pub fn main(&self, laid: &Laid) -> String {
        let floor = text(self.floor, &self.unit);
        let Some((p, [at, here, good, apart])) = self.most.as_ref().zip(self.numbers(laid)) else {
            return if laid.not.is_some() { format!("By the times in the files there is no difference over {floor} in the time that both cover, with the good one not moved.") } else { format!("No difference over {floor} in the time that both cover, with the good one {}.", laid.moved()) };
        };
        let within = text(laid.within, "s");
        let both = if p.sample_of_good {
            format!("{here} or {} here within {within}, {good} on the good one", p.bound())
        } else {
            format!("{here} here, {good} or {} on the good one within {within}", p.bound())
        };
        let start = if laid.not.is_some() { "By the times in the files it differs most" } else { "Differs most" };
        format!("{start} at {at}: {both}. That is {apart} apart.")
    }

    /// [`Pair::main`] in one short sentence. How the two were lined up is not in it, see [`Beside::said`].
    fn answer(&self, laid: &Laid) -> String {
        if let Some([at, here, good, apart]) = self.numbers(laid) {
            return format!("Differs most at {at}: {here} here, {good} on the good one, {apart} apart.");
        }
        let floor = text(self.floor, &self.unit);
        if self.compared < 1. { format!("No difference over {floor} in the {} that was compared.", percent(self.compared)) } else { format!("No difference over {floor}.") }
    }

    /// How much of the time is over the floor. Empty when nothing is.
    pub fn share(&self) -> String {
        self.shared("It")
    }

    fn shared(&self, what: &str) -> String {
        if self.most.is_none() {
            return String::new();
        }
        let mut out = format!("{what} is over {} for {} of the time.", text(self.floor, &self.unit), text(100. * self.over, "%"));
        if let Some(m) = self.middle {
            out += &format!(" In the middle this curve is {} {}.", text(m.abs(), &self.unit), if m > 0. { "higher" } else { "lower" });
        }
        out
    }

    /// All that a person has to know of this channel, in one line of text, for the JSON. A window has it in parts, see
    /// [`Beside::said`].
    pub fn sentence(&self, laid: &Laid) -> String {
        let main = self.main(laid);
        // What is not lined up as asked says so first.
        let mut all = if laid.not.is_some() { vec![laid.words(), main] } else { vec![main, laid.words()] };
        all.push(self.share());
        all.extend(self.open.iter().map(|o| format!("Not all was compared: {o}.")));
        all.retain(|s| !s.is_empty());
        all.join(" ")
    }
}

impl Place {
    /// The value of the curve that this is no sample of is the nearest one of a short time. The rest of that time it has more, or
    /// less.
    fn bound(&self) -> &'static str {
        let (sample, other) = if self.sample_of_good { (self.good, self.here) } else { (self.here, self.good) };
        if other > sample { "more" } else { "less" }
    }
}

impl Beside {
    /// The answer for one of its channels in parts.
    pub fn said(&self, p: &Pair) -> Said {
        let laid = &self.laid;
        let mut warnings = vec![];
        if laid.not.is_some() {
            warnings.push("Not lined up: the times are those in the files.".to_string());
        }
        // A rail that is late looks the same as the good one once it is moved. Two samples are no difference in time.
        if p.most.is_none() && laid.shift.abs() > laid.steps {
            warnings.push(format!("The good one was {}.", laid.moved()));
        }
        if p.compared < 1. {
            warnings.push(format!("Only {} of this capture was compared.", percent(p.compared)));
        }
        for (_, who) in [(p.clipped.0, "This capture"), (p.clipped.1, "The good one")].iter().filter(|c| c.0) {
            warnings.push(format!("{who} may be clipped, so the difference can be larger."));
        }
        if let Some((who, step)) = self.coarse {
            warnings.push(format!("{who} has a sample only every {}.", text(step, "s")));
        }
        let mut details = vec![];
        if let Some((m, [_, here, good, _])) = p.most.as_ref().zip(p.numbers(laid)) {
            let (who, value) = if m.sample_of_good { ("this capture", here) } else { ("the good one", good) };
            details.push(format!("Within {} of that moment, {who} is at {value} or {}.", text(laid.within, "s"), m.bound()));
            details.push(p.shared("The difference"));
        }
        details.push(laid.words());
        details.extend(p.open.iter().map(|o| format!("Not all was compared: {o}.")));
        details.extend(self.coarse.map(slow));
        details.push(format!("Here: {}.", p.here));
        details.push(format!("On the good one: {}.", p.good));
        Said { answer: p.answer(laid), warnings, details }
    }

    /// 0 compared, 5 something was not, or the two are not lined up as asked. A difference is no failure.
    pub fn exit(&self) -> i32 {
        if self.laid.not.is_some() || self.pairs.is_empty() || !self.open.is_empty() || self.pairs.iter().any(|p| !p.open.is_empty()) { 5 } else { 0 }
    }

    /// The answer as the command prints it.
    pub fn words(&self) -> String {
        let mut out = format!("{}\n", self.laid.words());
        self.laid.passed.iter().for_each(|p| out += &format!("Not used to line up: {p}.\n"));
        self.files.iter().for_each(|f| out += &format!("{f}\n"));
        for p in &self.pairs {
            out += &format!("\n{}\n  {}\n", p.channel, p.main(&self.laid));
            if p.most.is_some() {
                out += &format!("  {}\n", p.share());
            }
            if let Some(t) = p.first {
                out += &format!("  First difference at {}.\n", fine(t, tenth(self.laid.step), "s"));
            }
            out += &format!("  Floor: {}, {}.\n  Here: {}.\n  On the good one: {}.\n", text(p.floor, &p.unit), p.floor_is, p.here, p.good);
            p.open.iter().for_each(|o| out += &format!("  [not compared] {o}.\n"));
        }
        if !self.open.is_empty() {
            out += "\n";
        }
        self.open.iter().for_each(|(c, why)| out += &format!("[not compared] {c}: {why}.\n"));
        out
    }

    pub fn json(&self) -> Value {
        let l = &self.laid;
        json!({
            "exit_code": self.exit(),
            "lined_up": {
                "shift_s": l.shift,
                "within_s": l.within,
                "on": l.on.as_ref().map(|o| json!({"channel": o.channel, "edge": if o.fall { "falling" } else { "rising" }, "level": o.level, "unit": o.unit, "here_s": o.here, "good_s": o.good, "edges_here": o.of.0, "edges_good": o.of.1, "spread_s": o.spread})),
                "not_lined_up": l.not,
                "not_used": l.passed,
                "words": l.words(),
            },
            "files": self.files,
            "channels": self.pairs.iter().map(|p| json!({
                "channel": p.channel,
                "unit": p.unit,
                "floor": p.floor,
                "floor_is": p.floor_is,
                "differs_most": p.most.map(|m| json!({"at_s": m.at, "here": m.here, "good": m.good, "apart": m.apart, "sample_of": if m.sample_of_good { "good" } else { "this" }})),
                "first_difference_s": p.first,
                "part_over_floor": p.over,
                "middle_difference": p.middle,
                "compared_from_s": p.span.0,
                "compared_to_s": p.span.1,
                "here": p.here,
                "good": p.good,
                "words": p.sentence(l),
                "not_compared": p.open,
            })).collect::<Vec<_>>(),
            "not_compared": self.open.iter().map(|(c, why)| json!({"channel": c, "why": why})).collect::<Vec<_>>(),
        })
    }
}

/// Lays the good capture under this one. Each bench holds one file, as [`read`] gives it. The error is a reason why nothing can
/// be compared at all; what a single channel lacks is in the answer.
pub fn compare(good: &Bench, this: &Bench, how: &How, stop: &AtomicBool) -> Result<Beside, String> {
    let one = |b: &Bench| b.files.first().ok_or_else(|| "there is no capture to compare".to_string()).and_then(usable);
    one(good)?;
    one(this)?;
    let (g, h) = (&good.files[0], &this.files[0]);
    let step = |f: &File| gaps::usual_step(&f.time).ok_or_else(|| format!("{}: its time stands still", f.name));
    let (gd, hd) = (step(g)?, step(h)?);
    let (all, mut open) = shared(good, this);
    let mut asked = all.clone();
    if let Some(name) = &how.channel {
        let here = |b: &Bench| !bench::named(&b.rows, &b.files[0], 0, name).is_empty();
        if !here(good) && !here(this) {
            return Err(format!("neither capture has a channel {name}"));
        }
        (asked, open) = match pair(good, this, name) {
            Ok(p) => (vec![p], vec![]),
            Err(why) => (vec![], vec![(name.clone(), why)]),
        };
    }
    if let Some((_, u)) = how.over.filter(|o| !asked.is_empty() && !asked.iter().any(|p| good.rows[p.0].unit == o.1)) {
        return Err(format!("no channel that both captures have is in {u}, which --over is in"));
    }
    let ends = |f: &File| (f.time[0], f.time[f.time.len() - 1]);
    let zero = [ends(g), ends(h)].iter().all(|(a, b)| *a <= 0. && *b >= 0.);
    let steps = 2. * gd.max(hd);
    let mut laid = Laid { shift: 0., within: steps, on: None, not: None, typed: false, passed: vec![], step: gd.min(hd), steps, zero };
    match &how.lay {
        Lay::Times => {}
        Lay::By(t) => (laid.shift, laid.typed) = (*t, true),
        Lay::Edge { on, fall } => {
            let named = on.as_ref().map(|name| pair(good, this, name));
            let tried = match named {
                Some(Ok(p)) => vec![p],
                Some(Err(why)) => {
                    laid.not = Some(why);
                    vec![]
                }
                None => all,
            };
            for p in tried {
                if stop.load(Ordering::Relaxed) {
                    return Err(STOPPED.into());
                }
                match line_up(good, this, p, *fall) {
                    Ok(o) => {
                        laid.on = Some(o);
                        break;
                    }
                    Err(why) => laid.passed.push(why),
                }
            }
            match &laid.on {
                Some(o) => (laid.shift, laid.within) = (o.here - o.good, steps.max(o.spread)),
                None if laid.not.is_none() => {
                    let why = std::mem::take(&mut laid.passed);
                    laid.not = Some(if why.is_empty() { "no channel can be compared".into() } else { why.join("; ") });
                }
                None => {}
            }
        }
    }
    let mut pairs = vec![];
    for p in asked {
        match compare_pair(good, this, p, &laid, how.over, stop)? {
            Ok(x) => pairs.push(x),
            Err(why) => open.push((this.rows[p.1].channel.clone(), why)),
        }
    }
    let about = |who: &str, f: &File, d: f64| format!("{who}: {} samples, one every {}, from {} to {}.", f.time.len(), text(d, "s"), fine(f.time[0], tenth(d), "s"), fine(f.time[f.time.len() - 1], tenth(d), "s"));
    let mut files = vec![about("This capture", h, hd), about("The good one", g, gd)];
    let coarse = if hd > 3. * gd { Some(("This capture", hd)) } else if gd > 3. * hd { Some(("The good one", gd)) } else { None };
    files.extend(coarse.map(slow));
    Ok(Beside { laid, pairs, open, files, coarse })
}

/// What a file with a much longer sample interval cannot show.
fn slow((who, step): (&'static str, f64)) -> String {
    format!("{who} has a sample every {}. What is shorter than {} cannot be seen in it.", text(step, "s"), text(2. * step, "s"))
}

/// "50 mV" as an amount above 0 in its plain unit.
pub fn amount(typed: &str) -> Option<(f64, &'static str)> {
    let t = typed.trim();
    let end = (1..=t.len()).rev().filter(|i| t.is_char_boundary(*i)).find(|i| t[..*i].trim().parse::<f64>().is_ok())?;
    let v = t[..end].trim().parse::<f64>().ok()?;
    let (k, u) = scope::unit(&t[end..])?;
    (v.is_finite() && v > 0.).then_some((v * k, u))
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut files, mut channel, mut on, mut by, mut over) = (vec![], None, None, None, None);
    let (mut fall, mut triggered, mut as_json) = (false, false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--channel" => channel = Some(crate::cmd::next(&a, &mut args)?),
            "--on" => on = Some(crate::cmd::next(&a, &mut args)?),
            "--shift" => by = Some(crate::against::shift(&crate::cmd::next(&a, &mut args)?).filter(|t| t.is_finite()).ok_or("--shift is a time, such as \"-1 ms\"")?),
            "--over" => over = Some(amount(&crate::cmd::next(&a, &mut args)?).ok_or("--over is an amount above 0 with its unit, such as \"50 mV\"")?),
            "--fall" => fall = true,
            "--as-triggered" => triggered = true,
            "--json" => as_json = true,
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ => files.push(a),
        }
    }
    let [good, this] = files.as_slice() else { return Err(USAGE.into()) };
    let edge = fall || on.is_some();
    if usize::from(edge) + usize::from(triggered) + usize::from(by.is_some()) > 1 {
        return Err("choose one way to line up: an edge (--on, --fall), --as-triggered or --shift".into());
    }
    let lay = match by {
        Some(t) => Lay::By(t),
        None if triggered => Lay::Times,
        None => Lay::Edge { on, fall },
    };
    let never = AtomicBool::new(false);
    let (a, b) = (read(Path::new(good), &never)?, read(Path::new(this), &never)?);
    let out = compare(&a, &b, &How { channel, lay, over }, &never)?;
    if as_json {
        let mut j = out.json();
        j["good_file"] = json!({"name": good, "sha256": a.files[0].sha256});
        j["this_file"] = json!({"name": this, "sha256": b.files[0].sha256});
        println!("{j:#}");
    } else {
        print!("{}", out.words());
    }
    Ok(out.exit())
}
