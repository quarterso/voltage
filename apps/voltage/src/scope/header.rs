//! The lines above the data, compared with the data. A file can name its sample interval in its header and have other steps
//! in its time column, or name one unit in its header and another one over the column. Which of the two is correct is not
//! known then, so nothing that rests on it may pass.
//!
//! Only lines that have to agree with the column are a contradiction: a sample interval, and a sample rate or a duration
//! whose own number of samples is the number of rows. The others can honestly differ (the rate of an instrument that
//! exported fewer points, a clock that is not even) and are a warning. The volts per division, the seconds per division, the
//! trigger and the horizontal unit of the screen say nothing about the step, and are not compared.

use quarter_report::{beside, exact, gaps, text};

use super::{norm, unit, Channel};

/// How a note begins that says that the header and the time column are different.
const TIME_DIFFERS: &str = "The header and the time column are different: ";
/// What follows the name of a channel whose header names another unit than its column.
const UNIT_DIFFERS: &str = ": the header gives the unit ";
/// How a note begins that says that rows have more cells than the heading.
const TORN: &str = "More cells than the heading: ";
/// How a note begins that changes no verdict.
const WARNING: &str = "Warning: the header ";

/// Closer than this is the same: the file may have made both from one number with fewer digits.
const SAME: f64 = 1e-3;
/// Rounding of the header explains no more than this, however few digits it has: "1e-9" is not half a nanosecond.
const ROUNDED: f64 = 0.12;
/// A warning is for more than this.
const WORTH_SAYING: f64 = 0.01;
/// A clock of its own may be off its nominal interval by this much.
const DRIFT: f64 = 0.1;
/// More divisions than any screen has, with its position moved as far as it goes.
const DIVISIONS: f64 = 20.;

/// How a note begins that says that a channel has times of its own.
const OWN_TIME: &str = "Two time columns are different: ";
/// The note on a file whose rows went into one cell.
pub(super) const SWALLOWED: &str = "A quotation mark in a cell is not closed, so the rows after it were read as a part of that cell and are missing. Remove the mark, or export the file again.";

/// Why rows of this file are missing, though it was not cut off.
pub fn swallowed(notes: &[String]) -> Option<&str> {
    notes.iter().find(|n| *n == SWALLOWED).map(String::as_str)
}

/// Whether a cell holds rows of numbers: a remark can go over two lines, and none of them is a row.
pub(super) fn holds_rows(row: &[String]) -> bool {
    let is_row = |line: &str| [',', ';', '\t'].iter().any(|d| {
        let cells: Vec<&str> = line.split(*d).map(str::trim).collect();
        let number = |c: &&&str| c.parse::<f64>().is_ok() || d != &',' && c.replacen(',', ".", 1).parse::<f64>().is_ok();
        cells.first().is_some_and(|c| number(&c)) && cells.iter().filter(number).count() >= 2
    });
    row.iter().any(|c| c.contains('\n') && c.lines().skip(1).any(is_row))
}

/// The note on a channel behind a time column of its own.
pub(super) fn two_times(channel: &str) -> String {
    format!("{OWN_TIME}{channel} has a time column of its own, with other times than the first one. A capture has one time here, so no limit on time is checked. Save each channel with its own time in a file of its own.")
}

/// The note on a time column with one unit in its title and another one in the row of units.
pub(super) fn two_time_units(title: &str, below: &str) -> String {
    format!("{TIME_DIFFERS}the title gives the unit {}, and the row of units has {}. Which one is correct is not known, so no limit on time is checked. Correct the one that is wrong.", plain(title), plain(below))
}

/// Why no time of this capture is known, though it has times.
pub fn time_differs(notes: &[String]) -> Option<&str> {
    notes.iter().find(|n| n.starts_with(TIME_DIFFERS) || n.starts_with(OWN_TIME)).map(String::as_str)
}

/// Why the unit of this channel is not known, though the file names one.
pub fn unit_differs<'a>(notes: &'a [String], channel: &str) -> Option<&'a str> {
    notes.iter().find(|n| n.strip_prefix(channel).is_some_and(|rest| rest.starts_with(UNIT_DIFFERS))).map(String::as_str)
}

/// Which rows were not read because they have more cells than the heading names. No channel has a number there.
pub fn torn(notes: &[String]) -> Option<&str> {
    notes.iter().find(|n| n.starts_with(TORN)).map(String::as_str)
}

/// The note on `n` such rows, with the first of them in words.
pub(super) fn torn_rows(n: usize, first: &str) -> String {
    let more = match n { 0 | 1 => String::new(), 2 => " One more row is like it.".to_string(), n => format!(" {} more rows are like it.", n - 1) };
    format!("{TORN}{first}.{more} {}", crate::csv::TORN)
}

/// Whether a note is only a warning about the header: what was compared or checked stands.
pub(super) fn only_warns(note: &str) -> bool {
    note.starts_with(WARNING)
}

/// The note on a channel with two units.
pub(super) fn two_units(channel: &str, header: &str, title: &str) -> String {
    format!("{channel}{UNIT_DIFFERS}{}, and the column has {}. Which one is correct is not known, so the values are taken without a unit.", plain(header), plain(title))
}

/// The note on a unit in the header that no column has.
pub(super) fn unit_of_none(header: &str) -> String {
    format!("{WARNING}gives the unit {}, and no column has it. The units of the columns were used.", plain(header))
}

/// The note on a file with more rows than its header lists.
pub(super) fn more_rows(listed: f64, there: usize) -> String {
    format!("{WARNING}lists {listed} samples, and the file has {there}. All of them were used.")
}

fn plain(unit: &str) -> &str {
    unit.trim().trim_matches(['(', ')', '[', ']']).trim()
}

/// A channel whose values lie far outside of the screen that the header describes. The probe factor may be in one of the two
/// and not in the other. Some scopes write the scale without it, so this is a warning. `division` is the volts per division
/// and the offset, whose sign is not the same with every maker.
pub(super) fn off_the_screen(c: &Channel, division: Option<(f64, f64)>) -> Option<String> {
    let (scale, offset) = division?;
    // The scale is in the plain unit. A column in mV has other numbers.
    let of = match c.unit.as_deref() { None => "", Some(u) => unit(u).filter(|u| u.0 == 1.)?.1 };
    let far = |offset: f64| c.samples.iter().filter(|v| v.is_finite()).fold(0f64, |m, v| m.max((v + offset).abs()));
    let least = far(offset).min(far(-offset));
    (least > DIVISIONS * scale).then(|| format!("{WARNING}gives {} {} per division, and its values go up to {}. That fits on no screen, so the probe factor may be in one of them only. The values of the column were used.", c.name, exact(scale, of).trim_end(), text(far(0.), of).trim_end()))
}

/// The times of a capture in seconds, and what is known of how they were written.
pub(super) struct Times<'a> {
    pub time: &'a [f64],
    /// What the last written digit is worth, in seconds.
    pub digit: f64,
    /// What a number without a unit can be in, besides seconds: the unit of the time column, and the one of the header.
    pub scales: Vec<f64>,
}

/// The places behind the point and the exponent of a number as it is written.
fn places(t: &str) -> Option<(i32, Option<i32>)> {
    let (number, power) = match t.find(['e', 'E']) {
        Some(i) => (&t[..i], Some(t[i + 1..].parse::<i32>().ok()?)),
        None => (t, None),
    };
    Some((number.split_once('.').map_or(0, |(_, d)| d.len() as i32), power))
}

/// What the last digit of these cells is worth at the end of the column, where `largest` is the largest number. Of cells
/// whose zeros at the end were left out, the longest says it.
pub(super) fn digit<'a>(cells: impl Iterator<Item = &'a str>, largest: f64) -> f64 {
    let (mut fixed, mut power): (Option<i32>, Option<i32>) = (None, None);
    // "0" says nothing of the digits of the others.
    for c in cells.map(str::trim).filter(|c| c.parse::<f64>().is_ok_and(|v| v != 0.)) {
        if let Some((n, e)) = places(c) {
            let longest = if e.is_some() { &mut power } else { &mut fixed };
            *longest = Some(longest.map_or(n, |m| m.max(n)));
        }
    }
    let size = if largest > 0. { largest.log10().floor() as i32 } else { 0 };
    let (fixed, power) = (fixed.map(|n| 10f64.powi(-n)), power.map(|n| 10f64.powi(size - n)));
    // Both kinds in one column are numbers with all their digits, as Python writes them.
    match (fixed, power) {
        (Some(a), Some(b)) => a.min(b),
        (a, b) => a.or(b).unwrap_or(0.),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    /// The time from one sample to the next.
    Interval,
    Rate,
    /// The time of the whole capture.
    Span,
}

/// What the makers call it, without spaces and signs, in small letters.
fn kind(key: &str) -> Option<Kind> {
    match key {
        // Tektronix and Siglent; GW Instek; OWON; LabVIEW; Keysight; Yokogawa; loggers.
        "sampleinterval" | "samplinginterval" | "sampleperiod" | "samplingperiod" | "timeinterval" | "deltax" | "deltat" | "xinc" | "xincr" | "xincrement" | "hresolution" | "timestep" | "sampletime" | "dt" | "timeperpoint" | "loginterval" | "logginginterval" | "recordinginterval" | "scaninterval" | "interval" => Some(Kind::Interval),
        "samplerate" | "samplingrate" | "samplefrequency" | "samplingfrequency" | "scanrate" | "acquisitionrate" => Some(Kind::Rate),
        "duration" | "captureduration" | "recordduration" | "acquisitionduration" | "recordtime" | "recordingtime" | "timespan" | "capturetime" => Some(Kind::Span),
        _ => None,
    }
}

/// The number of samples of the export itself. Rigol's "Number of Data points" stands beside the rate of the instrument in
/// files of the screen, so it proves nothing about a rate.
fn is_count(key: &str) -> bool {
    matches!(key, "recordlength" | "memorylength" | "samples" | "numberofsamples" | "samplecount" | "numberofpoints" | "points" | "numpoints")
}

/// Samples per second as an instrument writes it: "MSa/s", "kHz", "S/s", "Msps".
fn rate(word: &str) -> Option<f64> {
    if let Some((k, "Hz")) = unit(word) {
        return Some(k);
    }
    let per = ["Samples/s", "samples/s", "Samples/sec", "samples/sec", "Sa/s", "SA/s", "sa/s", "Sa/S", "S/s", "s/s", "SPS", "Sps", "sps"];
    match per.iter().find_map(|p| word.trim().strip_suffix(*p))?.trim() {
        "" => Some(1.),
        "k" | "K" => Some(1e3),
        "M" => Some(1e6),
        "G" => Some(1e9),
        _ => None,
    }
}

/// "1,0uS" with a point. A comma before exactly three digits can stand for a thousand, so that is not read, except behind a zero.
fn with_point(t: &str) -> Option<String> {
    let (before, after) = t.split_once(',')?;
    let digits = after.bytes().take_while(u8::is_ascii_digit).count();
    let whole = before.strip_prefix(['+', '-']).unwrap_or(before);
    let sure = !whole.is_empty() && whole.bytes().all(|b| b.is_ascii_digit()) && digits > 0 && !after.contains([',', '.']);
    (sure && (digits != 3 || whole == "0")).then(|| format!("{before}.{after}"))
}

/// A number, how far its last digit may be off as a part of it, and the word behind it: "5.0uS", "Analog:0.0000000010".
fn amount(cell: &str) -> Option<(f64, f64, String)> {
    // "00:01:30" is a clock: 90 seconds, and not 30.
    let clock: Vec<&str> = cell.split(':').map(str::trim).collect();
    if (2..=3).contains(&clock.len()) && clock.iter().all(|p| p.parse::<f64>().is_ok()) {
        let v = clock.iter().fold(0f64, |a, p| a * 60. + p.parse::<f64>().unwrap_or(0.));
        return (v.is_finite() && v > 0.).then(|| (v, 0., "s".to_string()));
    }
    let t = cell.rsplit(':').map(str::trim).find(|p| !p.is_empty())?;
    let point = with_point(t);
    let t = point.as_deref().unwrap_or(t);
    if t.len() > 40 {
        return None;
    }
    // After a digit or a point, which are one byte, a text can always be cut.
    let end = (1..=t.len()).rev().find(|&i| matches!(t.as_bytes()[i - 1], b'0'..=b'9' | b'.') && t[..i].parse::<f64>().is_ok())?;
    let v: f64 = t[..end].parse().ok()?;
    let (n, e) = places(&t[..end])?;
    (v.is_finite() && v > 0.).then(|| (v, 0.5 * 10f64.powi(e.unwrap_or(0) - n) / v, t[end..].trim().to_string()))
}

/// A setting of the header: its name, the unit that stands in the name, and the cells behind it.
struct Setting {
    key: String,
    word: Option<String>,
    values: Vec<String>,
}

/// "Sample Interval,1e-6", "Sample Interval (us),1", "Time interval : 5.0uS" and "Sampling Rate =,1.0,GSa/s".
fn settings(head: &[Vec<String>]) -> Vec<Setting> {
    let name = |cell: &str| {
        let key = cell.split_once([':', '=']).map_or(cell, |x| x.0).trim();
        let known = |u: &str| rate(u).is_some() || unit(u).is_some();
        let inside = key.strip_suffix([')', ']']).and_then(|r| r.rsplit_once(['(', '['])).or_else(|| key.rsplit_once(" in ")).filter(|(_, u)| known(u));
        match inside {
            Some((n, u)) => (norm(n), Some(u.trim().to_string())),
            None => (norm(key), None),
        }
    };
    let ours = |key: &str| kind(key).is_some() || is_count(key);
    let mut out = vec![];
    for r in head {
        for (i, c) in r.iter().enumerate() {
            let (key, word) = name(c);
            if !ours(&key) {
                continue;
            }
            let rest = c.split_once([':', '=']).map_or("", |x| x.1).trim();
            let values: Vec<String> = if rest.is_empty() {
                // Numbers and units only: the next name ends them, and its number is not one of these.
                let ofthis = |c: &str| c.is_empty() || amount(c).is_some() || unit(c).is_some() || rate(c).is_some() || c.to_ascii_lowercase().contains("sec");
                r[i + 1..].iter().take(3).take_while(|c| ofthis(c.trim())).map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect()
            } else {
                vec![rest.to_string()]
            };
            out.push(Setting { key, word, values });
        }
    }
    out
}

/// One way to read what the header says: its number in seconds or in samples per second, and the sample intervals that it
/// can mean.
struct Reading {
    value: f64,
    steps: Vec<f64>,
    /// How far rounding can take it, as a part of it.
    rounded: f64,
}

/// Every way to read a setting. A number without a unit is in seconds, or in a unit that the file names elsewhere.
fn readings(s: &Setting, kind: Kind, t: &Times) -> Vec<Reading> {
    let n = t.time.len() as f64;
    let mut out = vec![];
    for (i, text) in s.values.iter().enumerate() {
        let Some((v, rounded, behind)) = amount(text) else { continue };
        // The unit is behind the number, in the next cell, or in the name.
        let next = s.values.get(i + 1).filter(|c| amount(c).is_none()).cloned();
        let word = if behind.is_empty() { next.or_else(|| s.word.clone()) } else { Some(behind) };
        // "Interval" alone can be of anything: only a time is ours.
        if s.key == "interval" && word.is_none() {
            continue;
        }
        let values: Vec<f64> = match (kind, word) {
            (Kind::Rate, None) => vec![v],
            (Kind::Rate, Some(w)) => rate(&w).map(|k| v * k).into_iter().collect(),
            (_, None) => std::iter::once(1.).chain(t.scales.iter().copied()).map(|k| v * k).collect(),
            (_, Some(w)) => match unit(&w) { Some((k, "s")) => vec![v * k], _ => vec![] },
        };
        for value in values {
            let steps = match kind {
                Kind::Interval => vec![value],
                Kind::Rate => vec![1. / value],
                Kind::Span => vec![value / (n - 1.), value / n],
            };
            out.push(Reading { value, steps, rounded });
        }
    }
    out
}

/// Whether the times are read off a clock that is not even, as a logger writes them, and are no multiples of one step.
fn own_clock(t: &Times, usual: f64) -> bool {
    let largest = t.time.iter().fold(0f64, |m, v| m.max(v.abs()));
    let room = 1.01 * t.digit + 1e-6 * usual + 4. * f64::EPSILON * largest;
    let odd = t.time.windows(2).map(|w| w[1] - w[0]).filter(|d| *d <= gaps::STEPS * usual && (d - usual).abs() > room).count();
    odd >= (t.time.len() / 100).max(3)
}

/// What the header says about the time and the time column does not: at most one contradiction, and the warnings.
pub(super) fn beside_times(head: &[Vec<String>], t: &Times) -> Vec<String> {
    let n = t.time.len();
    let all = settings(head);
    if n < 3 || !all.iter().any(|s| kind(&s.key).is_some()) {
        return vec![];
    }
    let mean = (t.time[n - 1] - t.time[0]) / (n - 1) as f64;
    if !(mean.is_finite() && mean > 0.) {
        return vec![];
    }
    let usual = gaps::usual_step(t.time).unwrap_or(mean);
    // Samples that are missing make the mean longer, and not the interval.
    let holes = gaps::first(t.time).is_some();
    let fits = |step: f64, rounded: f64| {
        let near = |is: f64, digit: f64| (step - is).abs() <= step * rounded.clamp(SAME, ROUNDED) + digit;
        near(mean, t.digit / (n - 1) as f64) || holes && near(usual, t.digit)
    };
    let counts: Vec<f64> = all.iter().filter(|s| is_count(&s.key)).flat_map(|s| s.values.iter().filter_map(|c| amount(c)).map(|a| a.0)).collect();
    let of_this = |count: f64| (count - n as f64).abs() <= 1.;
    // The lowest and the highest value of each interval are two rows of it.
    let envelope = head.iter().any(|r| r.first().is_some_and(|c| matches!(norm(c).as_str(), "pointformat" | "ptfmt" | "acquisitionmode" | "acquiremode")) && r.iter().skip(1).any(|c| { let c = norm(c); c.starts_with("env") || c.starts_with("peak") }));
    let (mut differs, mut warnings): (Option<String>, Vec<String>) = (None, vec![]);
    for (s, kind) in all.iter().filter_map(|s| Some((s, kind(&s.key)?))) {
        let read = readings(s, kind, t);
        if read.is_empty() || read.iter().any(|r| r.steps.iter().any(|step| fits(*step, r.rounded))) {
            continue;
        }
        // Of the ways to read it, the one that comes closest is told.
        let off = |step: f64| (step / mean).ln().abs();
        let Some((r, step)) = read.iter().flat_map(|r| r.steps.iter().map(move |s| (r, *s))).min_by(|a, b| off(a.1).total_cmp(&off(b.1))) else { continue };
        let times = step / mean;
        let half = envelope && [0.5f64, 2.].iter().any(|k| (times / *k - 1.).abs() <= 0.02);
        // As long as what was recorded, with another number of samples: thinned out, or with points put in between.
        let same_span = counts.iter().any(|c| !of_this(*c) && (*c * step / (n as f64 * mean) - 1.).abs() <= 0.02 + 1. / n as f64 + 1. / *c);
        let drifts = (times - 1.).abs() <= DRIFT && own_clock(t, usual);
        let must = kind == Kind::Interval || counts.iter().any(|c| of_this(*c));
        let every = beside(step, &[mean], "s");
        let said = match kind {
            Kind::Interval => format!("gives a sample interval of {every}"),
            Kind::Rate => format!("gives a sample rate of {}, one sample every {every}", exact(r.value, "Sa/s")),
            Kind::Span => format!("gives a duration of {} for {n} samples, one every {every}", exact(r.value, "s")),
        };
        let column = beside(mean, &[step], "s");
        if must && !half && !same_span && !drifts {
            differs.get_or_insert_with(|| format!("{TIME_DIFFERS}the header {said}, and the time column has one every {column}. Which one is correct is not known, so no limit on time is checked. Export the file again, or correct the one that is wrong."));
        } else if (times - 1.).abs() > WORTH_SAYING {
            warnings.push(format!("{WARNING}{said}, and the time column has one every {column}. The time column was used. The two can differ when the file has fewer or more points than were recorded, or when its clock is not even."));
        }
    }
    differs.into_iter().chain(warnings).collect()
}

/// How many samples the header counts, when the file has fewer of the same steps: its end is missing. A number of points alone can
/// be that of the memory, so it counts only beside a step that is that of the column. The number of samples counts also without one.
/// Fewer points over the same time were thinned out, and all of the time is there.
pub(super) fn fewer_rows(head: &[Vec<String>], t: &Times) -> Option<f64> {
    let n = t.time.len();
    if n < 3 {
        return None;
    }
    let all = settings(head);
    let mean = (t.time[n - 1] - t.time[0]) / (n - 1) as f64;
    let usual = gaps::usual_step(t.time).unwrap_or(mean);
    let steps: Vec<f64> = all.iter().filter_map(|s| Some((s, kind(&s.key).filter(|k| *k != Kind::Span)?))).flat_map(|(s, k)| readings(s, k, t)).flat_map(|r| r.steps).collect();
    let fits = steps.iter().any(|s| (s / usual - 1.).abs() <= WORTH_SAYING);
    // "1000", "1000 pts": with another word behind it, such as "16 avg" or "10k", it is something else.
    let count = |c: &String| amount(c).filter(|a| a.0.fract() == 0. && matches!(norm(&a.2).as_str(), "" | "pts" | "points" | "samples" | "sa")).map(|a| a.0);
    let sure = |key: &str| matches!(key, "samples" | "numberofsamples" | "samplecount");
    all.iter().filter(|s| is_count(&s.key) && s.key != "recordlength" && (fits || steps.is_empty() && sure(&s.key))).filter_map(|s| s.values.first().and_then(count)).find(|c| *c > n as f64 + 1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows with this step, their times written by `write`, under this header.
    fn notes(head: &str, n: usize, step: f64, write: impl Fn(f64) -> String) -> Vec<String> {
        let cells: Vec<String> = (0..n).map(|i| write(i as f64 * step)).collect();
        let time: Vec<f64> = cells.iter().map(|c| c.parse().unwrap()).collect();
        let head: Vec<Vec<String>> = head.lines().map(|l| l.split(',').map(String::from).collect()).collect();
        beside_times(&head, &Times { time: &time, digit: digit(cells.iter().map(String::as_str), time[n - 1]), scales: vec![1.] })
    }

    fn fixed(t: f64) -> String {
        format!("{t:.9}")
    }

    #[test]
    fn every_way_to_write_an_interval_is_compared_with_the_column() {
        // 0.1 us in the column. Each of these says 1 us, and its twin 0.1 us.
        for (wrong, good) in [
            ("Sample Interval,1.0e-06", "Sample Interval,1.0e-07"),
            ("Sample Interval,Analog:0.0000010000", "Sample Interval,Analog:0.0000001000"),
            ("Sample Interval,,Digital:0.0000010000", "Sample Interval,,Digital:0.0000001000"),
            ("Sample Interval (us),1.0", "Sample Interval (us),0.10"),
            ("Sample Interval,1.0,us", "Sample Interval,0.10,us"),
            ("Time interval : 1.0uS", "Time interval : 0.10uS"),
            ("Sampling Period,1.000E-06", "Sampling Period,1.000E-07"),
            ("Delta_X,1.000E-6,1.000E-6", "Delta_X,1.000E-7,1.000E-7"),
            ("XInc:1.0E-06", "XInc:1.0E-07"),
            ("HResolution,1.0000000E-06", "HResolution,1.0000000E-07"),
            ("#Samples: 1000\n#Sample rate: 1000000Hz", "#Samples: 1000\n#Sample rate: 10000000Hz"),
            ("Record Length,1000\nSample Rate,1.0 MSa/s", "Record Length,1000\nSample Rate,10.0 MSa/s"),
            ("Samples,1000\nDuration,1.000 ms", "Samples,1000\nDuration,100.0 us"),
        ] {
            let said = notes(wrong, 1000, 1e-7, fixed);
            assert!(said.len() == 1 && time_differs(&said).is_some_and(|w| w.contains("1.00 µs") && w.contains("100 ns")), "{wrong}: {said:?}");
            assert_eq!(notes(good, 1000, 1e-7, fixed), Vec::<String>::new(), "{good}");
        }
    }

    #[test]
    fn what_rounding_explains_is_no_contradiction() {
        // 400 ps with 10 places in the header, and 3 digits in the column of a capture that begins at 0.
        assert!(notes("Sample Interval,Analog:0.0000000004", 5000, 4e-10, |t| format!("{t:.2e}")).is_empty());
        // 3.33 us in the header, a third of 10 us in the column, and one digit in the header.
        assert!(notes("Sample Interval,3.33e-6", 3000, 1e-5 / 3., |t| format!("{t:e}")).is_empty());
        assert!(notes("Sample Interval,3e-6", 3000, 1e-5 / 3., |t| format!("{t:e}")).is_empty());
        // The column has whole microseconds for steps of 1.25 us.
        assert!(notes("Sample Interval,1.25e-6", 1000, 1.25e-6, |t| format!("{t:.6}")).is_empty());
        // Two digits of a wrong number explain nothing.
        assert!(time_differs(&notes("Sample Interval,4.0e-6", 3000, 1e-5 / 3., |t| format!("{t:e}"))).is_some());
    }

    #[test]
    fn a_number_of_one_digit_does_not_explain_half_or_twice_the_step() {
        let exp = |t: f64| format!("{t:e}");
        for (head, step) in [("Sample Interval,1e-9", 5e-10), ("Sample Interval,1e-6", 1.4e-6), ("#Samples: 1000\n#Sample rate: 1GSa/s", 8e-10)] {
            assert!(time_differs(&notes(head, 1000, step, exp)).is_some(), "{head}");
        }
        assert!(notes("Sample Interval,5e-10", 1000, 5e-10, exp).is_empty());
        assert!(notes("#Samples: 1000\n#Sample rate: 1.25GSa/s", 1000, 8e-10, exp).is_empty());
    }

    #[test]
    fn a_cell_that_is_no_unit_does_not_hide_the_interval() {
        for after in ["CH1", "Horizontal Offset,1.0e-07", "Trigger Point,500"] {
            assert!(time_differs(&notes(&format!("Sample Interval,1.0e-06,{after}"), 1000, 1e-7, fixed)).is_some(), "{after}");
        }
        for after in ["CH1", "Horizontal Offset,1.0e-06", "Trigger Point,500", "s"] {
            assert!(notes(&format!("Sample Interval,1.0e-07,{after}"), 1000, 1e-7, fixed).is_empty(), "{after}");
        }
    }

    #[test]
    fn a_decimal_comma_in_the_header_is_read() {
        // A file with semicolons: the comma is in the cell. 0.1 us in the column.
        let said = |cells: &[&str]| {
            let time: Vec<f64> = (0..1000).map(|i| f64::from(i) * 1e-7).collect();
            beside_times(&[cells.iter().map(|c| c.to_string()).collect()], &Times { time: &time, digit: 1e-9, scales: vec![1.] })
        };
        for (wrong, good) in [(["Time interval : 1,0uS", ""], ["Time interval : 0,10uS", ""]), (["Sample Interval", "Analog:1,0E-06"], ["Sample Interval", "Analog:1,0E-07"]), (["Time Step", "0,000001"], ["Time Step", "0,0000001"])] {
            assert!(time_differs(&said(&wrong)).is_some(), "{wrong:?}");
            assert!(said(&good).is_empty(), "{good:?}");
        }
        assert_eq!((with_point("1,000"), with_point("1,000,000"), with_point("0,001").as_deref()), (None, None, Some("0.001")));
    }

    #[test]
    fn a_clock_in_the_header_is_its_seconds() {
        assert!(notes("Log Interval,00:01:30", 100, 90., fixed).is_empty());
        assert!(notes("Log Interval : 00:00:10", 100, 10., fixed).is_empty());
        assert!(time_differs(&notes("Log Interval,00:00:30", 100, 90., fixed)).is_some());
    }

    #[test]
    fn a_header_that_can_honestly_differ_is_a_warning() {
        // The rate of the instrument over an export of the screen, also with Rigol's number of points.
        for head in ["Sample Rate,1.0 GSa/s", "\"Sampling Rate =\",1.0GSa/s\n\"Number of Data points =\",1000", "Duration,10 s", "Record Length,10000\nSample Interval,1.0e-8", "Point Format,ENV\nSample Interval,2.0e-7"] {
            let said = notes(&head.replace('"', ""), 1000, 1e-7, fixed);
            assert!(said.len() == 1 && time_differs(&said).is_none() && only_warns(&said[0]), "{head}: {said:?}");
        }
        // A logger that is asked for 100 ms and takes 98 to 108.
        let clock = |t: f64| { let i = (t / 0.1).round(); format!("{:.3}", i * 0.103 + [0., 0.005, -0.004, 0.002][i as usize % 4]) };
        let said = notes("Sample interval,100,ms", 1000, 0.1, clock);
        assert!(said.len() == 1 && only_warns(&said[0]), "{said:?}");
        // Nothing here is about the step.
        assert!(notes("Horizontal Scale,1e-3\nTime Scale (s/DIV),1E-7\nTrigger Point,500\nHorizontal Units,us\nInterval,5", 1000, 1e-7, fixed).is_empty());
    }

    #[test]
    fn a_time_without_samples_does_not_make_the_interval_wrong() {
        let time: Vec<f64> = (0..1000).filter(|i| !(300..900).contains(i)).map(|i| f64::from(i) * 1e-7).collect();
        let head = |v: &str| vec![vec!["Sample Interval".to_string(), v.to_string()]];
        let t = || Times { time: &time, digit: 1e-9, scales: vec![1.] };
        assert!(beside_times(&head("1.0e-7"), &t()).is_empty());
        assert!(time_differs(&beside_times(&head("1.0e-6"), &t())).is_some());
    }

    #[test]
    fn a_scale_that_the_values_do_not_fit_is_a_warning() {
        let c = |v: f64| Channel { name: "CH1".into(), unit: Some("V".into()), samples: vec![0., v] };
        assert!(off_the_screen(&c(33.), Some((1., 0.))).is_some_and(|n| only_warns(&n) && n.contains("33.0 V")));
        assert!(off_the_screen(&c(3.3), Some((1., 0.))).is_none() && off_the_screen(&c(33.), None).is_none());
        // 48 V moved down on the screen, with either sign of the offset.
        assert!(off_the_screen(&Channel { samples: vec![47.9, 48.1], ..c(0.) }, Some((0.1, -48.))).is_none());
        assert!(off_the_screen(&Channel { samples: vec![47.9, 48.1], ..c(0.) }, Some((0.1, 48.))).is_none());
    }
}
