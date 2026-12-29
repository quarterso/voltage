//! The response of a rail to a load step, from one capture:
//!
//! - `3V3 dip <= 100 mV`: the largest drop below the rail's settled level, from the step on.
//! - `3V3 overshoot <= 80 mV`: the largest rise above it, from the step on.
//! - `3V3 recover <= 50 us`: from the step until the rail is back within a band of its settled level and stays there.
//!   The band is 1 % of the settled level, or what the line says: `within 2 %`.
//!
//! A rail that stood above its settled level before the step comes down to it first. Until it is there, only what rises
//! higher than it stood, or comes after it turned back up, is an overshoot. The same the other way round for a dip.
//!
//! The step is the largest jump of the current channel (`I(3V3)` or `3V3 current`) when the file has one, else the rail's
//! own largest drop, and the row says which. The settled level is where the rail is at the end of the capture, and only if it
//! stays still there. While it still moves a little over the last half of the time since the step, its level may be off by as
//! much as it is from where it stood before the step, and a little move over the last three tenths of the capture may go on by as
//! much again: both are added to the doubt. What cannot be judged is Not checked with the reason, and never passes: no step, two
//! steps of similar size, a step that only one or two samples show, a rail that has not settled by the end, a clipped channel, a
//! band under two ADC steps, a value within the room of its limit.

use quarter_report::limits::Limit;

use super::{accuracy_words, every, named, no_unit, shown, Answer, By, File, Judged, Rail, Row};
use crate::scope;

/// The band around the settled level, in percent, unless the line says `within`.
pub const BAND: f64 = 1.;
/// A rail whose mean moves by no more than this part of its level from one quarter of the time after the step to the next
/// stands still.
const STILL: f64 = 1e-4;
/// Samples over which a jump is looked for.
const WINDOW: usize = 4;
/// A second step at least this part of the first one is a second step of similar size.
const SIMILAR: f64 = 0.7;

pub(super) const DIP: &str = "Load dip";
pub(super) const OVERSHOOT: &str = "Load overshoot";
pub(super) const RECOVER: &str = "Load recovery";

/// One of these lines as a limit, no channel to count from, and the band in percent.
pub(super) fn line(written: &str, kind: super::Kind) -> Result<(Limit, String, f64, super::Kind), String> {
    let example = "write it as 3V3 dip <= 100 mV, 3V3 overshoot <= 80 mV or 3V3 recover <= 50 us";
    let (stripped, requirement) = quarter_report::limits::requirement_of(written)?;
    let (file, rest) = match stripped.split_once(':') {
        Some((f, r)) => (Some(f.trim().to_string()), r.trim()),
        None => (None, stripped.trim()),
    };
    let (channel, after_channel) = rest.split_once(char::is_whitespace).ok_or(example)?;
    let (_, tail) = after_channel.trim_start().split_once(char::is_whitespace).unwrap_or((after_channel, ""));
    let mut tail = tail.trim();
    let mut band = BAND;
    let low = tail.to_lowercase();
    if let Some(i) = low.rfind(" within ") {
        if kind != super::Kind::Recover {
            return Err("within belongs to a recover line, such as 3V3 recover <= 50 us within 2 %".into());
        }
        band = tail[i + 8..].trim().strip_suffix('%').and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| *v > 0. && *v <= 50.).ok_or("write the band in percent from 0 to 50, such as: within 2 %")?;
        tail = tail[..i].trim();
    }
    if !(tail.contains(['<', '>', '≤', '≥']) || tail.contains("..")) {
        return Err(format!("give the limit, {example}"));
    }
    let (probe, what, unit) = match kind {
        super::Kind::Dip => ("Peak to peak", DIP, "V"),
        super::Kind::Overshoot => ("Peak to peak", OVERSHOOT, "V"),
        _ => ("Period", RECOVER, "s"),
    };
    let all = quarter_report::limits::Limits::read(&format!("{channel} {probe} {tail}"), &super::known(), scope::unit)?.all;
    let mut l = all.into_iter().next().ok_or(example)?;
    if l.unit != unit {
        return Err(format!("{} is in {unit}, such as {}", what.to_lowercase(), if unit == "V" { "100 mV" } else { "50 us" }));
    }
    l.what = what;
    l.text = written.trim().into();
    l.file = file;
    l.requirement = requirement;
    Ok((l, String::new(), band, kind))
}

/// What was found of a step and its rail.
struct Response {
    dip: f64,
    overshoot: f64,
    recovery: f64,
    /// How much sooner or later it may have been back: what one step of the converter hides at the edge of the band,
    /// and what a level that is still to come moves it by.
    recovery_doubt: f64,
    /// How far the rail may still go after the end of the capture, in volts: its settled level is off by as much.
    to_come: f64,
    /// How far the settled level may be off, since the rail still moved: as far as it is from where it stood before the step.
    off: f64,
    /// Where the step was found: "I(3V3)" or "the rail's own largest drop".
    from: String,
    /// Samples of the rail with no number.
    lost: usize,
    /// When the step was.
    step: f64,
    /// The sample at which the rail was lowest and the one at which it was highest. None when it never left its level that way.
    low_at: Option<f64>,
    high_at: Option<f64>,
}

/// Judgement of one rail against one of these limits.
pub(super) fn judge(l: &Limit, rl: &Rail, rows: &[Row], files: &[File], file: usize, row: usize, by: &By) -> Judged {
    let no = Judged::open;
    let f = &files[file];
    if let Some(why) = f.broken() {
        return no(why.clone());
    }
    if !f.timed || f.assumed {
        return no("The file gives no time, or no unit for it, so a load step cannot be timed. Name the unit in the time column, such as Time (s).".into());
    }
    // A dip and an overshoot are volts, found by counting samples: only the recovery is a time.
    if let Some(why) = f.time_differs().filter(|_| rl.kind == super::Kind::Recover) {
        return no(why.into());
    }
    let r = &rows[row];
    if rl.kind != super::Kind::Recover && r.unit != l.unit {
        return no(if r.unit.is_empty() { no_unit(r, f, &l.unit) } else { format!("The channel is in {}, the limit in {}.", r.unit, l.unit) });
    }
    let (rs, dt) = match respond(rows, f, file, row, rl.percent, rl.kind == super::Kind::Recover) {
        Err(e) => return no(e),
        Ok(rs) => (rs, every(f)),
    };
    let (v, room, mut why) = match rl.kind {
        super::Kind::Recover if rs.recovery_doubt > 0. => (rs.recovery, dt + rs.recovery_doubt, format!("The recovery time is within one sample interval and one ADC step of the limit. One interval is {}, and the edge of the band leaves up to {} open.", quarter_report::text(dt, "s"), quarter_report::text(rs.recovery_doubt, "s"))),
        super::Kind::Recover => (rs.recovery, dt, format!("The recovery time is within one sample interval of the limit. One interval is {}.", quarter_report::text(dt, "s"))),
        _ => {
            let big = r.samples.iter().fold(0f64, |a, v| a.max(v.abs()));
            let accuracy = by.accuracy;
            let unsure = !r.unsure.is_empty() && accuracy == 0.;
            // Two steps of a rail with few values can be more than 2 % of it.
            let room = rs.to_come + if unsure { (0.02 * big).max(2. * grain(r)) } else { 2. * r.step + accuracy * big };
            let mut why = if unsure {
                format!("{}. An uncertainty of 2 % of the value was assumed. To set your own, add a line such as: accuracy 3 %", r.unsure)
            } else if accuracy > 0. {
                format!("The value is within the accuracy of {} and two ADC steps of the limit.", accuracy_words(accuracy, None))
            } else {
                format!("The value is within two ADC steps of the limit. One step is {}.", quarter_report::text(r.step, &r.unit))
            };
            if rs.to_come > 0. {
                why += &format!(" The rail still moves where the capture ends, by up to {} more.", quarter_report::text(rs.to_come, &r.unit));
            }
            (if rl.kind == super::Kind::Dip { rs.dip } else { rs.overshoot }, room + rs.off, why)
        }
    };
    if rs.off > 0. {
        why += &format!(" {} still moved at the end of the capture, so its settled level may be off by {}, as far as it is from where it stood before the step. Capture for longer after the step.", r.channel, quarter_report::text(rs.off, &r.unit));
    }
    // For a person who looks at the curve. A rail that never left its band was back at once: that is one place.
    let at: Vec<f64> = match rl.kind {
        super::Kind::Recover if rs.recovery > 0. => vec![rs.step, rs.step + rs.recovery],
        super::Kind::Recover => vec![rs.step],
        super::Kind::Dip => rs.low_at.into_iter().collect(),
        _ => rs.high_at.into_iter().collect(),
    };
    if rs.lost > 0 {
        // What was seen can only be further out than this: over a largest value it has failed, else nothing is known.
        if l.most.is_some_and(|m| v - room > m) {
            return Judged::new(v, format!("at least {}, step from {}", shown(v, l), rs.from), Answer::Crossed, room).at(at);
        }
        return no(format!("{} has {} samples with no number (off the screen, or blank), so how far it went is not known.", r.channel, rs.lost));
    }
    let answer = if rl.kind == super::Kind::Recover { by.rule.hold(v, room, l.least, l.most, &why) } else { by.hold(v, room, l.least, l.most, &why) };
    Judged::new(v, format!("{}, step from {}", shown(v, l), rs.from), answer, room).at(at)
}

/// The step of the converter of a rail. Of a curve with so few values that nobody can tell it, the smallest gap between two
/// of them: the step is that or less.
fn grain(r: &Row) -> f64 {
    if r.step > 0. || r.unsure.is_empty() {
        return r.step;
    }
    let gap = super::levels(&r.samples).windows(2).map(|w| w[1] - w[0]).fold(f64::INFINITY, f64::min);
    if gap.is_finite() { gap } else { 0. }
}

/// The jumps over [`WINDOW`] samples: `y[i + WINDOW] - y[i]`.
fn jumps(y: &[f64]) -> Vec<f64> {
    (0..y.len() - WINDOW).map(|i| y[i + WINDOW] - y[i]).collect()
}

/// The middle one of these samples.
pub(super) fn middle(v: &[f64]) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// How far a rail moved over its last three stretches of `tail` samples, by the middle sample of each. What is still to come after
/// the last sample is taken to be as much. Nothing when that is the noise or a hundredth of the band. None when it is over a quarter
/// of the band, or when the rail turned back in between, as at the crest of a slow swing: then nobody knows where it settles. A
/// middle that is one `step` of the converter off is no turn, since a still rail between two steps does that.
fn to_come(y: &[f64], tail: usize, band: f64, step: f64) -> Option<f64> {
    let last = &y[y.len() - 3 * tail..];
    if last.iter().any(|v| !v.is_finite()) {
        return Some(0.);
    }
    let at: Vec<f64> = last.chunks(tail).map(middle).collect();
    let far = at[0].max(at[1]).max(at[2]) - at[0].min(at[1]).min(at[2]);
    let floor = (band / 100.).max(6. * noise(last) / (tail as f64).sqrt());
    if far <= floor {
        return Some(0.);
    }
    let turned = (at[1] - at[0].max(at[2])).max(at[0].min(at[2]) - at[1]);
    if turned > floor.max(1.5 * step) || far > band / 4. {
        return None;
    }
    Some(far.copysign(at[2] - at[0]))
}

/// The median of the changes from one sample to the next: what a quiet curve does between two samples.
fn noise(y: &[f64]) -> f64 {
    let mut apart: Vec<f64> = y.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
    apart.sort_by(f64::total_cmp);
    apart.get(apart.len() / 2).copied().unwrap_or(0.)
}

/// The largest jump of a channel (only drops when `down`): where its window begins, and the time at which it crosses the
/// middle of the jump. Or why there is none, or two of similar size. One or two samples apart from those around them may be wrong
/// numbers. A jump out of them is none. A jump into them and back is none when `back`: a drop is then still the largest there is, but
/// nothing recovers from it.
fn largest(name: &str, y: &[f64], x: &[f64], r: &Row, down: bool, back: bool) -> Result<(usize, f64), String> {
    let j = jumps(y);
    let size = |v: f64| if down { -v } else { v.abs() };
    let big = j.iter().map(|v| size(*v)).fold(f64::NEG_INFINITY, f64::max);
    // The first window that holds the whole jump (to a hundredth): where the step begins.
    let at = j.iter().position(|v| size(*v) >= 0.99 * big).unwrap_or(0);
    let jump = j[at];
    let what = if down { "drop" } else { "step" };
    if big.partial_cmp(&0.) != Some(std::cmp::Ordering::Greater) || big < 8. * r.step || big < 10. * noise(y) {
        return Err(format!("{name} has no clear {what}, so there is no load step to measure."));
    }
    // A second one, apart from the first: the window of one step is wide, and so is the stretch around it.
    let other = (0..j.len()).filter(|i| i.abs_diff(at) > 2 * WINDOW).map(|i| size(j[i])).fold(0., f64::max);
    if other >= SIMILAR * big {
        return Err(format!("{name} has two {what}s of similar size, so the load step that the response belongs to is not known."));
    }
    let mid = y[at] + jump / 2.;
    let up = jump > 0.;
    let cross = (at..at + WINDOW).find(|k| if up { y[k + 1] >= mid } else { y[k + 1] <= mid }).unwrap_or(at);
    let far = |k: usize| (y[k] >= mid) == up;
    let near = |a: usize, b: usize| (y[a] - y[b]).abs() <= 0.1 * big;
    let out = (1..=2).find(|n| *n <= cross && far(cross - *n)).is_some_and(|n| near(cross - n, cross + 1));
    let into = (1..=2).find(|n| cross + 1 + *n < y.len() && !far(cross + 1 + *n)).is_some_and(|n| near(cross, cross + 1 + n));
    if out || back && into {
        return Err(format!("The largest {what} of {name} is one or two samples wide. They may be wrong numbers, so there is no load step to measure. Look at them, or capture it with a faster sample rate."));
    }
    let t = x[cross] + (x[cross + 1] - x[cross]) * (mid - y[cross]) / (y[cross + 1] - y[cross]);
    Ok((at, t))
}

/// The rail's response: from the step on, how far it went down and up from its settled level, and how long it took to be
/// back within the band. `recover`: that time is asked for, so a band too narrow for the converter is an error.
fn respond(rows: &[Row], f: &File, file: usize, row: usize, band_percent: f64, recover: bool) -> Result<Response, String> {
    let r = &rows[row];
    let name = &r.channel;
    if r.ends != (false, false) {
        return Err(format!("{name} reaches the ADC full scale, so it may be clipped and its levels are not known."));
    }
    let (y, x) = (&r.samples, &f.time);
    // Samples with no number (off the screen, or blank): what was seen of the rail is only the least that happened.
    let lost = y.iter().filter(|v| !v.is_finite()).count();
    if y.len() != x.len() || y.len() < 4 * WINDOW + 8 {
        return Err(format!("{name} has no time for every sample, or too few samples for a load step."));
    }
    // The current of this rail, in the same file: `I(3V3)` or `3V3 current`.
    let mut cur = named(rows, f, file, &format!("I({name})"));
    cur.extend(named(rows, f, file, &format!("{name} current")));
    cur.dedup();
    let (at, t, from) = match cur.as_slice() {
        [] => {
            if lost > 0 {
                return Err(format!("{name} has {lost} samples with no number, so where its largest drop is is not known."));
            }
            let (at, t) = largest(name, y, x, r, true, recover).map_err(|e| format!("{e} The file has no current channel I({name}) or {name} current to find the step from."))?;
            (at, t, "the rail's own largest drop".to_string())
        }
        [k] => {
            let c = &rows[*k];
            if c.ends != (false, false) {
                return Err(format!("{} reaches the ADC full scale, so it may be clipped and its jump is not known.", c.channel));
            }
            if c.samples.len() != y.len() {
                return Err(format!("{} has no time for every sample.", c.channel));
            }
            if c.samples.iter().any(|v| !v.is_finite()) {
                return Err(format!("{} has samples with no number, so where its step is is not known.", c.channel));
            }
            let (at, t) = largest(&c.channel, &c.samples, x, c, false, true)?;
            (at, t, c.channel.clone())
        }
        _ => return Err(format!("More than one channel of this file is the current of {name}.")),
    };
    // Where the rail settles: the end of the capture, and only if it stays still there.
    let n = y.len();
    let tail = (n / 10).max(5);
    let mut end: Vec<f64> = y[n - tail..].to_vec();
    if end.iter().any(|v| !v.is_finite()) {
        return Err(format!("{name} has samples with no number at the end of the capture, so its settled level is not known."));
    }
    end.sort_by(f64::total_cmp);
    let level = end[end.len() / 2];
    let band = band_percent / 100. * level.abs();
    // Still moving: a wide tail, or a tail whose second half is not where its first half was (a slow recovery).
    let drift = (middle(&y[n - tail / 2..]) - middle(&y[n - tail..n - tail / 2])).abs();
    let moving = || format!("{name} is still moving at the end of the capture, so its settled level is not known and the recovery runs past the capture end.");
    if level == 0. || end[end.len() - 1] - end[0] > band / 2. || drift > band / 10. {
        return Err(moving());
    }
    if at + WINDOW + 1 >= n - tail {
        return Err(format!("The capture ends right after the step, before {name} has time to settle."));
    }
    // Just as still, and all the same on its way: seen over three times as long, when that is all after the step.
    let step = grain(r);
    let to_come = if at + WINDOW + 3 * tail < n { to_come(y, tail, band, step).ok_or_else(moving)? } else { 0. };
    // Where the rail stood just before the step. A rail that stood above the level it settles at comes down to it first, and
    // that way down is no overshoot: until it is there, only what goes higher than it stood counts. The same the other way
    // round for the dip of a rail that stood below.
    let mut before = y[at.saturating_sub(tail)..=at].to_vec();
    before.retain(|v| v.is_finite());
    if before.is_empty() {
        return Err(format!("{name} has no number just before the step, so where it stood is not known."));
    }
    before.sort_by(f64::total_cmp);
    let (least, most, stood) = (before[0], before[before.len() - 1], before[before.len() / 2]);
    // A capture that ends soon after the step has a short last tenth, and a rail that climbs slowly hardly moves in it. So the
    // last three quarters of the time since the step are held against each other. While the rail still moves, it may go all
    // the way back to where it stood, and its level is off by that much.
    let quarter = (n - at) / 4;
    let mean = |back: usize| {
        let v: Vec<f64> = y[n - (back + 1) * quarter..n - back * quarter].iter().copied().filter(|v| v.is_finite()).collect();
        v.iter().sum::<f64>() / v.len() as f64
    };
    let (moved, sooner) = ((mean(0) - mean(1)).abs(), (mean(1) - mean(2)).abs());
    let off = if moved <= (STILL * level.abs()).min(band / 10.) { 0. } else { (stood - level).abs() };
    let unsettled = || format!("{name} did not stand still for the last half of the time after the step, so its settled level is not known and the recovery may run past the capture end. Capture for longer after the step.");
    // A larger move is taken only of a rail that is back where it stood and slows down. Not a number: nothing was seen of the
    // rail in one of the quarters.
    let back_and_slow = off <= band / 4. && moved <= sooner / 2.;
    if moved.is_nan() || (moved > band / 10. && !back_and_slow) {
        return Err(unsettled());
    }
    let noise = (most - least).max(2. * r.step);
    // The way there ends where the rail reaches its level, or where it turns back by more than the noise: a rebound that
    // never gets down to the level is still higher than where the rail settles.
    let turn = |falling: bool| {
        let mut far = stood;
        (at..n).find(|i| {
            let v = y[*i];
            far = if falling { far.min(v) } else { far.max(v) };
            if falling { v <= level || v > far + 1.5 * noise } else { v >= level || v < far - 1.5 * noise }
        }).unwrap_or(n)
    };
    let (down, up) = (turn(true), turn(false));
    let dips = |i: &usize| level - stood <= noise || *i >= up || y[*i] < least;
    let rises = |i: &usize| stood - level <= noise || *i >= down || y[*i] > most;
    let low = (at..n).filter(dips).map(|i| y[i]).fold(f64::INFINITY, f64::min);
    let high = (at..n).filter(rises).map(|i| y[i]).fold(f64::NEG_INFINITY, f64::max);
    let low_at = (at..n).filter(dips).find(|i| y[*i] == low && low < level).map(|i| x[i]);
    let high_at = (at..n).filter(rises).find(|i| y[*i] == high && high > level).map(|i| x[i]);
    // The last sample outside the band, and the crossing of its edge on the way in. None when it is outside at the end.
    let back = |level: f64, band: f64| match (at..n).rev().find(|i| (y[*i] - level).abs() > band) {
        None => Some(0.),
        Some(m) if m + 1 >= n => None,
        // With samples lost, the last one seen outside is what is known: it was back no sooner than this.
        Some(m) if lost > 0 => Some(x[m] - t),
        Some(m) => {
            let (a, b) = ((y[m] - level).abs(), (y[m + 1] - level).abs());
            Some(x[m] + (x[m + 1] - x[m]) * (a - band) / (a - b) - t)
        }
    };
    let past = || format!("{name} is still outside its band at the last sample, so the recovery runs past the capture end.");
    let recovery = back(level, band).ok_or_else(past)?.max(0.);
    // The level and each sample are off by up to half a step, so the edge of the band lies within one step of where it is put,
    // and what the level itself may be off.
    let edge = step + off;
    let recovery_doubt = if edge <= 0. {
        Some(0.)
    } else if band < 2. * step {
        None
    } else {
        back(level, band + edge).zip(back(level, band - edge)).map(|(soon, late)| (recovery - soon.max(0.)).max(late.max(0.) - recovery).max(0.))
    };
    let recovery_doubt = match recovery_doubt {
        Some(d) => d,
        // The dip and the overshoot do not ask for the band.
        None if !recover => 0.,
        None if band >= 2. * step => return Err(unsettled()),
        None => return Err(format!("The band of {} is under two ADC steps of {} on {name}, so when it was back within it cannot be told. Capture it with fewer volts in a division, or name a wider band: within {} %.", quarter_report::text(band, "V"), quarter_report::text(step, "V"), (200. * step / level.abs()).ceil())),
    };
    // The same band around the level that the rail still goes to.
    let recovery_doubt = match back(level + to_come, band) {
        _ if to_come == 0. => recovery_doubt,
        Some(then) => recovery_doubt + (then.max(0.) - recovery).abs(),
        None if !recover => recovery_doubt,
        None => return Err(past()),
    };
    Ok(Response { dip: (level - low).max(0.), overshoot: (high - level).max(0.), recovery, recovery_doubt, to_come: to_come.abs(), off, from, lost, step: t, low_at, high_at })
}
