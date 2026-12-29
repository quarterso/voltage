//! The file that a receiver or an analyser saved: title lines, then a heading with the frequency and the levels.
//!
//! `Frequency (MHz)`, `Level (dBµV)`, `QuasiPeak [dBuV]` and `dB(µV/m)` are read as they are written. A column of a limit or a
//! margin is not a level, and is named as not used. A level under a name that is not known is refused: it may be the one that counts.

use std::collections::BTreeSet;

use super::Detector;

pub(super) struct Column {
    /// The detector that the heading names.
    detector: Option<Detector>,
    pub unit: &'static str,
    /// Frequency in MHz and level, as the file has it.
    pub points: Vec<(f64, f64)>,
}

pub(super) struct Scan {
    pub path: String,
    pub bytes: Vec<u8>,
    /// The line of the heading, counted from 1.
    pub line: usize,
    pub columns: Vec<Column>,
    /// Columns that are neither the frequency nor a level.
    pub unused: Vec<String>,
    titles: Vec<String>,
    /// What a column of the detector or of the line has in its rows: "detector: av", "line: n".
    marks: BTreeSet<String>,
}

/// Small letters, one sign for micro, and brackets as spaces: "dB(µV/m)" is "dbuv/m" and "Frequency [MHz]" "frequency mhz".
fn plain(h: &str) -> String {
    let h = h.to_lowercase().replace(['µ', 'μ'], "u").replace("db(", "db").replace("db[", "db").replace(['(', ')', '[', ']', '_', '-', ',', ':'], " ").replace(" / ", " ");
    h.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How many MHz one of its unit is, as a division, so that 150 kHz is exactly 0.15.
fn frequency(h: &str) -> Option<f64> {
    let h = plain(h);
    let (name, unit) = h.rsplit_once(' ').unwrap_or(("", h.as_str()));
    if !["", "frequency", "freq", "freq.", "f"].contains(&name) {
        return None;
    }
    match unit { "hz" => Some(1e6), "khz" => Some(1e3), "mhz" => Some(1.), "ghz" => Some(1e-3), _ => None }
}

/// The detectors that some words name. "quasi peak" is no peak.
fn detectors<'a>(words: impl Iterator<Item = &'a str>) -> Vec<Detector> {
    let words: Vec<&str> = words.collect();
    let any = |of: &[&str]| words.iter().any(|w| of.contains(w));
    let quasi = any(&["quasi", "quasipeak", "qp", "qpk"]);
    let peak = words.iter().enumerate().any(|(i, w)| ["peak", "pk", "maxpeak"].contains(w) && !(i > 0 && words[i - 1] == "quasi"));
    [(quasi, Detector::Quasi), (any(&["average", "avg", "av"]), Detector::Average), (peak, Detector::Peak)].into_iter().filter(|d| d.0).map(|d| d.1).collect()
}

enum Heading {
    Level(Option<Detector>, &'static str),
    /// In a unit of a level, and no word says what it is.
    Unknown,
    Other,
}

fn level(h: &str) -> Heading {
    const KNOWN: [&str; 20] = ["level", "reading", "amplitude", "measured", "value", "result", "corrected", "final", "detector", "max", "peak", "pk", "maxpeak", "quasi", "quasipeak", "qp", "qpk", "average", "avg", "av"];
    let h = plain(h);
    let Some(unit) = ["dbuv", "dbm", "dbuv/m"].into_iter().find(|u| h.split(' ').any(|w| w == *u)) else { return Heading::Other };
    let words: Vec<&str> = h.split(' ').filter(|w| *w != unit).collect();
    if words.iter().any(|w| ["limit", "margin", "delta"].iter().any(|n| w.starts_with(n))) {
        return Heading::Other;
    }
    match detectors(words.iter().copied()).as_slice() {
        _ if words.iter().any(|w| !KNOWN.contains(w)) => Heading::Unknown,
        [] => Heading::Level(None, unit),
        [d] => Heading::Level(Some(*d), unit),
        _ => Heading::Unknown,
    }
}

/// `Frequency;Average` in the line above `MHz;dBuV`: the names of the columns are there, and the units below them.
fn named_above(above: Option<&&str>, head: Vec<String>) -> Vec<String> {
    let joined = |d: char| -> Option<Vec<String>> {
        let names = crate::csv::one_line(above?, d);
        let all: Vec<String> = names.iter().zip(&head).map(|(n, h)| format!("{n} {}", h.trim())).collect();
        (head.len() > 1 && names.len() == head.len() && all.iter().any(|c| frequency(c).is_some())).then_some(all)
    };
    [';', '\t', ','].into_iter().find_map(joined).unwrap_or(head)
}

/// What a column that is no level says of its rows: which detector, or which line of the port.
fn mark(h: &str) -> Option<&'static str> {
    match plain(h).split([' ', '.']).next()? { "detector" | "det" => Some("detector"), "line" | "conductor" | "phase" => Some("line"), _ => None }
}

pub(super) fn read(path: &str) -> Result<Scan, String> {
    let bytes = quarter_report::read_file(path, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{path} was not opened: {e}"))?;
    if let Some(why) = crate::work::cut_off(&bytes) {
        return Err(format!("{path}: {why}"));
    }
    let text = crate::titles::text(&bytes);
    let is = |cells: &[String]| cells.iter().any(|c| frequency(c).is_some()) && cells.iter().any(|c| !matches!(level(c), Heading::Other));
    let Some(found) = crate::titles::heading(&text, is).map_err(|e| format!("{path}: {e}"))? else {
        return Err(format!("{path} has no heading with a column of the frequency, such as MHz or Frequency (MHz), and one of a level in dBuV, dBm or dBuV/m"));
    };
    let mut rows = crate::csv::read_table(found.text);
    let head = named_above(found.titles.last(), rows.remove(0));
    let (mut at, mut columns, mut places, mut unused): (Option<(usize, f64)>, Vec<Column>, Vec<usize>, Vec<String>) = (None, vec![], vec![], vec![]);
    let (mut marked, mut marks): (Vec<(usize, &str)>, BTreeSet<String>) = (vec![], BTreeSet::new());
    for (i, h) in head.iter().map(|h| h.trim()).enumerate() {
        match (frequency(h), level(h)) {
            (Some(_), _) if at.is_some() => return Err(format!("{path} has two columns of the frequency")),
            (Some(per), _) => at = Some((i, per)),
            (_, Heading::Unknown) => return Err(format!("{path}: the column {h} is in the unit of a level, and its name is not recognized. Name it after its detector, such as Quasi-peak dBuV, Average dBuV or Peak dBuV")),
            (_, Heading::Level(detector, unit)) => {
                if columns.iter().any(|c| c.detector == detector) {
                    return Err(format!("{path}: two columns are levels of one detector, and only one of them can be judged. Leave out one"));
                }
                columns.push(Column { detector, unit, points: vec![] });
                places.push(i);
            }
            (_, Heading::Other) if mark(h).is_some() => marked.extend(mark(h).map(|m| (i, m))),
            (_, Heading::Other) => unused.extend((!h.is_empty()).then(|| h.to_string())),
        }
    }
    let Some((f_at, per)) = at else { return Err(format!("{path} has no column of the frequency")) };
    if columns.is_empty() {
        return Err(format!("{path} has no column of a level in dBuV, dBm or dBuV/m"));
    }
    let mut last = 0.;
    for (i, r) in rows.iter().enumerate() {
        let row = format!("row {}", i + 1 + found.line);
        if r.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        if r.len() != head.len() {
            return Err(format!("{path}: {row} has {} cells and the heading has {}. A decimal comma splits a number in two", r.len(), head.len()));
        }
        let cell = |i: usize| crate::rows_b::needed(path, &row, head[i].trim(), r[i].trim());
        let f = cell(f_at)? / per;
        if f <= last {
            return Err(format!("{path}: {row}: the frequencies have to rise"));
        }
        last = f;
        for (c, i) in columns.iter_mut().zip(&places) {
            c.points.push((f, cell(*i)?));
        }
        marks.extend(marked.iter().filter(|m| !r[m.0].trim().is_empty()).map(|m| format!("{}: {}", m.1, r[m.0].trim())));
    }
    if last == 0. {
        return Err(format!("{path} has a heading and no rows"));
    }
    let (line, titles) = (found.line, found.titles.iter().map(|t| t.to_string()).collect());
    Ok(Scan { path: path.into(), bytes, line, columns, unused, titles, marks })
}

const NAME_IT: &str = "Name the column of the levels after its detector, such as Quasi-peak dBuV";

impl Scan {
    /// The detector of a scan with one level: from its heading, or from a title line such as `Detector: Average`, the line right
    /// above the heading, or a column of the detector. One that is not supported, and two of them, are refused.
    fn detector(&self) -> Result<Option<Detector>, String> {
        if let Some(d) = self.columns.iter().find_map(|c| c.detector) {
            return Ok(Some(d));
        }
        let mut all: Vec<Detector> = vec![];
        for (i, t) in self.titles.iter().chain(&self.marks).enumerate() {
            let low = t.to_lowercase();
            let (about, words): (Vec<&str>, Vec<&str>) = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).partition(|w| w.starts_with("detector"));
            let named = detectors(words.iter().copied());
            let foreign = named.is_empty() || words.iter().any(|w| ["rms", "sample", "negative", "rosenfell"].contains(w));
            if !about.is_empty() && !words.is_empty() && foreign {
                return Err(format!("{}: the detector in \"{t}\" is not recognized as peak, quasi-peak or average. {NAME_IT}", self.path));
            }
            if !about.is_empty() || i + 1 == self.titles.len() {
                all.extend(named);
            }
        }
        match all.as_slice() {
            [] => Ok(None),
            [d, rest @ ..] if rest.iter().all(|r| r == d) => Ok(Some(*d)),
            _ => Err(format!("{} names more than one detector for one column of levels. {NAME_IT}", self.path)),
        }
    }

    /// A line in `lines` that is not `given`, and that a title such as `Line: minus` or a column of the line names.
    pub fn other_line<'a>(&self, lines: &'a [String], given: &str) -> Option<&'a String> {
        let words = |t: &str| format!(" {} ", t.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '+').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
        let titles: Vec<String> = self.titles.iter().chain(&self.marks).map(|t| words(t.as_str())).filter(|t| [" line ", " conductor ", " phase "].iter().any(|w| t.contains(*w))).collect();
        lines.iter().filter(|l| l.as_str() != given).find(|l| titles.iter().any(|t| t.contains(words(l.as_str()).as_str())))
    }
}

/// The one level of a scan for one detector.
pub(super) fn one<'a>(scans: &[&'a Scan], used: Detector) -> Result<&'a Column, String> {
    let [scan] = scans else { return Err("one detector goes with one scan for each line. With --detector both, a line can have two: one of the quasi-peak and one of the average detector".into()) };
    let [column] = scan.columns.as_slice() else {
        return Err(format!("{} has a column for a quasi-peak or an average detector. Judge both with --detector both, or leave one column of dBuV, dBm or dBuV/m", scan.path));
    };
    match scan.detector()? {
        Some(d) if d != used => Err(format!("{} says that its detector is {}, and --detector is {}", scan.path, d.name(), used.name())),
        _ => Ok(column),
    }
}

/// The quasi-peak and the average levels: two columns of one scan, or two scans. `order` is what a person typed of two scans.
pub(super) fn two<'a>(scans: &[&'a Scan], order: Option<[Detector; 2]>) -> Result<(&'a Column, &'a Column), String> {
    let pick = |all: &[(Option<Detector>, &'a Column)]| -> Option<(&'a Column, &'a Column)> {
        let of = |d: Detector| all.iter().find(|c| c.0 == Some(d)).map(|c| c.1);
        of(Detector::Quasi).zip(of(Detector::Average)).filter(|_| all.len() == 2)
    };
    let found = match scans {
        [one] => pick(&one.columns.iter().map(|c| (c.detector, c)).collect::<Vec<_>>()).ok_or_else(|| format!("--detector both needs two columns in {} beside the frequency, such as MHz,Quasi-peak dBuV,Average dBuV, or a second scan", one.path))?,
        [a, b] => {
            let mut all: Vec<(Option<Detector>, &'a Column)> = vec![];
            for (i, s) in [*a, *b].into_iter().enumerate() {
                let [column] = s.columns.as_slice() else { return Err(format!("{} has more than one level, and is one of two scans", s.path)) };
                let typed = order.map(|o| o[i]);
                let named = s.detector()?;
                if named.zip(typed).is_some_and(|(t, d)| t != d) {
                    return Err(format!("{} and --detector name different detectors: the two scans may be the wrong way round", s.path));
                }
                all.push((named.or(typed), column));
            }
            pick(&all).ok_or_else(|| format!("which of {} and {} is of the quasi-peak and which of the average detector cannot be determined. Write --detector quasi-peak,average in the order of the files", a.path, b.path))?
        }
        _ => return Err("--detector both takes one scan with two levels for each line, or two scans".into()),
    };
    if found.0.unit != found.1.unit {
        return Err("the quasi-peak and the average levels have to be in one unit".into());
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_are_read_as_receivers_write_them() {
        for (h, per) in [("MHz", 1.), ("Frequency (MHz)", 1.), ("Freq [kHz]", 1e3), ("Frequency / Hz", 1e6), ("f_GHz", 1e-3)] {
            assert_eq!(frequency(h), Some(per), "{h}");
        }
        // Without a unit, and the rate of something else.
        assert!(frequency("Frequency").is_none() && frequency("RBW (kHz)").is_none());
        assert_eq!(150. / frequency("kHz").unwrap(), 0.15);
        for (h, detector, unit) in [("dBuV", None, "dbuv"), ("Level (dBµV)", None, "dbuv"), ("QuasiPeak [dBμV]", Some(Detector::Quasi), "dbuv"), ("Quasi-peak dBuV", Some(Detector::Quasi), "dbuv"), ("AVG_dBm", Some(Detector::Average), "dbm"), ("Max Peak dB(µV/m)", Some(Detector::Peak), "dbuv/m"), ("dBuV QP", Some(Detector::Quasi), "dbuv")] {
            assert!(matches!(level(h), Heading::Level(d, u) if d == detector && u == unit), "{h}");
        }
        // A limit is no level, and a name that is not known may be the level that counts.
        for h in ["QP Limit (dBµV)", "Margin (dB)", "Line", "Margin QP dBuV"] {
            assert!(matches!(level(h), Heading::Other), "{h}");
        }
        assert!(matches!(level("Trace 2 (dBuV)"), Heading::Unknown) && matches!(level("QP or AV dBuV"), Heading::Unknown));
        // Two detectors in one name, and names in the line above the units.
        assert!(matches!(level("Peak Quasi-peak dBuV"), Heading::Unknown));
        let units = || vec!["MHz".to_string(), "dBuV".to_string()];
        assert_eq!(named_above(Some(&"Frequency;Average"), units()), ["Frequency MHz", "Average dBuV"]);
        assert_eq!(named_above(Some(&"Detector;Average"), units()), units());
        assert_eq!(named_above(None, units()), units());
    }
}
