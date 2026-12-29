//! Tektronix .wfm files of the kind `:WFM#003`, little endian, with one analog waveform in them.
//!
//! The layout is that of the maker's note on the file format, as far as it is needed here. Places in bytes: 0 the byte order,
//! 2 the kind, 11 the bytes that follow, 15 the bytes of a sample, 16 where the curve begins, 40 the label, 72 the frames less
//! one, 78 one waveform or a set, 122 the kind of data, 168 the volts (scale, offset, 188 their unit, 240 the number format, 244
//! how it is stored), 488 the time (scale, offset, 508 its unit), 822 and 826 where the samples begin and end in the curve.
//! What stands before and after them helps a program to interpolate and is no part of the record.
//!
//! volts = offset + scale * code, seconds = offset + scale * index.
//! No file of an instrument was tried here: the tests write the bytes. Everything else is refused with what to do about it.

use crate::scope::{Capture, Channel};
use crate::sealed::SAVE;

const KIND: &[u8] = b":WFM#003";
/// The fixed part in front of the curve.
const HEAD: usize = 838;

/// Whether the first bytes say that it is of this kind.
pub fn is_wfm(bytes: &[u8]) -> bool {
    bytes.get(2..10) == Some(KIND)
}

fn part<const N: usize>(b: &[u8], at: usize) -> [u8; N] {
    let mut out = [0; N];
    if let Some(p) = b.get(at..at + N) {
        out.copy_from_slice(p);
    }
    out
}

fn int(b: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(part(b, at))
}

fn count(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes(part(b, at)) as usize
}

fn real(b: &[u8], at: usize) -> f64 {
    f64::from_le_bytes(part(b, at))
}

/// A text of a fixed length, up to its first zero.
fn words(b: &[u8], at: usize, long: usize) -> String {
    let all = b.get(at..at + long).unwrap_or(&[]);
    let end = all.iter().position(|c| *c == 0).unwrap_or(all.len());
    String::from_utf8_lossy(&all[..end]).trim().to_string()
}

/// "CH2" for `tek0003CH2.wfm`: a scope writes the channel at the end of the name. Else the label, else the name of the file.
fn channel(file: &str, label: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |x| x.0);
    let digits = stem.chars().rev().take_while(char::is_ascii_digit).count();
    let front = &stem[..stem.len() - digits];
    // "glitch1.wfm" and "batch2.wfm" are no channels: CH stands alone, or in capitals behind a small letter.
    let head = front.strip_suffix("CH").map(|h| !h.ends_with(|c: char| c.is_ascii_uppercase())).or_else(|| front.strip_suffix("ch").map(|h| !h.ends_with(|c: char| c.is_ascii_alphabetic())));
    if digits > 0 && digits < 3 && head == Some(true) {
        return format!("CH{}", &stem[stem.len() - digits..]);
    }
    if label.is_empty() || label.chars().any(char::is_control) { stem.to_string() } else { label.to_string() }
}

/// The capture, and whether a sample stands at the lowest and at the highest code of the converter.
pub fn read(file: &str, b: &[u8]) -> Result<(Capture, (bool, bool)), String> {
    let no = |why: &str| Err(format!("{why}. {SAVE}"));
    if !is_wfm(b) {
        return no("it is no waveform file of the kind that is read here");
    }
    if b[..2] != [0x0F, 0x0F] {
        return no("its numbers stand in the other byte order, which is not read here");
    }
    if b.len() < HEAD || (int(b, 11) as i64) > b.len() as i64 - 15 {
        return no("the file is cut off");
    }
    if int(b, 78) != 0 || count(b, 72) != 0 {
        return no("it has several frames, and only a file with one is read here");
    }
    if int(b, 122) != 2 || int(b, 244) != 0 {
        return no("it is no plain analog waveform: digital lines, an envelope and a spectrum are not read here");
    }
    let (size, limit) = match int(b, 240) {
        0 => (2, 32768.),
        7 => (1, 128.),
        4 => (4, f64::INFINITY),
        _ => return no("its samples are in a number format that is not read here"),
    };
    if usize::from(b[15]) != size {
        return no("its head gives two sizes for a sample");
    }
    let (scale, offset, every, first) = (real(b, 168), real(b, 176), real(b, 488), real(b, 496));
    if ![scale, offset, every, first].iter().all(|v| v.is_finite()) || scale == 0. || every <= 0. {
        return no("its head has no usable scale for the volts and the time");
    }
    if !words(b, 508, 20).eq_ignore_ascii_case("s") {
        return no("its samples do not stand over a time in seconds");
    }
    let (from, to, curve) = (count(b, 822), count(b, 826), count(b, 16));
    if curve < HEAD || to < from || (to - from) % size != 0 || (to - from) / size < 2 {
        return no("its head does not say where the samples are");
    }
    let Some(data) = b.get(curve + from..curve + to) else { return no("the file is cut off inside its samples") };
    let codes: Vec<f64> = data
        .chunks_exact(size)
        .map(|c| match size {
            1 => f64::from(c[0] as i8),
            2 => f64::from(i16::from_le_bytes([c[0], c[1]])),
            _ => f64::from(f32::from_le_bytes([c[0], c[1], c[2], c[3]])),
        })
        .collect();
    // An 8 bit converter has its codes in the upper byte of two, so its ends are -127 and 127 times 256.
    let end = 127. / 128. * limit;
    let ends = (codes.iter().any(|c| *c <= -end), codes.iter().any(|c| *c >= end));
    let ends = if scale < 0. { (ends.1, ends.0) } else { ends };
    let unit = match words(b, 188, 20) {
        u if u.is_empty() => None,
        u if u.eq_ignore_ascii_case("volts") => Some("V".to_string()),
        u if u.eq_ignore_ascii_case("amps") => Some("A".to_string()),
        u => Some(u),
    };
    let name = channel(file, &words(b, 40, 32));
    let time = (0..codes.len()).map(|i| first + every * i as f64).collect();
    let samples = codes.iter().map(|c| offset + scale * c).collect();
    let c = Capture { time_name: "Time".into(), time_unit: Some("s".into()), time, channels: vec![Channel { name, unit, samples }], notes: vec![], whole: true, empty: vec![] };
    Ok((crate::scope::in_plain_units(c), ends))
}

/// The scales of a file that [`write`] makes.
#[derive(Debug, Clone, Copy)]
pub struct Scales {
    pub volts: f64,
    pub offset: f64,
    pub every: f64,
    pub first: f64,
}

/// Bytes of such a file as the tests write it, from 16 bit codes, with `around` samples before and after the record.
pub fn write(label: &str, unit: &str, s: Scales, codes: &[i16], around: usize) -> Vec<u8> {
    let mut b = vec![0u8; HEAD];
    let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
    let body = 2 * (codes.len() + 2 * around);
    put(0, &[0x0F, 0x0F]);
    put(2, KIND);
    // The sum of the bytes stands behind the curve, 8 bytes long.
    put(11, &((HEAD + body + 8 - 15) as i32).to_le_bytes());
    put(15, &[2]);
    put(16, &(HEAD as i32).to_le_bytes());
    put(40, &label.as_bytes()[..label.len().min(31)]);
    put(76, &(HEAD as u16).to_le_bytes());
    put(122, &2i32.to_le_bytes());
    put(168, &s.volts.to_le_bytes());
    put(176, &s.offset.to_le_bytes());
    put(188, &unit.as_bytes()[..unit.len().min(19)]);
    put(488, &s.every.to_le_bytes());
    put(496, &s.first.to_le_bytes());
    put(504, &((codes.len() + 2 * around) as u32).to_le_bytes());
    put(508, b"s");
    put(822, &((2 * around) as u32).to_le_bytes());
    put(826, &((2 * (around + codes.len())) as u32).to_le_bytes());
    put(830, &(body as u32).to_le_bytes());
    put(834, &(body as u32).to_le_bytes());
    // Samples that are no part of the record: far off, so that one read by mistake is seen.
    let extra = vec![30000i16; around];
    for c in extra.iter().chain(codes).chain(&extra) {
        b.extend(c.to_le_bytes());
    }
    let sum: u64 = b.iter().map(|v| u64::from(*v)).sum();
    b.extend(sum.to_le_bytes());
    b
}
