//! A current probe on a voltage input: `CH4 probe 100 mV per A`. The file has the volts of the probe, and with this line they
//! are amperes, for every limit, the table and the page. Written the other way round, `CH4 probe 10 A per V`, it says the same.

use super::{edges, scope, File, Row};
use crate::measure;

/// One such line of the limits.
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub file: Option<String>,
    pub of: String,
    /// What the probe gives for one ampere, in volts.
    pub volts: f64,
}

/// A channel that was read through its probe.
#[derive(Debug, Clone, PartialEq)]
pub struct Probed {
    pub volts: f64,
    /// As it is in the file.
    pub(super) raw: Box<Row>,
}

const WORD: &str = " probe ";
const EXAMPLE: &str = "write the factor of the current probe as volts for one ampere, such as: CH4 probe 100 mV per A";

/// None when the line is no such line.
pub(super) fn line(t: &str) -> Option<Result<Probe, String>> {
    let i = t.to_ascii_lowercase().find(WORD)?;
    if t.starts_with('#') || t.contains(['<', '>', '≤', '≥']) || t.contains("..") || t.contains(" unit ") {
        return None;
    }
    let (file, of) = t[..i].split_once(':').map_or((None, &t[..i]), |(f, o)| (Some(f.trim().to_string()), o));
    let of = of.trim();
    Some(match factor(&t[i + WORD.len()..]) {
        Some(volts) if !of.is_empty() => Ok(Probe { file, of: of.into(), volts }),
        _ => Err(EXAMPLE.into()),
    })
}

/// "100 mV per A", "0.1 V/A" and "10 A per V" as volts for one ampere.
fn factor(s: &str) -> Option<f64> {
    let small = s.to_ascii_lowercase();
    let (a, b) = match small.find(" per ") {
        Some(i) => (&s[..i], &s[i + 5..]),
        None => s.split_once('/')?,
    };
    let (a, b) = (a.trim(), b.trim());
    let end = a.find(|c: char| c.is_whitespace() || c.is_alphabetic() || c == 'µ' || c == 'μ')?;
    let v = a[..end].parse::<f64>().ok()?;
    let (k, unit) = scope::unit(&a[end..])?;
    let volts = match (unit, scope::unit(b)?) {
        ("V", (one, "A")) => v * k / one,
        ("A", (one, "V")) => one / (v * k),
        _ => return None,
    };
    (v > 0. && volts.is_finite() && volts > 0.).then_some(volts)
}

/// "100 mV per A", for the page.
pub fn words(volts: f64) -> String {
    // The dust of a division: 1 / 10 / 0.001.
    let round = format!("{volts:.9e}").parse().unwrap_or(volts);
    format!("{} per A", quarter_report::exact(round, "V"))
}

/// Reads one channel through its probe. What the file already has in amperes is not scaled a second time.
pub(super) fn apply(r: &mut Row, f: &File, volts: f64) {
    if r.probe.is_some() {
        // As it is in the file, since nobody can tell which of the two is right.
        if let Some(Ok(p)) = r.probe.take() {
            *r = *p.raw;
        }
        r.probe = Some(Err(format!("The limits give {} two current probes. Keep one of the lines.", r.channel)));
        return;
    }
    if r.unit != "V" && !r.unit.is_empty() {
        r.probe = Some(Err(format!("{} is in {} already, so the line of its current probe would scale it twice. Take that line out, or check the setting of the scope.", r.channel, r.unit)));
        return;
    }
    if let Some(why) = scope::unit_differs(&f.notes, &r.channel).filter(|_| r.unit.is_empty()) {
        r.probe = Some(Err(format!("{why} So its current probe cannot be used. If the numbers in the file are in V, add a line to the limits: {} unit V", r.channel)));
        return;
    }
    let raw = Box::new(r.clone());
    // A file without a unit leaves it to this line that the numbers are the volts of the probe.
    r.given = r.unit.is_empty() || r.given;
    r.unit = "A".into();
    r.samples.iter_mut().for_each(|v| *v /= volts);
    r.step /= volts;
    r.range /= volts;
    r.measured = measure::capture(&f.time, &r.samples);
    (r.rises, r.cycles) = edges(&f.time, &r.samples, r.measured.as_ref(), r.step, r.unsure);
    r.probe = Some(Ok(Probed { volts, raw }));
}
