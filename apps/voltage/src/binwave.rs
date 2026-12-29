//! Rigol and Keysight/Agilent binary waveform files (.bin), read from the documented layout only.
//!
//! Checked on 20 December 2026 against published sources, field by field: `apps/voltage/tests/data/scope-formats.md` has the
//! table with every URL. The tests write the bytes themselves, from the published offsets; no real file is in the repository.
//! Every check below is there so that a layout that is not this one is Not checked and never read as wrong numbers.
//!
//! File header, 12 bytes: cookie 2 bytes ("AG" Keysight/Agilent, "RG" Rigol), version 2 ASCII bytes, file size i32,
//! number of waveforms i32. Keysight's own reader script says the size is "always zero" in Infiniium files, so 0 is accepted there.
//! Waveform header: header size i32, waveform type i32 (1 normal), number of buffers i32 (1), points i32,
//! count i32, x display range f32, x display origin f64, x increment f64, x origin f64 (time of the first point), x units i32
//! (2 = s), y units i32 (1 = V, 4 = A), date 16, time 16, frame 24, label 16, time tag f64, segment index u32 = 140 bytes
//! (Keysight, vendor script). Rigol's MSO5000 .bin has the same fields at the same offsets, with a header of 140 or of 144
//! bytes: the first field of the header says which. What the last 4 bytes of 144 hold is not published, and they are not read.
//! Data header, 12 bytes: header size i32 (12), buffer type i16 (1 = normal, float32), bytes per point i16 (4), buffer size i32.
//! Then the samples: float32, already in the y unit. seconds = x origin + x increment * index.
//! Byte order: little endian. Keysight does not state it (its script reads in the host's order); a big endian file fails the
//! header size check and is Not checked. Rigol: little endian as RigolWFM reads it.
//! Several waveforms in one file are several channels and must share their points, increment and origin.
//! A digital waveform (waveform type 6, or a buffer of type 6, or of type 5 with 1 byte a point) holds no voltage: it is
//! stepped over by the size of its own buffers, and named in the notes and in [`Capture::empty`] as left out.
//! Whether the file is whole is judged by walking its waveforms, which have to end exactly where the file ends. The size
//! field alone is wrong in some files of the scopes themselves, so a size that disagrees with a walk that fits is a note.

use crate::scope::{Capture, Channel};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Flavor {
    Keysight,
    Rigol,
}

impl Flavor {
    fn cookie(self) -> &'static [u8; 2] {
        match self {
            Flavor::Keysight => b"AG",
            Flavor::Rigol => b"RG",
        }
    }
    fn version(self) -> &'static [u8; 2] {
        match self {
            Flavor::Keysight => b"10",
            Flavor::Rigol => b"01",
        }
    }
    /// Waveform header sizes in bytes that are read, the first one as [`write`] writes it: Keysight 140 (its binary-to-csv.py),
    /// Rigol MSO5000 144 (EEVblog: data at 0xA8 = 12 + 144 + 12) or 140 (RigolWFM, rigol_mso5000_bin.ksy: "header_size - 140" more bytes).
    fn wave_heads(self) -> &'static [usize] {
        match self {
            Flavor::Keysight => &[140],
            Flavor::Rigol => &[144, 140],
        }
    }
    fn who(self) -> &'static str {
        match self {
            Flavor::Keysight => "Keysight/Agilent",
            Flavor::Rigol => "Rigol",
        }
    }
}

pub fn is_bin(name: &str) -> bool {
    name.to_lowercase().ends_with(".bin")
}

const FILE_HEAD: usize = 12;
const DATA_HEAD: usize = 12;

fn i32at(b: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn f64at(b: &[u8], at: usize) -> f64 {
    f64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

pub fn read(bytes: &[u8]) -> Result<Capture, String> {
    if bytes.len() < FILE_HEAD {
        return Err(format!("the file is cut off: {} bytes, and the file header alone is {FILE_HEAD}", bytes.len()));
    }
    let flavor = match &bytes[..2] {
        b"AG" => Flavor::Keysight,
        b"RG" => Flavor::Rigol,
        o => return Err(format!("it starts with {:02x} {:02x}, not the AG of a Keysight/Agilent file nor the RG of a Rigol file", o[0], o[1])),
    };
    let ver = &bytes[2..4];
    // Keysight: the version is "two bytes" and no value is published; its own script never looks at it, so any two digits are read, with a note.
    // Rigol: only "01" (the RG01 of RigolWFM) is known.
    let keysight_digits = flavor == Flavor::Keysight && ver.iter().all(u8::is_ascii_digit);
    if ver != flavor.version() && !keysight_digits {
        return Err(format!("{} file version \"{}\" is not known: only \"{}\" is read", flavor.who(), String::from_utf8_lossy(ver).escape_debug(), String::from_utf8_lossy(flavor.version())));
    }
    let n = i32at(bytes, 8);
    if n < 1 || n > 64 {
        return Err(format!("the file says it holds {n} waveforms: nothing to read"));
    }
    let mut notes: Vec<String> = vec![];
    if flavor == Flavor::Keysight && ver != flavor.version() {
        notes.push(format!("Keysight file version \"{}\": no version value is published, read by the layout of version \"10\"", String::from_utf8_lossy(ver)));
    }
    let mut at = FILE_HEAD;
    let mut time: Vec<f64> = vec![];
    let mut first: Option<(i32, f64, f64)> = None;
    let mut channels = vec![];
    let mut left: Vec<String> = vec![];
    // Unnamed channels are called by their place, and with a digital waveform among them the place says less.
    let mut placed = vec![];
    for w in 0..n as usize {
        let k = w + 1;
        if bytes.len() < at + 4 {
            return Err(format!("the file is cut off before waveform {k} of {n}"));
        }
        let hs = i32at(bytes, at);
        let Some(wave_head) = flavor.wave_heads().iter().copied().find(|h| *h as i32 == hs) else {
            return Err(format!("waveform {k} header size is {hs}, not the {} that is read", flavor.wave_heads().iter().map(usize::to_string).collect::<Vec<_>>().join(" or ")));
        };
        if bytes.len() < at + wave_head + DATA_HEAD {
            return Err(format!("the file is cut off inside the header of waveform {k}"));
        }
        let h = &bytes[at..at + wave_head];
        let label: String = String::from_utf8_lossy(&h[112..128]).split('\0').next().unwrap_or("").trim().to_string();
        let wtype = i32at(h, 4);
        let (btype, bpp) = buffer(bytes, at + wave_head);
        if wtype == 6 || btype == 6 || (btype == 5 && bpp == 1) {
            at = step_over(bytes, at + wave_head, i32at(h, 8), k)?;
            let name = if label.is_empty() { format!("Digital waveform {k}") } else { label };
            notes.push(format!("{name} is left out: waveform {k} of the file is digital, not a voltage."));
            left.push(name);
            continue;
        }
        if wtype != 1 {
            return Err(format!("waveform {k} is of type {wtype}: only type 1 (normal) is read, not peak detect or average"));
        }
        let nbuf = i32at(h, 8);
        if nbuf != 1 {
            return Err(format!("waveform {k} has {nbuf} buffers: only 1 is read"));
        }
        let points = i32at(h, 12);
        let (xinc, xorg) = (f64at(h, 32), f64at(h, 40));
        let (xunits, yunits) = (i32at(h, 48), i32at(h, 52));
        if points < 1 {
            return Err(format!("waveform {k} says {points} points"));
        }
        if !(xinc.is_finite() && xinc > 0. && xorg.is_finite()) {
            return Err(format!("waveform {k} has an x increment of {xinc} and an x origin of {xorg}: not a time axis"));
        }
        if xunits != 2 {
            return Err(format!("waveform {k} has x units code {xunits}, not 2 (seconds)"));
        }
        let unit = match yunits {
            1 => "V",
            4 => "A",
            o => return Err(format!("waveform {k} has y units code {o}: only 1 (volts) and 4 (amps) are read")),
        };
        let d = &bytes[at + wave_head..at + wave_head + DATA_HEAD];
        let dhs = i32at(d, 0);
        let bsize = i32at(d, 8);
        if dhs != DATA_HEAD as i32 {
            return Err(format!("waveform {k} data header size is {dhs}, not the {DATA_HEAD} that is read"));
        }
        if btype != 1 || bpp != 4 {
            return Err(format!("waveform {k} has buffer type {btype} at {bpp} bytes a point: only type 1 as 4 byte floats is read"));
        }
        if i64::from(bsize) != i64::from(points) * 4 {
            return Err(format!("the file contradicts its own header: waveform {k} says {points} points but a buffer of {bsize} bytes, and 4 bytes a point are {}", i64::from(points) * 4));
        }
        let start = at + wave_head + DATA_HEAD;
        let end = start + bsize as usize;
        if bytes.len() < end {
            return Err(format!("the file contradicts its own header: the {points} points of 4 bytes of waveform {k} end at byte {end}, and the file has {} bytes. It was cut off, or its samples are not what the header says", bytes.len()));
        }
        let samples: Vec<f64> = bytes[start..end].chunks_exact(4).map(|c| f64::from(f32::from_le_bytes([c[0], c[1], c[2], c[3]]))).collect();
        match first {
            None => {
                first = Some((points, xinc, xorg));
                time = (0..points as usize).map(|i| xorg + xinc * i as f64).collect();
            }
            Some((p, i, o)) => {
                if p != points || i != xinc || o != xorg {
                    return Err(format!("waveform {k} does not share the points, increment and origin of waveform 1: not read as one capture"));
                }
            }
        }
        let name = if label.is_empty() {
            placed.push(format!("CH{k}"));
            format!("CH{k}")
        } else {
            label
        };
        channels.push(Channel { name, unit: Some(unit.to_string()), samples });
        at = end;
    }
    let size = i32at(bytes, 4);
    if at != bytes.len() {
        return Err(format!("the file contradicts its own header: its {n} waveform{} end at byte {at}, and the file has {} bytes. Its size field says {size}", if n == 1 { "" } else { "s" }, bytes.len()));
    }
    // Keysight's script: the size is "always zero" in Infiniium files, so 0 there says nothing.
    if i64::from(size) != bytes.len() as i64 && !(flavor == Flavor::Keysight && size == 0) {
        notes.push(format!("The size field of the file says {size}, and the file has {} bytes. Its waveforms end exactly where the file ends, so it was read.", bytes.len()));
    }
    if channels.is_empty() {
        return Err(format!("it holds only digital channels ({}), and no voltage or current to measure", left.join(", ")));
    }
    if !left.is_empty() && !placed.is_empty() {
        notes.push(format!("{} {} no name in the file and {} called by the place in it, digital ones counted. Look which input that was.", placed.join(", "), if placed.len() == 1 { "has" } else { "have" }, if placed.len() == 1 { "is" } else { "are" }));
    }
    Ok(Capture { time_name: "Time".into(), time_unit: Some("s".into()), time, channels, notes, whole: true, empty: left })
}

/// The type and the bytes a point of the buffer whose header starts here.
fn buffer(b: &[u8], at: usize) -> (i16, i16) {
    (i16::from_le_bytes([b[at + 4], b[at + 5]]), i16::from_le_bytes([b[at + 6], b[at + 7]]))
}

/// Where the buffers of a digital waveform end, by the sizes that they give themselves.
fn step_over(bytes: &[u8], mut at: usize, buffers: i32, k: usize) -> Result<usize, String> {
    if !(1..=64).contains(&buffers) {
        return Err(format!("waveform {k} is digital and says it has {buffers} buffers: not stepped over"));
    }
    for _ in 0..buffers {
        if bytes.len() < at + DATA_HEAD {
            return Err(format!("the file is cut off inside the digital waveform {k}"));
        }
        let (head, size) = (i32at(bytes, at), i32at(bytes, at + 8));
        if head != DATA_HEAD as i32 || size < 0 {
            return Err(format!("the digital waveform {k} has a data header of {head} bytes and a buffer of {size}: not stepped over"));
        }
        at += DATA_HEAD + size as usize;
        if bytes.len() < at {
            return Err(format!("the file is cut off inside the digital waveform {k}: it ends at byte {at}, and the file has {} bytes", bytes.len()));
        }
    }
    Ok(at)
}

/// A file as the tests and the example write it. `waves` are (label, samples); all share `xinc` and `xorg`.
pub fn write(flavor: Flavor, xinc: f64, xorg: f64, waves: &[(&str, &[f32])]) -> Vec<u8> {
    write_with(flavor, flavor.version(), xinc, xorg, waves)
}

pub fn write_with(flavor: Flavor, version: &[u8; 2], xinc: f64, xorg: f64, waves: &[(&str, &[f32])]) -> Vec<u8> {
    let mut body = vec![];
    for (label, s) in waves {
        let mut h = vec![0u8; flavor.wave_heads()[0]];
        h[0..4].copy_from_slice(&(flavor.wave_heads()[0] as i32).to_le_bytes());
        h[4..8].copy_from_slice(&1i32.to_le_bytes());
        h[8..12].copy_from_slice(&1i32.to_le_bytes());
        h[12..16].copy_from_slice(&(s.len() as i32).to_le_bytes());
        h[16..20].copy_from_slice(&1i32.to_le_bytes());
        h[24..32].copy_from_slice(&0f64.to_le_bytes());
        h[32..40].copy_from_slice(&xinc.to_le_bytes());
        h[40..48].copy_from_slice(&xorg.to_le_bytes());
        h[48..52].copy_from_slice(&2i32.to_le_bytes());
        h[52..56].copy_from_slice(&1i32.to_le_bytes());
        let l = label.as_bytes();
        h[112..112 + l.len().min(15)].copy_from_slice(&l[..l.len().min(15)]);
        body.extend(h);
        body.extend((DATA_HEAD as i32).to_le_bytes());
        body.extend(1i16.to_le_bytes());
        body.extend(4i16.to_le_bytes());
        body.extend((s.len() as i32 * 4).to_le_bytes());
        for v in *s {
            body.extend(v.to_le_bytes());
        }
    }
    let mut out = Vec::with_capacity(FILE_HEAD + body.len());
    out.extend(flavor.cookie());
    out.extend(version);
    out.extend(((FILE_HEAD + body.len()) as i32).to_le_bytes());
    out.extend((waves.len() as i32).to_le_bytes());
    out.extend(body);
    out
}
