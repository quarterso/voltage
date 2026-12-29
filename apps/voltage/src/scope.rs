//! Scope and DAQ captures. Reads a CSV capture as Keysight, Rigol, Siglent, Tektronix (both layouts), LeCroy, PicoScope,
//! Digilent and most DAQ tools write it: a time column and one column per channel, after whatever stands above them.
//! Then compares two captures of the same channels: per-channel min, max, mean and RMS, and the largest pointwise
//! difference and the time it happens, against a tolerance.
//!
//! What stands above the data is compared with the data in `scope/header.rs`: a sample interval that is not that of the time
//! column makes every limit on time Not checked ([`time_differs`]).
//!
//! A row with a filled cell behind the columns that the heading names is not read: with a comma inside a number each cell
//! behind it stands under another column. Its samples are NaN, so every limit that needs them is Not checked ([`torn`]).
//!
//! Time is always in seconds here. A file that has only sample numbers and no step says so in [`Capture::notes`]. What
//! was tried with files that the instruments themselves wrote stands in `tests/scopes.rs`.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::json;

use quarter_engine::{ExitCode, Report, ReportError};
use quarter_report::gaps;

mod header;

pub use header::{swallowed, time_differs, torn, unit_differs};

/// One channel of a capture. Unreadable cells are NaN.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Channel {
    pub name: String,
    pub unit: Option<String>,
    pub samples: Vec<f64>,
}

/// The most cells a row of a capture may have: as many as a spreadsheet has columns.
pub const MOST_COLUMNS: usize = 16_384;

/// What a capture says when its time has no unit. A time limit is not held against a guess.
pub const SECONDS_ASSUMED: &str = "The file gives no time unit. Seconds were assumed.";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Capture {
    pub time_name: String,
    /// "s", or "sample" when the file does not say how long a sample is, or the word of the file when nobody here knows it.
    pub time_unit: Option<String>,
    pub time: Vec<f64>,
    pub channels: Vec<Channel>,
    /// What a person has to know before they believe a time or a value.
    pub notes: Vec<String>,
    /// False when the file promises more samples than it has, or its last row stops in the middle.
    pub whole: bool,
    /// Named columns whose every cell is blank. They are no channel and nothing was checked of them.
    #[serde(skip)]
    pub empty: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeError {
    pub kind: &'static str,
    pub message: String,
}

impl ScopeError {
    fn new(kind: &'static str, message: impl Into<String>) -> ScopeError {
        ScopeError { kind, message: message.into() }
    }
}

const TIME_NAMES: &[&str] = &["time", "t", "times", "timeseconds", "second", "seconds", "xaxis", "x", "timestamp", "sec"];
/// Words of a units row that are not units: the column counts samples.
const COUNTS: &[&str] = &["sequence", "index", "sample", "samples", "point", "points"];

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

/// A number, or None. Keysight writes 9.9E+37 for an overrange sample; that is None.
fn num(s: &str) -> Option<f64> {
    let v: f64 = s.trim().parse().ok()?;
    (v.is_finite() && v.abs() < 9.0e37).then_some(v)
}

/// A unit as an instrument writes it, as a number of the plain unit: "mV" is 0.001 of "V". Capitals count: m is milli and
/// M is mega, so a word in capitals that could be both is no unit here.
pub fn unit(s: &str) -> Option<(f64, &'static str)> {
    let t = s.trim().trim_matches(['(', ')', '[', ']']).trim();
    // A logger counts in these. Small letters only: H is a henry.
    match t {
        "min" | "mins" | "minute" | "minutes" => return Some((60., "s")),
        "h" | "hr" | "hrs" | "hour" | "hours" => return Some((3600., "s")),
        _ => {}
    }
    let whole = match t.to_lowercase().as_str() {
        "s" | "sec" | "secs" | "second" | "seconds" => Some("s"),
        "v" | "volt" | "volts" => Some("V"),
        "a" | "amp" | "amps" | "ampere" | "amperes" => Some("A"),
        "hz" | "hertz" => Some("Hz"),
        "w" | "watt" | "watts" => Some("W"),
        "ohm" | "ohms" | "ω" => Some("Ω"),
        "°c" | "degc" | "c" | "celsius" => Some("°C"),
        _ => None,
    };
    if let Some(u) = whole {
        return Some((1., u));
    }
    let first = t.chars().next()?;
    let scale = match first { 'p' => 1e-12, 'n' => 1e-9, 'u' | 'µ' | 'μ' => 1e-6, 'm' => 1e-3, 'k' | 'K' => 1e3, 'M' => 1e6, 'G' => 1e9, _ => return None };
    let plain = match &t[first.len_utf8()..] { "s" | "S" | "sec" => "s", "V" | "v" => "V", "A" | "a" => "A", "Hz" | "hz" | "HZ" => "Hz", "W" | "w" => "W", "Ω" | "Ohm" | "ohm" => "Ω", _ => return None };
    // Whoever types "mhz" means megahertz, and read as millihertz every clock is faster than its limit. "mHz" is a millihertz.
    if first == 'm' && t.ends_with("hz") {
        return None;
    }
    // "MV" and "MS" are how some write millivolts and milliseconds. Nobody can know, so nothing is guessed.
    if first == 'M' && (plain != "Hz" && plain != "Ω" && plain != "W" || t.ends_with("HZ")) { None } else { Some((scale, plain)) }
}

/// "CH 1 (V)", "C1 [mV]" and "C1 in V" are a name and a unit.
fn name_and_unit(cell: &str) -> (String, Option<String>) {
    let c = cell.trim();
    let inside = c.strip_suffix([')', ']']).and_then(|r| r.rsplit_once(['(', '[']));
    if let Some((n, u)) = inside.or_else(|| c.rsplit_once(" in ")).filter(|(_, u)| unit(u).is_some()) {
        return (n.trim().to_string(), Some(u.trim().to_string()));
    }
    // "Time (MS)" and "time_xy" name a unit that nobody knows here. It may not be lost: the times are not seconds.
    let time = |n: &str| TIME_NAMES.contains(&norm(n).as_str());
    if let Some((n, u)) = inside.or_else(|| c.rsplit_once([' ', '_', '/', ',']).filter(|_| !time(c))).filter(|(n, u)| time(n) && !u.trim().is_empty() && !matches!(norm(u).as_str(), "stamp" | "axis" | "base" | "value" | "values" | "data")) {
        return (n.trim().to_string(), Some(u.trim().to_string()));
    }
    match c.strip_prefix("in ").filter(|u| unit(u).is_some()) {
        Some(u) => (String::new(), Some(u.trim().to_string())),
        None => (c.to_string(), None),
    }
}

fn is_data_row(r: &[String]) -> bool {
    let filled: Vec<&String> = r.iter().filter(|c| !c.trim().is_empty()).collect();
    // Overrange markers (9.9E+37) count as numbers here, so one clipped sample does not hide a row.
    let n = filled.iter().filter(|c| c.trim().parse::<f64>().is_ok()).count();
    // "Attenuation =,10,1" is a setting, however many numbers follow.
    n >= 2 && n * 2 > filled.len() && filled[0].trim().parse::<f64>().is_ok()
}

fn empty(r: &[String]) -> bool {
    r.iter().all(|c| c.trim().is_empty())
}

/// What is gathered of a column while its rows go by.
struct Found {
    samples: Vec<f64>,
    /// How many cells hold a number, one beyond the screen too.
    there: usize,
    /// Every cell is blank.
    blank: bool,
}

/// A time without any value. A Keysight capture can begin with some.
fn hollow(r: &[String]) -> bool {
    r.len() > 1 && num(&r[0]).is_some() && empty(&r[1..])
}

/// True for "weeks,V" under "Time,CH1": the other units are known, so the word that is not is a unit too.
fn is_strange_units_row(r: &[String], above: &[String]) -> bool {
    let known = |c: &String| unit(c).is_some();
    let names = |c: &String| TIME_NAMES.contains(&norm(c).as_str());
    r.len() > 1 && r.len() == above.len() && above.iter().any(names) && !r.iter().any(names) && !known(&r[0]) && num(&r[0]).is_none() && !r[0].trim().is_empty() && r[1..].iter().any(known) && r[1..].iter().all(|c| c.trim().is_empty() || known(c))
}

fn is_units_row(r: &[String]) -> bool {
    let word = |t: &str| unit(t).is_some() || COUNTS.contains(&norm(t).as_str()) || matches!(norm(t).as_str(), "unit" | "units" | "pa" | "g");
    !empty(r) && r.iter().map(|c| c.trim()).all(|t| t.is_empty() || num(t).is_some() || word(t)) && r.iter().any(|c| word(c.trim()))
}

/// The first row of data: a numeric row followed by another (or by the end), so a
/// header with numeric channel names ("x-axis,1,2") is not taken for data.
fn data_start(rows: &[Vec<String>]) -> Option<usize> {
    (0..rows.len()).filter(|&i| !hollow(&rows[i])).take(60).find(|&i| is_data_row(&rows[i]) && rows.get(i + 1).map_or(true, |r| is_data_row(r)))
}

/// How the rows of a file whose time stands only in its head are made a plain table.
struct InHead {
    /// How many columns hold values.
    n: usize,
    from: f64,
    every: f64,
    names: Vec<String>,
    units: Vec<String>,
}

fn first(a: &str, rest: Vec<String>) -> Vec<String> {
    std::iter::once(a.to_string()).chain(rest).collect()
}

/// Tektronix TDS and TPS write the settings beside the data: "Record Length,2500,,0.000,1.92,". The same as a plain table.
/// Rigol's DHO800 and DHO900 write the time only in the head: "CH1V,CH2V,t0 =-5.0e-04, tInc = 2.0e-06," and then the
/// values. Made after one file that somebody posted. The same as a plain table.
fn time_in_the_head(rows: &[Vec<String>]) -> Option<InHead> {
    let head = rows.first()?;
    let at = |name: &str| head.iter().enumerate().find_map(|(i, c)| c.split_once('=').filter(|(n, _)| norm(n) == name).and_then(|(_, v)| Some((i, num(v)?))));
    let ((n, from), (_, every)) = (at("t0")?, at("tinc").filter(|e| e.1 > 0.)?);
    if n == 0 || rows.get(1)?.get(..n)?.iter().any(|c| c.trim().parse::<f64>().is_err()) {
        return None;
    }
    let name = |c: &str| { let c = c.trim(); ["V", "A", "W"].iter().find_map(|u| c.strip_suffix(u).map(|n| (n.trim().to_string(), u.to_string()))).unwrap_or((c.to_string(), String::new())) };
    let (names, units): (Vec<String>, Vec<String>) = head[..n].iter().map(|c| name(c)).unzip();
    Some(InHead { n, from, every, names, units })
}

/// The two rows that go above the columns 4 and 5 of a file with its settings beside its data.
fn beside_settings(rows: &[Vec<String>]) -> Option<[Vec<String>; 2]> {
    let top = rows.first()?;
    if norm(top.first()?) != "recordlength" || top.len() < 5 || num(&top[3]).is_none() || num(&top[4]).is_none() {
        return None;
    }
    let set = |name: &str| rows.iter().take(60).find(|r| r.first().is_some_and(|c| norm(c) == name)).and_then(|r| r.get(1)).map(|c| c.trim().to_string()).filter(|c| !c.is_empty());
    Some([vec!["Time".into(), set("source").unwrap_or_else(|| "CH1".into())], vec![set("horizontalunits").unwrap_or_default(), set("verticalunits").unwrap_or_default()]])
}

/// True when the rows hold a capture: data starts near the top.
pub fn looks_like_capture(rows: &[Vec<String>]) -> bool {
    data_start(rows).is_some() || beside_settings(rows).is_some() || time_in_the_head(rows).is_some()
}

/// A capture in seconds, volts, amperes and so on, whatever the file is in: to lay it over a simulation.
pub fn read(rows: &[Vec<String>], time_hint: Option<&str>) -> Result<Capture, ScopeError> {
    Ok(in_plain_units(read_as_written(rows, time_hint)?))
}

/// The same capture with its values in volts, amperes and so on. A file of a scope's own form can be in millivolts too.
pub(crate) fn in_plain_units(mut c: Capture) -> Capture {
    for ch in &mut c.channels {
        if let Some((k, plain)) = ch.unit.as_deref().and_then(unit) {
            ch.scale(k, plain);
        }
    }
    c
}

/// [`read`] of the text of a capture, split with its decimal commas read as [`crate::csv::read_table`] does. The numbers
/// go straight into columns, and the text is not held a second time. Also gives the rows at the top of the file, which
/// [`last_row_open`] and [`division`] look at.
pub fn read_table_text(text: &str) -> Result<(Capture, Vec<Vec<String>>), ScopeError> {
    read_streamed(crate::csv::table_rows(text), text)
}

/// [`read`] of text split as [`crate::csv::read_file`] splits a file, straight into columns of numbers.
pub fn read_text(text: &str) -> Result<Capture, ScopeError> {
    read_streamed(crate::csv::rows(text, crate::csv::sniff_delimiter(text)), text).map(|(c, _)| c)
}

/// The capture in a file, as [`read_text`] reads it.
pub fn read_path(path: &std::path::Path) -> Result<Capture, String> {
    let bytes = quarter_report::read_file(path, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{}: {e}", path.display()))?;
    read_text(&String::from_utf8_lossy(&bytes)).map_err(|e| e.message)
}

fn read_streamed(rows: crate::csv::Rows<'_>, text: &str) -> Result<(Capture, Vec<Vec<String>>), ScopeError> {
    let lines = text.bytes().filter(|b| *b == b'\n').count() + 1;
    let (c, top) = from_rows(&mut rows.map(Cow::<[String]>::Owned), None, (lines, text.len()), 0)?;
    Ok((in_plain_units(c), top))
}

impl Channel {
    fn scale(&mut self, k: f64, to: &str) {
        if k != 1. {
            self.samples.iter_mut().for_each(|v| *v *= k);
        }
        self.unit = Some(to.to_string());
    }
}

/// How many samples there have to be, as each maker writes it: "Record Length,2500" (Tektronix), "Record Length,Analog:2800"
/// and "Record Length,,Digital:700" (Siglent), "Segments,1,SegmentSize,2502" (LeCroy), "Number of Data points =",8192 (Rigol).
pub fn promised(rows: &[Vec<String>]) -> Option<f64> {
    rows.iter().take(60).find_map(|r| {
        let after = |i: usize| r.get(i).and_then(|c| num(c.rsplit(':').next().unwrap_or(c)));
        match norm(r.first()?).as_str() {
            "recordlength" => after(1).or_else(|| after(2)),
            "numberofdatapoints" => after(1),
            "segments" if r.get(2).is_some_and(|c| norm(c) == "segmentsize") => Some(after(1)? * after(3)?),
            _ => None,
        }
    })
}

/// The volts in a division and the offset of a channel, where the file says them: with 25 steps of the converter in a
/// division (Tektronix TDS and TPS, Siglent), they say where its 8 bits end.
pub fn division(rows: &[Vec<String>], channel: &str) -> Option<(f64, f64)> {
    let of = |name: &str| rows.iter().take(60).find(|r| r.first().is_some_and(|c| norm(c) == name)).and_then(|r| r.get(1)).and_then(|c| {
        // "CH1:+1.0E+00 CH3:+1.0E+00" names each, a plain number is for the only one.
        num(c).or_else(|| c.split_whitespace().find_map(|w| w.split_once(':').filter(|(n, _)| norm(n) == norm(channel)).and_then(|(_, v)| num(v))))
    });
    Some((of("verticalscale").filter(|v| *v > 0.)?, of("verticaloffset")?))
}

/// Read a capture with its values in the units of the file. `time_hint` names the time column; else a time-like header,
/// else the first column.
pub fn read_as_written(rows: &[Vec<String>], time_hint: Option<&str>) -> Result<Capture, ScopeError> {
    from_rows(&mut rows.iter().map(|r| Cow::Borrowed(r.as_slice())), time_hint, (rows.len(), usize::MAX), 0).map(|c| c.0)
}

/// The rows at the top that are kept as text: what stands above the data is looked for there.
const TOP: usize = 1000;

/// [`read_as_written`] of rows that come one at a time. `likely` is how many rows there may be and how many bytes they
/// came from, to make room once. `made` is how many more rows there are above the data than in the file, so that a row is
/// called by its number there. Gives the capture and the first rows of the file.
fn from_rows<'a>(more: &mut dyn Iterator<Item = Cow<'a, [String]>>, time_hint: Option<&str>, likely: (usize, usize), made: usize) -> Result<(Capture, Vec<Vec<String>>), ScopeError> {
    // At least TOP rows, and past them until data could have started: hollow rows do not count for that.
    let (mut rows, mut full): (Vec<Vec<String>>, usize) = (Vec::new(), 0);
    while rows.len() < TOP || full <= 60 {
        let Some(r) = more.next() else { break };
        full += usize::from(!hollow(&r));
        rows.push(r.into_owned());
    }
    // A file of one enormous line has a million cells in its row, and each would be a channel. No spreadsheet is wider
    // than this, and no scope writes so many channels: it is refused with a sentence, and nothing is waited for.
    let widest = rows.iter().take(TOP).map(Vec::len).max().unwrap_or(0);
    if widest > MOST_COLUMNS {
        return Err(ScopeError::new("read_error", format!("a row has {widest} cells. A capture has a time and a few channels, so this is not a capture and it was not read")));
    }
    let promised = promised(&rows);
    if let Some(InHead { n, from, every, names, units }) = time_in_the_head(&rows) {
        let top: Vec<Vec<String>> = rows.iter().take(60).cloned().collect();
        let rest = rows.into_iter().skip(1).map(Cow::<[String]>::Owned).chain(more).filter(|r| !empty(r)).enumerate().map(move |(i, r)| Cow::<[String]>::Owned(first(&format!("{:e}", from + i as f64 * every), r.iter().take(n.max(crate::csv::width(&r))).cloned().collect())));
        let mut plain = [first("Time", names), first("s", units)].into_iter().map(Cow::<[String]>::Owned).chain(rest);
        let (mut c, _) = from_rows(&mut plain, time_hint, likely, 1)?;
        c.look_whole(promised);
        return Ok((c, top));
    }
    if let Some(above) = beside_settings(&rows) {
        let top: Vec<Vec<String>> = rows.iter().take(60).cloned().collect();
        // The time and one channel. A number behind them belongs to neither, and the row is then as torn as in any other file.
        let rest = rows.into_iter().map(Cow::<[String]>::Owned).chain(more).map(|r| Cow::<[String]>::Owned(r.iter().enumerate().skip(3).take(3).filter(|(i, c)| *i < 5 || num(c).is_some()).map(|(_, c)| c.clone()).collect()));
        let mut plain = above.into_iter().map(Cow::<[String]>::Owned).chain(rest);
        let (mut c, _) = from_rows(&mut plain, time_hint, likely, 2)?;
        if c.time_unit.as_deref() == Some("s") {
            // The settings are the first three cells of a row, and the time is the fourth.
            let settings: Vec<Vec<String>> = top.iter().map(|r| r.iter().take(3).cloned().collect()).collect();
            let factor = settings.iter().find(|r| r.first().is_some_and(|c| norm(c) == "horizontalunits")).and_then(|r| unit(r.get(1)?)).filter(|u| u.1 == "s").map_or(1., |u| u.0);
            let times = top.iter().filter_map(|r| r.get(3)).map(String::as_str);
            c.notes.extend(header::beside_times(&settings, &times_of(&c.time, factor, times, vec![factor])));
        }
        c.look_whole(promised);
        c.look_at_scale(&top);
        return Ok((c, top));
    }
    let start = data_start(&rows).ok_or_else(|| ScopeError::new("read_error", "no numeric data near the top of the file"))?;
    let width = rows[start].len();
    let mut above = (0..start).rev().filter(|&i| !empty(&rows[i]) && !hollow(&rows[i]));
    let (mut head, mut units) = (above.next(), None);
    if let Some(i) = head {
        let next = above.next();
        if is_units_row(&rows[i]) || next.is_some_and(|n| is_strange_units_row(&rows[i], &rows[n])) {
            (head, units) = (next, Some(i));
        }
    }
    let cell = |row: Option<usize>, i: usize| row.and_then(|r| rows[r].get(i)).map(|c| c.trim().to_string()).unwrap_or_default();
    // A line above the data with one cell is a label, such as "Waveform Data,", and no heading.
    let label = head.filter(|_| units.is_none()).is_some_and(|h| crate::csv::width(&rows[h]) < 2);
    let mut columns: Vec<(String, Option<String>)> = match head {
        Some(h) => (0..if label { rows[h].len().max(width) } else { rows[h].len() }).map(|i| name_and_unit(&cell(head, i))).collect(),
        None => (0..width).map(|i| (if i == 0 { "time".to_string() } else { format!("ch{i}") }, None)).collect(),
    };
    // How many columns the file names, and what the last of them holds. Without a heading its first row of data says it.
    let heading = head.filter(|_| !label);
    let wide = heading.map_or(width, |h| crate::csv::width(&rows[h]).max(units.map_or(0, |u| crate::csv::width(&rows[u]))));
    let kind = crate::csv::Last::of(heading.map(|h| rows[h].as_slice()), wide, &rows[start..]);
    // Without a heading, a first row that ends in a separator says that the others do. A longer row with a number where that one
    // is blank was moved. One that is as long has a number in a column that began empty.
    let ends = crate::csv::width(&rows[start]);
    let bare = heading.is_none() && ends < width;
    // The title of a column and the row of units under it can name two units, and nobody can tell which is right.
    let mut two: Vec<(usize, String, String)> = vec![];
    for (i, c) in columns.iter_mut().enumerate() {
        let below = cell(units, i);
        if let Some(title) = c.1.as_deref().filter(|u| unit(u).zip(unit(&below)).is_some_and(|(a, b)| a != b)) {
            two.push((i, below.clone(), title.to_string()));
        }
        c.1 = c.1.take().or_else(|| Some(cell(units, i)).filter(|u| !u.is_empty() && num(u).is_none()));
    }
    // Newer Tektronix scopes name one unit for all of it, in a line of its own.
    let said = |name: &str| (0..start).find(|&r| rows[r].first().is_some_and(|c| norm(c) == name)).map(|r| cell(Some(r), 1)).filter(|u| unit(u).is_some());
    let (across, down) = (said("horizontalunits"), said("verticalunits"));
    // "Vertical Units,V,A" names one over each column, and "CH1:V CH2:A" names it with its channel.
    let vertical: Vec<String> = (0..start).find(|&r| rows[r].first().is_some_and(|c| norm(c) == "verticalunits")).map_or(vec![], |r| rows[r].iter().map(|c| c.trim().to_string()).collect());
    let for_each = vertical.iter().skip(1).filter(|c| unit(c).is_some()).count() > 1;

    // "Voltage (V),Voltage (V)" are two channels. Some instruments name them further up, in a row of their own.
    let same = |cs: &[(String, Option<String>)], i: usize| cs.iter().enumerate().any(|(k, c)| k != i && !c.0.is_empty() && c.0.eq_ignore_ascii_case(&cs[i].0));
    let twice: Vec<usize> = (0..columns.len()).filter(|&i| same(&columns, i)).collect();
    let named = (0..start).find(|&r| rows[r].first().is_some_and(|c| norm(c).starts_with("channel")) && twice.iter().all(|&i| rows[r].get(i).is_some_and(|c| !c.trim().is_empty())));
    for (n, &i) in twice.iter().enumerate() {
        columns[i].0 = match named { Some(r) => cell(Some(r), i), None => format!("{} {}", columns[i].0, n + 1) };
    }

    let t = match time_hint {
        Some(h) => columns.iter().position(|c| norm(&c.0) == norm(h)).ok_or_else(|| ScopeError::new("missing_key", format!("no time column named {h}")))?,
        None => columns.iter().position(|c| TIME_NAMES.contains(&norm(&c.0).as_str())).unwrap_or(0),
    };
    // "Second" over the times says it, whatever stands further up about the screen.
    if matches!(norm(&columns[t].0).as_str(), "s" | "sec" | "second" | "seconds" | "timeseconds") && columns[t].1.is_none() {
        columns[t].1 = Some("s".into());
    }
    columns[t].1 = columns[t].1.take().or_else(|| across.clone());
    // A unit in the header and another one over the column of the same channel: V and mV are 1000 apart, and nobody can tell
    // which is right. The channel has none then, so no limit in volts passes on it.
    let others = columns.iter().enumerate().filter(|(i, c)| *i != t && !c.0.trim().is_empty()).count();
    let mut notes: Vec<String> = vec![];
    for (i, below, title) in &two {
        if *i == t {
            notes.push(header::two_time_units(title, below));
        } else {
            notes.push(header::two_units(&columns[*i].0, below, title));
        }
    }
    for (i, c) in columns.iter_mut().enumerate().filter(|(i, _)| *i != t) {
        let named = vertical.iter().skip(1).flat_map(|v| v.split_whitespace()).filter_map(|w| w.split_once(':')).find(|(n, u)| norm(n) == norm(&c.0) && unit(u).is_some()).map(|(_, u)| u.to_string());
        let own = named.or_else(|| vertical.get(i).filter(|u| for_each && unit(u).is_some()).cloned());
        let of_header = own.clone().or_else(|| down.clone().filter(|_| others == 1 && !c.0.trim().is_empty()));
        let differ = |a: &str, b: &str| unit(a).zip(unit(b)).is_some_and(|(a, b)| a != b);
        let note = of_header.as_deref().zip(c.1.as_deref()).filter(|(h, u)| differ(h, u)).map(|(h, u)| header::two_units(&c.0, h, u));
        c.1 = if note.is_some() || two.iter().any(|x| x.0 == i) { None } else { c.1.take().or(own).or_else(|| down.clone()) };
        notes.extend(note.filter(|_| !two.iter().any(|x| x.0 == i)));
    }
    // One unit for several columns that each have another one: which column it is for is not said.
    if let Some(h) = down.as_deref().filter(|_| others > 1 && !for_each) {
        let here: Vec<Option<(f64, &str)>> = columns.iter().enumerate().filter(|(i, c)| *i != t && !c.0.trim().is_empty()).map(|(_, c)| c.1.as_deref().and_then(unit)).collect();
        if here.iter().all(|u| u.is_some() && *u != unit(h)) {
            notes.push(header::unit_of_none(h));
        }
    }
    // The columns that are channels, or may be: not the time, and not what Rigol says about the time.
    let wanted: Vec<bool> = columns.iter().enumerate().map(|(i, c)| !(i == t || units.is_some() && matches!(norm(&c.0).as_str(), "start" | "increment"))).collect();
    // Room for as many rows as there may be, and never more than the text could hold.
    let room = if columns.len() <= 64 { likely.0.min(likely.1 / (2 * columns.len().max(1))) } else { 0 };
    let mut time = Vec::with_capacity(room);
    let mut found: Vec<Found> = wanted.iter().map(|w| Found { samples: Vec::with_capacity(if *w { room } else { 0 }), there: 0, blank: true }).collect();
    // One row is held back: a file that was cut off ends in the middle of a row, and what is left of it is no sample.
    // Empty rows at the end are no rows. One with data after it has no time.
    let (mut held, mut blanks, mut shortest, mut taken): (Option<Vec<String>>, usize, usize, usize) = (None, 0, usize::MAX, 0);
    let (mut torn_rows, mut first_torn): (usize, Option<String>) = (0, None);
    let mut take = |r: &[String], i: usize, time: &mut Vec<f64>| -> Result<(), ScopeError> {
        let at = (start + i + 1).saturating_sub(made);
        match r.get(t).and_then(|c| num(c)) {
            Some(v) => time.push(v),
            None => return Err(ScopeError::new("read_error", format!("row {at}: time cell is not a number"))),
        }
        // Which column its numbers belong to is not known, so no channel has one here.
        let behind = bare && r.len() > width && crate::csv::begins_with_a_number(&r[ends]);
        let torn = behind || crate::csv::moved(r, wide, &kind);
        if torn {
            torn_rows += 1;
            first_torn.get_or_insert_with(|| format!("row {at} {}", crate::csv::too_wide(r, if behind { ends } else { wide })));
        }
        for (k, f) in found.iter_mut().enumerate().filter(|(k, _)| wanted[*k]) {
            let c = r.get(k);
            f.samples.push(c.filter(|_| !torn).and_then(|c| num(c)).unwrap_or(f64::NAN));
            f.there += usize::from(c.is_some_and(|c| c.trim().parse::<f64>().is_ok()));
            f.blank &= !torn && c.is_none_or(|c| c.trim().is_empty());
        }
        Ok(())
    };
    // A quotation mark that is not closed takes the rows behind it into its cell.
    let mut lost = rows[..start].iter().any(|r| header::holds_rows(r));
    for r in rows[start..].iter().cloned().chain((&mut *more).map(|r| r.into_owned())) {
        if empty(&r) {
            blanks += 1;
            continue;
        }
        lost |= header::holds_rows(&r);
        if let Some(h) = held.replace(r) {
            take(&h, taken, &mut time)?;
            shortest = shortest.min(h.len());
            taken += 1;
            if blanks > 0 {
                take(&[], taken, &mut time)?;
            }
        }
        blanks = 0;
    }
    let mut cut = false;
    if let Some(h) = held {
        cut = taken > 0 && h.len() < shortest;
        if !cut {
            take(&h, taken, &mut time)?;
        }
    }
    if let Some(row) = &first_torn {
        notes.push(header::torn_rows(torn_rows, row));
    }
    // Rigol writes the number of the sample, and under "Start" and "Increment" when it began and how long one is.
    let beside = |name: &str| columns.iter().position(|c| norm(&c.0) == name).and_then(|i| num(&cell(units, i)));
    match (0..start).filter(|&i| hollow(&rows[i])).count() {
        0 => {}
        1 => notes.push("The first row has a time and no value. It is left out.".to_string()),
        n => notes.push(format!("The first {n} rows have a time and no value. They are left out.")),
    }
    // "Sample" may stand over the column too. One without a name counts when it goes 0, 1, 2, 3.
    let one_by_one = || time.iter().enumerate().all(|(i, v)| *v == i as f64 + time[0]) && (time[0] == 0. || time[0] == 1.);
    let counts = match columns[t].1.as_deref() {
        Some(u) => COUNTS.contains(&norm(u).as_str()),
        None => match norm(&columns[t].0).as_str() { n if COUNTS.contains(&n) => true, "" | "n" | "i" | "no" => one_by_one(), _ => false },
    };
    // A channel behind a time column of its own has the times of that one, and not of the first.
    if !counts {
        notes.extend(own_time(&columns, &found, t, &time));
    }
    let mut factor = 1.;
    let time_unit = match (counts, columns[t].1.as_deref()) {
        (true, _) => match (beside("start"), beside("increment")) {
            (Some(from), Some(step)) if step > 0. => {
                time.iter_mut().for_each(|v| *v = from + *v * step);
                "s"
            }
            _ => {
                notes.push("The file numbers its samples and does not say how long one is, so times, frequencies and slopes are in samples.".to_string());
                "sample"
            }
        },
        (false, Some(u)) => match unit(u) {
            Some((k, "s")) => {
                if k != 1. {
                    time.iter_mut().for_each(|v| *v *= k);
                }
                factor = k;
                "s"
            }
            _ => {
                notes.push(format!("The unit of time, {u}, is not known here, so the times are not seconds, and no frequency, period or rise is given."));
                u
            }
        },
        // A column that is called a voltage, a current or a frequency is no time, however it rises: a table of V against I, not a capture.
        (false, None) if matches!(norm(&columns[t].0).as_str(), "v" | "u" | "i" | "volt" | "volts" | "voltage" | "current" | "amp" | "amps" | "frequency" | "freq" | "f" | "resistance" | "r") => {
            notes.push(format!("This looks like a table, not a capture: its first column is called {}, not time. It is not taken as seconds, so no frequency, period or rise is given. To fit one column against another, use voltage fit.", columns[t].0.trim()));
            columns[t].0.as_str()
        }
        (false, None) => {
            notes.push(SECONDS_ASSUMED.to_string());
            "s"
        }
    };
    let mut fewer: Option<f64> = None;
    // Numbered samples have their step from the header alone, and nothing beside it.
    if time_unit == "s" && !counts {
        let screen = across.as_deref().and_then(unit).filter(|u| u.1 == "s").map(|u| u.0);
        let cells = rows[start..].iter().filter_map(|r| r.get(t)).map(String::as_str);
        let times = times_of(&time, factor, cells, screen.into_iter().chain([factor]).collect());
        notes.extend(header::beside_times(&rows[..start], &times));
        fewer = header::fewer_rows(&rows[..start], &times);
    }
    let mut channels = Vec::new();
    let mut empty: Vec<String> = Vec::new();
    for (i, ((name, u), found)) in columns.iter().zip(found).enumerate() {
        if !wanted[i] {
            continue;
        }
        let Found { samples, there, blank } = found;
        // A column with a name is a channel, also when most of its cells are empty or beyond the screen: those samples are
        // NaN, and every limit on it comes out Not checked, with the reason. Only a column with no name at all and
        // hardly a number in it is taken for metadata and left out.
        let unnamed = name.trim().is_empty();
        let name = if unnamed { format!("col{}", i + 1) } else { name.clone() };
        // A named column whose every cell is blank (a spare CH3) has nothing to hold a limit against. It is listed,
        // and it is no part of a `*` limit. One with some numbers stays a channel, and its bad cells make it Not checked.
        if !unnamed && blank && !samples.is_empty() {
            empty.push(name.clone());
            notes.push(format!("{name} is empty, not checked: it has a name and every cell of it is blank."));
            continue;
        }
        if unnamed && there * 2 <= samples.len() {
            if there > 1 {
                notes.push(format!("{name} is left out: only {there} of its {} rows have a number.", samples.len()));
            }
            continue;
        }
        channels.push(Channel { name, unit: u.clone(), samples });
    }
    let time_name = if TIME_NAMES.contains(&norm(&columns[t].0).as_str()) || time_hint.is_some() { columns[t].0.clone() } else { "time".into() };
    let mut c = Capture { time_name, time_unit: Some(time_unit.into()), time, channels, notes, whole: true, empty };
    if cut {
        c.whole = false;
        c.notes.push("The last row stops in the middle: the file was cut off.".into());
    }
    if lost {
        c.whole = false;
        c.notes.push(header::SWALLOWED.into());
    }
    c.look_whole(promised.or(fewer));
    c.look_at_scale(&rows[..start]);
    Ok((c, rows))
}

/// The note on a channel that stands behind a second time column, as LabVIEW writes a time for each channel, when the times in it
/// are not those of the first one. The X, Y and Z of two sensors are no times, a temperature T in °C is none, and neither is a second
/// clock in front of all channels. A name that only begins or ends with the word, as "CH2 Time (s)" does, needs a unit of time and
/// numbers that never go back: "Rise time (s)" is a measured value.
fn own_time(columns: &[(String, Option<String>)], found: &[Found], t: usize, time: &[f64]) -> Option<String> {
    let stem = |i: usize| norm(&columns[i].0).trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
    let factor = |i: usize| columns[i].1.as_deref().and_then(unit).filter(|u| u.1 == "s").map(|u| u.0);
    let onward = |i: usize| found[i].samples.windows(2).all(|w| !(w[1] < w[0]));
    let is_time = |i: usize| {
        let (name, seconds) = (stem(i), factor(i).is_some());
        if columns[i].1.is_some() && !seconds {
            return false;
        }
        let whole = TIME_NAMES.contains(&name.as_str()) && (seconds || name.starts_with("time") || name == stem(t));
        whole || seconds && (name.starts_with("time") || name.ends_with("time")) && onward(i)
    };
    let steps = time.len().checked_sub(1).filter(|n| *n > 0)?;
    let first = factor(t).unwrap_or(1.);
    let room = 0.1 * first * (time[steps] - time[0]).abs() / steps as f64;
    // One channel at least stands between the two, and one behind the second.
    let own = (t + 2..columns.len().min(found.len()).saturating_sub(1)).filter(|i| is_time(*i) && !is_time(*i - 1) && !is_time(*i + 1));
    own.filter(|i| {
        let k = factor(*i).unwrap_or(first);
        found[*i].samples.iter().zip(time).any(|(a, b)| (a * k - b * first).abs() > room)
    }).map(|i| header::two_times(&columns[i + 1].0)).next()
}

/// The times of a capture with what their text says of them. `factor` is what the unit of the column is in seconds.
fn times_of<'a, 'b>(time: &'a [f64], factor: f64, cells: impl Iterator<Item = &'b str>, scales: Vec<f64>) -> header::Times<'a> {
    let largest = time.first().into_iter().chain(time.last()).fold(0f64, |m, v| m.max(v.abs())) / factor;
    header::Times { time, digit: factor * header::digit(cells, largest), scales }
}

/// A file that does not end with a line break was most likely cut off in its last row, and half a number is a number too:
/// "-5.99" of "-5.99E-02". Every scope ends its last row with one. That row is left out and told. When the head of the file
/// says how many samples there are and all the others are there, the capture is whole; else it is not, and the answer is
/// why. `ends_with_break` is whether the last byte of the file is a line break.
pub fn last_row_open(c: &mut Capture, rows: &[Vec<String>], ends_with_break: bool) -> Option<&'static str> {
    if !c.whole || c.time.len() <= 2 || ends_with_break {
        return None;
    }
    c.time.pop();
    c.channels.iter_mut().for_each(|ch| _ = ch.samples.pop());
    let there = promised(rows).is_some_and(|n| c.time.len() as f64 + 1. >= n);
    c.notes.push(format!("The last row has no line break, as in a file that was cut off. It is left out.{}", if there { " All the others are there, by the number that the file names." } else { "" }));
    if there {
        return None;
    }
    c.whole = false;
    Some("The last row has no line break, as in a file that was cut off. If the file is whole, add an empty line at its end.")
}

impl Capture {
    fn look_whole(&mut self, promised: Option<f64>) {
        if let Some(n) = promised.filter(|n| (self.time.len() as f64) < *n) {
            self.whole = false;
            self.notes.push(format!("The file has {} of the {n} samples listed in its header. It is truncated.", self.time.len()));
        } else if let Some(n) = promised.filter(|n| self.time.len() as f64 > 1.01 * *n + 1.) {
            self.notes.push(header::more_rows(n, self.time.len()));
        }
    }

    /// Whether the values can be of the screen that the header describes.
    fn look_at_scale(&mut self, top: &[Vec<String>]) {
        // One number for several channels does not say which of them it is for.
        if self.channels.len() > 1 && !top.iter().any(|r| r.first().is_some_and(|c| norm(c) == "verticalscale") && r.get(1).is_some_and(|c| c.contains(':'))) {
            return;
        }
        let odd: Vec<String> = self.channels.iter().filter_map(|c| header::off_the_screen(c, division(top, &c.name))).collect();
        self.notes.extend(odd);
    }
}

/// Summary statistics over the finite samples.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Stats {
    pub n: usize,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    pub rms: f64,
}

pub fn stats(samples: &[f64]) -> Stats {
    let (mut n, mut min, mut max, mut sum, mut sq) = (0usize, f64::INFINITY, f64::NEG_INFINITY, 0.0, 0.0);
    for &v in samples.iter().filter(|v| v.is_finite()) {
        n += 1;
        min = min.min(v);
        max = max.max(v);
        sum += v;
        sq += v * v;
    }
    if n == 0 {
        return Stats { n, min: f64::NAN, max: f64::NAN, mean: f64::NAN, rms: f64::NAN };
    }
    Stats { n, min, max, mean: sum / n as f64, rms: (sq / n as f64).sqrt() }
}

/// How far apart two captures may be. The limit for a channel is
/// `abs + rel * full_scale`, where full scale is the largest |sample| in capture A.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Tolerance {
    pub abs: f64,
    pub rel: f64,
    /// Per-channel absolute limits, by channel name. They replace `abs` for that channel.
    pub per_channel: BTreeMap<String, f64>,
}

impl Tolerance {
    pub fn limit(&self, channel: &str, a: &Stats) -> f64 {
        let abs = self.per_channel.get(channel).copied().unwrap_or(self.abs);
        abs + self.rel * a.min.abs().max(a.max.abs())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChannelDiff {
    pub name: String,
    pub unit: Option<String>,
    pub a: Stats,
    pub b: Stats,
    /// Largest |b - a| over the compared points.
    pub max_abs_diff: f64,
    /// The time (capture A's clock) of that largest difference.
    pub at_time: f64,
    pub compared: usize,
    pub limit: f64,
    pub exceeds: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScopeDiff {
    pub time_name: String,
    /// "index" when both time bases match, else "interpolated".
    pub alignment: &'static str,
    pub channels: Vec<ChannelDiff>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// What could not be checked: skipped samples, points outside the overlap.
    pub not_checked: Vec<String>,
}

impl ScopeDiff {
    pub fn exceeding(&self) -> impl Iterator<Item = &ChannelDiff> {
        self.channels.iter().filter(|c| c.exceeds)
    }

    pub fn to_report(&self, a: &str, b: &str, show_values: bool) -> Report {
        let changed: Vec<_> = self
            .exceeding()
            .map(|c| {
                let mut v = json!({"key": [c.name], "column": "samples", "max_abs_diff": c.max_abs_diff, "at_time": c.at_time, "limit": c.limit});
                if show_values {
                    v["a"] = json!(c.a);
                    v["b"] = json!(c.b);
                }
                v
            })
            .collect();
        Report {
            a: a.to_string(),
            b: b.to_string(),
            key: vec![self.time_name.clone()],
            added: self.added.iter().map(|n| json!({"key": [n]})).collect(),
            removed: self.removed.iter().map(|n| json!({"key": [n]})).collect(),
            changed_count: Some(changed.len() as u64),
            changed,
            ..Report::default()
        }
    }

    /// The report's code, or 5 when nothing differs but something was not checked.
    pub fn exit_code(&self, report: &Report) -> ExitCode {
        let extra = if self.not_checked.is_empty() { ExitCode::Fine } else { ExitCode::Unchecked };
        ExitCode::combine(&[report.exit_code(), extra])
    }
}

fn increasing(t: &[f64]) -> bool {
    t.windows(2).all(|w| w[1] > w[0])
}

/// Linear interpolation of (t, y) at x. None outside the range or next to a NaN.
fn interp(t: &[f64], y: &[f64], x: f64) -> Option<f64> {
    if t.is_empty() || x < t[0] || x > t[t.len() - 1] {
        return None;
    }
    let i = t.partition_point(|&v| v < x);
    if i < t.len() && t[i] == x {
        return y[i].is_finite().then_some(y[i]);
    }
    let (t0, t1, y0, y1) = (t[i - 1], t[i], y[i - 1], y[i]);
    let v = y0 + (y1 - y0) * (x - t0) / (t1 - t0);
    v.is_finite().then_some(v)
}

/// Whether a time lies in a hole, and on neither of its two samples.
fn inside(holes: &[gaps::Hole], t: f64) -> bool {
    holes.get(holes.partition_point(|h| h.to <= t)).is_some_and(|h| h.from < t)
}

/// Compare two captures channel by channel.
pub fn compare(a: &Capture, b: &Capture, tol: &Tolerance) -> Result<ScopeDiff, ScopeError> {
    for (cap, side) in [(a, "a"), (b, "b")] {
        if cap.time.len() < 2 {
            return Err(ScopeError::new("read_error", format!("file {side} has fewer than 2 samples")));
        }
        if !increasing(&cap.time) {
            return Err(ScopeError::new("unsorted_time", format!("file {side}: time does not increase on every row")));
        }
    }
    let span = (a.time[a.time.len() - 1] - a.time[0]).abs();
    let same_base = a.time.len() == b.time.len()
        && a.time.iter().zip(&b.time).all(|(x, y)| (x - y).abs() <= 1e-9 * span.max(f64::MIN_POSITIVE));
    let (lo, hi) = (a.time[0].max(b.time[0]), a.time[a.time.len() - 1].min(b.time[b.time.len() - 1]));
    if lo > hi {
        return Err(ScopeError::new("no_overlap", "the two captures share no time range"));
    }
    let key = |n: &str| n.trim().to_ascii_lowercase();
    let bmap: BTreeMap<String, &Channel> = b.channels.iter().map(|c| (key(&c.name), c)).collect();
    let amap: BTreeMap<String, &Channel> = a.channels.iter().map(|c| (key(&c.name), c)).collect();
    let mut diff = ScopeDiff {
        time_name: a.time_name.clone(),
        alignment: if same_base { "index" } else { "interpolated" },
        channels: Vec::new(),
        added: b.channels.iter().filter(|c| !amap.contains_key(&key(&c.name))).map(|c| c.name.clone()).collect(),
        removed: a.channels.iter().filter(|c| !bmap.contains_key(&key(&c.name))).map(|c| c.name.clone()).collect(),
        // What both files lack is the same in both, and the samples can still be held against each other.
        // A warning about the header is about how the file was made, and its samples are compared all the same.
        not_checked: if a.notes == b.notes { vec![] } else { [(a, "a"), (b, "b")].iter().flat_map(|(c, side)| c.notes.iter().filter(|n| !header::only_warns(n)).map(move |n| format!("File {side}: {n}"))).collect() },
    };
    // A file that was cut off is not all of the capture, even when the other was cut off at the same place and says the same.
    for (c, side) in [(a, "a"), (b, "b")] {
        if !c.whole {
            diff.not_checked.push(format!("File {side} was cut off, so what came after its last row was not compared"));
        }
    }
    // A column that is empty in one file and has data in the other was not compared.
    for (empty, other, side, again) in [(&a.empty, b, "a", "b"), (&b.empty, a, "b", "a")] {
        for n in empty.iter().filter(|n| other.channels.iter().any(|c| key(&c.name) == key(n))) {
            diff.not_checked.push(format!("{n}: empty in file {side}, so it was not compared with file {again}"));
        }
    }
    if a.time_unit != b.time_unit {
        return Err(ScopeError::new("no_time", "one file has times and the other only sample numbers, so they cannot be laid over each other"));
    }
    if !same_base {
        let outside = a.time.iter().filter(|&&t| t < lo || t > hi).count();
        if outside > 0 {
            diff.not_checked.push(format!("{outside} samples of file a fall outside file b's time range"));
        }
        let outside = b.time.iter().filter(|&&t| t < lo || t > hi).count();
        if outside > 0 {
            diff.not_checked.push(format!("{outside} samples of file b fall outside file a's time range"));
        }
    }
    // Samples by a clock with some of them missing: the line over the hole is a guess, and nothing is held against it. A
    // simulation writes its points as it needs them, and its long steps are no holes.
    let holes = |c: &Capture| if !same_base && gaps::even(&c.time) { gaps::holes(&c.time) } else { vec![] };
    let (holes_a, holes_b) = (holes(a), holes(b));
    for (all, side) in [(&holes_a, "a"), (&holes_b, "b")] {
        if let Some(h) = all.iter().find(|h| h.from < hi && h.to > lo) {
            diff.not_checked.push(format!("File {side}: {}", h.words(if a.time_unit.as_deref() == Some("s") { "s" } else { "" })));
        }
    }
    for ca in &a.channels {
        let Some(cb) = bmap.get(&key(&ca.name)) else { continue };
        // The answer and its limits are in the unit of file a.
        let mut cb = (*cb).clone();
        match (ca.unit.as_deref().and_then(unit), cb.unit.as_deref().and_then(unit)) {
            (Some((x, p)), Some((y, q))) if p == q => cb.scale(y / x, ca.unit.as_deref().unwrap_or_default()),
            (Some((_, p)), Some((_, q))) => {
                diff.not_checked.push(format!("{}: {p} in one file and {q} in the other", ca.name));
                continue;
            }
            // 3.3 is 3.3 V or 3.3 mV: without its unit nobody can say that it is the same. A difference is still shown.
            _ => {
                let plain = |u: &Option<String>| u.as_deref().map_or("", |u| u.trim().trim_matches(['(', ')', '[', ']']).trim()).to_string();
                let (x, y) = (plain(&ca.unit), plain(&cb.unit));
                if x != y {
                    let name = |u: &str| if u.is_empty() { "no unit".to_string() } else { u.to_string() };
                    diff.not_checked.push(format!("{}: {} in file a and {} in file b, so the numbers may not mean the same", ca.name, name(&x), name(&y)));
                }
            }
        }
        let (sa, sb) = (stats(&ca.samples), stats(&cb.samples));
        let (mut worst, mut at, mut compared, mut skipped) = (0.0f64, a.time[0], 0usize, 0usize);
        for (i, &t) in a.time.iter().enumerate() {
            if !same_base && (t < lo || t > hi) {
                continue;
            }
            if inside(&holes_b, t) {
                continue;
            }
            let va = ca.samples[i];
            let vb = if same_base { Some(cb.samples[i]).filter(|v| v.is_finite()) } else { interp(&b.time, &cb.samples, t) };
            match (va.is_finite(), vb) {
                (true, Some(vb)) => {
                    compared += 1;
                    let d = (vb - va).abs();
                    if d > worst {
                        worst = d;
                        at = t;
                    }
                }
                _ => skipped += 1,
            }
        }
        // The other way round: a glitch of b between two samples of a stands at no time of a. There a says only where it was
        // before and after, so a value of b differs by what it lies outside both: an edge sampled two ways is no difference.
        let mut unread = 0usize;
        for (&t, &vb) in b.time.iter().zip(&cb.samples).filter(|(t, _)| !same_base && **t >= lo && **t <= hi) {
            let i = a.time.partition_point(|&v| v < t);
            if a.time.get(i) == Some(&t) || inside(&holes_a, t) {
                continue;
            }
            if !vb.is_finite() {
                unread += 1;
                continue;
            }
            // `t` is inside the times of a and on none of them, so there is a sample on each side.
            let (p, q) = (ca.samples[i - 1], ca.samples[i]);
            if p.is_finite() && q.is_finite() {
                let d = (p.min(q) - vb).max(vb - p.max(q));
                if d > worst {
                    worst = d;
                    at = t;
                }
            }
        }
        let skipped = skipped.max(unread);
        if skipped > 0 {
            diff.not_checked.push(format!("{}: {skipped} samples unreadable or missing", ca.name));
        }
        let limit = tol.limit(&ca.name, &sa);
        let stat_deltas = [sa.min - sb.min, sa.max - sb.max, sa.mean - sb.mean, sa.rms - sb.rms];
        // A difference of 0.1 V between 3.4 V and 3.3 V is 0.10000000000000009 in a computer: on the limit is inside. A limit of
        // 0 asks for the same numbers, and has no such room.
        let peak = [sa.min, sa.max, sb.min, sb.max].iter().fold(0f64, |m, v| m.max(v.abs()));
        let most = if limit > 0. { limit + 1e-12 * limit.max(peak) } else { limit };
        let exceeds = worst > most || stat_deltas.iter().any(|d| !d.is_finite() || d.abs() > most);
        diff.channels.push(ChannelDiff {
            name: ca.name.clone(),
            unit: ca.unit.clone(),
            a: sa,
            b: sb,
            max_abs_diff: worst,
            at_time: at,
            compared,
            limit,
            exceeds,
        });
    }
    Ok(diff)
}

pub fn refused(a: &str, b: &str, e: &ScopeError) -> Report {
    Report {
        a: a.to_string(),
        b: b.to_string(),
        error: Some(ReportError { kind: e.kind.to_string(), message: e.message.clone() }),
        ..Report::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::csv::read_text;

    #[test]
    fn keysight_style_units_row() {
        let c = read(&read_text("x-axis,1,2\nsecond,Volt,Volt\n0,0.1,3.3\n1e-6,0.2,3.31\n"), None).unwrap();
        assert_eq!(c.time_name, "x-axis");
        assert_eq!(c.time_unit.as_deref(), Some("s"));
        assert_eq!(c.channels.len(), 2);
        assert_eq!(c.channels[1].unit.as_deref(), Some("V"));
    }

    /// A Keysight DSO-X wrote this: the first rows have a time and nothing else. Names and units were lost over it.
    #[test]
    fn rows_without_values_at_the_start_are_left_out_and_told() {
        let hollow: String = (0..70).map(|i| format!("{:e},,\n", f64::from(i) * 1e-8)).collect();
        for (top, want) in [("0.0E+00,,\n", "The first row has"), (hollow.as_str(), "The first 70 rows have")] {
            let c = read(&read_text(&format!("x-axis,1,MATH1\nsecond,Volt,Volt\n{top}7.0E-07,4.45,3.1\n7.1E-07,4.46,3.2\n7.2E-07,4.47,3.3\n")), None).unwrap();
            assert_eq!(c.channels.iter().map(|c| (c.name.as_str(), c.unit.as_deref())).collect::<Vec<_>>(), [("1", Some("V")), ("MATH1", Some("V"))]);
            assert_eq!((c.time.len(), c.time[0], c.channels[0].samples[0]), (3, 7e-7, 4.45));
            assert!(c.notes.len() == 1 && c.notes[0].starts_with(want), "{:?}", c.notes);
        }
        // One column of numbers with an empty one beside it is no time without a value.
        assert!(read(&read_text("a,b\n1,\n2,\n"), None).is_err());
    }

    #[test]
    fn rigol_style_drops_metadata_columns() {
        let c = read(&read_text("X,CH1,CH2,Start,Increment,\nSequence,Volt,Volt,-1.0e-03,1.0e-06,\n0,1.0,2.0,\n1,1.1,2.1,\n2,1.2,2.2,\n"), None).unwrap();
        let names: Vec<_> = c.channels.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["CH1", "CH2"]);
        // The time is what the scope showed, and not the number of the sample.
        assert!((c.time[0] + 1e-3).abs() < 1e-12 && (c.time[2] + 0.998e-3).abs() < 1e-12, "{:?}", c.time);
        assert!(c.notes.is_empty());
        let bare = read(&read_text("X,CH1\nSequence,Volt\n0,1.0\n1,1.1\n"), None).unwrap();
        assert_eq!((bare.time_unit.as_deref(), bare.notes.len()), (Some("sample"), 1));
    }

    fn both(text: &str) -> (Vec<f64>, Vec<(String, String, f64)>) {
        let c = read(&read_text(text), None).unwrap();
        (c.time, c.channels.into_iter().map(|c| (c.name, c.unit.unwrap_or_default(), c.samples[1])).collect())
    }

    /// Settings above the data with numbers in them, two channels of one name, and a row of commas at the end: how a
    /// DS1052E writes it. Before, one of the channels was never compared, and nothing said so.
    #[test]
    fn two_channels_of_one_name_are_two_channels() {
        let file = "\"Time Scale (s/DIV) =\",1E-7,\n\"Channel Data\",\"CH 1\",\"CH 2\"\n\"Attenuation = \",10,1\n\"Pos (V) = \",0.2,-6\n\"Time (s)\",\"Voltage (V)\",\"Voltage (V)\"\n0,1.72,9.92\n2E-9,-4.52,9.9\n,,\n";
        let (t, ch) = both(file);
        assert_eq!(t, [0., 2e-9]);
        assert_eq!(ch, [("CH 1".into(), "V".into(), -4.52), ("CH 2".into(), "V".into(), 9.9)]);
        let (_, ch) = both("Time (s),Voltage (V),Voltage (V)\n0,1,2\n1,3,4\n");
        assert_eq!((ch[0].0.as_str(), ch[1].0.as_str()), ("Voltage 1", "Voltage 2"));
    }

    /// A TDS2014C writes its settings beside the data.
    #[test]
    fn settings_beside_the_data_are_no_data() {
        let (t, ch) = both("Record Length,2.5e+03,,   0.000000000000,   2.32000,\nSample Interval,2.0e-03,,   0.002000000000,   2.30000,\nSource,CH1,,   0.004000000000,   2.32000,\nVertical Units,V,,   0.006000000000,   2.32000,\nHorizontal Units,s,,   0.008000000000,   2.32000,\n,,,0.010000000000,   2.32000,\n");
        assert_eq!((t.len(), t[5]), (6, 0.01));
        assert_eq!(ch, [("CH1".into(), "V".into(), 2.3)]);
    }

    /// An MSO64 names the unit once, above the table.
    #[test]
    fn a_unit_for_all_stands_above() {
        let (_, ch) = both("Model,MSO64\nHorizontal Units,s\nSample Interval,4e-11\nVertical Units,A\n\nLabels,\nTIME,CH1\n-9.99e-07,-1.48e-01\n-9.98e-07,-1.50e-01\n");
        assert_eq!(ch, [("CH1".into(), "A".into(), -0.15)]);
    }

    /// The layouts of other makers, each written after its manual. Files of their own were not tried yet.
    #[test]
    fn milliseconds_and_millivolts_are_not_seconds_and_volts() {
        let near = |a: &[f64], b: &[f64]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-12);
        let (t, ch) = both("Time,Channel A,Channel B\n(ms),(mV),(V)\n,,\n-5.0,100,1\n-4.0,250,2\n");
        assert!(near(&t, &[-5e-3, -4e-3]), "{t:?}");
        assert_eq!(ch[0], ("Channel A".into(), "V".into(), 0.25));
        assert_eq!(ch[1], ("Channel B".into(), "V".into(), 2.));
        let (t, ch) = both("Time [us],Probe [mA]\n0,5\n1,20\n");
        assert!(near(&t, &[0., 1e-6]));
        assert_eq!(ch, [("Probe".into(), "A".into(), 0.02)]);
        let (t, ch) = both("in s,C1 in V\n0,5\n1e-3,20\n");
        assert!(near(&t, &[0., 1e-3]));
        assert_eq!(ch, [("C1".into(), "V".into(), 20.)]);
        assert_eq!((unit("MV"), unit("mV"), unit("MHz"), unit("Ms")), (None, Some((1e-3, "V")), Some((1e6, "Hz")), None));
        assert_eq!((unit("mhz"), unit("mHz"), unit("khz")), (None, Some((1e-3, "Hz")), Some((1e3, "Hz"))));
    }

    #[test]
    fn two_files_in_other_units_are_the_same_capture() {
        let read = |t: &str| read_as_written(&read_text(t), None).unwrap();
        let volts = read("Time (s),CH1 (V)\n0,0.1\n0.001,0.2\n");
        let milli = read("Time (ms),CH1 (mV)\n0,100\n1,200\n");
        let d = compare(&milli, &volts, &Tolerance { abs: 0.01, ..Tolerance::default() }).unwrap();
        assert!(!d.channels[0].exceeds && d.channels[0].max_abs_diff < 1e-9 && d.not_checked.is_empty(), "{d:?}");
        let amps = read("Time (s),CH1 (A)\n0,0.1\n0.001,0.2\n");
        assert_eq!(compare(&volts, &amps, &Tolerance::default()).unwrap().not_checked, ["CH1: V in one file and A in the other"]);
        let bare = read("X,CH1\nSequence,Volt\n0,0.1\n1,0.2\n");
        assert_eq!(compare(&volts, &bare, &Tolerance::default()).unwrap_err().kind, "no_time");
    }

    /// Audit A8: a channel that is mostly blank in both files was dropped from both, so nothing said that it was not compared.
    #[test]
    fn a_mostly_blank_channel_in_both_files_is_named_as_not_compared() {
        let rows = |n: usize| (0..n).fold("Time (s),CH1 (V),CH2 (V)\n".to_string(), |a, i| a + &format!("{i},0.5,{}\n", if i < 2 { "1.0" } else { "" }));
        let read = |t: &str| read_as_written(&read_text(t), None).unwrap();
        let d = compare(&read(&rows(10)), &read(&rows(10)), &Tolerance::default()).unwrap();
        assert!(d.channels.iter().any(|c| c.name == "CH2") && d.not_checked.iter().any(|n| n.contains("CH2")), "{d:?}");
    }

    /// An empty column in one file and data in the same column of the other is a column that was not compared.
    #[test]
    fn an_empty_column_in_one_file_and_data_in_the_other_is_not_compared() {
        let rows = |blank: bool| (0..10).fold("Time (s),CH1 (V),CH2 (V)\n".to_string(), |a, i| a + &format!("{i},0.5,{}\n", if blank { String::new() } else { "1.0".into() }));
        let read = |t: &str| read_as_written(&read_text(t), None).unwrap();
        let (empty, full) = (read(&rows(true)), read(&rows(false)));
        for d in [compare(&empty, &full, &Tolerance::default()).unwrap(), compare(&full, &empty, &Tolerance::default()).unwrap()] {
            assert!(d.not_checked.iter().any(|n| n.contains("CH2") && n.contains("empty")), "{d:?}");
        }
    }

    #[test]
    fn stats_of_a_square_wave() {
        let s = stats(&[1.0, -1.0, 1.0, -1.0, f64::NAN]);
        assert_eq!((s.n, s.min, s.max, s.mean, s.rms), (4, -1.0, 1.0, 0.0, 1.0));
    }

    /// QA of 23 December: a is sampled every 1 us, b every 0.1 us with one 0 V sample at 500.5 us on a 3.3 V line. The files
    /// gave "same" one way round and not the other. Both fall to 0 V at 900 us, which is no difference.
    #[test]
    fn a_glitch_between_the_samples_of_a_is_found() {
        let text = |per_us: u32, glitch: Option<u32>| (0..=1000 * per_us).fold("Time (s),CH1 (V)\n".to_string(), |s, i| s + &format!("{:e},{}\n", f64::from(i) * 1e-6 / f64::from(per_us), if glitch == Some(i) || i >= 900 * per_us { 0.0 } else { 3.3 }));
        let read = |t: &str| read_as_written(&read_text(t), None).unwrap();
        let a = read(&text(1, None));
        let tol = Tolerance { abs: 0.1, ..Tolerance::default() };
        let d = compare(&a, &read(&text(10, Some(5005))), &tol).unwrap();
        assert!(d.channels[0].exceeds && (d.channels[0].max_abs_diff - 3.3).abs() < 1e-9 && (d.channels[0].at_time - 500.5e-6).abs() < 1e-10, "{d:?}");
        let d = compare(&a, &read(&text(10, None)), &tol).unwrap();
        assert!(d.channels[0].max_abs_diff < 1e-9, "one edge, sampled two ways: {d:?}");
    }

    /// Capture b lost its samples from 41 to 60 us. The straight line over them agrees with a, and nobody measured it.
    #[test]
    fn a_line_over_missing_samples_is_no_agreement() {
        let read = |lost: std::ops::Range<i32>| read_as_written(&read_text(&(0..200).filter(|i| !lost.contains(i)).fold("Time (s),CH1 (V)\n".to_string(), |s, i| s + &format!("{:e},3.3\n", f64::from(i) * 1e-6))), None).unwrap();
        let tol = Tolerance { abs: 0.1, ..Tolerance::default() };
        for (a, b, side) in [(read(0..0), read(41..61), "File b"), (read(41..61), read(0..0), "File a")] {
            let d = compare(&a, &b, &tol).unwrap();
            assert!(!d.channels[0].exceeds && d.not_checked.iter().any(|n| n.starts_with(side) && n.contains("There is no sample from")), "{d:?}");
            assert_eq!(d.exit_code(&d.to_report("a", "b", false)), ExitCode::Unchecked);
        }
    }

    /// 3.4 V and 3.3 V are 0.1 V apart, and 0.10000000000000009 in a computer.
    #[test]
    fn a_difference_that_is_the_tolerance_is_within_it() {
        let read = |v: f64| read_as_written(&read_text(&(0..50).fold("Time (s),CH1 (V)\n".to_string(), |s, i| s + &format!("{:e},{v}\n", f64::from(i) * 1e-6))), None).unwrap();
        let exceeds = |v: f64, abs: f64| compare(&read(3.3), &read(v), &Tolerance { abs, ..Tolerance::default() }).unwrap().channels[0].exceeds;
        assert!(!exceeds(3.4, 0.1));
        assert!(exceeds(3.4001, 0.1) && exceeds(3.4, 0.0999));
    }

    #[test]
    fn interpolates_between_points() {
        assert_eq!(interp(&[0.0, 1.0], &[0.0, 10.0], 0.25), Some(2.5));
        assert_eq!(interp(&[0.0, 1.0], &[0.0, 10.0], 2.0), None);
    }

    #[test]
    fn rows_that_come_one_at_a_time_read_as_the_whole_table_does() {
        let long: String = (0..2500).map(|i| format!("{i},{},\n", i % 7)).collect();
        let held = "x,1\n".repeat(1100);
        for text in [
            format!("t,CH1,\n{long}"),
            format!("t,CH1,\n{long}2500,"),
            format!("t,CH1,\n{long},,,\n,,,\n"),
            format!("t,CH1,\n{long},,,\n2501,1,\n"),
            format!("Note\n{held}t,V\n0,1\n1,2\n"),
            "Record Length,3,,0.0,1.5,\nSample Interval,1,,1.0,1.6,\nSource,CH2,,2.0,1.7,\n".to_string(),
            "CH1V,CH2V,t0 =-5.0e-04, tInc = 2.0e-06,\n1,2,,\n\n3,4,,\n".to_string(),
            "t;V\n0,0;1,5\n0,1;1,6\n".to_string(),
        ] {
            let whole = read(&crate::csv::read_table(&text), None);
            let one = read_table_text(&text).map(|(c, _)| c);
            // NaN is not equal to itself: the two are compared as they are written.
            assert_eq!(format!("{whole:?}"), format!("{one:?}"), "{}", &text[..text.len().min(80)]);
        }
    }
}
