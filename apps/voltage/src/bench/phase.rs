//! The phase of one channel against another in the same file: `phase from CH1 to CH2 85..95 deg`. It is above zero when CH2
//! comes after CH1, and 360 degrees is one cycle of CH1. Each cycle of CH1 is one value, taken from the rise of both curves
//! at the middle between their levels, and the worst one is the answer, or their mean or standard deviation.
//!
//! A phase of 350 degrees is one of -10 degrees, so the limit has two ends, and each value is read on the turn that lies
//! nearest to their middle. Two channels of another frequency, one that stops, or a rise that is missing or comes twice have
//! no phase: Not checked. A rise comes twice, or is missing, when a cycle is shorter than 0.6 or longer than 1.5 of the usual one
//! of its channel.

use quarter_report::limits::Limit;
use quarter_report::{text, Answer};

use super::cycles::{answer, uncounted, Cross, Each, Many, Stat};
use super::{clipped, every, named, scope, File, Judged, Row, Rule, What, ONE_STEP};

/// The name of this limit, for the list of the measurements. The page says both channels: see [`words`].
pub const NAME: &str = "Phase";
const EXAMPLE: &str = "write it with both ends, as: phase from CH1 to CH2 85..95 deg";
/// The words for what is held of the cycles, the longer ones first.
const STATS: [(&str, Stat); 6] = [("standard deviation", Stat::Deviation), ("std dev", Stat::Deviation), ("worst cycle", Stat::Worst), ("average", Stat::Mean), ("worst", Stat::Worst), ("mean", Stat::Mean)];

#[derive(Debug, Clone, PartialEq)]
pub struct Phase {
    /// Index in `Limits::all`. The limit is of the second channel.
    pub limit: usize,
    /// The channel that it is counted from.
    pub from: String,
    pub stat: Stat,
}

/// A line without its requirement: the file in front, if any, and what comes after "phase from".
fn split(line: &str) -> Option<(Option<&str>, &str)> {
    if line.trim_start().starts_with('#') {
        return None;
    }
    let (file, body) = line.split_once(':').map_or((None, line), |(f, r)| (Some(f.trim()), r.trim()));
    let body = body.trim();
    body.get(..11).filter(|p| p.eq_ignore_ascii_case("phase from ")).map(|_| (file, body[11..].trim()))
}

/// None when the line is no such line.
pub(super) fn line(written: &str) -> Option<Result<(Limit, String, Stat), String>> {
    let written = written.trim();
    let line = quarter_report::limits::requirement_of(written).map_or(written, |x| x.0);
    split(line).map(|_| read(written))
}

/// "CH2 mean 85..95 deg" as the channel, what is held, and the limit in percent, which is read as any other.
fn target(tail: &str) -> Option<(&str, Stat, Limit)> {
    let ends = ["deg", "degrees", "°"].iter().any(|u| tail.ends_with(u));
    // The channel may have a space in it: the limit begins at the first place from which the rest is one.
    let (i, limit) = tail.char_indices().filter(|(_, c)| c.is_whitespace()).find_map(|(i, _)| {
        // It begins with a sign or a number, and never with a word such as mean.
        let spec = tail[i..].trim().replace("degrees", "%").replace("deg", "%").replace('°', "%");
        if !spec.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | '<' | '>' | '≤' | '≥')) {
            return None;
        }
        let all = quarter_report::limits::Limits::read(&format!("CH1 Duty cycle {spec}"), &super::known(), scope::unit).ok()?.all;
        all.into_iter().next().map(|l| (i, l))
    }).filter(|_| ends && !tail.contains('%'))?;
    let head = tail[..i].trim();
    let small = head.to_ascii_lowercase();
    let stat = STATS.iter().find(|s| small.ends_with(&format!(" {}", s.0)));
    Some(stat.map_or((head, Stat::Worst, limit.clone()), |s| (head[..head.len() - s.0.len()].trim(), s.1, limit)))
}

fn read(written: &str) -> Result<(Limit, String, Stat), String> {
    let (line, requirement) = quarter_report::limits::requirement_of(written)?;
    let (file, body) = split(line).ok_or(EXAMPLE)?;
    let k = body.to_ascii_lowercase().find(" to ").ok_or(EXAMPLE)?;
    let (from, tail) = (body[..k].trim(), body[k + 4..].trim());
    let (of, stat, mut l) = target(tail).ok_or(EXAMPLE)?;
    if from.is_empty() || of.is_empty() || from.contains('*') || of.contains('*') {
        return Err(format!("name one channel on each side, {EXAMPLE}"));
    }
    if stat == Stat::Deviation {
        if l.least.is_some_and(|x| x < 0.) {
            return Err("a standard deviation is not below zero".into());
        }
    } else {
        let (Some(low), Some(high)) = (l.least, l.most) else { return Err(format!("a phase goes round, so a limit with one end holds for everything, {EXAMPLE}")) };
        if high - low >= 360. {
            return Err("a range of 360 degrees or more holds every phase".into());
        }
    }
    l.text = written.into();
    l.file = file.map(String::from);
    l.of = of.into();
    l.what = NAME;
    l.unit = "°".into();
    l.requirement = requirement;
    Ok((l, from.into(), stat))
}

/// "Phase from CH1 to CH2, mean", for the table and the page.
pub(crate) fn words(line: &str) -> Option<String> {
    let (l, from, stat) = read(line.trim()).ok()?;
    Some(format!("Phase from {from} to {}{}", l.of, match stat { Stat::Worst => "", Stat::Mean => ", mean", Stat::Deviation => ", std dev" }))
}

pub(super) fn judge(l: &Limit, p: &Phase, rows: &[Row], files: &[File], file: usize, row: usize, rule: Rule) -> Judged {
    let no = Judged::open;
    let f = &files[file];
    if let Some(why) = f.broken() {
        return no(why.clone());
    }
    let first = match named(rows, f, file, &p.from).as_slice() {
        [k] => *k,
        [] => return no(format!("This file has no {}. Both channels have to be in one file: two files have clocks of their own.", p.from)),
        _ => return no(format!("{} names more than one channel of this file.", p.from)),
    };
    if first == row {
        return no(format!("{} and {} are the same channel of this file, so there is no phase between them.", l.of, p.from));
    }
    match cycles_of(l, p, &rows[first], &rows[row], if f.timed && !f.assumed { "s" } else { "" }) {
        Ok(m) => {
            let mut said = answer(l, p.stat, &m, if f.timed && !f.assumed { every(f) } else { 0. }, rule);
            let count = f.time.len();
            if said.answer == Answer::Held && count < quarter_report::gaps::FEW {
                said.answer = Answer::NotChecked(format!("The capture has {count} samples, too few to show what happens between them. It takes {} or more.", quarter_report::gaps::FEW));
            }
            said.beside(first)
        }
        Err(why) => no(why),
    }
}

/// The phase in each cycle of `a`. `unit` is that of the time, empty when the file has none.
fn cycles_of(l: &Limit, p: &Phase, a: &Row, b: &Row, unit: &str) -> Result<Many, String> {
    let mut rises: Vec<Vec<Cross>> = vec![];
    let mut periods = vec![];
    for r in [a, b] {
        if let Some(Err(why)) = &r.probe {
            return Err(why.clone());
        }
        if r.measured.is_none() {
            return Err(format!("{}: {}", r.channel, r.why));
        }
        // Of a clipped curve the levels are not known, nor the middle between them.
        if let Some(why) = clipped(What::Duty, r) {
            return Err(format!("{}: {why}", r.channel));
        }
        let ups: Vec<Cross> = r.cycles.edges.iter().filter(|e| e.up).copied().collect();
        if r.unsure == ONE_STEP || ups.len() < 2 {
            return Err(format!("{} does not have two complete rises well above the noise, so it has no cycle.", r.channel));
        }
        let longest = ups.windows(2).map(|w| w[1].time - w[0].time).fold(0., f64::max);
        if let Some(why) = uncounted(&r.cycles, longest) {
            return Err(format!("{}: {why}", r.channel));
        }
        periods.push((ups[ups.len() - 1].time - ups[0].time) / (ups.len() - 1) as f64);
        rises.push(ups);
    }
    let (ups, others) = (&rises[0], &rises[1]);
    // The same room as between the cycles of a clock that is stable.
    if (periods[1] / periods[0] - 1.).abs() > 0.05 {
        return Err(format!("{} and {} do not have the same frequency: {} and {}.", a.channel, b.channel, text(1. / periods[0], if unit.is_empty() { "" } else { "Hz" }), text(1. / periods[1], if unit.is_empty() { "" } else { "Hz" })));
    }
    // One rise too many cuts a cycle in two, of which the shorter part is at most half of it, and one that is missing makes two
    // cycles one. Beside a hundred others neither moves the frequency by much, and it need not lie beside the rise that is looked for.
    for (r, own) in [a, b].into_iter().zip(&rises) {
        let mut cycles: Vec<f64> = own.windows(2).map(|w| w[1].time - w[0].time).collect();
        cycles.sort_by(f64::total_cmp);
        let usual = cycles[cycles.len() / 2];
        if let Some(w) = own.windows(2).find(|w| !(0.6..=1.5).contains(&((w[1].time - w[0].time) / usual))) {
            return Err(format!("{} rises at {} and then {} later, and most of its cycles take {}: it has a rise too many or one is missing, so there is no one phase.", r.channel, text(w[0].time, unit), text(w[1].time - w[0].time, unit), text(usual, unit)));
        }
    }
    let middle = l.least.zip(l.most).map_or(0., |(x, y)| (x + y) / 2.);
    // A mean and a deviation are of values that lie beside each other: they are read beside the first one that is found, for
    // 179 and -179 degrees are two degrees apart, and their mean is not 0.
    let mut centre = (p.stat == Stat::Worst).then_some(middle);
    let mut all: Vec<Each> = vec![];
    for w in ups.windows(2) {
        let (start, whole) = (w[0].time, w[1].time - w[0].time);
        let turn = centre.unwrap_or(0.) / 360.;
        let expected = start + (turn - turn.round()) * whole;
        let Some(near) = others.iter().min_by(|x, y| (x.time - expected).abs().total_cmp(&(y.time - expected).abs())) else { continue };
        let beside = others.iter().filter(|x| (x.time - expected).abs() < 0.4 * whole).count();
        if (near.time - expected).abs() > 0.6 * whole {
            // At the ends of the capture its rise can lie outside of the file.
            if expected - 0.6 * whole < a.cycles.span.0 || expected + 0.6 * whole > a.cycles.span.1 {
                continue;
            }
            return Err(format!("{} has no rise that belongs to the one of {} at {}.", b.channel, a.channel, text(start, unit)));
        }
        if beside > 1 {
            return Err(format!("{} rises {beside} times beside the rise of {} at {}, so there is no one phase.", b.channel, a.channel, text(start, unit)));
        }
        let phase = 360. * (near.time - start) / whole;
        let to = *centre.get_or_insert(phase);
        let value = phase - 360. * ((phase - to) / 360.).round();
        let doubt = 360. / whole * (w[0].doubt + near.doubt + (phase / 360.).abs() * (w[0].doubt + w[1].doubt));
        all.push(Each { value, doubt, at: start, to: Some(near.time) });
    }
    if all.is_empty() {
        return Err(format!("No cycle of {} has the rise of {} in this capture.", a.channel, b.channel));
    }
    if p.stat != Stat::Worst {
        let (low, high) = all.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), e| (a.min(e.value), b.max(e.value)));
        if high - low > 180. {
            return Err(format!("The phase goes over more than half a turn in this capture, {}, so it has no mean and no standard deviation.", quarter_report::both(low, high, "°")));
        }
        let mean = all.iter().map(|e| e.value).sum::<f64>() / all.len() as f64;
        let turns = 360. * ((mean - middle) / 360.).round();
        if p.stat == Stat::Mean {
            all.iter_mut().for_each(|e| e.value -= turns);
        }
    }
    Ok(Many { all, mean_doubt: None, open: None, reads_low: false, noun: "cycles" })
}
