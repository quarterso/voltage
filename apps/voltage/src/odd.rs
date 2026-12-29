//! Which capture is different from the others: one measurement of one channel in every capture of a folder, the one that is
//! furthest from the middle value on top.
//!
//! The middle value is the median: as many captures are above it as below, so one capture that is far off does not move it, as
//! it would move a mean. The usual distance is the median of the distances from it: half of the captures are at least that near.
//! A capture is called different when it is more than [`FAR`] times that far away, and further than the steps and the samples of
//! the files leave open. With fewer than [`FEWEST`] values nobody can say which of them is the usual one, and none is called
//! different. It is only said that a capture is different, never why, and never that it is a fault: a limit decides that.
//!
//! The numbers are those of [`bench::value`], as in the Excel table and the checks.

use quarter_report::text;
use serde_json::{Value, json};

use crate::bench::{self, Bench, What};

/// With fewer values none is called different.
pub const FEWEST: usize = 4;

/// So many times the usual distance is far. Of captures that differ only by chance (a normal distribution, tried 8000 times for
/// each number of captures) this calls one different in 5 of 100 folders with four captures, and in 1 of 100 with ten.
pub const FAR: f64 = 10.;

/// Under this part of the largest value a difference is the rounding of the computer.
const DUST: f64 = 1e-9;

/// A value, and how far it may be off.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct One {
    pub value: f64,
    pub doubt: f64,
}

/// How values lie around their middle one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ranked {
    pub middle: f64,
    /// Half of the values are at least this near to the middle one.
    pub usual: f64,
    /// None is further from the middle than the doubt.
    pub agree: bool,
    /// For each value that was given its distance from the middle one, below it with a minus, and whether it is different.
    pub all: Vec<(f64, bool)>,
}

/// The middle one of these, or the mean of the two in the middle. 0 when there is none.
fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    match v.len() {
        0 => 0.,
        n if n % 2 == 1 => v[n / 2],
        n => v[n / 2 - 1] / 2. + v[n / 2] / 2.,
    }
}

/// Every value has to be a number.
pub fn rank(values: &[One]) -> Ranked {
    let middle = median(values.iter().map(|o| o.value).collect());
    let dust = DUST * values.iter().fold(0f64, |m, o| m.max(o.value.abs()));
    let usual = Some(median(values.iter().map(|o| (o.value - middle).abs()).collect())).filter(|u| *u > dust).unwrap_or(0.);
    let doubt = |o: &One| if o.doubt.is_finite() { o.doubt.max(0.) } else { f64::INFINITY };
    // The middle value has a doubt too: that of a usual capture.
    let of_middle = median(values.iter().map(doubt).collect());
    let clear = |o: &One| (o.value - middle).abs() > (doubt(o) + of_middle).max(dust);
    let all = values.iter().map(|o| (o.value - middle, values.len() >= FEWEST && clear(o) && (o.value - middle).abs() > FAR * usual)).collect();
    Ranked { middle, usual, agree: !values.iter().any(clear), all }
}

/// One capture in the table.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Its file, by its number in the bench.
    pub file: usize,
    /// Its channel, by its number in the bench. None when the file does not have it.
    pub row: Option<usize>,
    pub name: String,
    /// What was measured, or why there is no value to compare.
    pub value: Result<f64, String>,
    /// How far it is from the middle value, below it with a minus.
    pub off: f64,
    pub different: bool,
}

/// All captures for one channel and one measurement: the different ones first, then by their distance from the middle value,
/// and last those without a value.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub channel: String,
    pub what: What,
    pub unit: String,
    pub middle: f64,
    pub usual: f64,
    pub agree: bool,
    pub lines: Vec<Line>,
}

/// The channels that can be picked, each once, in the order of the files.
pub fn channels(b: &Bench) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for r in &b.rows {
        if !all.contains(&r.channel) && !all.iter().any(|c| bench::same_name(c, &r.channel)) {
            all.push(r.channel.clone());
        }
    }
    all
}

pub fn table(b: &Bench, channel: &str, what: What) -> Table {
    let mut found: Vec<(Line, Option<One>)> = vec![];
    for (i, f) in b.files.iter().enumerate() {
        let rows = if f.refused.is_some() { vec![] } else { bench::named(&b.rows, f, i, channel) };
        if rows.is_empty() {
            let why = f.refused.as_ref().map_or_else(|| bench::without(f, channel), |e| format!("The file was not read: {}.", e.trim_end_matches('.')));
            found.push((Line { file: i, row: None, name: f.name.clone(), value: Err(why), off: 0., different: false }, None));
        }
        let several = rows.len() > 1;
        for k in rows {
            let r = &b.rows[k];
            // As for a limit: of a file that was cut off, or has a hole, nobody knows the value of the whole.
            let read = match (&r.probe, f.broken()) {
                (Some(Err(why)), _) => Err(why.clone()),
                (_, Some(why)) => Err(why.clone()),
                _ => bench::value_and_doubt(what, r, f),
            };
            let read = read.and_then(|(value, doubt)| if value.is_finite() { Ok(One { value, doubt }) } else { Err("The value is not a number.".to_string()) });
            let name = if several { format!("{}, {}", f.name, r.channel) } else { f.name.clone() };
            let one = read.as_ref().ok().copied();
            found.push((Line { file: i, row: Some(k), name, value: read.map(|o| o.value), off: 0., different: false }, one));
        }
    }
    // Volts are not compared with amperes. The unit of most captures counts, and of two that are as common the one that came first.
    let unit_of = |l: &Line| l.row.map_or("", |k| what.unit(&b.rows[k].unit));
    let units: Vec<&str> = found.iter().filter(|x| x.1.is_some()).map(|x| unit_of(&x.0)).collect();
    let unit = units.iter().rev().max_by_key(|u| (units.iter().filter(|o| o == u).count(), !u.is_empty())).map_or(String::new(), |u| u.to_string());
    for (l, one) in found.iter_mut().filter(|x| x.1.is_some()) {
        let here = unit_of(&*l);
        if here != unit {
            let (this, most) = (if here.is_empty() { "without a unit".to_string() } else { format!("in {here}") }, if unit.is_empty() { "without one".to_string() } else { format!("in {unit}") });
            (l.value, *one) = (Err(format!("{channel} is {this} in this file and {most} in most of the others, so it is not compared.")), None);
        }
    }
    let ranked = rank(&found.iter().filter_map(|x| x.1).collect::<Vec<_>>());
    for ((l, _), (off, different)) in found.iter_mut().filter(|x| x.1.is_some()).zip(&ranked.all) {
        (l.off, l.different) = (*off, *different);
    }
    let mut lines: Vec<Line> = found.into_iter().map(|x| x.0).collect();
    lines.sort_by(|a, b| (a.value.is_err(), !a.different).cmp(&(b.value.is_err(), !b.different)).then(b.off.abs().total_cmp(&a.off.abs())));
    Table { channel: channel.trim().into(), what, unit, middle: ranked.middle, usual: ranked.usual, agree: ranked.agree, lines }
}

/// What the number of a capture is of, where it has many of them.
pub fn of_many(what: What) -> &'static str {
    match what {
        What::PositiveWidth | What::NegativeWidth => "The value of a capture is the mean of all its pulses.",
        What::Rise => "The value of a capture is its slowest rise.",
        What::Fall => "The value of a capture is its slowest fall.",
        What::Overshoot | What::Undershoot => "The value of a capture is the largest of all its edges.",
        _ => "",
    }
}

impl Table {
    /// The channel and the measurement: "CH1 max".
    pub fn title(&self) -> String {
        format!("{} {}", self.channel, if self.what == What::Rms { "RMS".to_string() } else { self.what.name().to_lowercase() })
    }

    /// The answer in words.
    pub fn says(&self) -> String {
        let t = |v: f64| text(v, &self.unit);
        let measured: Vec<(&Line, f64)> = self.lines.iter().filter_map(|l| Some((l, *l.value.as_ref().ok()?))).collect();
        let (n, lost) = (measured.len(), self.lines.len() - measured.len());
        let different = measured.iter().filter(|m| m.0.different).count();
        let half = if self.usual > 0. { format!("Half of the captures are within {} of the middle value.", t(self.usual)) } else { "At least half of the captures have the middle value.".to_string() };
        let mut s = match measured.first() {
            None => return "No capture has a value to compare. The table gives the reasons.".into(),
            Some(_) if n < FEWEST => format!("Only {n} {} a value. With fewer than four, none is called different. They are only sorted: the one furthest from the middle value of {} is first.", if n == 1 { "capture has" } else { "captures have" }, t(self.middle)),
            Some((l, v)) if l.different => {
                let more = if different > 1 { format!(" In all, {different} captures are different from the others.") } else { String::new() };
                format!("{} is the most different from the others: {}. That is {} the middle value of {}. {half}{more}", l.name, t(*v), self.off(l), t(self.middle))
            }
            Some(_) if self.agree => format!("All {n} captures agree: the differences are no larger than the steps and samples of the files can show."),
            Some((l, v)) => format!("No capture stands out from the others. The one furthest from the middle value of {} is {} with {}. {half}", t(self.middle), l.name, t(*v)),
        };
        match lost {
            0 => {}
            1 => s += " 1 capture has no value to compare and stands last, with the reason.",
            _ => s += &format!(" {lost} captures have no value to compare and stand last, with the reason."),
        }
        s
    }

    /// How far a capture is from the middle value: "600 mV above".
    pub fn off(&self, l: &Line) -> String {
        if l.off == 0. { "at".into() } else { format!("{} {}", text(l.off.abs(), &self.unit), if l.off > 0. { "above" } else { "below" }) }
    }

    /// The same in a column of its own.
    pub fn distance(&self, l: &Line) -> String {
        if l.off == 0. { "the middle value".into() } else { self.off(l) }
    }

    /// Why a capture is called different. Empty for the others.
    pub fn why(&self, l: &Line) -> String {
        match l.different {
            false => String::new(),
            true if self.usual > 0. => format!("Different from the others: {:.0} times as far from the middle value as the nearer half of the captures.", (l.off / self.usual).abs()),
            true => "Different from the others: at least half of them have the middle value.".into(),
        }
    }

    /// The table for a terminal.
    pub fn words(&self) -> String {
        let mut s = format!("Which capture is different in {}: {}\n", self.title(), self.says());
        if !of_many(self.what).is_empty() {
            s += &format!("{}\n", of_many(self.what));
        }
        let wide = self.lines.iter().map(|l| l.name.chars().count()).max().unwrap_or(0);
        for l in &self.lines {
            s += format!("  {:<wide$}  {}", l.name, match &l.value {
                Ok(v) => format!("{:<10}  {:<16}  {}", text(*v, &self.unit), self.distance(l), if l.different { "different from the others" } else { "" }),
                Err(why) => format!("no value: {why}"),
            }).trim_end();
            s.push('\n');
        }
        s
    }

    pub fn json(&self) -> Value {
        let any = self.lines.iter().any(|l| l.value.is_ok());
        let lines: Vec<Value> = self.lines.iter().map(|l| json!({"capture": l.name, "value": l.value.as_ref().ok(), "from_middle": l.value.is_ok().then_some(l.off), "different": l.different, "why_not": l.value.as_ref().err()})).collect();
        json!({"channel": self.channel, "measurement": self.what.key(), "unit": self.unit, "middle": any.then_some(self.middle), "usual_distance": any.then_some(self.usual), "captures": lines, "says": self.says()})
    }
}

/// The channel and the measurement of a text such as "CH1 max", as they are typed in a limit.
pub fn asked(b: &Bench, words: &str) -> Result<(String, What), String> {
    let words = words.trim();
    let split = words.match_indices(char::is_whitespace).find_map(|(i, _)| Some((words[..i].trim(), What::of(words[i..].trim())?)));
    let Some((channel, what)) = split.filter(|x| !x.0.is_empty()) else {
        return Err(format!("\"{words}\" is not a channel and a measurement, such as \"CH1 max\". The measurements are {}", What::ALL.map(|w| w.name().to_lowercase()).join(", ")));
    };
    if channel.contains('*') {
        return Err(format!("\"{channel}\" can be several channels. Name one"));
    }
    if !b.files.iter().enumerate().any(|(i, f)| !bench::named(&b.rows, f, i, channel).is_empty()) {
        let has = channels(b);
        return Err(format!("no capture has a channel {channel}. {}", if has.is_empty() { "No channel was read".to_string() } else { format!("The channels are {}", has.join(", ")) }));
    }
    Ok((channel.into(), what))
}

/// The beginning of a limit on this channel and measurement: all but the sign and the number, which a person types. An error when a
/// limit cannot name the channel, as with a colon in its name.
pub fn limit_line(channel: &str, what: What, unit: &str) -> Result<String, String> {
    let line = format!("{} {} ", channel.trim(), what.name().to_lowercase());
    let whole = bench::limits(&format!("{line}<= 1 {}", if unit.is_empty() { "V" } else { unit }));
    let reads = whole.is_ok_and(|a| matches!(a.limits.all.as_slice(), [l] if l.file.is_none() && l.what == what.name() && l.of == channel.trim()));
    if reads { Ok(line) } else { Err(format!("A limit cannot name {channel} as it is written in the file, so the line was not started")) }
}

/// The text of the limits with this line at its end, once: pressed twice, the line that was started is still the last one.
pub fn with_line(text: &str, line: &str) -> String {
    let text = text.trim_end();
    let before = text.strip_suffix(line.trim()).filter(|t| t.is_empty() || t.ends_with('\n')).unwrap_or(text).trim_end();
    if before.is_empty() { line.into() } else { format!("{before}\n{line}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranked(values: &[f64], doubt: f64) -> Ranked {
        rank(&values.iter().map(|v| One { value: *v, doubt }).collect::<Vec<_>>())
    }

    fn different(values: &[f64], doubt: f64) -> Vec<usize> {
        ranked(values, doubt).all.iter().enumerate().filter(|x| x.1.1).map(|x| x.0).collect()
    }

    #[test]
    fn one_far_value_is_different_and_does_not_move_the_middle() {
        let r = ranked(&[3.30, 3.32, 3.92, 3.31, 3.29], 0.001);
        assert!((r.middle - 3.31).abs() < 1e-12 && (r.usual - 0.01).abs() < 1e-9, "{r:?}");
        assert_eq!(different(&[3.30, 3.32, 3.92, 3.31, 3.29], 0.001), [2]);
        // A mean would have been pulled up by it, and one below counts as one above.
        assert_eq!(different(&[3.30, 3.32, 2.70, 3.31, 3.29], 0.001), [2]);
        assert!(ranked(&[3.30, 3.32, 2.70, 3.31, 3.29], 0.001).all[2].0 < 0.);
    }

    #[test]
    fn fewer_than_four_values_are_never_called_different() {
        for v in [&[1., 1., 900.][..], &[1., 900.], &[900.], &[]] {
            assert!(different(v, 0.).is_empty(), "{v:?}");
        }
        assert_eq!(different(&[1., 1., 1., 900.], 0.), [3], "four are enough");
    }

    /// The usual distance is 0 then, and nothing is divided by it.
    #[test]
    fn when_most_values_are_the_same_one_other_is_different_and_equal_ones_are_not() {
        assert!(different(&[3.3; 6], 0.).is_empty() && ranked(&[3.3; 6], 0.).agree);
        let r = ranked(&[3.3, 3.3, 3.3, 3.4], 0.01);
        assert_eq!((r.usual, r.all[3].1, r.agree), (0., true, false));
        // The dust of a sum is no difference.
        assert!(different(&[0.3, 0.3, 0.3, 0.1 + 0.2], 0.).is_empty() && ranked(&[0.3, 0.3, 0.3, 0.1 + 0.2], 0.).agree);
        assert!(different(&[0.; 4], 0.).is_empty());
    }

    /// 0.1 V apart, and each of the two may be off by 0.06 V: nobody can say that they differ.
    #[test]
    fn a_difference_inside_the_doubt_is_none() {
        let r = ranked(&[3.3, 3.3, 3.3, 3.4], 0.06);
        assert!(r.agree && !r.all[3].1);
        assert_eq!(different(&[3.3, 3.3, 3.3, 3.4], 0.04), [3]);
        // One that nobody can tell is not called different, and takes nothing from the others.
        let mut v: Vec<One> = [3.3, 3.3, 3.3, 3.3, 9., 9.].map(|value| One { value, doubt: 0.01 }).into();
        v[5].doubt = f64::INFINITY;
        assert_eq!(rank(&v).all.iter().map(|a| a.1).collect::<Vec<_>>(), [false, false, false, false, true, false]);
        v[5].doubt = f64::NAN;
        assert!(!rank(&v).all[5].1);
    }

    #[test]
    fn values_that_are_spread_and_two_groups_have_no_different_one() {
        assert!(different(&[1., 2., 3., 4., 5., 6.], 0.).is_empty());
        assert!(different(&[1., 1., 1., 5., 5., 5.], 0.).is_empty(), "nobody can say which half is the usual one");
        assert!(!ranked(&[1., 2., 3., 4.], 0.).agree);
    }

    #[test]
    fn two_far_ones_of_many_are_both_different() {
        assert_eq!(different(&[10., 10.1, 9.9, 10., 10.1, 9.9, 10., 14., 6.], 0.), [7, 8]);
    }

    /// A folder with one capture for each of these heights: a square wave from 0 V.
    fn boards(tag: &str, tops: &[f64]) -> Bench {
        let dir = std::env::temp_dir().join(format!("voltage-odd-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (n, top) in tops.iter().enumerate() {
            let text = (0..500).fold("Time (s),CH1 (V),CH2 (V)\n".to_string(), |a, i| a + &format!("{:e},{},{}\n", f64::from(i) * 1e-5, if i % 100 < 50 { 0. } else { *top }, i % 40));
            std::fs::write(dir.join(format!("board-{}.csv", n + 1)), text).unwrap();
        }
        let b = bench::read(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        b
    }

    fn names(t: &Table) -> Vec<&str> {
        t.lines.iter().map(|l| l.name.as_str()).collect()
    }

    #[test]
    fn the_different_capture_is_first_and_said_in_words() {
        let b = boards("first", &[3.3, 3.3, 3.9, 3.3, 3.2]);
        let t = table(&b, "CH1", What::Highest);
        assert_eq!(names(&t), ["board-3.csv", "board-5.csv", "board-1.csv", "board-2.csv", "board-4.csv"]);
        assert_eq!(t.lines.iter().map(|l| l.different).collect::<Vec<_>>(), [true, false, false, false, false], "0.1 V is within what a curve of two values can show");
        assert_eq!(t.says(), "board-3.csv is the most different from the others: 3.90 V. That is 600 mV above the middle value of 3.30 V. At least half of the captures have the middle value.");
        assert!(t.words().contains("\n  board-3.csv  3.90 V") && t.words().contains("600 mV above") && t.words().contains("different from the others\n"), "{}", t.words());
        for word in ["cause", "bad", "wrong", "—"] {
            assert!(!t.words().contains(word), "{word}");
        }
    }

    /// The table, the Excel file and the checks have one source.
    #[test]
    fn every_value_is_the_one_of_the_excel_table() {
        let b = boards("same", &[3.3, 3.1, 3.9, 3.3]);
        for what in What::ALL {
            for l in table(&b, "CH1", what).lines {
                let r = &b.rows[l.row.unwrap()];
                assert_eq!(l.value, bench::value(what, r, &b.files[r.file]), "{} of {}", what.name(), l.name);
            }
        }
    }

    #[test]
    fn what_has_no_value_stands_last_with_its_reason() {
        let mut b = boards("lost", &[3.3, 3.3, 3.3, 3.3, 3.3, 3.9, 3.3]);
        b.files[0].cut = Some("The file was cut off.".into());
        b.rows.retain(|r| r.file != 1 || r.channel != "CH1");
        b.files[2].refused = Some("it is a picture".into());
        let t = table(&b, "CH1", What::Highest);
        assert_eq!(names(&t), ["board-6.csv", "board-4.csv", "board-5.csv", "board-7.csv", "board-1.csv", "board-2.csv", "board-3.csv"]);
        let why: Vec<&str> = t.lines.iter().filter_map(|l| l.value.as_ref().err().map(String::as_str)).collect();
        assert_eq!(why, ["The file was cut off.", "This file has no CH1.", "The file was not read: it is a picture."]);
        assert!(t.lines[0].different && t.says().ends_with("3 captures have no value to compare and stand last, with the reason."), "{}", t.says());
        // Three that are left say nothing.
        b.files[3].cut = Some("The file was cut off.".into());
        let t = table(&b, "CH1", What::Highest);
        assert!(t.lines.iter().all(|l| !l.different) && t.says().starts_with("Only 3 captures have a value."), "{}", t.says());
    }

    #[test]
    fn amperes_are_not_compared_with_volts() {
        let mut b = boards("units", &[3.3, 3.3, 3.3, 3.3, 9.]);
        let last = b.rows.iter().position(|r| r.file == 4 && r.channel == "CH1").unwrap();
        b.rows[last].unit = "A".into();
        let t = table(&b, "CH1", What::Highest);
        assert_eq!((t.unit.as_str(), t.lines[4].value.clone()), ("V", Err("CH1 is in A in this file and in V in most of the others, so it is not compared.".to_string())));
        assert!(t.says().starts_with("All 4 captures agree"), "{}", t.says());
        b.rows[last].unit = String::new();
        assert!(table(&b, "CH1", What::Highest).lines[4].value.as_ref().is_err_and(|e| e.contains("without a unit")));
        // A time is in seconds in all of them.
        assert!(table(&b, "CH1", What::Period).lines.iter().all(|l| l.value.is_ok()));
    }

    /// The example that Voltage brings: the regulator of board 3 overshoots, and its reset line is as the others.
    #[test]
    fn board_3_of_the_example_is_the_different_one() {
        let dir = std::env::temp_dir().join(format!("voltage-odd-{}-sample", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let b = bench::read(&crate::captures_sample::put(&dir).unwrap()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(channels(&b), ["CH1", "CH2"]);
        let t = table(&b, "CH1", What::Highest);
        assert!(t.lines[0].name == "board-3.csv" && t.lines[0].different && t.lines[0].off > 0.4 && t.lines[1..].iter().all(|l| !l.different), "{t:?}");
        let t = table(&b, "CH2", What::Highest);
        assert!(t.agree && t.says().starts_with("All 4 captures agree"), "{}", t.says());
    }

    #[test]
    fn a_channel_and_a_measurement_are_read_as_in_a_limit() {
        let b = boards("asked", &[3.3]);
        for (words, want) in [("CH1 max", What::Highest), ("ch1 Peak to Peak", What::PeakToPeak), ("CH1 vmax", What::Highest), (" CH2  rise time ", What::Rise), ("1 rms", What::Rms), ("Channel 1 high level", What::HighLevel)] {
            assert_eq!(asked(&b, words).map(|a| a.1), Ok(want), "{words}");
        }
        for (words, says) in [("max", "such as \"CH1 max\""), ("CH1", "such as \"CH1 max\""), ("CH1 colour", "peak to peak"), ("CH3 max", "The channels are CH1, CH2"), ("CH* max", "several channels"), ("CH1 positive width worst", "The measurements are"), ("", "such as")] {
            assert!(asked(&b, words).is_err_and(|e| e.contains(says)), "{words}: {:?}", asked(&b, words));
        }
    }

    /// Every line that is started can be ended: with a sign, a number and the unit it is a limit on that channel.
    #[test]
    fn a_started_line_is_a_limit_once_the_number_is_typed() {
        for what in What::ALL {
            let line = limit_line("CH1", what, what.unit("V")).unwrap();
            let a = bench::limits(&format!("{line}>= 0 {}", what.unit("V"))).unwrap();
            assert_eq!((a.limits.all.len(), a.limits.all[0].what, a.limits.all[0].of.as_str()), (1, what.name(), "CH1"));
        }
        assert_eq!(limit_line("CH1", What::Highest, "V").unwrap(), "CH1 max ", "no number is made up");
        assert_eq!(limit_line("I(3V3)", What::Mean, "").unwrap(), "I(3V3) mean ");
        assert!(limit_line("Math: CH1", What::Highest, "V").is_err(), "what stands before a colon is a file");
    }

    #[test]
    fn the_line_stands_at_the_end_once_and_no_other_line_is_lost() {
        assert_eq!(with_line("", "CH1 max "), "CH1 max ");
        assert_eq!(with_line("# Rail\nCH2 max <= 3 V\n\n", "CH1 max "), "# Rail\nCH2 max <= 3 V\nCH1 max ");
        assert_eq!(with_line("CH2 max <= 3 V\nCH1 max ", "CH1 max "), "CH2 max <= 3 V\nCH1 max ");
        assert_eq!(with_line("CH1 max", "CH1 max "), "CH1 max ");
        assert_eq!(with_line("CH1 max <= 3 V", "CH1 max "), "CH1 max <= 3 V\nCH1 max ", "a finished limit stays");
        assert_eq!(with_line("b.csv: CH1 max", "CH1 max "), "b.csv: CH1 max\nCH1 max ");
    }

    #[test]
    fn the_json_has_the_order_of_the_table() {
        let j = table(&boards("json", &[3.3, 3.3, 3.9, 3.3]), "CH1", What::Highest).json();
        assert_eq!((&j["captures"][0]["capture"], &j["captures"][0]["different"], &j["measurement"]), (&json!("board-3.csv"), &json!(true), &json!("highest")));
        assert!(j["captures"][0]["why_not"].is_null() && j["middle"] == json!(3.3));
    }
}
