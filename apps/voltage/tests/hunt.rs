//! Wrong results and lost work that a hunt through the engine found, 16 December. Each test failed before its fix.

use std::path::PathBuf;

use quarter_engine::{CompareRequest, ExitCode};
use voltage::bench::{bench, limits, Answer, Bench};
use voltage::csv::read_text;
use voltage::engine::{Detail, VoltageEngine};
use voltage::scope::{compare, read_as_written, Tolerance};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Folder {
        let dir = std::env::temp_dir().join(format!("voltage-hunt-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        files.iter().for_each(|(n, t)| std::fs::write(dir.join(n), t).unwrap());
        Folder(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn held(name: &str, files: &[(&str, &str)], text: &str) -> Bench {
    let f = Folder::new(name, files);
    bench(&f.0, limits(text).unwrap()).unwrap()
}

/// 1 kHz between 0 and 3.3 V, a sample every 10 µs, `n` samples: 250 are two and a half periods.
fn square(n: usize, decimal_comma: bool) -> String {
    let head = if decimal_comma { "Time (s);CH1 (V)\n" } else { "Time (s),CH1 (V)\n" };
    (0..n).fold(head.to_string(), |a, i| {
        let (t, v) = (format!("{:.5}", i as f64 * 1e-5), format!("{:.1}", if i % 100 < 50 { 0. } else { 3.3 }));
        a + &if decimal_comma { format!("{};{}\n", t.replace('.', ","), v.replace('.', ",")) } else { format!("{t},{v}\n") }
    })
}

/// Two and a half periods of a square wave: its mean over the whole capture is 40 % of its height, and a limit around
/// 50 % failed. A scope's cycle mean, and the mean of the wave, is half of 3.3 V.
#[test]
fn the_mean_and_rms_of_a_repeating_wave_are_of_its_whole_periods() {
    let t = square(250, false);
    let b = held("periods", &[("a.csv", &t)], "CH1 mean 1.5..1.8 V\nCH1 RMS 2.2..2.5 V");
    let m = b.rows[0].measured.unwrap();
    assert!((m.mean - 1.65).abs() < 1e-3, "mean {}", m.mean);
    // The RMS of a square wave between 0 and 3.3 V, high half the time: 3.3 / √2.
    assert!((m.rms - 3.3 / 2f64.sqrt()).abs() < 1e-2, "rms {}", m.rms);
    assert!(b.verdicts.iter().all(|v| v.answer == Answer::Held), "{:?}", b.verdicts);
    // A curve that does not repeat keeps the mean over all of it.
    let step = (0..300).fold("Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:e},{}\n", i as f64 * 1e-5, if i < 100 { 0. } else { 3. }));
    let m = held("step", &[("a.csv", &step)], "CH1 highest <= 5 V").rows[0].measured.unwrap();
    assert!((m.mean - 3. * (199.5 / 299.)).abs() < 1e-9, "{}", m.mean);
}

/// A capture saved by a spreadsheet in Germany: semicolons between the cells, commas in the numbers. Its times all read 0,
/// or every sample read as no number, and the file was refused or every limit came out Not checked for the wrong reason.
#[test]
fn a_capture_with_decimal_commas_is_read() {
    let t = square(500, true);
    let b = held("comma", &[("a.csv", &t)], "CH1 highest <= 3.6 V\nCH1 frequency 0.9..1.1 kHz");
    assert!(b.files[0].refused.is_none(), "{:?}", b.files[0].refused);
    assert!(b.verdicts.iter().all(|v| v.answer == Answer::Held), "{:?}", b.verdicts);
    assert!((b.files[0].time[1] - 1e-5).abs() < 1e-12);
    // The same through the engine's compare: one file with points, one with commas, are the same capture.
    let f = Folder::new("comma-compare", &[("a.csv", &square(500, false)), ("b.csv", &t)]);
    let out = VoltageEngine::default().compare_full(&CompareRequest { a: f.path("a.csv"), b: f.path("b.csv"), key: vec![], show_values: false });
    let Detail::Scope(d) = &out.detail else { panic!("{:?}", out.report) };
    assert!(d.channels.len() == 1 && d.channels[0].compared == 500 && d.channels[0].max_abs_diff < 1e-12, "{d:?}");
    assert_eq!(out.exit, ExitCode::Fine);
}

/// Two captures that were both cut off at the same row say the same about it, and what both say was taken for what both
/// lack alike: the compare came out Fine, as if the captures were whole.
#[test]
fn two_files_cut_off_alike_are_not_whole() {
    let text = (0..5).fold("Record Length,10\nTime (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:e},1.0\n", i as f64 * 1e-3));
    let read = || read_as_written(&read_text(&text), None).unwrap();
    let (a, b) = (read(), read());
    assert!(!a.whole && a.notes == b.notes);
    let d = compare(&a, &b, &Tolerance { abs: 0.1, ..Tolerance::default() }).unwrap();
    assert!(d.not_checked.iter().any(|n| n.contains("cut off")), "{d:?}");
}

/// The engine's compare read a last row that stops in the middle of a number as a sample: "1." of "1.234" is 1, and the
/// two files differed where nothing differs. The folder of captures knew this; the compare did not.
#[test]
fn a_last_row_without_its_line_break_is_no_sample_in_a_compare() {
    let rows = |n: usize| (0..n).fold("Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:e},1.234\n", i as f64 * 1e-3));
    let whole = rows(5);
    let cut = format!("{}0.004,1.", rows(4));
    let f = Folder::new("open-end", &[("a.csv", &whole), ("b.csv", &cut)]);
    let mut e = VoltageEngine::default();
    e.tolerance.abs = 0.1;
    let out = e.compare_full(&CompareRequest { a: f.path("a.csv"), b: f.path("b.csv"), key: vec![], show_values: false });
    let Detail::Scope(d) = &out.detail else { panic!("{:?}", out.report) };
    assert_eq!(d.exceeding().count(), 0, "{d:?}");
    assert!(d.not_checked.iter().any(|n| n.contains("line break")), "{d:?}");
    assert_eq!(out.exit, ExitCode::Unchecked);
}

/// Review finding: a limit for a pattern of channels, `CH*`, passed over a channel that has a name and no value. Only `*`
/// named it. Each empty channel that the pattern fits is Not checked, by its name.
#[test]
fn a_pattern_of_channels_does_not_pass_over_an_empty_one() {
    let t = (0..50).fold("Time (s),CH1 (V),CH2 (V),MATH (V)\n".to_string(), |a, i| a + &format!("{:e},{},,\n", i as f64 * 1e-6, 1. + f64::from(i % 3) * 0.01));
    let b = held("pattern", &[("a.csv", &t)], "CH* highest <= 5 V");
    let open: Vec<&str> = b.verdicts.iter().map(|v| v.answer.why()).filter(|w| !w.is_empty()).collect();
    assert!(open.len() == 1 && open[0].contains("CH2 is empty") && open[0].contains("instead of CH*"), "{:?}", b.verdicts);
    assert_eq!(b.exit(), 5);
    // A channel that the pattern does not fit is no part of it.
    assert!(!open[0].contains("MATH"));
}

/// Gate blocker 3 (scorecard A11): names were compared with every sign taken out, so `+12V` and `-12V` were one channel to
/// a limit, and the -12 V rail failed a limit of the +12 V one.
#[test]
fn a_sign_at_the_end_of_a_name_makes_another_channel() {
    let t = (0..60).fold("Time (s),+12V (V),-12V (V)\n".to_string(), |a, i| a + &format!("{:e},{},{}\n", i as f64 * 1e-6, 12. + f64::from(i % 3) * 0.01, -12. - f64::from(i % 3) * 0.01));
    let b = held("signs", &[("a.csv", &t)], "+12V min >= 11.4 V\n-12V max <= -11.4 V");
    assert_eq!(b.verdicts.len(), 2, "{:?}", b.verdicts);
    assert!(b.verdicts.iter().all(|v| v.answer == Answer::Held), "{:?}", b.verdicts);
    // A pattern still takes both.
    assert_eq!(held("signs-all", &[("a.csv", &t)], "* min >= -13 V").verdicts.len(), 2);
}
