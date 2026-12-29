//! A limit that holds only for a part of the capture: `CH1 max <= 3 V from 20 us to 5 ms`. The time is that of the time
//! column of the file. What lies outside is not judged by this line, and the line says so on the page. A capture that does not
//! reach over the whole of that time, or has only a few samples in it, is Not checked, but a value beyond the limit that was
//! seen in it fails all the same.

use quarter_report::gaps;
use quarter_report::limits::Limit;

use super::{edges, every, judge, missing, scope, seconds, By, File, Judged, Row};
use crate::measure;

/// The time in which the limit with this index holds, in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Gate {
    /// Index in `Limits::all`.
    pub limit: usize,
    pub from: f64,
    pub to: f64,
}

const FROM: &str = " from ";
const TO: &str = " to ";

/// Where the time begins in a line that has one after its limit.
fn at(line: &str) -> Option<usize> {
    let i = line.to_ascii_lowercase().rfind(FROM)?;
    let head = &line[..i];
    (!line.starts_with('#') && (head.contains(['<', '>', '≤', '≥']) || head.contains(".."))).then_some(i)
}

/// The time of a line as it was written, "from 20 us to 5 ms", for the table and the page.
pub(crate) fn words(line: &str) -> Option<String> {
    let (line, _) = quarter_report::limits::requirement_of(line.trim()).ok()?;
    at(line).map(|i| line[i..].trim().to_string())
}

/// A line with a time as the limit without it, and the time. None when it has no time.
pub(super) fn line(written: &str) -> Option<Result<(Limit, f64, f64), String>> {
    let written = written.trim();
    let line = quarter_report::limits::requirement_of(written).map_or(written, |x| x.0);
    at(line).map(|i| read(written, i))
}

fn read(written: &str, i: usize) -> Result<(Limit, f64, f64), String> {
    let (line, requirement) = quarter_report::limits::requirement_of(written)?;
    let tail = &line[i + FROM.len()..];
    let k = tail.to_ascii_lowercase().find(TO).ok_or("write the time with both ends, such as: CH1 max <= 3 V from 20 us to 5 ms")?;
    let (from, to) = (seconds(&tail[..k])?, seconds(&tail[k + TO.len()..])?);
    if from >= to {
        return Err("the time has to go forward, such as: from 20 us to 5 ms".into());
    }
    let read = quarter_report::limits::Limits::read(&line[..i], &super::known(), scope::unit).map_err(|e| e.split_once("\": ").map_or(e.clone(), |x| x.1.to_string())).map_err(|e| super::cycles::shorter(&e, super::cycles::MORE))?;
    let mut l = read.all.into_iter().next().ok_or("no limit in front of the time")?;
    l.text = written.into();
    l.requirement = requirement;
    Ok((l, from, to))
}

/// Measures one channel in that time only and holds it.
pub(super) fn judge_in(l: &Limit, g: &Gate, r: &Row, f: &File, by: &By) -> Judged {
    let no = Judged::open;
    if !f.timed || f.assumed {
        return no("The file gives no time, or no unit for it, so a limit for a part of the time cannot be held. Name the unit in the time column, such as Time (s).".into());
    }
    if let Some(why) = f.time_differs() {
        return no(why.into());
    }
    let (Some(first), Some(last)) = (f.time.first().copied(), f.time.last().copied()) else { return no("The file has no samples.".into()) };
    let s = |v: f64| quarter_report::exact(v, "s");
    let dt = gaps::usual_step(&f.time).unwrap_or_else(|| every(f));
    // 20 us is a hair under the time that a file writes as 2e-05.
    let hair = 1e-6 * dt;
    let (a, z) = (f.time.partition_point(|t| *t < g.from - hair), f.time.partition_point(|t| *t <= g.to + hair));
    let time = f.time[a..z].to_vec();
    if time.is_empty() {
        return no(format!("The capture has no sample from {} to {}. It goes from {} to {}.", s(g.from), s(g.to), s(first), s(last)));
    }
    let y = r.samples[a..z].to_vec();
    let cut = if f.cut.is_some() {
        f.cut.clone()
    } else if g.from < first - dt - hair || g.to > last + dt + hair {
        Some(format!("The capture goes from {} to {}, and this limit asks for {} to {}.", s(first), s(last), s(g.from), s(g.to)))
    } else if y.len() < gaps::FEW {
        Some(format!("Only {} samples lie from {} to {}, too few to show what {} did in that time. It takes {} or more.", y.len(), s(g.from), s(g.to), r.channel, gaps::FEW))
    } else {
        None
    };
    let measured = measure::capture(&time, &y);
    let (rises, cycles) = edges(&time, &y, measured.as_ref(), r.step, r.unsure);
    let lost = y.iter().filter(|v| !v.is_finite()).count();
    let why = if measured.is_some() { String::new() } else if lost > 0 { format!("{lost} samples in this time have no number: empty, or beyond the screen.") } else { "There are too few samples in this time.".to_string() };
    // The end of the converter counts where the curve is at it in this time: a peak outside of it says nothing here.
    let span = |y: &[f64]| y.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
    let (all, here) = (span(&r.samples), span(&y));
    let ends = (r.ends.0 && here.0 <= all.0 + 0.5 * r.step, r.ends.1 && here.1 >= all.1 - 0.5 * r.step);
    let flat = (r.flat.0 && here.0 <= all.0 + 0.5 * r.step, r.flat.1 && here.1 >= all.1 - 0.5 * r.step);
    let part = Row {
        file: r.file,
        channel: r.channel.clone(),
        unit: r.unit.clone(),
        given: r.given,
        measured,
        rises,
        cycles,
        ends,
        flat,
        step: r.step,
        unsure: r.unsure,
        why,
        samples: y,
        band: r.band.as_ref().map(|_| Err("With a bandwidth, RMS and peak to peak are measured over the whole capture only. Take the time from this line, or the bandwidth from the list.".to_string())),
        // The scope measured this part on the range of the whole.
        range: r.range.max(all.0.abs()).max(all.1.abs()),
        // For the offset of the accuracy, which is in volts at the input.
        probe: r.probe.clone(),
    };
    let file = File {
        name: f.name.clone(),
        sha256: f.sha256.clone(),
        refused: None,
        missing: gaps::in_span(&f.time, g.from, g.to).map(|h| missing(h, true)),
        time,
        notes: f.notes.clone(),
        timed: true,
        assumed: false,
        cut,
        empty: vec![],
        unproven: f.unproven.clone(),
    };
    judge(l, &part, &file, by)
}
