//! `voltage thermal LOG.csv PARTS.csv` (rows 128 and 166): the temperatures of a thermal log held against the rating of each part,
//! and the load against a derating curve.
//!
//! LOG.csv: a heading with the names of the columns, a row a sample, in the order of time; temperatures in degrees Celsius. Title
//! lines may be above the heading, which is the first line with every column that PARTS.csv names.
//! PARTS.csv: Part, Temperature (a column of the log), Rating (C), Margin (C), Load (a column of the log), At (the column of the
//! temperature that the curve goes by) and Curve, such as `-40:3 70:3 125:0` (temperature:allowed load, straight lines between).
//! Each row needs a rating or a curve. Nothing is judged between samples, and a sample that is missing is never 0. A column of time,
//! `t (s)`, `time ...` or `Date/Time`, in numbers or as 14:05:30, shows where the logger stood still: then nothing passes, and
//! neither does a log without that column. A few readings that a person wrote down at uneven times are taken as they are.

use std::path::PathBuf;

use quarter_report::{gaps, Answer, Report, Source, Verdict};
use serde_json::json;

pub const USAGE: &str = "usage: voltage thermal LOG.csv PARTS.csv [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         part temperatures of a thermal log against their ratings, and load against a derating curve. PARTS.csv: Part,Temperature,Rating,Margin,Load,At,Curve (Temperature, Load and At name columns of the log; Curve is temperature:load pairs such as -40:3 70:3 125:0). Title lines of the logger above the heading are not used, and the output says in which line the heading is. Temperatures in C. A pass needs 8 samples or more, no dead sensor (a reading below -100 C or 0 in every sample; with a Load on the row also a part reading that never changes), and a temperature that has settled, for a rating and for a curve: the mean of the last quarter no more than 1 C above the mean of the quarter before, and the last half within 3 C. A sensor that froze cannot be told from a settled temperature; exit codes: 0 all held, 2 could not run, 3 one over, 5 one not checked";

/// How much the mean temperature may rise from the third quarter of the log to the last and still count as settled, in C.
const SETTLED: f64 = 1.0;
/// How far apart the readings of the last half may lie and still count as settled, in C.
const SPREAD: f64 = 3.0;
const FROZEN: &str = "A sensor that froze reads like a settled temperature: this cannot be told from the log.";

/// Why the temperature of a log of 8 samples or more has not settled.
fn unsettled(known: &[f64]) -> Option<&'static str> {
    let n = known.len();
    if n < 8 {
        return None;
    }
    let half = &known[n / 2..];
    let high = half.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let low = half.iter().copied().fold(f64::INFINITY, f64::min);
    if mean(&known[n * 3 / 4..]) - mean(&known[n / 2..n * 3 / 4]) > SETTLED {
        Some("The temperature is still climbing at the end of the log.")
    } else if high - low > SPREAD {
        Some("The temperature is not steady in the last half of the log.")
    } else {
        None
    }
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

struct Text {
    rows: Vec<Vec<String>>,
    cut: bool,
    bytes: Vec<u8>,
    /// The line of the heading, counted from 1.
    line: usize,
    /// The heading is the first line with all the columns that were asked for.
    found: bool,
}

/// A table whose heading is the first line with all `columns`, else its first line.
fn read(path: &str, columns: &[String]) -> Result<Text, String> {
    let bytes = quarter_report::read_file(path, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{path} was not opened: {e}"))?;
    let text = crate::titles::text(&bytes);
    let all = |cells: &[String]| !columns.is_empty() && columns.iter().all(|c| cells.contains(c));
    let head = crate::titles::heading(&text, all).map_err(|e| format!("{path}: {e}"))?;
    let rows = crate::csv::read_table(head.as_ref().map_or(text.as_str(), |h| h.text));
    if rows.len() < 2 {
        return Err(format!("{path} has no heading and rows"));
    }
    Ok(Text { rows, cut: !text.ends_with('\n'), bytes, line: head.as_ref().map_or(1, |h| h.line), found: head.is_some() })
}

/// The columns of the log that the parts name.
fn named(parts: &[Vec<String>]) -> Vec<String> {
    let of_log = |h: &String| ["temperature", "load", "at"].contains(&h.trim().to_lowercase().as_str());
    let columns: Vec<usize> = parts[0].iter().enumerate().filter(|(_, h)| of_log(*h)).map(|(i, _)| i).collect();
    let mut out: Vec<String> = parts[1..].iter().flat_map(|r| columns.iter().filter_map(move |i| r.get(*i))).map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
    out.sort();
    out.dedup();
    out
}

/// No electronics reads below -100 C (-999 and -273 are what loggers write for no sensor), or exactly 0 from end to end.
/// A steady reading of another value is normal for the air around.
fn dead(s: &[Option<f64>]) -> bool {
    let known: Vec<f64> = s.iter().copied().flatten().collect();
    known.iter().any(|v| *v < -100.) || (known.len() > 1 && known.iter().all(|v| *v == 0.))
}

/// A part under test that reads one value from the first sample on was not measured, or did not warm.
fn flat(s: &[Option<f64>]) -> bool {
    let known: Vec<f64> = s.iter().copied().flatten().collect();
    known.len() > 1 && known.iter().all(|v| *v == known[0])
}

/// Why the log may lack samples: by its column of time a stretch has none, or that column cannot be read, or there is none.
/// `line` is that of the heading.
fn lacks(rows: &[Vec<String>], line: usize) -> Option<String> {
    // "T (C)" and "t board" are temperatures.
    let is_time = |h: &str| ["time", "elapsed", "seconds"].iter().any(|w| h.to_lowercase().starts_with(w)) || h.strip_prefix('t').is_some_and(|u| ["", "s", "ms", "min", "h"].contains(&u.trim_matches([' ', '(', ')', '[', ']'])));
    let head = rows.first()?;
    // "Date/Time" and "Log time" too, when no column begins with the word.
    let at = head.iter().position(|h| is_time(h.trim())).or_else(|| head.iter().position(|h| h.to_lowercase().contains("time")));
    let Some(k) = at else { return Some("The log has no column of time, so samples that are missing would not be seen. Add one, such as t (s).".into()) };
    // A clock beside a column of the date: without the day a stop of 24 hours would not be seen.
    let first = |i: usize| rows.get(1).and_then(|r| r.get(i)).map_or("", |c| c.trim());
    let clock = first(k).split([' ', 'T']).next().is_some_and(|c| c.contains(':')) && !head[k].to_lowercase().contains("elapsed");
    let of_day = |h: &String| h.trim().eq_ignore_ascii_case("day") || h.to_lowercase().split(|c: char| !c.is_alphabetic()).any(|w| w == "date");
    let date = (0..head.len()).find(|i| *i != k && of_day(&head[*i])).filter(|_| clock);
    let day = date.filter(|d| rows[1..].iter().all(|r| r.get(*d).is_some_and(|c| !c.trim().is_empty())) && gaps::times(&[format!("{} {}", first(*d), first(k)).as_str()]).is_ok());
    if let Some(d) = date.filter(|_| day.is_none()) {
        if rows[1..].iter().any(|r| r.get(d).map_or("", |c| c.trim()) != first(d)) {
            return Some(format!("The column {} has a date that is blank or not recognized, so a stop of a day would not be seen. Write each date such as 2026-12-24.", head[d].trim()));
        }
    }
    let cells: Vec<String> = rows[1..].iter().map(|r| [day, Some(k)].into_iter().flatten().filter_map(|i| r.get(i)).map(|c| c.trim()).collect::<Vec<_>>().join(" ")).collect();
    let cells: Vec<&str> = cells.iter().map(String::as_str).collect();
    match gaps::times(&cells) {
        Ok(t) if gaps::by_hand(&t) => None,
        Ok(t) => gaps::first(&t).map(|h| stopped(h, &t, &cells)),
        Err(i) => Some(format!("The time in row {} of the log is blank, goes back or is no time, so samples that are missing would not be seen.", i + 1 + line)),
    }
}

/// The stretch without a sample. A time of the day is written as the file has it, and not in seconds.
fn stopped(h: gaps::Hole, t: &[f64], cells: &[&str]) -> String {
    match t.windows(2).position(|w| w[0] == h.from && w[1] == h.to).filter(|i| cells[*i].contains(':')) {
        Some(i) => format!("There is no sample from {} to {}, where one comes every {}: what happened in between is not known.", cells[i], cells[i + 1], quarter_report::text(h.usual, "s")),
        None => format!("{}.", h.words("")),
    }
}

/// The unit in the heading of a column, when it is none of C: a thermocouple in mV reads far under any rating.
fn other_unit(heading: &str) -> Option<String> {
    let h = heading.trim().replace("deg ", "deg");
    let inside = h.strip_suffix(&[')', ']'][..]).and_then(|s| s.rsplit_once(&['(', '['][..])).map(|p| p.1);
    let known: &[&str] = if inside.is_some() { &["f", "°f", "degf", "k", "v", "mv", "uv", "µv", "ohm", "kohm", "a", "ma", "w"] } else { &["°f", "degf", "v", "mv", "uv", "µv", "ohm", "kohm"] };
    let unit = inside.or(h.rsplit_once(&[' ', '_', '/'][..]).map(|p| p.1))?.trim();
    known.contains(&unit.to_lowercase().as_str()).then(|| unit.to_string())
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

/// temperature:load pairs, temperatures rising.
fn curve(s: &str) -> Result<Vec<(f64, f64)>, String> {
    let mut out: Vec<(f64, f64)> = vec![];
    for pair in s.split_whitespace() {
        let p = pair.split_once(':').and_then(|(t, l)| Some((t.parse::<f64>().ok()?, l.parse::<f64>().ok()?)));
        match p {
            Some((t, l)) if t.is_finite() && l.is_finite() && l >= 0. && out.last().map_or(true, |x| t > x.0) => out.push((t, l)),
            _ => return Err(format!("\"{s}\" is no curve: temperature:load pairs with rising temperatures, such as -40:3 70:3 125:0")),
        }
    }
    if out.len() < 2 {
        return Err(format!("\"{s}\" is no curve: it needs two points or more"));
    }
    Ok(out)
}

/// The load that the curve allows, or None outside its points.
fn allowed(c: &[(f64, f64)], t: f64) -> Option<f64> {
    c.windows(2).find(|w| t >= w[0].0 && t <= w[1].0).map(|w| w[0].1 + (t - w[0].0) / (w[1].0 - w[0].0) * (w[1].1 - w[0].1))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut files, mut opts) = (vec![], crate::cmd::Opts::default());
    while let Some(a) = args.next() {
        if opts.take(&a, &mut args)? {
            continue;
        }
        if a.starts_with("--") {
            return Err(USAGE.into());
        }
        files.push(a);
    }
    let [log_file, part_file] = files.as_slice() else { return Err(USAGE.into()) };
    let parts = read(part_file, &[])?;
    let log = read(log_file, &named(&parts.rows))?;
    let head: Vec<String> = log.rows[0].iter().map(|c| c.trim().to_string()).collect();
    for (k, h) in head.iter().enumerate() {
        if head[..k].contains(h) {
            return Err(format!("{log_file}: the column \"{h}\" stands twice"));
        }
    }
    if let Some(i) = log.rows.iter().skip(1).position(|r| r.len() != head.len()) {
        let why = if log.found { "" } else { ". No line of the file has all the columns that the parts name, so its first line was read as the heading" };
        return Err(format!("{log_file}: row {} and the heading have different numbers of cells{why}", i + 1 + log.line));
    }
    let columns: Vec<String> = parts.rows[0].iter().map(|c| c.trim().to_lowercase()).collect();
    let known = ["part", "temperature", "rating", "margin", "load", "at", "curve"];
    if let Some(c) = columns.iter().find(|c| !known.contains(&c.as_str())) {
        return Err(format!("{part_file}: the column \"{c}\" is not one of {}", known.join(", ")));
    }
    if let Some((_, c)) = columns.iter().enumerate().find(|(k, c)| columns[..*k].contains(c)) {
        return Err(format!("{part_file}: the column \"{c}\" stands twice"));
    }
    if !columns.iter().any(|c| c == "part") {
        return Err(format!("{part_file}: the heading has no Part column"));
    }
    // The samples of a column; None where a cell is blank or no number.
    let samples = |name: &str| -> Result<Vec<Option<f64>>, String> {
        let i = head.iter().position(|h| h == name).ok_or_else(|| format!("{log_file} has no column \"{name}\""))?;
        Ok(log.rows.iter().skip(1).map(|r| r[i].trim().parse::<f64>().ok().filter(|v| v.is_finite())).collect())
    };
    // How hot a part got while the logger stood still is not in the log.
    let hole = lacks(&log.rows, log.line);
    let mut verdicts = vec![];
    for (n, row) in parts.rows.iter().enumerate().skip(1) {
        if row.len() != columns.len() {
            return Err(format!("{part_file}: row {} has another number of cells than the heading", n + 1));
        }
        let cell = |name: &str| columns.iter().position(|c| c == name).map_or("", |i| row[i].trim());
        let number = |name: &str| -> Result<Option<f64>, String> {
            match cell(name) {
                "" => Ok(None),
                s => s.parse::<f64>().ok().filter(|v| v.is_finite()).map(Some).ok_or_else(|| format!("{part_file}: row {}: the {name} \"{s}\" is not a number", n + 1)),
            }
        };
        let part = cell("part").to_string();
        if part.is_empty() {
            return Err(format!("{part_file}: row {} names no part", n + 1));
        }
        let (rating, margin) = (number("rating")?, number("margin")?.unwrap_or(0.));
        if margin < 0. {
            return Err(format!("{part_file}: row {}: a margin is 0 or more", n + 1));
        }
        let derate = !cell("curve").is_empty() || !cell("load").is_empty() || !cell("at").is_empty();
        if rating.is_none() && !derate {
            return Err(format!("{part_file}: row {}: {part} has neither a rating nor a curve", n + 1));
        }
        let mut add = |what: &str, found: String, answer: Answer| verdicts.push(Verdict { place: vec![part.clone()], what: what.into(), value: None, found, least: None, most: None, unit: String::new(), answer });
        if let Some(rating) = rating {
            let limit = rating - margin;
            let s = samples(cell("temperature"))?;
            let known: Vec<f64> = s.iter().copied().flatten().collect();
            let top = known.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let other = other_unit(cell("temperature"));
            let found = if known.is_empty() || other.is_some() { String::new() } else { format!("highest {top} C against {limit} C (rating {rating} C less {margin} C), {} C to spare, {} samples", ((limit - top) * 1000.).round() / 1000., known.len()) };
            // A part that is under load and reads one value from the first sample on was not measured.
            let loaded = !cell("load").is_empty() && samples(cell("load"))?.iter().flatten().any(|l| *l > 0.);
            let answer = if let Some(u) = other {
                Answer::NotChecked(format!("The log has this column in {u}, and the rating is in C."))
            } else if top > limit {
                Answer::Crossed
            } else if known.len() < s.len() || log.cut || parts.cut {
                Answer::NotChecked("A sample is missing or a file may be cut.".into())
            } else if let Some(why) = &hole {
                Answer::NotChecked(why.clone())
            } else if known.len() < 8 {
                Answer::NotChecked("Fewer than 8 samples: too few to show how hot it gets.".into())
            } else if dead(&s) || (loaded && flat(&s)) {
                Answer::NotChecked("The reading is impossible or never changes from the first sample: a dead sensor, or nothing warmed.".into())
            } else if let Some(why) = unsettled(&known) {
                Answer::NotChecked(why.into())
            } else {
                Answer::Held
            };
            let note = if flat(&s) { "; the reading never changes" } else { "" };
            add("temperature", format!("{found}{note}"), answer);
        }
        if derate {
            if cell("load").is_empty() || cell("at").is_empty() || cell("curve").is_empty() {
                return Err(format!("{part_file}: row {}: a derating needs Load, At and Curve", n + 1));
            }
            let c = curve(cell("curve")).map_err(|e| format!("{part_file}: row {}: {e}", n + 1))?;
            let (load, at) = (samples(cell("load"))?, samples(cell("at"))?);
            let last = c[c.len() - 1];
            // The sample nearest its limit or farthest over it: (spare, load, temperature, allowed, row).
            let mut worst: Option<(f64, f64, f64, f64, usize)> = None;
            let (mut open, mut over) = (0, 0);
            for (k, (l, t)) in load.iter().zip(&at).enumerate() {
                let (Some(l), Some(t)) = (*l, *t) else {
                    open += 1;
                    continue;
                };
                if l < 0. {
                    return Err(format!("{log_file}: row {}: a load below 0; write the size of the load", k + 1 + log.line));
                }
                let a = match allowed(&c, t) {
                    Some(a) => a,
                    // Beyond the end of a curve that has come down to nothing, nothing is allowed.
                    None if t > last.0 && last.1 == 0. => 0.,
                    None => {
                        open += 1;
                        continue;
                    }
                };
                let spare = a - l;
                if spare < -1e-9 {
                    over += 1;
                }
                if worst.map_or(true, |w| spare < w.0) {
                    worst = Some((spare, l, t, a, k + 1 + log.line));
                }
            }
            let round = |v: f64| (v * 1000.).round() / 1000.;
            let found = worst.map_or(String::new(), |w| format!("nearest at row {}: load {} at {} C, allowed {}, spare {}; {over} of {} samples over", w.4, round(w.1), round(w.2), round(w.3), round(w.0), load.len()));
            let answer = if let Some(u) = other_unit(cell("at")) {
                Answer::NotChecked(format!("The log has the temperature of the curve in {u}, and the curve is in C."))
            } else if over > 0 {
                Answer::Crossed
            } else if open > 0 || log.cut || parts.cut {
                Answer::NotChecked(format!("{open} samples are missing or outside the curve, or a file may be cut."))
            } else if let Some(why) = &hole {
                Answer::NotChecked(why.clone())
            } else if load.len() < 8 {
                Answer::NotChecked("Fewer than 8 samples.".into())
            } else if load.iter().flatten().all(|l| *l == 0.) {
                Answer::NotChecked("The load is 0 in every sample, so no load was measured.".into())
            } else if dead(&at) {
                Answer::NotChecked("The temperature of the curve is below -100 C or 0 in every sample: a dead sensor.".into())
            } else if let Some(why) = unsettled(&at.iter().copied().flatten().collect::<Vec<_>>()) {
                Answer::NotChecked(why.into())
            } else {
                Answer::Held
            };
            add("load against derating", found, answer);
        }
    }
    if verdicts.is_empty() {
        return Err(format!("{part_file} names no part"));
    }
    let r = Report {
        title: "Thermal pass or fail".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} samples, {} checks.{}", log.rows.len() - 1, verdicts.len(), if log.line > 1 { format!(" The heading is in line {} of the log. The lines above it are not used.", log.line) } else { String::new() }),
        places: vec!["Part".into()],
        limits: verdicts.len(),
        verdicts,
        sources: [(log_file, &log), (part_file, &parts)].iter().map(|(n, t)| Source { name: PathBuf::from(n).file_name().map_or(n.to_string(), |f| f.to_string_lossy().into_owned()), sha256: quarter_report::sha256(&t.bytes) }).collect(),
        last_word: "The log shows what was measured, at that load and that air temperature. It does not show a hotter day. A sensor that froze reads like a settled temperature.".into(),
        ..Report::default()
    };
    let words = format!("{}\n{}\n{}{FROZEN}\n", r.headline(), r.summary, crate::cmd::points(&r));
    let rows: Vec<_> = r.verdicts.iter().map(|v| json!({"part": v.place[0], "check": v.what, "verdict": v.answer.word(), "found": v.found, "why": v.answer.why()})).collect();
    let json = json!({"headline": r.headline(), "exit_code": r.exit_code(), "heading_line": log.line, "checks": rows});
    opts.end(&r, &words, &json)
}
