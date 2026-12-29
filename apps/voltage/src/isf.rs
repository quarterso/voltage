//! Tektronix .isf scope files: an ASCII header of waveform preamble fields, then `CURVE #<n><length><binary samples>`.
//! Read from the documented field names only (BYT_NR, BIT_NR, ENCDG, BN_FMT, BYT_OR, NR_PT, PT_FMT, XINCR, XZERO, PT_OFF, XUNIT,
//! YMULT, YOFF, YZERO, YUNIT). No real file from an instrument was tried: the tests write the bytes themselves.
//!
//! volts = YZERO + YMULT * (raw - YOFF), seconds = XZERO + XINCR * (index - PT_OFF).
//! A field that is missing, an encoding that is not known or a curve that stops short is an error with its reason, never a guess.

use crate::scope::{Capture, Channel};

/// Why a picture of a trace is no capture.
pub const PICTURE: &str = "a picture of a trace is not data, so it was not checked. If its waveform is already here as a table, move the picture out of this folder. If not, save the waveform from the scope as .csv, .isf or .bin";

/// True for a file name that is a screenshot.
pub fn is_picture(name: &str) -> bool {
    let low = name.to_lowercase();
    ["png", "jpg", "jpeg", "bmp", "gif"].iter().any(|e| low.ends_with(&format!(".{e}")))
}

pub fn is_isf(name: &str) -> bool {
    name.to_lowercase().ends_with(".isf")
}

fn field<'a>(h: &'a [(String, String)], names: &[&str]) -> Option<&'a str> {
    h.iter().find(|(k, _)| names.contains(&k.as_str())).map(|(_, v)| v.as_str())
}

fn need<'a>(h: &'a [(String, String)], names: &[&str]) -> Result<&'a str, String> {
    field(h, names).ok_or_else(|| format!("the header has no {}, so the samples cannot be turned into volts and seconds", names[0]))
}

fn num(h: &[(String, String)], names: &[&str]) -> Result<f64, String> {
    let t = need(h, names)?;
    t.trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{} is \"{t}\", which is no number", names[0]))
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches('"').trim().to_string()
}

/// The most points a curve may say it has: 2^31, more than any Tektronix record length. A count above it is refused
/// before any size is worked out from it.
pub const MOST_POINTS: usize = 1 << 31;

/// Where the header ends and the curve starts: the field name CURVE or CURV at the start of a field (after `:` or `;`
/// or at the start of the file), outside any quoted text, followed by spaces and the `#` of the block. "CURV" inside a
/// WFID or other quoted text is no curve. Returns where the name starts and where the `#` is.
fn curve_at(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut quote = false;
    for i in 0..bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            quote = !quote;
            continue;
        }
        if quote || !(i == 0 || matches!(bytes[i - 1], b':' | b';' | b'\n' | b'\r')) {
            continue;
        }
        let up = |k: usize| bytes.get(i + k).map(u8::to_ascii_uppercase);
        if (0..4).any(|k| up(k) != Some(b"CURV"[k])) {
            continue;
        }
        let mut j = i + 4;
        if up(4) == Some(b'E') {
            j += 1;
        }
        while bytes.get(j).is_some_and(|c| *c == b' ' || *c == b'\t') {
            j += 1;
        }
        if bytes.get(j) == Some(&b'#') {
            return Some((i, j));
        }
    }
    None
}

pub fn read(bytes: &[u8]) -> Result<Capture, String> {
    read_ends(bytes).map(|x| x.0)
}

/// As [`read`], with whether a sample stands at the lowest and at the highest code of its type: what lay beyond was cut off
/// there, and in volts that can no longer be seen.
pub fn read_ends(bytes: &[u8]) -> Result<(Capture, (bool, bool)), String> {
    // The header ends where the curve starts: "CURVE #" or "CURV #".
    let (at, hash) = curve_at(bytes).ok_or("it has no CURVE # block in it, so there are no samples")?;
    let head = String::from_utf8_lossy(&bytes[..at]);
    let h: Vec<(String, String)> = head
        .split(';')
        .filter_map(|seg| {
            let seg = seg.trim();
            let (k, v) = seg.split_once(char::is_whitespace).unwrap_or((seg, ""));
            let k = k.rsplit(':').next().unwrap_or("").to_uppercase();
            (!k.is_empty()).then(|| (k, v.trim().to_string()))
        })
        .collect();
    let width = num(&h, &["BYT_NR", "BYT_N"])? as usize;
    if width != 1 && width != 2 {
        return Err(format!("BYT_NR is {width}: only 1 and 2 bytes a sample are known"));
    }
    let enc = need(&h, &["ENCDG", "ENC"])?.trim().to_uppercase();
    if !(enc == "BIN" || enc == "BINARY") {
        return Err(format!("the encoding {enc} is not known: only binary (ENCDG BIN) is read"));
    }
    let fmt = need(&h, &["BN_FMT", "BN_F"])?.trim().to_uppercase();
    let signed = match fmt.as_str() {
        "RI" => true,
        "RP" => false,
        o => return Err(format!("the number format {o} is not known: only RI (signed) and RP (unsigned) are read")),
    };
    let msb = if width == 2 {
        match need(&h, &["BYT_OR", "BYT_O"])?.trim().to_uppercase().as_str() {
            "MSB" => true,
            "LSB" => false,
            o => return Err(format!("the byte order {o} is not known: only MSB and LSB are read")),
        }
    } else {
        true
    };
    // PT_FMT Y is one sample a point. ENV is min and max pairs (envelope mode) and is not one waveform: reading it as
    // samples would give a wrong trace, so it is refused, as is any other format.
    let mut notes = vec![];
    match field(&h, &["PT_FMT", "PT_F"]).map(|t| t.trim().to_uppercase()) {
        Some(f) if f == "Y" => {}
        Some(f) if f == "ENV" || f == "ENVELOPE" => {
            return Err("the curve is an envelope (PT_FMT ENV): min and max pairs, not one sample a point. Save it from the scope in sample mode (PT_FMT Y) to check it".into());
        }
        Some(f) => return Err(format!("the point format PT_FMT {f} is not known: only Y (one sample a point) is read")),
        None => notes.push("The header has no PT_FMT; it was read as Y, one sample a point, the Tektronix default.".to_string()),
    }
    let n = num(&h, &["NR_PT", "NR_P"])?;
    let (xincr, xzero, ymult, yoff, yzero) = (num(&h, &["XINCR", "XIN"])?, num(&h, &["XZERO", "XZE"])?, num(&h, &["YMULT", "YMU"])?, num(&h, &["YOFF", "YOF"])?, num(&h, &["YZERO", "YZE"])?);
    let pt_off = field(&h, &["PT_OFF", "PT_O"]).and_then(|t| t.trim().parse::<f64>().ok()).unwrap_or(0.);
    if n < 1. || n.fract() != 0. {
        return Err(format!("NR_PT is {n}: not a count of samples"));
    }
    if n > MOST_POINTS as f64 {
        return Err(format!("NR_PT is {n}: more than {MOST_POINTS} points, which no scope record has"));
    }
    let n = n as usize;
    let size = n.checked_mul(width).ok_or_else(|| format!("NR_PT {n} at {width} bytes is too large to be a curve"))?;
    // The block: # <digits of the length> <length> <data>.
    let digits = bytes.get(hash + 1).filter(|b| b.is_ascii_digit()).map(|b| usize::from(b - b'0')).filter(|d| *d > 0).ok_or("the CURVE block has no length")?;
    let len_text = bytes.get(hash + 2..hash + 2 + digits).ok_or("the CURVE block stops inside its length")?;
    let len: usize = std::str::from_utf8(len_text).ok().and_then(|t| t.parse().ok()).ok_or("the length of the CURVE block is no number")?;
    let data = &bytes[(hash + 2 + digits).min(bytes.len())..];
    if len != size {
        return Err(format!("the CURVE says {len} bytes but NR_PT {n} at {width} byte{} is {size}", if width == 1 { "" } else { "s" }));
    }
    if data.len() < len {
        return Err(format!("the file is cut off: the curve has {} of its {len} bytes, so {} of {n} samples", data.len(), data.len() / width));
    }
    // Of two channels that were asked for in one go, the second one has its own header behind the samples of the first.
    if curve_at(&data[len..]).is_some() {
        return Err("it has more than one curve, and only a file with one is read. Save each channel in a file of its own".into());
    }
    let raw = |i: usize| -> f64 {
        if width == 1 {
            if signed { f64::from(data[i] as i8) } else { f64::from(data[i]) }
        } else {
            let p = [data[2 * i], data[2 * i + 1]];
            let u = if msb { u16::from_be_bytes(p) } else { u16::from_le_bytes(p) };
            if signed { f64::from(u as i16) } else { f64::from(u) }
        }
    };
    let time: Vec<f64> = (0..n).map(|i| xzero + xincr * (i as f64 - pt_off)).collect();
    let samples: Vec<f64> = (0..n).map(|i| yzero + ymult * (raw(i) - yoff)).collect();
    // An 8 bit digitiser sends its codes in the upper byte of two, so the ends of two bytes are -127 and 127 times 256.
    let full = if width == 1 { 128. } else { 32768. };
    let code = |i: usize| if signed { raw(i) } else { raw(i) - full };
    let ends = ((0..n).any(|i| code(i) <= -127. * full / 128.), (0..n).any(|i| code(i) >= 127. * full / 128.));
    // With a negative multiplier the highest code is the lowest voltage.
    let ends = if ymult < 0. { (ends.1, ends.0) } else { ends };
    let unit = field(&h, &["YUNIT", "YUN"]).map(unquote).map(|u| match u.to_lowercase().as_str() {
        "volts" | "volt" => "V".to_string(),
        "amps" | "amp" | "ampere" => "A".to_string(),
        _ => u,
    });
    let name = field(&h, &["WFID", "WFI"]).map(unquote).and_then(|w| w.split(',').next().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).unwrap_or_else(|| "CH1".into());
    if let Some(x) = field(&h, &["XUNIT", "XUN"]).map(unquote) {
        if !x.eq_ignore_ascii_case("s") {
            return Err(format!("the time unit is \"{x}\", not seconds"));
        }
    } else {
        notes.push(crate::scope::SECONDS_ASSUMED.to_string());
    }
    let c = Capture { time_name: "Time".into(), time_unit: Some("s".into()), time, channels: vec![Channel { name, unit, samples }], notes, whole: true, empty: vec![] };
    Ok((crate::scope::in_plain_units(c), ends))
}

/// Bytes of a file as the tests and the example write it, from raw sample values.
#[allow(clippy::too_many_arguments)]
pub fn write(name: &str, xincr: f64, xzero: f64, ymult: f64, yoff: f64, yzero: f64, width: usize, msb: bool, raw: &[i32]) -> Vec<u8> {
    let mut body = vec![];
    for v in raw {
        match (width, msb) {
            (1, _) => body.push(*v as i8 as u8),
            (_, true) => body.extend_from_slice(&(*v as i16).to_be_bytes()),
            (_, false) => body.extend_from_slice(&(*v as i16).to_le_bytes()),
        }
    }
    let len = body.len().to_string();
    let head = format!(
        ":WFMPRE:BYT_NR {width};BIT_NR {};ENCDG BIN;BN_FMT RI;BYT_OR {};NR_PT {};WFID \"{name}, DC coupling, 1.000V/div\";PT_FMT Y;XUNIT \"s\";XINCR {xincr:e};XZERO {xzero:e};PT_OFF 0;YUNIT \"V\";YMULT {ymult:e};YOFF {yoff:e};YZERO {yzero:e};:CURVE #{}{len}",
        width * 8,
        if msb { "MSB" } else { "LSB" },
        raw.len(),
        len.len()
    );
    let mut out = head.into_bytes();
    out.extend(body);
    out
}
