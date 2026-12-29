//! Scope waveform files: Tektronix .isf is read from its documented header fields, and a picture of a trace is not data.
//! No real file from an instrument was tried. Every file here is written byte by byte by the test.

use std::path::PathBuf;

use voltage::bench::{bench, limits, Answer, Bench};
use voltage::binwave::{self, Flavor};
use voltage::isf;
use voltage::wfm::{self, Scales};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, Vec<u8>)]) -> Folder {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-scopefiles-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        files.iter().for_each(|(n, t)| std::fs::write(dir.join(n), t).unwrap());
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

const XINCR: f64 = 1e-5;
const XZERO: f64 = -2e-3;
const YMULT: f64 = 1e-4;
const YOFF: f64 = -1000.;
const YZERO: f64 = 0.5;

/// 3V3 with a dip of 0.08 V from 1.00 ms, coming back in 0.5 ms: raw values of a 16 bit digitiser.
fn raw_rail() -> Vec<i32> {
    (0..600)
        .map(|i| {
            let ms = f64::from(i) * 0.01;
            let dip = if ms < 1. { 0. } else if ms < 1.1 { -0.08 * (ms - 1.) / 0.1 } else if ms < 1.6 { -0.08 * (1. - (ms - 1.1) / 0.5) } else { 0. };
            (((3.3 + dip - YZERO) / YMULT) + YOFF).round() as i32
        })
        .collect()
}

fn file(width: usize, msb: bool, raw: &[i32]) -> Vec<u8> {
    isf::write("3V3", XINCR, XZERO, YMULT, YOFF, YZERO, width, msb, raw)
}

fn held(files: &[(&str, Vec<u8>)], text: &str) -> Bench {
    let f = Folder::new(files);
    bench(&f.0, limits(text).unwrap()).unwrap()
}

#[test]
fn a_written_isf_reads_back_to_the_same_volts_and_times_in_both_widths_and_byte_orders() {
    let eight: Vec<i32> = vec![-128, -100, -1, 0, 1, 77, 100, 127];
    let sixteen: Vec<i32> = vec![-32768, -12345, -256, -1, 0, 1, 255, 256, 4660, 32767];
    for (width, raw) in [(1, &eight), (2, &sixteen)] {
        for msb in [true, false] {
            let c = isf::read(&file(width, msb, raw)).unwrap_or_else(|e| panic!("{width} {msb}: {e}"));
            assert_eq!(c.channels.len(), 1);
            assert_eq!(c.channels[0].name, "3V3");
            assert_eq!(c.channels[0].unit.as_deref(), Some("V"));
            assert_eq!(c.time.len(), raw.len());
            for (i, r) in raw.iter().enumerate() {
                let volts = YZERO + YMULT * (f64::from(*r) - YOFF);
                assert!((c.channels[0].samples[i] - volts).abs() < 1e-9, "{width} {msb} sample {i}: {} is not {volts}", c.channels[0].samples[i]);
                assert!((c.time[i] - (XZERO + XINCR * i as f64)).abs() < 1e-12, "time {i}");
            }
        }
    }
}

#[test]
fn the_same_signal_as_csv_and_as_isf_gives_the_same_bench_result() {
    let raw = raw_rail();
    let volts: Vec<f64> = raw.iter().map(|r| YZERO + YMULT * (f64::from(*r) - YOFF)).collect();
    let mut csv = "Time (s),3V3 (V)\n".to_string();
    for (i, v) in volts.iter().enumerate() {
        csv += &format!("{:e},{:e}\n", XZERO + XINCR * i as f64, v);
    }
    let text = "accuracy 0.1 %\n3V3 dip <= 100 mV\n3V3 max <= 4 V\n3V3 recover <= 600 us";
    let a = held(&[("a.csv", csv.into_bytes())], text);
    for (msb, w) in [(true, 2), (false, 2)] {
        let b = held(&[("a.isf", file(w, msb, &raw))], text);
        assert_eq!(b.files[0].refused, None);
        assert_eq!(a.verdicts.len(), 3);
        assert_eq!(a.verdicts.len(), b.verdicts.len());
        for (x, y) in a.verdicts.iter().zip(&b.verdicts) {
            assert_eq!(x.answer, y.answer, "{x:?} {y:?}");
            let (vx, vy) = (x.value.unwrap(), y.value.unwrap());
            assert!((vx - vy).abs() < 1e-9 * vx.abs().max(1e-3), "{vx} {vy}");
        }
        // The dip is the 0.08 V that was written, so the file was read in volts and not in counts.
        assert!(b.verdicts.iter().any(|v| (v.value.unwrap() - 0.08).abs() < 1e-3), "{:?}", b.verdicts.iter().map(|v| v.value).collect::<Vec<_>>());
        assert!(b.verdicts.iter().all(|v| v.answer == Answer::Held));
    }
}

/// QA of 23 December: a signal that went to 5 V, on a screen that ends at code 127 x 0.02 V = 2.54 V, passed a limit of
/// 3 V. A code at the end of its type says only "this or more".
#[test]
fn an_isf_that_stands_at_the_last_code_has_no_highest() {
    for (width, one, ymult) in [(1, 1, 0.02), (2, 256, 0.02 / 256.)] {
        let ramp = |top: i32| -> Vec<u8> { isf::write("CH1", XINCR, 0., ymult, 0., 0., width, true, &(0..200).map(|i| i.min(top) * one).collect::<Vec<_>>()) };
        let b = held(&[("a.isf", ramp(127))], "CH1 max <= 3 V");
        assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("full scale")), "{width}: {:?}", b.verdicts);
        let b = held(&[("a.isf", ramp(127))], "CH1 min >= -1 V");
        assert_eq!(b.verdicts[0].answer, Answer::Held, "{width}: the bottom was not reached");
        // One code under the end is a value like any other: 126 x 0.02 V = 2.52 V.
        let b = held(&[("a.isf", ramp(126))], "CH1 max <= 3 V");
        assert!(b.verdicts[0].answer == Answer::Held && b.verdicts[0].value.is_some_and(|v| (v - 2.52).abs() < 1e-9), "{width}: {:?}", b.verdicts);
    }
}

fn not_read(bytes: Vec<u8>, name: &str, why: &str) {
    let b = held(&[(name, bytes)], "3V3 max <= 4 V");
    let r = b.files[0].refused.clone().unwrap_or_else(|| panic!("{name} was read"));
    assert!(r.contains(why), "{r}");
    assert!(b.rows.is_empty());
    assert!(b.verdicts.iter().all(|v| matches!(v.answer, Answer::NotChecked(_))), "{:?}", b.verdicts);
}

#[test]
fn a_truncated_curve_is_not_checked_with_its_reason_and_is_not_padded() {
    let mut f = file(2, true, &raw_rail());
    f.truncate(f.len() - 100);
    not_read(f, "a.isf", "cut off");
}

#[test]
fn a_missing_ymult_is_not_checked_with_its_reason() {
    let f = file(2, true, &raw_rail());
    let f = String::from_utf8_lossy(&f[..400]).replace("YMULT", "YMULQ").into_bytes().into_iter().chain(f[400..].iter().copied()).collect::<Vec<u8>>();
    not_read(f, "a.isf", "YMULT");
}

#[test]
fn an_unknown_encoding_is_not_checked_with_its_reason() {
    let mut f = file(1, true, &[1, 2, 3]);
    let at = f.windows(9).position(|w| w == b"ENCDG BIN").unwrap();
    f[at + 6..at + 9].copy_from_slice(b"ASC");
    not_read(f, "a.isf", "ASC");
}

#[test]
fn a_screenshot_is_not_data() {
    let png = [&[0x89u8, b'P', b'N', b'G', 13, 10, 26, 10][..], &[0u8; 64][..]].concat();
    not_read(png, "screen.png", "a picture of a trace is not data");
}

// ---- Rigol and Keysight .bin: bytes written by the test from the documented layout; no real instrument file was tried ----

const FLAVORS: [Flavor; 2] = [Flavor::Keysight, Flavor::Rigol];

fn rail_f32() -> Vec<f32> {
    raw_rail().iter().map(|r| (YZERO + YMULT * (f64::from(*r) - YOFF)) as f32).collect()
}

#[test]
fn a_written_bin_reads_back_to_the_same_volts_and_times_for_each_vendor() {
    let ch1: Vec<f32> = vec![-1.5, 0.0, 0.25, 3.3, 12.0, -0.001];
    let ch2: Vec<f32> = vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6];
    for f in FLAVORS {
        let c = binwave::read(&binwave::write(f, 2e-6, -5e-4, &[("CH1", &ch1), ("3V3", &ch2)])).unwrap_or_else(|e| panic!("{f:?}: {e}"));
        assert_eq!(c.channels.len(), 2);
        assert_eq!(c.channels[0].name, "CH1");
        assert_eq!(c.channels[1].name, "3V3");
        assert_eq!(c.channels[1].unit.as_deref(), Some("V"));
        assert_eq!(c.time.len(), 6);
        for i in 0..6 {
            assert_eq!(c.channels[0].samples[i], f64::from(ch1[i]), "{f:?} ch1 {i}");
            assert_eq!(c.channels[1].samples[i], f64::from(ch2[i]), "{f:?} ch2 {i}");
            assert!((c.time[i] - (-5e-4 + 2e-6 * i as f64)).abs() < 1e-15, "{f:?} time {i}");
        }
    }
}

#[test]
fn the_same_signal_as_csv_and_as_each_bin_gives_the_same_bench_result() {
    let v = rail_f32();
    let mut csv = "Time (s),3V3 (V)\n".to_string();
    for (i, x) in v.iter().enumerate() {
        csv += &format!("{:e},{:e}\n", XZERO + XINCR * i as f64, f64::from(*x));
    }
    let text = "accuracy 0.1 %\n3V3 dip <= 100 mV\n3V3 max <= 4 V\n3V3 recover <= 600 us";
    let a = held(&[("a.csv", csv.into_bytes())], text);
    assert_eq!(a.verdicts.len(), 3);
    for f in FLAVORS {
        let b = held(&[("a.bin", binwave::write(f, XINCR, XZERO, &[("3V3", &v)]))], text);
        assert_eq!(b.files[0].refused, None, "{f:?}");
        assert_eq!(a.verdicts.len(), b.verdicts.len());
        for (x, y) in a.verdicts.iter().zip(&b.verdicts) {
            assert_eq!(x.answer, y.answer, "{f:?} {x:?} {y:?}");
            let (vx, vy) = (x.value.unwrap(), y.value.unwrap());
            assert!((vx - vy).abs() < 1e-9 * vx.abs().max(1e-3), "{f:?} {vx} {vy}");
        }
        assert!(b.verdicts.iter().any(|d| (d.value.unwrap() - 0.08).abs() < 1e-3));
        assert!(b.verdicts.iter().all(|d| d.answer == Answer::Held));
    }
    // And the .isf of the same signal agrees with the .bin.
    let i = held(&[("a.isf", file(2, true, &raw_rail()))], text);
    let b = held(&[("a.bin", binwave::write(Flavor::Keysight, XINCR, XZERO, &[("3V3", &v)]))], text);
    for (x, y) in i.verdicts.iter().zip(&b.verdicts) {
        assert_eq!(x.answer, y.answer);
    }
}

fn bin_not_read(bytes: Vec<u8>, why: &str) {
    not_read(bytes, "a.bin", why);
}

#[test]
fn a_truncated_bin_is_not_checked_with_its_reason_for_each_vendor() {
    for f in FLAVORS {
        let full = binwave::write(f, XINCR, XZERO, &[("3V3", &rail_f32())]);
        let mut a = full.clone();
        a.truncate(a.len() - 100);
        bin_not_read(a, "cut off");
        let mut b = full.clone();
        b.truncate(8);
        bin_not_read(b, "cut off");
        let mut c = full;
        c.truncate(12 + 60);
        bin_not_read(c, "cut off");
    }
}

#[test]
fn an_unknown_version_or_cookie_is_not_checked_with_its_reason() {
    // Rigol: only "01" is known. Keysight publishes no version value, so any two digits are read, with a note (see below); letters are not.
    bin_not_read(binwave::write_with(Flavor::Rigol, b"99", XINCR, XZERO, &[("3V3", &rail_f32())]), "version \"99\" is not known");
    bin_not_read(binwave::write_with(Flavor::Keysight, b"ZZ", XINCR, XZERO, &[("3V3", &rail_f32())]), "version \"ZZ\" is not known");
    bin_not_read(b"XX0123456789abcdef".to_vec(), "not the AG");
}

#[test]
fn a_field_that_is_not_the_documented_one_is_not_checked_and_not_guessed() {
    let ok = binwave::write(Flavor::Keysight, XINCR, XZERO, &[("3V3", &[1.0, 2.0, 3.0])]);
    let at = |off: usize, v: i32| {
        let mut b = ok.clone();
        b[12 + off..12 + off + 4].copy_from_slice(&v.to_le_bytes());
        b
    };
    bin_not_read(at(4, 2), "peak detect"); // waveform type
    bin_not_read(at(48, 3), "x units"); // not seconds
    bin_not_read(at(52, 5), "y units"); // dB
    bin_not_read(at(12, 4), "points but a buffer"); // points disagree with the buffer
    bin_not_read(at(0, 100), "header size"); // header size
    let mut grown = ok.clone();
    grown.push(0);
    bin_not_read(grown, "size field");
}

#[test]
fn waveforms_that_do_not_share_one_time_axis_are_not_checked() {
    let mut f = binwave::write(Flavor::Rigol, XINCR, XZERO, &[("A", &[1.0, 2.0]), ("B", &[3.0, 4.0])]);
    // Second waveform header starts at 12 + 144 + 12 + 8 (Rigol's header is 144 bytes); its x increment is 32 bytes in.
    let at = 12 + 144 + 12 + 8 + 32;
    f[at..at + 8].copy_from_slice(&(XINCR * 2.).to_le_bytes());
    bin_not_read(f, "does not share");
}

// ---- Published layouts, built byte by byte here and NOT with binwave::write, so a wrong offset in the writer cannot agree with a wrong offset in the reader ----

fn put(b: &mut [u8], at: usize, v: &[u8]) {
    b[at..at + v.len()].copy_from_slice(v);
}

/// One waveform, offsets as in Keysight's binary-to-csv.py (https://helpfiles.keysight.com/csg/d9300a/Help/examples/XR8/binary-to-csv.py,
/// read 20 Dec 2026) and the field order of https://helpfiles.keysight.com/csg/d9300a/Help/Infiniium-UG/Content/Topics/Files/BIN_File_Format.htm .
/// `head` is the waveform header size: 140 for Keysight; Rigol MSO5000 is 144 (RigolWFM mso5000.py, EEVblog "MSO5000 waveform data format
/// problem": date at 0x44, time at 0x54, model at 0x64, samples from 0xA8 = 12 + 144 + 12).
fn published(cookie: &[u8; 2], version: &[u8; 2], size_field: Option<i32>, head: usize, samples: &[f32]) -> Vec<u8> {
    let total = 12 + head + 12 + samples.len() * 4;
    let mut b = vec![0u8; total];
    put(&mut b, 0, cookie);
    put(&mut b, 2, version);
    put(&mut b, 4, &size_field.unwrap_or(total as i32).to_le_bytes());
    put(&mut b, 8, &1i32.to_le_bytes());
    let h = 12;
    put(&mut b, h, &(head as i32).to_le_bytes()); // header size
    put(&mut b, h + 4, &1i32.to_le_bytes()); // waveform type 1 = normal
    put(&mut b, h + 8, &1i32.to_le_bytes()); // buffers
    put(&mut b, h + 12, &(samples.len() as i32).to_le_bytes()); // points
    put(&mut b, h + 16, &0i32.to_le_bytes()); // count
    put(&mut b, h + 20, &1e-3f32.to_le_bytes()); // x display range, f32
    put(&mut b, h + 24, &0f64.to_le_bytes()); // x display origin
    put(&mut b, h + 32, &4e-6f64.to_le_bytes()); // x increment
    put(&mut b, h + 40, &(-1e-4f64).to_le_bytes()); // x origin, time of the first point
    put(&mut b, h + 48, &2i32.to_le_bytes()); // x units 2 = second
    put(&mut b, h + 52, &1i32.to_le_bytes()); // y units 1 = volt
    put(&mut b, h + 56, b"27 DEC 1996"); // date, 16
    put(&mut b, h + 72, b"01:00:00:00"); // time, 16
    put(&mut b, h + 88, b"MSO5074:DS0000"); // frame, 24
    put(&mut b, h + 112, b"PWR"); // label, 16
    put(&mut b, h + 128, &0f64.to_le_bytes()); // time tag
    put(&mut b, h + 136, &0u32.to_le_bytes()); // segment index
    let d = h + head;
    put(&mut b, d, &12i32.to_le_bytes()); // data header size
    put(&mut b, d + 4, &1i16.to_le_bytes()); // buffer type 1 = normal float32
    put(&mut b, d + 6, &4i16.to_le_bytes()); // bytes per point
    put(&mut b, d + 8, &((samples.len() * 4) as i32).to_le_bytes()); // buffer size
    for (i, v) in samples.iter().enumerate() {
        put(&mut b, d + 12 + 4 * i, &v.to_le_bytes());
    }
    b
}

fn check_published(c: &voltage::scope::Capture, samples: &[f32]) {
    assert_eq!(c.channels.len(), 1);
    assert_eq!(c.channels[0].name, "PWR");
    assert_eq!(c.channels[0].unit.as_deref(), Some("V"));
    for (i, v) in samples.iter().enumerate() {
        assert_eq!(c.channels[0].samples[i], f64::from(*v));
        assert!((c.time[i] - (-1e-4 + 4e-6 * i as f64)).abs() < 1e-15, "time {i}");
    }
}

#[test]
fn a_keysight_file_built_to_the_published_layout_is_read() {
    let s = [0.5f32, 3.3, -1.0];
    let c = binwave::read(&published(b"AG", b"10", None, 140, &s)).unwrap();
    check_published(&c, &s);
    // The vendor's script says the size field is "always zero in Infiniium": still read.
    let c = binwave::read(&published(b"AG", b"10", Some(0), 140, &s)).unwrap();
    check_published(&c, &s);
    // No version value is published: another two digits are read, with a note that says so.
    let c = binwave::read(&published(b"AG", b"11", None, 140, &s)).unwrap();
    check_published(&c, &s);
    assert!(c.notes.iter().any(|n| n.contains("no version value is published")), "{:?}", c.notes);
    // A 144 byte header is not Keysight's: not checked.
    bin_not_read(published(b"AG", b"10", None, 144, &s), "header size");
}

#[test]
fn a_rigol_file_built_to_the_published_layout_is_read() {
    let s = [0.5f32, 3.3, -1.0];
    let c = binwave::read(&published(b"RG", b"01", None, 144, &s)).unwrap();
    check_published(&c, &s);
    // 12 + 144 + 12 = 168 = 0xA8: where the samples start (EEVblog).
    assert_eq!(published(b"RG", b"01", None, 144, &s).len(), 0xA8 + 12);
    // The header says its own size, and Rigol writes 140 too. No other size is read.
    check_published(&binwave::read(&published(b"RG", b"01", None, 140, &s)).unwrap(), &s);
    bin_not_read(published(b"RG", b"01", None, 148, &s), "header size");
    // A size field that is wrong is told, and the walk through the waveforms judges whether the file is whole.
    let c = binwave::read(&published(b"RG", b"01", Some(0), 144, &s)).unwrap();
    assert!(c.notes.iter().any(|n| n.contains("size field of the file says 0")), "{:?}", c.notes);
}

#[test]
fn the_writer_agrees_with_the_published_bytes() {
    let s = [0.5f32, 3.3, -1.0];
    let mut a = binwave::write(Flavor::Rigol, 4e-6, -1e-4, &[("PWR", &s)]);
    let mut b = published(b"RG", b"01", None, 144, &s);
    // Only fields the reader does not use may differ (count, display range, date, time, frame).
    for x in [&mut a, &mut b] {
        x[12 + 16..12 + 24].fill(0); // count, x display range
        x[12 + 56..12 + 112].fill(0);
    }
    assert_eq!(a, b);
}

// ---- Layouts seen in public files of a Rigol MSO5000 and a Keysight scope: rebuilt here byte by byte, with made-up samples and no real name or number ----

/// One waveform: its header, and for each buffer the type, the bytes a point and the bytes.
fn wave(head: usize, kind: i32, label: &str, y_units: i32, points: usize, buffers: &[(i16, i16, Vec<u8>)]) -> Vec<u8> {
    let mut h = vec![0u8; head];
    for (at, v) in [(0, head as i32), (4, kind), (8, buffers.len() as i32), (12, points as i32), (48, 2), (52, y_units)] {
        put(&mut h, at, &v.to_le_bytes());
    }
    put(&mut h, 20, &1e-3f32.to_le_bytes());
    put(&mut h, 32, &4e-6f64.to_le_bytes());
    put(&mut h, 40, &(-1e-4f64).to_le_bytes());
    put(&mut h, 88, b"SCOPE:0000");
    put(&mut h, 112, label.as_bytes());
    for (kind, each, data) in buffers {
        h.extend(12i32.to_le_bytes());
        h.extend(kind.to_le_bytes());
        h.extend(each.to_le_bytes());
        h.extend((data.len() as i32).to_le_bytes());
        h.extend(data);
    }
    h
}

fn volts(head: usize, label: &str, v: &[f32]) -> Vec<u8> {
    wave(head, 1, label, 1, v.len(), &[(1, 4, v.iter().flat_map(|v| v.to_le_bytes()).collect())])
}

/// `size` in place of the size field when it is given.
fn scope_file(cookie: &[u8; 4], size: Option<i32>, waves: &[Vec<u8>]) -> Vec<u8> {
    let all = 12 + waves.iter().map(Vec::len).sum::<usize>();
    [&cookie[..], &size.unwrap_or(all as i32).to_le_bytes(), &(waves.len() as i32).to_le_bytes(), &waves.concat()].concat()
}

/// 40 samples between 1 V and 3 V: the largest is 3 V.
fn saw() -> Vec<f32> {
    (0..40).map(|i| 1. + 0.5 * (i % 5) as f32).collect()
}

/// Rigol: the logic analyzer, waveform type 6 with a buffer of type 5. Keysight: y units 0 and a buffer of type 6. 1 byte a point.
fn digital(cookie: &[u8; 4], label: &str) -> Vec<u8> {
    let bits: Vec<u8> = (0..40).map(|i| i % 2).collect();
    if &cookie[..2] == b"RG" { wave(140, 6, label, 0, 40, &[(5, 1, bits)]) } else { wave(140, 1, label, 0, 40, &[(6, 1, bits)]) }
}

/// Every layout that is read, small.
fn layouts() -> Vec<(&'static str, Vec<u8>)> {
    let v = saw();
    let mut out = vec![
        ("Rigol, 144", scope_file(b"RG01", None, &[volts(144, "CH1", &v), volts(144, "CH2", &v)])),
        ("Rigol, 140", scope_file(b"RG01", None, &[volts(140, "CH1", &v), volts(140, "CH2", &v)])),
        ("Rigol, 140, wrong size", scope_file(b"RG01", Some(500), &[volts(140, "CH1", &v), volts(140, "CH2", &v)])),
        ("Keysight", scope_file(b"AG10", None, &[volts(140, "1", &v), volts(140, "2", &v)])),
        ("Keysight, size 0", scope_file(b"AG10", Some(0), &[volts(140, "1", &v)])),
    ];
    for cookie in [b"RG01", b"AG10"] {
        out.push(("digital first", scope_file(cookie, None, &[digital(cookie, "LA"), volts(140, "CH1", &v)])));
        out.push(("digital last", scope_file(cookie, None, &[volts(140, "CH1", &v), digital(cookie, "LA")])));
    }
    out
}

/// Four channels of 1000 points: 12 + 4 x (140 + 12 + 4000) = 16620 bytes, with a size field that says 16164. The samples
/// are the ones that were written, the time is -100 µs + 4 µs x i, and the note says both sizes.
#[test]
fn a_rigol_file_with_a_140_byte_header_and_a_wrong_size_field_is_read_with_a_note() {
    let ch: Vec<Vec<f32>> = (0..4).map(|c| (0..1000).map(|i| c as f32 + i as f32 * 1e-3).collect()).collect();
    let names = ["CH1", "CH2", "CH3", "CH4"];
    let waves: Vec<Vec<u8>> = ch.iter().zip(names).map(|(v, n)| volts(140, n, v)).collect();
    let right = scope_file(b"RG01", None, &waves);
    assert_eq!(right.len(), 16620);
    for (bytes, told) in [(right, false), (scope_file(b"RG01", Some(16164), &waves), true)] {
        let c = binwave::read(&bytes).unwrap();
        assert_eq!(c.channels.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), names);
        for (got, v) in c.channels.iter().zip(&ch) {
            assert!(got.samples.iter().zip(v).all(|(a, b)| *a == f64::from(*b)) && got.samples.len() == 1000);
        }
        assert!((c.time[999] - (-1e-4 + 4e-6 * 999.)).abs() < 1e-12);
        assert_eq!(c.notes.iter().any(|n| n.contains("says 16164") && n.contains("16620 bytes")), told, "{:?}", c.notes);
        assert_eq!(c.notes.len(), usize::from(told));
    }
}

/// A cut file is never read as a whole one, wherever it is cut, also when its size field names the length that is left; nor
/// is a file with one byte too many.
#[test]
fn a_bin_cut_at_any_byte_is_refused_in_every_layout() {
    for (what, whole) in layouts() {
        binwave::read(&whole).unwrap_or_else(|e| panic!("{what}: {e}"));
        for n in 0..whole.len() {
            let mut cut = whole[..n].to_vec();
            assert!(binwave::read(&cut).is_err(), "{what}: cut at {n} of {}", whole.len());
            if n >= 12 {
                put(&mut cut, 4, &(n as i32).to_le_bytes());
                assert!(binwave::read(&cut).is_err(), "{what}: cut at {n} with a size field that agrees");
            }
        }
        assert!(binwave::read(&[&whole[..], &[0]].concat()).unwrap_err().contains("contradicts its own header"), "{what}");
    }
}

fn command(files: &[(&str, Vec<u8>)], limits: &str, more: &[&str]) -> (i32, String) {
    let mut all = files.to_vec();
    all.push(("limits.txt", limits.as_bytes().to_vec()));
    let f = Folder::new(&all);
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).arg("bench").arg(&f.0).args(more).output().unwrap();
    (o.status.code().unwrap(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

/// The analog channel is measured (its largest value is 3 V), the digital one is stepped over and named, and a limit on it is
/// Not checked: exit 5. With a limit on the analog one alone the exit code is 0, and the note still stands there.
#[test]
fn a_digital_channel_is_left_out_by_name_and_a_limit_on_it_is_not_checked() {
    for cookie in [b"RG01", b"AG10"] {
        for waves in [[digital(cookie, "LA"), volts(140, "CH1", &saw())], [volts(140, "CH1", &saw()), digital(cookie, "LA")]] {
            let bytes = scope_file(cookie, None, &waves);
            let c = binwave::read(&bytes).unwrap();
            assert_eq!((c.channels.len(), c.channels[0].name.as_str(), c.empty.as_slice()), (1, "CH1", &["LA".to_string()][..]));
            assert_eq!(c.channels[0].samples, saw().iter().map(|v| f64::from(*v)).collect::<Vec<_>>());
            for more in [&[][..], &["--json"]] {
                let (code, said) = command(&[("a.bin", bytes.clone())], "accuracy 1 %\nCH1 max <= 5 V", more);
                assert!(code == 0 && said.contains("LA is left out: waveform") && said.contains("is digital"), "{code} {said}");
                let (code, said) = command(&[("a.bin", bytes.clone())], "accuracy 1 %\nCH1 max <= 5 V\nLA max <= 4 V", more);
                assert!(code == 5 && said.contains("Not checked"), "{code} {said}");
                let (code, said) = command(&[("a.bin", bytes.clone())], "accuracy 1 %\nCH1 max <= 1 V", more);
                assert!(code == 3 && said.contains("LA is left out"), "{code} {said}");
            }
            let b = held(&[("a.bin", bytes)], "accuracy 1 %\nLA max <= 4 V");
            assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("is digital, not a voltage")), "{:?}", b.verdicts);
        }
    }
}

/// A digital channel that carries the number of an analog one: a limit on its name is not judged on the other. An unnamed
/// analog channel beside a digital one says that its name is only its place.
#[test]
fn a_limit_on_a_digital_channel_is_never_judged_on_an_analog_one() {
    let b = held(&[("a.bin", scope_file(b"AG10", None, &[volts(140, "2", &saw()), digital(b"AG10", "CH2")]))], "accuracy 1 %\nCH2 max <= 4 V");
    assert!(b.verdicts.len() == 1 && matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("digital")), "{:?}", b.verdicts);
    let c = binwave::read(&scope_file(b"AG10", None, &[digital(b"AG10", ""), volts(140, "", &saw())])).unwrap();
    assert_eq!((c.channels[0].name.as_str(), c.empty.as_slice()), ("CH2", &["Digital waveform 1".to_string()][..]));
    assert!(c.notes.iter().any(|n| n.contains("CH2 has no name in the file")), "{:?}", c.notes);
}

#[test]
fn a_file_with_only_digital_channels_is_refused_in_words() {
    for cookie in [b"RG01", b"AG10"] {
        bin_not_read(scope_file(cookie, None, &[digital(cookie, "LA")]), "only digital channels (LA)");
    }
}

/// The header says 1000 points of 4 bytes, so 12 + 144 + 12 + 4000 = 4168 bytes. A file of 2336 or of 400672 bytes is not that.
#[test]
fn a_file_that_contradicts_its_own_header_is_refused_in_those_words() {
    let whole = scope_file(b"RG01", None, &[volts(144, "CH1", &[0.; 1000])]);
    assert_eq!(whole.len(), 4168);
    for n in [2336, 400_672] {
        let mut f = whole.clone();
        f.resize(n, 0x7f);
        bin_not_read(f, "contradicts its own header");
    }
}

/// Codes -10, -5, 0, 5, 10 with 0.05 V a code and an offset of 0.25 V, 1.25 ns a sample from -2.5 ns: the numbers of
/// https://raw.githubusercontent.com/scottprahl/RigolWFM/main/tests/test_tek.py for a WFM#003 file.
#[test]
fn a_tektronix_wfm_gives_the_published_volts_and_times() {
    let s = Scales { volts: 0.05, offset: 0.25, every: 1.25e-9, first: -2.5e-9 };
    for around in [0, 32] {
        let (c, ends) = wfm::read("tek0001CH2.wfm", &wfm::write("", "V", s, &[-10, -5, 0, 5, 10], around)).unwrap();
        assert_eq!((c.channels[0].name.as_str(), c.channels[0].unit.as_deref(), ends), ("CH2", Some("V"), (false, false)));
        for (got, want) in c.channels[0].samples.iter().zip([-0.25, 0., 0.25, 0.5, 0.75]) {
            assert!((got - want).abs() < 1e-12, "{got} is not {want}");
        }
        for (got, want) in c.time.iter().zip([-2.5e-9, -1.25e-9, 0., 1.25e-9, 2.5e-9]) {
            assert!((got - want).abs() < 1e-20, "{got} is not {want}");
        }
        assert_eq!((c.time.len(), c.channels[0].samples.len()), (5, 5));
    }
}

/// The size of the real analog file of the same page: 50,000 points from -1.0e-6 s, one every 4.0e-11 s, with 32 samples in
/// front that are no part of the record, the first -0.148 V and the last 0.144 V. The last time is 1.0e-6 s less one interval.
/// The codes are of this test: 0.008 V for each 256, as an 8 bit converter has them, and an offset of 0.012 V.
#[test]
fn the_samples_in_front_of_the_record_are_no_part_of_it() {
    let s = Scales { volts: 0.008 / 256., offset: 0.012, every: 4e-11, first: -1e-6 };
    let mut codes: Vec<i16> = (0..50_000i32).map(|i| ((i / 2500 - 10) * 256) as i16).collect();
    codes[0] = -20 * 256;
    codes[49_999] = 33 * 128;
    let bytes = wfm::write("", "V", s, &codes, 32);
    let (c, _) = wfm::read("analog.wfm", &bytes).unwrap();
    let y = &c.channels[0].samples;
    assert_eq!((y.len(), c.channels[0].name.as_str()), (50_000, "analog"));
    assert!((y[0] + 0.148).abs() < 1e-12 && (y[49_999] - 0.144).abs() < 1e-12, "{} {}", y[0], y[49_999]);
    assert!((c.time[0] + 1e-6).abs() < 1e-18 && (c.time[49_999] - (1e-6 - 4e-11)).abs() < 1e-16, "{}", c.time[49_999]);
    let b = held(&[("tek1CH1.wfm", bytes)], "CH1 max <= 0.2 V\nCH1 min >= -0.1 V");
    assert_eq!((b.refused(), b.verdicts[0].answer.clone(), b.verdicts[1].answer.clone(), b.exit()), (0, Answer::Held, Answer::Crossed, 3));
}

#[test]
fn a_wfm_that_is_not_the_plain_kind_is_not_read_and_says_what_to_do() {
    let s = Scales { volts: 1e-4, offset: 0., every: 1e-9, first: 0. };
    let codes: Vec<i16> = (0..400).map(|i| ((i % 20) * 256) as i16).collect();
    let good = wfm::write("", "V", s, &codes, 4);
    assert_eq!(held(&[("aCH1.wfm", good.clone())], "CH1 max <= 1 V").exit(), 0);
    let with = |at: usize, bytes: &[u8]| {
        let mut b = good.clone();
        b[at..at + bytes.len()].copy_from_slice(bytes);
        b
    };
    let bad = [
        ("several frames", with(72, &3u32.to_le_bytes())),
        ("several frames", with(78, &1i32.to_le_bytes())),
        ("no plain analog", with(122, &6i32.to_le_bytes())),
        ("other byte order", with(0, &[0xF0, 0xF0])),
        ("number format", with(240, &1i32.to_le_bytes())),
        ("two sizes", with(15, &[1])),
        ("no usable scale", with(488, &0f64.to_le_bytes())),
        ("time in seconds", with(508, b"Hz")),
        ("where the samples are", with(826, &0u32.to_le_bytes())),
        ("cut off", good[..good.len() - 100].to_vec()),
        ("does not read this kind", with(2, b":WFM#002")),
        ("does not read this kind", vec![1, 2, 3, 4]),
    ];
    for (says, bytes) in bad {
        let b = held(&[("aCH1.wfm", bytes), ("ok.csv", b"Time (s),CH1 (V)\n0,1\n1,1\n".to_vec())], "ok.csv: CH1 max <= 9 V");
        let why = b.files.iter().find(|f| f.name == "aCH1.wfm").and_then(|f| f.refused.clone()).unwrap_or_default();
        assert!(why.contains(says) && why.contains("save each waveform as .csv") && b.exit() == 5, "{says}: {why}");
    }
    // The channel stands at the end of the name, and a glitch is no channel.
    for (file, name) in [("tekCH3.wfm", "CH3"), ("run_ch4.wfm", "CH4"), ("CH1.wfm", "CH1"), ("glitch1.wfm", "glitch1"), ("GLITCH1.WFM", "GLITCH1")] {
        assert_eq!(wfm::read(file, &good).unwrap().0.channels[0].name, name);
    }
    // At the highest code of an 8 bit converter what lies above is lost, so the highest value never passes.
    let mut top = codes.clone();
    top[7] = 127 * 256;
    let b = held(&[("aCH1.wfm", wfm::write("", "V", s, &top, 4))], "CH1 max <= 9 V");
    assert!(b.exit() == 5 && b.rows[0].ends.1, "{:?}", b.verdicts);
}
