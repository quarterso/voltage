//! Phase noise from an analyser's CSV: a curve in dBc/Hz over the offset from the carrier, and spurs in dBc, held against
//! a mask, with the integrated noise and the rms jitter of a band.
//!
//! The curve is taken as straight between its points as an analyser draws it, in dB over the logarithm of the offset. The
//! sum under it is worked out in closed form for each piece. L(f) is one side of the carrier, so the phase is
//! √(2 · sum) in radians, and the jitter is that over 2π times the carrier.

use std::f64::consts::{LN_10, PI};

use super::judge::{decide, gather, nothing, Found, Point};
use super::mask::{hz, Band, Mask, What};
use super::touchstone::{cut_inside, written, Cut, Digits};
use crate::csv;

#[derive(Debug, Clone, PartialEq)]
pub struct PhaseNoise {
    /// In hertz, rising.
    pub offset: Vec<f64>,
    /// In dBc/Hz.
    pub level: Vec<f64>,
    /// None when the file has no column for them. Offset and dBc.
    pub spurs: Option<Vec<(f64, f64)>>,
    pub notes: Vec<String>,
    /// Columns that were left out, and why.
    pub skipped: Vec<(String, String)>,
    pub digits: Digits,
}

/// A column of values with the column of its offsets.
#[derive(Clone)]
struct Column {
    offset: usize,
    unit: f64,
    value: usize,
    spur: bool,
}

/// The unit of a frequency in a header: "Offset (kHz)", "Hz", "Frequency [MHz]".
fn unit_of(cell: &str) -> Option<f64> {
    let t = cell.trim().trim_end_matches([')', ']']);
    // Written like this it is milli, which no offset is in.
    let milli = t.ends_with("mHz");
    let t = t.to_lowercase();
    if milli || t.contains("db") {
        return None;
    }
    let last = t.rsplit(['(', '[', ' ', '_', '/', ',']).next().unwrap_or_default();
    match last { "hz" => Some(1.), "khz" => Some(1e3), "mhz" => Some(1e6), "ghz" => Some(1e9), _ => None }
}

/// The columns that a header names. None when it is no header of these.
fn header(cells: &[String]) -> Result<Option<Vec<Column>>, String> {
    let mut all = vec![];
    for (i, c) in cells.iter().enumerate() {
        let t: String = c.to_lowercase().split_whitespace().collect();
        if !t.contains("dbc") {
            continue;
        }
        let Some((offset, unit)) = (0..i).rev().find_map(|k| unit_of(&cells[k]).map(|u| (k, u))) else {
            return Err(format!("the column \"{}\" has no column with the offset and its unit before it, such as Offset (Hz)", c.trim()));
        };
        all.push(Column { offset, unit, value: i, spur: !t.contains("/hz") });
    }
    Ok(Some(all).filter(|a| !a.is_empty()))
}

pub fn read(bytes: &[u8]) -> Result<PhaseNoise, String> {
    if bytes.contains(&0) {
        return Err("it is not a text file".into());
    }
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim_start_matches('\u{feff}');
    // A comment of ours or of an analyser is no part of the table.
    let comment = |l: &str| l.trim_start().starts_with(['#', '!']);
    let table: String = text.split('\n').filter(|l| !comment(l)).collect::<Vec<_>>().join("\n");
    let delim = csv::sniff_table(&table);
    let mut p = PhaseNoise { offset: vec![], level: vec![], spurs: None, notes: vec![], skipped: vec![], digits: Digits::NONE };
    let mut columns: Vec<Column> = vec![];
    let mut curve = None::<usize>;
    // The last header, and what its last column holds.
    let (mut named, mut kind): (Vec<String>, csv::Last) = (vec![], csv::Last::Any);
    // The rows of numbers, by line: a last row may have been cut inside a number.
    let mut rows: Vec<(usize, Vec<String>)> = vec![];
    let number = |c: &str| {
        let c = c.trim();
        let c = if delim != ',' && c.matches(',').count() == 1 && !c.contains('.') { c.replace(',', ".") } else { c.to_string() };
        c.parse::<f64>().ok()
    };
    for (i, line) in text.split('\n').enumerate() {
        let at = i + 1;
        if line.trim().is_empty() || comment(line) {
            continue;
        }
        let cells = csv::parse(line, delim).pop().unwrap_or_default();
        let Some(first) = cells.iter().find(|c| !c.trim().is_empty()) else { continue };
        if number(first).is_none() {
            match header(&cells).map_err(|e| format!("line {at}: {e}"))? {
                Some(c) => {
                    named = cells.clone();
                    let below: Vec<Vec<String>> = text.split('\n').skip(at).filter(|l| !l.trim().is_empty() && !comment(l)).take(100).filter_map(|l| csv::parse(l, delim).pop()).collect();
                    kind = csv::Last::of(Some(named.as_slice()), csv::width(&named), &below);
                    for c in c.iter().filter(|c| !c.spur) {
                        match curve {
                            None => curve = Some(c.value),
                            Some(v) if v == c.value => {}
                            Some(_) => p.skipped.push((cells[c.value].trim().to_string(), format!("the file has more than one curve in dBc/Hz, and only the first is read (line {at})"))),
                        }
                    }
                    if c.iter().any(|c| c.spur) {
                        p.spurs.get_or_insert_with(Vec::new);
                    }
                    columns = c.into_iter().filter(|c| c.spur || Some(c.value) == curve).collect();
                }
                None if p.offset.is_empty() && p.spurs.as_ref().is_none_or(Vec::is_empty) => {}
                None => return Err(format!("line {at}: \"{}\" is not a number", first.trim().chars().take(40).collect::<String>())),
            }
            continue;
        }
        if columns.is_empty() {
            return Err(format!("line {at}: there are numbers before a header that names dBc/Hz, such as: Offset (Hz),Phase noise (dBc/Hz)"));
        }
        if let Some(row) = csv::torn_under(&named, &cells, &kind) {
            return Err(format!("line {at}: {row}. {}", csv::TORN.trim_end_matches('.')));
        }
        rows.push((at, cells.iter().map(|c| c.trim().to_string()).collect()));
        let mut any = false;
        for c in &columns {
            let get = |k: usize| cells.get(k).map_or("", |s| s.trim());
            let (o, v) = (get(c.offset), get(c.value));
            // A list of spurs is shorter than the curve beside it, and its rows are blank then.
            if v.is_empty() && (columns.len() > 1 || o.is_empty()) {
                // One offset column for the curve and the spurs has rows for one of them. With an offset of its own, a level is missing.
                if !o.is_empty() && columns.iter().filter(|x| x.offset == c.offset).count() == 1 {
                    return Err(format!("line {at}: there is an offset and no level. The file is cut off or damaged"));
                }
                continue;
            }
            let value = |s: &str| number(s).filter(|v| v.is_finite()).ok_or_else(|| format!("line {at}: \"{}\" is not a number. The file is cut off or damaged", s.chars().take(40).collect::<String>()));
            let (f, l) = (value(o)? * c.unit, value(v)?);
            if !(f > 0. && f.is_finite()) {
                return Err(format!("line {at}: an offset has to be above 0"));
            }
            if l.abs() > 1000. {
                return Err(format!("line {at}: {l} is no level in dB"));
            }
            any = true;
            p.digits.take(&v.replace(',', "."));
            if c.spur {
                p.spurs.get_or_insert_with(Vec::new).push((f, l));
                continue;
            }
            if p.offset.last().is_some_and(|x| f <= *x) {
                return Err(format!("line {at}: the offset does not rise"));
            }
            p.offset.push(f);
            p.level.push(l);
        }
        if !any {
            return Err(format!("line {at}: there is an offset and no level. The file is cut off or damaged"));
        }
    }
    if columns.is_empty() {
        return Err("no column is in dBc/Hz. The header has to name it, such as: Offset (Hz),Phase noise (dBc/Hz)".into());
    }
    if p.offset.is_empty() && p.spurs.as_ref().is_none_or(Vec::is_empty) {
        return Err("it has no data".into());
    }
    // No line end after the last number: it may be cut inside, and -90.25 reads as -90.2. Its column tells, as in Touchstone.
    let open_end = !text.ends_with(char::is_whitespace) && !text.rsplit('\n').next().is_some_and(comment);
    if let (true, Some((at, last))) = (open_end, rows.last()) {
        let plain = |c: &str| if delim != ',' { c.replace(',', ".") } else { c.to_string() };
        if let Some(k) = last.iter().rposition(|c| !c.is_empty()) {
            let column: Vec<_> = rows[..rows.len() - 1].iter().filter_map(|r| r.1.get(k).filter(|c| !c.is_empty())).map(|c| written(&plain(c))).collect();
            match cut_inside(&plain(&last[k]), &column) {
                Cut::Yes => return Err(format!("line {at}: the last number, {}, is shorter than the others of its column and no line end follows. The file is cut off", last[k])),
                Cut::Maybe => p.skipped.push((format!("line {at}, the last number, {}", last[k]), "no line end follows it and others of its column are longer, so the file may be cut off inside it. Export the file again, or add a line end if it is whole".into())),
                Cut::No => {}
            }
        }
    }
    if let Some(s) = &mut p.spurs {
        s.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    Ok(p)
}

/// The curve summed from one offset to another, as a part of the carrier, one side. Only what the curve covers is in it.
pub fn sum(p: &PhaseNoise, lo: f64, hi: f64) -> f64 {
    let mut all = 0.;
    for (f, l) in p.offset.windows(2).zip(p.level.windows(2)) {
        let (a, b) = (f[0].max(lo), f[1].min(hi));
        if a >= b {
            continue;
        }
        // In dB over ln(f) the piece is straight, so the power goes with a power of the offset.
        let slope = (l[1] - l[0]) / 10. * LN_10 / (f[1] / f[0]).ln();
        let from = 10f64.powf(l[0] / 10.) * (a / f[0]).powf(slope);
        let width = (b / a).ln();
        let e = (slope + 1.) * width;
        all += from * a * width * if e.abs() < 1e-12 { 1. } else { e.exp_m1() / e };
    }
    all
}

/// The spurs of a band, summed as a part of the carrier, and how many.
pub fn spur_sum(p: &PhaseNoise, lo: f64, hi: f64) -> (f64, usize) {
    let within = p.spurs.iter().flatten().filter(|s| (lo..=hi).contains(&s.0));
    within.fold((0., 0), |a, s| (a.0 + 10f64.powf(s.1 / 10.), a.1 + 1))
}

/// The rms phase in radians of a sum on one side of the carrier. The other side has as much.
pub fn radians(sum: f64) -> f64 {
    (2. * sum).sqrt()
}

pub fn jitter(sum: f64, carrier: f64) -> f64 {
    radians(sum) / (2. * PI * carrier)
}

pub fn judge(p: &PhaseNoise, mask: &Mask) -> Vec<Found> {
    let digit = p.level.iter().chain(p.spurs.iter().flatten().map(|s| &s.1)).map(|l| p.digits.half_step(*l)).fold(0., f64::max);
    let doubt = digit + mask.accuracy;
    let mut all = vec![];
    for (i, l) in mask.lines.iter().enumerate() {
        for band in l.bands.iter().copied() {
            if !l.what.of_noise() {
                all.push(nothing(i, band, format!("{} is asked of a Touchstone file, and this file has phase noise.", l.what.name())));
                continue;
            }
            let mut g = gather(&p.offset, &|k| Ok((p.level[k], doubt)), band, mask.points, true);
            let (lo, hi) = match band {
                Band::All => (p.offset.first().copied().unwrap_or(0.), p.offset.last().copied().unwrap_or(0.)),
                Band::At(f) => (f * (1. - 1e-6), f * (1. + 1e-6)),
                Band::From(a, b) => (a, b),
            };
            let mut more = String::new();
            match l.what {
                What::Spur => {
                    let Some(s) = &p.spurs else {
                        all.push(nothing(i, band, "The file has no column with spurs in dBc.".into()));
                        continue;
                    };
                    let here: Vec<Point> = s.iter().filter(|s| band == Band::All || (lo..=hi).contains(&s.0)).map(|s| Point { x: s.0, v: s.1, doubt, measured: true }).collect();
                    if here.is_empty() {
                        let mut f = nothing(i, band, g.why.take().unwrap_or_default());
                        // Nothing in the list is only good news where the analyser looked.
                        if f.answer.why().is_empty() {
                            f.answer = quarter_report::Answer::Held;
                            f.more = "no spur is listed in the band".into();
                        }
                        f.points = g.measured;
                        all.push(f);
                        continue;
                    }
                    more = format!("{} spur{} in the band", here.len(), if here.len() == 1 { "" } else { "s" });
                    g.points = here;
                    // A file of spurs alone is its list: there is no curve that could stop too early.
                    if p.offset.is_empty() {
                        g.why = None;
                    }
                }
                What::Integrated | What::Jitter => {
                    let (noise, (spurs, n)) = (sum(p, lo, hi), spur_sum(p, lo, hi));
                    let total = noise + spurs;
                    let measured = g.measured > 1;
                    g.points.clear();
                    let wide = 10f64.powf(doubt / 10.);
                    if l.what == What::Integrated {
                        if total > 0. {
                            g.points.push(Point { x: lo, v: 10. * total.log10(), doubt, measured });
                        }
                    } else if let Some(c) = mask.carrier {
                        let j = jitter(total, c);
                        g.points.push(Point { x: lo, v: j, doubt: j * (wide.sqrt() - 1.), measured });
                    } else {
                        g.why = Some("Jitter needs the carrier. Add a line to the mask, such as: carrier 100 MHz, or give --carrier.".into());
                    }
                    if n > 0 {
                        more = format!("with {n} spur{} in it", if n == 1 { "" } else { "s" });
                    }
                }
                _ => {}
            }
            let mut f = decide(&g, l, i, band);
            if matches!(l.what, What::Integrated | What::Jitter) {
                f.at = None;
            }
            f.more = [more, f.more].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
            all.push(f);
        }
    }
    all
}

/// The whole curve in words: name, value.
pub fn facts(p: &PhaseNoise, carrier: Option<f64>) -> Vec<(String, String)> {
    let mut out = vec![];
    let (Some(a), Some(b)) = (p.offset.first().copied(), p.offset.last().copied()) else { return out };
    let mut f = 10f64.powi(a.log10().ceil() as i32);
    while f <= b * (1. + 1e-9) {
        if let Some(q) = gather(&p.offset, &|k| Ok((p.level[k], 0.)), Band::At(f), 1, true).points.first() {
            out.push((format!("At {}", hz(f)), format!("{:.1} dBc/Hz", q.v)));
        }
        f *= 10.;
    }
    let s = sum(p, a, b);
    if s > 0. {
        out.push((format!("Integrated, {} to {}", hz(a), hz(b)), format!("{:.2} dBc", 10. * s.log10())));
        out.push(("RMS phase".into(), format!("{} rad", super::out::digits(radians(s), 4))));
        if let Some(c) = carrier {
            out.push((format!("RMS jitter at {}", hz(c)), quarter_report::text(jitter(s, c), "s")));
        }
    }
    out
}
