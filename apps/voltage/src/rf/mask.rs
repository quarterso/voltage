//! A mask for a network analyser file or a phase noise curve, one limit on each line, as people write them:
//!
//! ```text
//! # Low noise amplifier, 2.4 GHz
//! S11 <= -10 dB 2.4..2.5 GHz
//! VSWR1 <= 2 2.4..2.5 GHz
//! S21 >= 12 dB 2.4..2.5 GHz [RF-003]
//! flatness S21 <= 1 dB 2.4..2.5 GHz
//! mu > 1 all
//! ```
//!
//! A line that cannot be read refuses all of them, with its number: a limit must never be lost.

use crate::scope;

/// What a line asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// |S| of a row and a column, in dB. With a word, when the line says which band of a filter it is.
    S(usize, usize, &'static str),
    /// -|Sii| in dB.
    ReturnLoss(usize),
    /// -|Sij| in dB.
    Loss(usize, usize),
    Isolation(usize, usize),
    /// The highest less the lowest |Sij| in the band.
    Flatness(usize, usize),
    Vswr(usize),
    K,
    Delta,
    Mu,
    /// How far |Sij| of two files may be apart, in dB.
    Within(usize, usize),
    /// How far their angles may be apart.
    WithinPhase(usize, usize),
    /// The curve of a phase noise file.
    Noise,
    Spur,
    /// The curve summed over a band, one side of the carrier.
    Integrated,
    Jitter,
}

/// "S21", and "S10,3" with a port above 9.
pub fn s_name(i: usize, j: usize) -> String {
    if i > 9 || j > 9 { format!("S{i},{j}") } else { format!("S{i}{j}") }
}

impl What {
    pub fn name(self) -> String {
        match self {
            What::S(i, j, "") => s_name(i, j),
            What::S(i, j, band) => format!("{} {band}", s_name(i, j)),
            What::ReturnLoss(i) => format!("Return loss {}", s_name(i, i)),
            What::Loss(i, j) => format!("Insertion loss {}", s_name(i, j)),
            What::Isolation(i, j) => format!("Isolation {}", s_name(i, j)),
            What::Flatness(i, j) => format!("Flatness {}", s_name(i, j)),
            What::Vswr(i) => format!("VSWR{i}"),
            What::K => "K".into(),
            What::Delta => "|delta|".into(),
            What::Mu => "mu".into(),
            What::Within(i, j) => format!("{} between the files", s_name(i, j)),
            What::WithinPhase(i, j) => format!("{} phase between the files", s_name(i, j)),
            What::Noise => "Phase noise".into(),
            What::Spur => "Spur".into(),
            What::Integrated => "Integrated phase noise".into(),
            What::Jitter => "RMS jitter".into(),
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            What::Vswr(_) | What::K | What::Delta | What::Mu => "",
            What::WithinPhase(..) => "°",
            What::Noise => "dBc/Hz",
            What::Spur | What::Integrated => "dBc",
            What::Jitter => "s",
            _ => "dB",
        }
    }

    /// The parameter it is made of. None for those that need the whole matrix, or no matrix.
    pub fn parameter(self) -> Option<(usize, usize)> {
        match self {
            What::S(i, j, _) | What::Loss(i, j) | What::Isolation(i, j) | What::Flatness(i, j) | What::Within(i, j) | What::WithinPhase(i, j) => Some((i, j)),
            What::ReturnLoss(i) | What::Vswr(i) => Some((i, i)),
            _ => None,
        }
    }

    pub fn of_noise(self) -> bool {
        matches!(self, What::Noise | What::Spur | What::Integrated | What::Jitter)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Band {
    All,
    At(f64),
    From(f64, f64),
}

/// "2.4 GHz", with as many digits as it needs.
pub fn hz(f: f64) -> String {
    let (k, u) = if f >= 1e9 { (1e9, "GHz") } else if f >= 1e6 { (1e6, "MHz") } else if f >= 1e3 { (1e3, "kHz") } else { (1., "Hz") };
    let t = format!("{:.6}", f / k);
    format!("{} {u}", t.trim_end_matches('0').trim_end_matches('.'))
}

impl Band {
    pub fn text(self) -> String {
        match self { Band::All => "the whole file".into(), Band::At(f) => format!("at {}", hz(f)), Band::From(a, b) => format!("{} to {}", hz(a), hz(b)) }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    pub requirement: Option<String>,
    pub what: What,
    pub least: Option<f64>,
    pub most: Option<f64>,
    /// "<" and ">": a value that is the limit itself does not hold it.
    pub strict: bool,
    pub bands: Vec<Band>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mask {
    pub title: String,
    pub lines: Vec<Line>,
    /// Of the analyser with its calibration, in dB. 0 when nobody gave it.
    pub accuracy: f64,
    /// How many measured points a band needs before anything in it can pass.
    pub points: usize,
    /// The carrier of a phase noise file, in hertz.
    pub carrier: Option<f64>,
}

/// The points a band needs, unless the mask asks for more.
pub const POINTS: usize = 3;

impl Default for Mask {
    fn default() -> Mask {
        Mask { title: String::new(), lines: vec![], accuracy: 0., points: POINTS, carrier: None }
    }
}

/// The number at the start, and what follows it: 2.4 and "..2.5 GHz". Two dots end a number.
fn number(s: &str) -> Option<(f64, &str)> {
    let s = s.trim_start();
    let b = s.as_bytes();
    let mut i = usize::from(matches!(b.first(), Some(b'-' | b'+')));
    let mut dot = false;
    while i < b.len() && (b[i].is_ascii_digit() || (b[i] == b'.' && !dot && b.get(i + 1) != Some(&b'.'))) {
        dot |= b[i] == b'.';
        i += 1;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(b.get(i + 1), Some(b'-' | b'+')));
        if b.get(i + 1 + sign).is_some_and(u8::is_ascii_digit) {
            i += 1 + sign;
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
    }
    s[..i].parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| (v, s[i..].trim_start()))
}

/// The word at the start, up to a space, and what follows it.
fn word(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    let i = s.find(char::is_whitespace).unwrap_or(s.len());
    (&s[..i], s[i..].trim_start())
}

/// A frequency with its unit, as hertz.
pub fn frequency(s: &str) -> Result<f64, String> {
    let (v, u) = number(s).ok_or_else(|| format!("\"{}\" is not a frequency, such as 2.4 GHz", s.trim()))?;
    match scope::unit(u) {
        // "mhz" would be milli, and an engineer who types it means mega. Nothing is guessed.
        None if u == "mhz" => Err(format!("\"{}\" would be millihertz. Write MHz with a capital M", s.trim())),
        Some((k, "Hz")) if k < 1. => Err(format!("\"{}\" would be millihertz. Write MHz with a capital M", s.trim())),
        Some((k, "Hz")) if v >= 0. => Ok(v * k),
        _ => Err(format!("\"{}\" is not a frequency with its unit, such as 2.4 GHz", s.trim())),
    }
}

fn band(s: &str) -> Result<Band, String> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("all") {
        return Ok(Band::All);
    }
    if let ("at" | "At" | "AT", f) = word(s) {
        return Ok(Band::At(frequency(f)?));
    }
    let Some((a, b)) = s.split_once("..") else { return Err(format!("\"{s}\" is not a band. Write 2.4..2.5 GHz, at 2.45 GHz, or all")) };
    let high = frequency(b)?;
    // "2.4..2.5 GHz" names its unit once, for both.
    let low = match number(a) {
        Some((_, "")) => frequency(&format!("{} {}", a.trim(), number(b).map_or("", |x| x.1)))?,
        _ => frequency(a)?,
    };
    if low >= high {
        return Err("the lower end of the band must come first".into());
    }
    Ok(Band::From(low, high))
}

/// "S21", "S2,1", "S(10,3)": the row and the column.
fn parameter(s: &str) -> Result<(usize, usize), String> {
    let wrong = || format!("\"{s}\" is not a parameter such as S21, or S10,3 with a port above 9");
    let bare = s.strip_prefix(['S', 's']).ok_or_else(wrong)?.trim_matches(['(', ')']);
    let one = |t: &str| t.parse::<usize>().ok().filter(|n| (1..=999).contains(n) && !t.starts_with('+'));
    let two = if let Some((a, b)) = bare.split_once([',', '_', '.']) { one(a).zip(one(b)) } else if bare.len() == 2 && bare.is_ascii() { one(&bare[..1]).zip(one(&bare[1..])) } else { None };
    two.ok_or_else(wrong)
}

/// "VSWR1", "VSWR 1" and "VSWR S11" name one port.
fn port(s: &str) -> Result<usize, String> {
    let s = s.trim();
    if let Some(n) = s.parse::<usize>().ok().filter(|n| (1..=999).contains(n) && !s.starts_with('+')) {
        return Ok(n);
    }
    match parameter(s) {
        Ok((i, j)) if i == j => Ok(i),
        _ => Err(format!("\"{s}\" is not a port. Write VSWR1, or return loss S11")),
    }
}

const KNOWN: &str = "S21, return loss S11, VSWR1, insertion loss S21, gain S21, flatness S21, isolation S31, pass band S21, stop band S21, K, delta, mu, S21 within 0.5 dB, and for phase noise: L, spur, integrated, jitter";

fn what(name: &str) -> Result<What, String> {
    let small = name.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let after = |heads: &[&str]| heads.iter().find_map(|h| small.strip_prefix(h).filter(|r| h.ends_with("vswr") || h.ends_with("rl") || h.ends_with("il") || r.starts_with(' ')).map(|r| r.trim().to_string()));
    match small.as_str() {
        "k" => return Ok(What::K),
        "delta" | "|delta|" => return Ok(What::Delta),
        "mu" | "µ" | "μ" => return Ok(What::Mu),
        "l" | "l(f)" | "phase noise" => return Ok(What::Noise),
        "spur" | "spurs" => return Ok(What::Spur),
        "integrated" | "integrated phase noise" | "integrated noise" => return Ok(What::Integrated),
        "jitter" | "rms jitter" => return Ok(What::Jitter),
        "vswr" | "swr" => return Err("say which port: VSWR1".into()),
        _ => {}
    }
    if let Some(p) = after(&["vswr", "swr"]) {
        return Ok(What::Vswr(port(&p)?));
    }
    if let Some(p) = after(&["return loss", "rl"]) {
        return Ok(What::ReturnLoss(port(&p)?));
    }
    let two = |heads: &[&str]| after(heads).map(|p| parameter(&p));
    if let Some(p) = two(&["insertion loss", "loss"]) {
        return p.map(|(i, j)| What::Loss(i, j));
    }
    if let Some(p) = two(&["isolation"]) {
        return p.map(|(i, j)| What::Isolation(i, j));
    }
    if let Some(p) = two(&["flatness", "gain flatness", "ripple"]) {
        return p.map(|(i, j)| What::Flatness(i, j));
    }
    if let Some(p) = two(&["pass band", "passband"]) {
        return p.map(|(i, j)| What::S(i, j, "pass band"));
    }
    if let Some(p) = two(&["stop band", "stopband"]) {
        return p.map(|(i, j)| What::S(i, j, "stop band"));
    }
    if let Some(p) = two(&["gain"]) {
        return p.map(|(i, j)| What::S(i, j, ""));
    }
    if small.starts_with('s') {
        return parameter(&small).map(|(i, j)| What::S(i, j, ""));
    }
    Err(format!("\"{}\" is not known. A line can ask for {KNOWN}", name.trim()))
}

fn line(written: &str) -> Result<Line, String> {
    let (t, requirement) = quarter_report::limits::requirement_of(written)?;
    let t = t.trim();
    // "S21 within 0.5 dB 2.4..2.5 GHz" compares two files.
    let small = t.to_ascii_lowercase();
    if let Some(i) = small.find(" within ") {
        let mut name = t[..i].trim();
        let phase = small[..i].trim_end().ends_with(" phase");
        if phase {
            name = name[..name.len() - " phase".len()].trim();
        }
        let (a, b) = parameter(name)?;
        let (v, rest) = number(&t[i + " within ".len()..]).ok_or("write the tolerance, such as: S21 within 0.5 dB 2.4..2.5 GHz")?;
        let (u, rest) = word(rest);
        match (u.to_ascii_lowercase().as_str(), phase) {
            ("db", false) | ("deg" | "°" | "degrees", true) => {}
            (_, false) => return Err("the tolerance is in dB, such as: S21 within 0.5 dB 2.4..2.5 GHz".into()),
            (_, true) => return Err("the tolerance of a phase is in deg, such as: S21 phase within 5 deg 2.4..2.5 GHz".into()),
        }
        if v < 0. {
            return Err("a tolerance is not below 0".into());
        }
        return Ok(Line { text: written.trim().into(), requirement, what: if phase { What::WithinPhase(a, b) } else { What::Within(a, b) }, least: None, most: Some(v), strict: false, bands: bands(rest)? });
    }
    let (name, least, most, strict, rest);
    let (value, after);
    if let Some(i) = t.find(['<', '>', '≤', '≥']) {
        name = &t[..i];
        let s = &t[i..];
        let (up, tail) = if let Some(r) = s.strip_prefix("<=").or_else(|| s.strip_prefix('≤')) { ((true, false), r) } else if let Some(r) = s.strip_prefix(">=").or_else(|| s.strip_prefix('≥')) { ((false, false), r) } else { ((s.starts_with('<'), true), &s[1..]) };
        (value, after) = number(tail).ok_or("a number has to follow the sign, such as S11 <= -10 dB 2.4..2.5 GHz")?;
        strict = up.1;
        (least, most) = if up.0 { (None, Some(value)) } else { (Some(value), None) };
        // "VSWR1 <= 2:1" is how it is often written.
        rest = after.strip_prefix(":1").filter(|r| r.is_empty() || r.starts_with(char::is_whitespace)).filter(|_| name.to_lowercase().contains("swr")).unwrap_or(after);
    } else {
        // "S21 11..13 dB 2.4..2.5 GHz": the range is the last word before the unit.
        let wrong = "write a limit and a band, such as S11 <= -10 dB 2.4..2.5 GHz";
        let dots = t.find("..").ok_or(wrong)?;
        let start = t[..dots].rfind(char::is_whitespace).ok_or(wrong)? + 1;
        name = &t[..start];
        let (a, r) = number(&t[start..]).ok_or(wrong)?;
        let (b, r) = r.strip_prefix("..").and_then(number).ok_or(wrong)?;
        if scope::unit(word(r).0).is_some_and(|u| u.1 == "Hz") {
            return Err(format!("there is a band and no limit. {}", { let mut w = wrong.to_string(); w.replace_range(..1, "W"); w }));
        }
        if a > b {
            return Err("the lower limit must come first".into());
        }
        (least, most, strict, rest) = (Some(a), Some(b), false, r);
    }
    let what = what(name)?;
    let (mut least, mut most, mut rest) = (least, most, rest);
    if what == What::Jitter {
        let (u, r) = word(rest);
        // Femtoseconds are how a good clock is specified, and no scope counts in them.
        let k = if u == "fs" { 1e-15 } else { scope::unit(u).filter(|u| u.1 == "s").ok_or("jitter is a time, such as: jitter <= 1 ps 12 kHz..20 MHz")?.0 };
        (least, most, rest) = (least.map(|v| v * k), most.map(|v| v * k), r);
    } else if !what.unit().is_empty() {
        let (u, r) = word(rest);
        if !u.eq_ignore_ascii_case(what.unit()) {
            return Err(format!("{} is in {}, and \"{u}\" stands there", what.name(), what.unit()));
        }
        rest = r;
    }
    // A sign that was left away makes a limit that everything passes.
    let of = |v: Option<f64>| v.unwrap_or(0.);
    match what {
        What::S(i, j, _) if i == j && of(most) > 0. => return Err(format!("{} of a port that reflects less than it gets is below 0 dB. Write {} <= -{} dB, or return loss {} >= {} dB", s_name(i, i), s_name(i, i), of(most), s_name(i, i), of(most))),
        What::S(_, _, "stop band") if most.is_none() || of(most) > 0. => return Err("a stop band needs a highest level below 0 dB, such as: stop band S21 <= -40 dB 3..6 GHz".into()),
        What::S(_, _, "pass band") if least.is_none() => return Err("a pass band needs a lowest level, such as: pass band S21 >= -1 dB 0.1..0.7 GHz".into()),
        What::ReturnLoss(_) | What::Loss(..) | What::Isolation(..) if of(least) < 0. || of(most) < 0. => return Err(format!("{} is a loss, written without a minus", what.name())),
        What::Flatness(..) if most.is_none() || least.is_some() || of(most) < 0. => return Err("flatness has a highest value, such as: flatness S21 <= 1 dB 2.4..2.5 GHz".into()),
        What::Vswr(_) if most.is_none() || least.is_some() || of(most) < 1. => return Err("VSWR has a highest value, and it is never below 1, such as: VSWR1 <= 2 2.4..2.5 GHz".into()),
        What::Integrated | What::Jitter | What::Spur | What::Noise if most.is_none() || least.is_some() => return Err(format!("{} has a highest value: use <=", what.name())),
        What::Jitter if of(most) <= 0. => return Err("jitter is above 0".into()),
        // A noise or a spur is far under its carrier, a negative number of dBc. Without its minus, every file holds the limit.
        What::Integrated | What::Spur | What::Noise if of(most) >= 0. => return Err(format!("{} lies under the carrier, a negative number of {}. Write {} <= -{} {}", what.name(), what.unit(), name.trim(), of(most), what.unit())),
        _ => {}
    }
    let bands = bands(rest)?;
    if matches!(what, What::Flatness(..) | What::Integrated | What::Jitter) && bands.iter().any(|b| matches!(b, Band::At(_))) {
        return Err(format!("{} needs a band, and not one frequency", what.name()));
    }
    Ok(Line { text: written.trim().into(), requirement, what, least, most, strict, bands })
}

fn bands(s: &str) -> Result<Vec<Band>, String> {
    if s.trim().is_empty() {
        return Err("the band is missing: 2.4..2.5 GHz, at 2.45 GHz, or all".into());
    }
    s.split(',').map(band).collect()
}

/// Reads a mask. All lines that cannot be read are named.
pub fn read(text: &str) -> Result<Mask, String> {
    let (mut m, mut bad) = (Mask::default(), vec![]);
    for (i, l) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let t = l.trim();
        if let Some(h) = t.strip_prefix('#') {
            if m.title.is_empty() {
                m.title = h.trim().into();
            }
            continue;
        }
        if t.is_empty() {
            continue;
        }
        let (first, rest) = word(t);
        let done = match first.to_ascii_lowercase().as_str() {
            "accuracy" => match number(rest) {
                Some((v, u)) if (0. ..=20.).contains(&v) && u.eq_ignore_ascii_case("db") => { m.accuracy = v; Ok(()) }
                _ => Err("write the accuracy of the analyser in dB, such as: accuracy 0.2 dB".into()),
            },
            "points" => match rest.parse::<usize>() {
                Ok(n) if (POINTS..=1_000_000).contains(&n) => { m.points = n; Ok(()) }
                _ => Err(format!("write how many points a band needs, {POINTS} or more, such as: points 11")),
            },
            "carrier" => frequency(rest).and_then(|f| if f > 0. { m.carrier = Some(f); Ok(()) } else { Err("the carrier is above 0".into()) }),
            _ => line(t).map(|l| m.lines.push(l)),
        };
        if let Err(e) = done {
            bad.push(format!("line {}, \"{t}\": {e}", i + 1));
        }
    }
    if !bad.is_empty() {
        return Err(bad.join("\n"));
    }
    if m.lines.is_empty() {
        return Err("there is no limit in it".into());
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(s: &str) -> Line {
        read(s).unwrap_or_else(|e| panic!("{e}")).lines.remove(0)
    }

    #[test]
    fn lines_as_people_write_them() {
        let l = one("S11 <= -10 dB 2.4..2.5 GHz");
        assert_eq!((l.what, l.least, l.most, l.strict, l.bands.as_slice()), (What::S(1, 1, ""), None, Some(-10.), false, &[Band::From(2.4e9, 2.5e9)][..]));
        assert_eq!(one("VSWR1 <= 2 2.4..2.5 GHz").what, What::Vswr(1));
        assert_eq!(one("VSWR S22 ≤ 2:1 900 MHz..1.2 GHz").bands, [Band::From(9e8, 1.2e9)]);
        assert_eq!(one("mu > 1 all"), Line { text: "mu > 1 all".into(), requirement: None, what: What::Mu, least: Some(1.), most: None, strict: true, bands: vec![Band::All] });
        assert_eq!(one("S21 11..13 dB 2.4..2.5 GHz [RF-001]").requirement.as_deref(), Some("RF-001"));
        let l = one("gain S21 11..13.5 dB at 2.45 GHz");
        assert_eq!((l.least, l.most, l.bands[0]), (Some(11.), Some(13.5), Band::At(2.45e9)));
        assert_eq!(one("stop band S21 <= -40 dB 1..800 MHz, 1.2..3 GHz").bands.len(), 2);
        assert_eq!(one("isolation S10,3 >= 30 dB all").what, What::Isolation(10, 3));
        assert_eq!(one("S21 phase within 5 deg 1..2 GHz").what, What::WithinPhase(2, 1));
        assert_eq!((one("S21 within 0.5 dB 1..2 GHz").what, one("jitter <= 200 fs 12 kHz..20 MHz").most), (What::Within(2, 1), Some(200. * 1e-15)));
        let m = read("# Filter\naccuracy 0.2 dB\npoints 11\ncarrier 100 MHz\nL <= -100 dBc/Hz at 10 kHz").unwrap();
        assert_eq!((m.title.as_str(), m.accuracy, m.points, m.carrier), ("Filter", 0.2, 11, Some(1e8)));
    }

    #[test]
    fn a_line_that_could_hide_a_failure_is_refused() {
        for bad in ["S11 <= 10 dB 2.4..2.5 GHz", "return loss S11 >= -10 dB all", "S11 <= -10 2.4..2.5 GHz", "S11 <= -10 dB", "S11 <= -10 dB 2.4..2.5", "S11 <= -10 dB 2.5..2.4 GHz", "S111 <= -10 dB all", "S01 <= -1 dB all", "VSWR <= 2 all", "VSWR1 <= 0.5 all", "VSWR1 >= 2 all", "flatness S21 >= 1 dB all", "S21 2.4..2.5 GHz", "stop band S21 >= -40 dB all", "pass band S21 <= -1 dB all", "S21 within -1 dB all", "S21 within 1 deg all", "gain <= 2 dB all", "acuracy 3 dB", "points 1", "jitter <= 1 ps at 10 kHz", "S11 <= nan dB all", "S11 <= inf dB all", "spur <= 80 dBc all", "L <= 95 dBc/Hz 1..1000 kHz", "integrated <= 0 dBc 1..1000 kHz", "", "# only a title"] {
            assert!(read(bad).is_err(), "{bad} was read");
        }
        let e = read("S11 <= -10 dB all\nS21 => 3 dB all\nfoo <= 1 all").unwrap_err();
        assert!(e.contains("line 2") && e.contains("line 3") && !e.contains("line 1"), "{e}");
    }
}
