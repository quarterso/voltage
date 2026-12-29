//! Clocks and resets, from captures in one folder:
//!
//! - `CLK startup <= 2 ms after 3V3`: from the rail having gone 90 % of the way to its settled level to the first of the clock's stable
//!   cycles. Stable means [`STABLE_CYCLES`] cycles in a row, each period within 5 % of the settled period, each cycle
//!   reaching within 10 % of both settled levels.
//! - `CLK amplitude >= 2.8 V`: the high level less the low level of the settled clock, which is its second half of the
//!   capture. Overshoot and undershoot are no part of it. The amplitude of a sine, also one with its tops cut, is its peak
//!   to peak, and how far it is from that shape is a part of the doubt. Any other clock that stays at no level has its peak
//!   to peak as the most that it can be: that can fail a least amplitude and keep a largest one, and nothing more.
//! - `NRST release after 3V3 >= 1 ms`: the reset's rising edge (50 % of its high level, or `at 70 %`) after the rail
//!   reaches 90 %.
//!
//! What cannot be judged is Not checked with the reason, and never passes. Both channels have to be in one file.

use quarter_report::limits::Limit;

use super::{accuracy_words, came_up, came_up_as, close_words, every, named, no_unit, same_name, shown, By, Judged, Rail, Row, File};
use super::Answer;
use crate::scope;

/// Cycles in a row that make a clock stable.
pub const STABLE_CYCLES: usize = 4;
/// How far a period may be from the settled one, as a part of it.
const WITHIN: f64 = 0.05;
/// How far a clock may be from a sine, as a part of its peak to peak, and still be one.
const SINE: f64 = 0.05;
/// A converter rounds each sample by up to half its step, so a sine that it read lies beside a true one by a part of a step.
/// Of rounded sines with 0.8 to 2.2 ms a cycle and 20 samples in each ms, the step was at most 4.2 times the farthest sample.
/// Twice that is taken.
const STEP_BESIDE_SINE: f64 = 8.;
/// The part of the way from its low to its settled level at which a rail counts as up for these lines.
const RAIL_LEVEL: f64 = 90.;

const STARTUP: &str = "Clock start-up";
const AMPLITUDE: &str = "Clock amplitude";
const RELEASE: &str = "Reset release";

/// Which line a limit of rails and clocks is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `CH2 after CH1 1..5 ms`
    Order,
    Startup,
    Amplitude,
    Release,
    /// `3V3 dip <= 100 mV`, `3V3 overshoot <= 80 mV` and `3V3 recover <= 50 us`: see `load_step`.
    Dip,
    Overshoot,
    Recover,
}

/// The kind of a line, when its second word says so: `CLK startup ...`, `CLK amplitude ...`, `NRST release ...`.
pub(super) fn kind_of(line: &str) -> Option<Kind> {
    let body = line.split_once(':').map_or(line, |(_, r)| r.trim());
    match body.split_whitespace().nth(1)?.to_lowercase().as_str() {
        "startup" | "start-up" => Some(Kind::Startup),
        "amplitude" => Some(Kind::Amplitude),
        "release" => Some(Kind::Release),
        "dip" => Some(Kind::Dip),
        "overshoot" => Some(Kind::Overshoot),
        "recover" => Some(Kind::Recover),
        _ => None,
    }
}

/// One of these lines as a limit, the channel it is counted from (empty for the amplitude) and the level in percent.
pub(super) fn line(written: &str, kind: Kind) -> Result<(Limit, String, f64, Kind), String> {
    if matches!(kind, Kind::Dip | Kind::Overshoot | Kind::Recover) {
        return super::load_step::line(written, kind);
    }
    let (stripped, requirement) = quarter_report::limits::requirement_of(written)?;
    let (file, rest) = match stripped.split_once(':') {
        Some((f, r)) => (Some(f.trim().to_string()), r.trim()),
        None => (None, stripped.trim()),
    };
    let (channel, after_channel) = rest.split_once(char::is_whitespace).ok_or("name a channel first, such as CLK startup <= 2 ms after 3V3")?;
    let (_, tail) = after_channel.trim_start().split_once(char::is_whitespace).unwrap_or((after_channel, ""));
    let tail = tail.trim();
    let has_number = |s: &str| s.contains(['<', '>', '≤', '≥']) || s.contains("..");
    let (mut limit, after, percent) = match kind {
        Kind::Startup => {
            let low = tail.to_lowercase();
            let i = low.rfind(" after ").ok_or("write it as CLK startup <= 2 ms after 3V3")?;
            let (spec, from) = (tail[..i].trim(), tail[i + 7..].trim());
            if !has_number(spec) {
                return Err("give the time that it may take, such as CLK startup <= 2 ms after 3V3".into());
            }
            // "3V3 at 50 %": the level at which the rail counts as up.
            let (rail, level) = match from.to_lowercase().rfind(" at ") {
                Some(k) => (from[..k].trim(), format!(" at {}", from[k + 4..].trim())),
                None => (from, String::new()),
            };
            let (mut l, a, p) = super::rail(&format!("{channel} after {rail} {spec}{level}"))?;
            // A clock that starts before its rail is at 90 % is not late. A range such as 0..2 ms names its lower end.
            if l.least == Some(0.) && l.most.is_some() && !spec.contains("..") {
                l.least = None;
            }
            l.what = STARTUP;
            (l, a, p)
        }
        Kind::Release => {
            if !tail.to_lowercase().starts_with("after ") {
                return Err("write it as NRST release after 3V3 >= 1 ms".into());
            }
            let (mut l, a, p) = super::rail(&format!("{channel} {tail}"))?;
            l.what = RELEASE;
            // At 50 % of the high level of the reset, unless the line says otherwise.
            (l, a, if tail.to_lowercase().contains(" at ") { p } else { 50. })
        }
        Kind::Amplitude => {
            if !has_number(tail) {
                return Err("write it as CLK amplitude >= 2.8 V".into());
            }
            let all = quarter_report::limits::Limits::read(&format!("{channel} Peak to peak {tail}"), &super::known(), scope::unit)?.all;
            let mut l = all.into_iter().next().ok_or("write it as CLK amplitude >= 2.8 V")?;
            l.what = AMPLITUDE;
            (l, String::new(), RAIL_LEVEL)
        }
        Kind::Order | Kind::Dip | Kind::Overshoot | Kind::Recover => unreachable!("read by rail() or load_step::line()"),
    };
    limit.text = written.trim().into();
    limit.file = file;
    limit.requirement = requirement;
    Ok((limit, after, percent, kind))
}

/// The judgement of one channel against one of these limits.
pub(super) fn judge(l: &Limit, rl: &Rail, rows: &[Row], files: &[File], file: usize, row: usize, by: &By) -> Judged {
    let no = Judged::open;
    let f = &files[file];
    if let Some(why) = f.broken() {
        return no(why.clone());
    }
    match rl.kind {
        Kind::Amplitude => amplitude(l, &rows[row], f, by),
        Kind::Startup | Kind::Release => {
            if !f.timed || f.assumed {
                return no("The file gives no time, or no unit for it, so a time between a rail and a clock or a reset cannot be held. Name the unit in the time column, such as Time (s).".into());
            }
            if let Some(why) = f.time_differs() {
                return no(why.into());
            }
            let rail = match partner(rows, files, file, &rl.after) {
                Ok(k) => k,
                Err(e) => return no(e),
            };
            if rail == row {
                return no(format!("{} and {} are the same channel of this file, so there is no time between two signals.", l.of, rl.after));
            }
            let dt = every(f);
            let (from, to, later, what) = if rl.kind == Kind::Startup {
                let ((up, late), clock) = match (came_up(&rows[rail], f, rl.percent), clock(&rows[row], f)) {
                    (Ok(a), Ok(b)) => (a, b),
                    (Err(e), _) | (_, Err(e)) => return no(e),
                };
                (up, clock.start, late + clock.start_doubt, "The start-up")
            } else {
                let ((up, late), (released, later)) = match (came_up(&rows[rail], f, RAIL_LEVEL), came_up_as(&rows[row], f, rl.percent, "released")) {
                    (Ok(a), Ok(b)) => (a, b),
                    (Err(e), _) | (_, Err(e)) => return no(e),
                };
                (up, released, late + later, "The release")
            };
            let delay = to - from;
            let doubt = dt + later;
            let why = close_words(what, dt, later);
            Judged::new(delay, format!("{}, after {}", shown(delay, l), rows[rail].channel), by.rule.hold(delay, doubt, l.least, l.most, &why), doubt).at(vec![from, to]).beside(rail)
        }
        Kind::Order | Kind::Dip | Kind::Overshoot | Kind::Recover => no("Not a line of clocks and resets.".into()),
    }
}

/// The other channel of a line, in the same file: one only. Two files have clocks of their own.
fn partner(rows: &[Row], files: &[File], file: usize, name: &str) -> Result<usize, String> {
    match named(rows, &files[file], file, name).as_slice() {
        [k] => Ok(*k),
        [] => {
            let mut other: Vec<&str> = rows.iter().filter(|r| r.file != file && same_name(name, &r.channel)).map(|r| files[r.file].name.as_str()).collect();
            other.dedup();
            Err(if other.is_empty() {
                let all: Vec<&str> = rows.iter().filter(|r| r.file == file).map(|r| r.channel.as_str()).collect();
                format!("This file has {}, no {name}.", if all.is_empty() { "no channel".to_string() } else { all.join(", ") })
            } else {
                format!("{name} is in {}, not in this file. Two files have clocks of their own, so the time between their channels cannot be measured. {}", other.join(", "), super::ONE_FILE)
            })
        }
        _ => Err(format!("{name} names more than one channel of this file.")),
    }
}

/// A clock that has settled: its lowest and highest in the second half of the capture, the levels where it stays there, and
/// the start of its first stable cycles.
struct Clock {
    min: f64,
    max: f64,
    levels: Option<(f64, f64)>,
    /// Without levels, when it is a sine: how far it is from one at the most.
    off_sine: Option<f64>,
    start: f64,
    /// How much later the start may be, by what the clock still grew from the third to the last quarter of the capture and two
    /// steps of the converter.
    start_doubt: f64,
}

/// Measures a clock, or says why it cannot be: clipped, no swing, never settles, no stable cycles.
fn clock(r: &Row, f: &File) -> Result<Clock, String> {
    let name = &r.channel;
    if r.ends != (false, false) {
        return Err(format!("{name} reaches the ADC full scale, so it may be clipped and its levels are not known."));
    }
    let Some(_) = &r.measured else { return Err(format!("{name}: {}", r.why)) };
    let (y, x) = (&r.samples, &f.time);
    if y.len() != x.len() || y.len() < 8 {
        return Err(format!("{name} has no time for every sample."));
    }
    // The settled clock is the second half of the capture.
    let half = x.partition_point(|t| *t < (x[0] + x[x.len() - 1]) / 2.).min(y.len() - 2);
    let (min, max) = y[half..].iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
    let span = max - min;
    let mut apart: Vec<f64> = y[half..].windows(2).map(|w| (w[1] - w[0]).abs()).collect();
    apart.sort_by(f64::total_cmp);
    let noise = apart.get(apart.len() / 2).copied().unwrap_or(0.);
    if span.partial_cmp(&0.) != Some(std::cmp::Ordering::Greater) || span < 8. * r.step || span < 10. * noise {
        return Err(format!("{name} has no clear swing in the second half of the capture, so there is no settled clock to measure."));
    }
    // A clock that is still a good part lower in the third quarter of the capture than in the last one has not settled. Coarse steps
    // get no room here: how far a clock grew cannot be told finer than they are.
    let last = x.partition_point(|t| *t < (x[half] + x[x.len() - 1]) / 2.).clamp(half + 1, y.len() - 1);
    let swing = |v: &[f64]| v.iter().fold(f64::NEG_INFINITY, |a, b| a.max(*b)) - v.iter().fold(f64::INFINITY, |a, b| a.min(*b));
    let grown = (swing(&y[last..]) - swing(&y[half..last])).max(0.);
    if grown > 0.05 * span {
        return Err(format!("{name} still grows at the end of the capture, so its settled swing and its start are not known. Record it until its swing stays the same."));
    }
    // Rising edges through the middle, counted only after the clock has been under 35 % and gone over 65 % of its swing.
    let (low, middle, high) = (min + 0.35 * span, min + 0.5 * span, min + 0.65 * span);
    let (mut edges, mut armed, mut below) = (vec![], false, None);
    for i in 0..y.len() {
        if y[i] <= low {
            armed = true;
        }
        if y[i] < middle {
            below = Some(i);
        } else if armed && y[i] >= high {
            // The last sample under the middle, and the one after it.
            if let Some(j) = below.filter(|j| j + 1 < y.len()) {
                edges.push(x[j] + (x[j + 1] - x[j]) * (middle - y[j]) / (y[j + 1] - y[j]));
            }
            armed = false;
        }
    }
    let n = STABLE_CYCLES;
    let never = || format!("{name} never settles: its last {n} periods are not within 5 % of its settled period, so it has no start-up to time.");
    if edges.len() < n + 1 {
        return Err(never());
    }
    let periods: Vec<f64> = edges.windows(2).map(|w| w[1] - w[0]).collect();
    let mut late: Vec<f64> = periods[periods.len() / 2..].to_vec();
    late.sort_by(f64::total_cmp);
    let settled = late[late.len() / 2];
    let near = |p: &f64| (p / settled - 1.).abs() <= WITHIN;
    if !periods[periods.len() - n..].iter().all(near) {
        return Err(never());
    }
    // A full cycle reaches within 10 % of both levels, also when the swing is this much wider in the end.
    let full = |a: f64, b: f64, wider: f64| {
        let (i, j) = (x.partition_point(|t| *t < a), x.partition_point(|t| *t <= b));
        let (low, swing) = (min - wider / 2., span + wider);
        y[i..j].iter().any(|v| *v >= low + 0.9 * swing) && y[i..j].iter().any(|v| *v <= low + 0.1 * swing)
    };
    let start = |wider: f64| (0..=periods.len() - n).find(|k| (*k..k + n).all(|j| near(&periods[j]) && full(edges[j], edges[j + 1], wider)));
    // What the steps of the converter hide of its growing counts as grown.
    match start(0.).zip(start(grown + 2. * r.step)) {
        Some((k, later)) => {
            let levels = crate::measure::capture(&x[half..], &y[half..]).and_then(|m| m.settled.0.zip(m.settled.1));
            let settled: Vec<f64> = edges.iter().copied().filter(|e| *e >= x[half]).collect();
            let off_sine = if levels.is_none() { off_sine(x, y, &settled, min, max).filter(|off| *off <= SINE * span) } else { None };
            Ok(Clock { min, max, levels, off_sine, start: edges[k], start_doubt: edges[later] - edges[k] })
        }
        None => Err(format!("{name} has no {n} full cycles in a row within 5 % of its settled period.")),
    }
}

/// How far a clock is at the most from a sine between `min` and `max`, one for each cycle from edge to edge, or from one whose
/// tops are cut there. Ringing has more than one top in a half cycle, and overshoot has its top at one side: both are far
/// from it. None with fewer than two cycles.
fn off_sine(x: &[f64], y: &[f64], edges: &[f64], min: f64, max: f64) -> Option<f64> {
    if edges.len() < 3 {
        return None;
    }
    let (middle, half) = ((min + max) / 2., (max - min) / 2.);
    let sine: Vec<(f64, f64)> = edges.windows(2).flat_map(|w| {
        let (i, j) = (x.partition_point(|t| *t < w[0]), x.partition_point(|t| *t < w[1]));
        (i..j).map(move |k| ((std::f64::consts::TAU * (x[k] - w[0]) / (w[1] - w[0])).sin(), y[k]))
    }).collect();
    // From a whole sine to one that would be three times as high without its cut.
    (0..=40).map(|k| {
        let high = 1. + 0.05 * f64::from(k);
        sine.iter().map(|(s, v)| (v - middle - half * (high * s).clamp(-1., 1.)).abs()).fold(0., f64::max)
    }).min_by(f64::total_cmp)
}

/// The high level less the low level of the settled clock, against the limit.
fn amplitude(l: &Limit, r: &Row, f: &File, by: &By) -> Judged {
    let no = Judged::open;
    if r.unit != l.unit {
        return no(if r.unit.is_empty() { no_unit(r, f, &l.unit) } else { format!("The channel is in {}, the limit in {}.", r.unit, l.unit) });
    }
    let c = match clock(r, f) {
        Ok(c) => c,
        Err(e) => return no(e),
    };
    let amplitude = c.levels.map_or(c.max - c.min, |(low, high)| high - low);
    // A gain that is wrong by 3 % makes the amplitude wrong by 3 %, and of a clock around 0 V that is more than its highest.
    let big = c.max.abs().max(c.min.abs()).max(c.max - c.min);
    let accuracy = by.accuracy;
    let unsure = !r.unsure.is_empty() && accuracy == 0.;
    // The gaps between the values of a clean sine with few samples in a cycle are places on its slope, and no steps of a
    // converter: with such steps its samples would lie far beside a sine.
    let (step, most) = match c.off_sine.map(|off| STEP_BESIDE_SINE * off) {
        Some(s) if s < r.step => (s, "at most "),
        _ => (r.step, ""),
    };
    let room = if unsure { 0.02 * big } else { 2. * step + accuracy * big };
    let why = if unsure {
        format!("{}. An uncertainty of 2 % of the value was assumed. To set your own, add a line such as: accuracy 3 %", r.unsure)
    } else if accuracy > 0. {
        format!("The amplitude is within the accuracy of {} and two ADC steps of the limit.", accuracy_words(accuracy, None))
    } else {
        format!("The amplitude is within two ADC steps of the limit. One step is {most}{}.", quarter_report::text(step, &r.unit))
    };
    if let Some(off) = c.off_sine {
        // Its peaks may each be off by as much as its shape is.
        let why = format!("{why} It is no exact sine: up to {} beside one.", quarter_report::text(off, &r.unit));
        let room = room + 2. * off;
        return Judged::new(amplitude, format!("{}, peak to peak of a sine", shown(amplitude, l)), by.hold(amplitude, room, l.least, l.most, &why), room);
    }
    if c.levels.is_none() {
        // Ringing that never dies away is in the peak to peak, so the amplitude is that or less.
        let answer = match (by.hold(amplitude, room, l.least, None, &why), by.hold(amplitude, room, None, l.most, &why)) {
            (Answer::Crossed, _) => Answer::Crossed,
            (_, Answer::Held) if l.least.is_none() => Answer::Held,
            _ => return no(format!("{} stays at no high and low level, so its amplitude is not known. Its peak to peak is {}, with any ringing in it. To hold that, write {} peak to peak and the limit.", r.channel, quarter_report::text(amplitude, &r.unit), r.channel)),
        };
        return Judged::new(amplitude, format!("at most {}", shown(amplitude, l)), answer, room);
    }
    Judged::new(amplitude, shown(amplitude, l), by.hold(amplitude, room, l.least, l.most, &why), room)
}
