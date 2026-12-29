//! A folder of captures against limits. What cannot be judged is never passed. Files of real scopes: tests/scopes.rs and
//! tools/check/bench.py, which holds the same table against NumPy and openpyxl.

use std::path::PathBuf;

use voltage::bench::{bench, is_saved, last_limit_open, limits, prints, prints_on_disk, read_limits, same_limits, save_limits, Answer, Bench};
use voltage::bench_out;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Folder {
        let dir = std::env::temp_dir().join(format!("voltage-bench-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        files.iter().for_each(|(n, t)| { std::fs::create_dir_all(dir.join(n).parent().unwrap()).unwrap(); std::fs::write(dir.join(n), t).unwrap() });
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// Save wrote `NRST release after 3V3` without a line break, and the command line then refused the file as one that was cut off.
#[test]
fn a_saved_list_ends_its_last_line_and_the_command_line_takes_it() {
    let f = Folder::new("last-line", &[]);
    for (was, typed, file) in [("", "NRST release after 3V3", "NRST release after 3V3\n"), ("NRST release after 3V3\n", "CH1 max <= 3 V\nCH2 after CH1", "CH1 max <= 3 V\nCH2 after CH1\n")] {
        save_limits(&f.0, was, typed).unwrap();
        let now = read_limits(&f.0).unwrap();
        assert_eq!((now.as_str(), last_limit_open(&now)), (file, Ok(())));
        assert!(is_saved(typed, &now) && is_saved(&now, &now), "the box is as the file");
    }
    // A list with CRLF keeps them, also at the end that is added.
    std::fs::write(f.0.join("limits.txt"), "CH1 max <= 3 V\r\n").unwrap();
    save_limits(&f.0, "CH1 max <= 3 V\r\n", "CH1 max <= 3 V\nCH2 after CH1").unwrap();
    assert_eq!(read_limits(&f.0).unwrap(), "CH1 max <= 3 V\r\nCH2 after CH1\r\n");
    // An emptied box writes an empty file, and no line.
    save_limits(&f.0, "CH1 max <= 3 V\r\nCH2 after CH1\r\n", "").unwrap();
    assert_eq!(read_limits(&f.0).unwrap(), "");
}

#[test]
fn a_list_is_saved_when_save_would_change_nothing() {
    assert!(is_saved("", "") && is_saved("a\nb", "a\r\nb\r\n") && is_saved("a\n", "a\n"));
    // Nothing was typed since the file was read, although its last line has no end.
    assert!(is_saved("a", "a"));
    assert!(!is_saved("a\n", "a") && !is_saved("a", "") && !is_saved("", "a\n") && !is_saved("a\n\n", "a\n"));
}

/// 1 kHz between 0 and 3.3 V, 5 ms long.
fn square(unit: &str, k: f64) -> String {
    (0..500).map(|i| format!("{:e},{}\n", f64::from(i) * 1e-5, if i % 100 < 50 { 0. } else { 3.3 * k })).fold(format!("Time (s),CH 1 ({unit})\n"), |a, l| a + &l)
}

fn held(files: &[(&str, &str)], text: &str) -> Bench {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let f = Folder::new(&N.fetch_add(1, std::sync::atomic::Ordering::Relaxed).to_string(), files);
    bench(&f.0, limits(text).unwrap()).unwrap()
}

fn one(files: &[(&str, &str)], text: &str) -> (Option<f64>, Answer) {
    let b = held(files, text);
    assert_eq!(b.verdicts.len(), 1, "{:?}", b.verdicts);
    (b.verdicts[0].value, b.verdicts[0].answer.clone())
}

#[test]
fn a_limit_names_a_channel_and_what_voltage_measures() {
    let l = limits("# Supply\nCH1 high level 3.2..3.4 V\nstart*.csv: CH2 rise <= 5 us\n").unwrap();
    let l = l.limits;
    assert_eq!((l.title.as_str(), l.all[0].what, l.all[1].what, l.all[1].most), ("Supply", "High level", "Rise time", Some(5. * 1e-6)));
    for bad in ["CH1 rise <= 3 V", "CH1 hihgest <= 3 V", "CH1 highest <= 3 MV", "CH1 duty <= 3 V"] {
        assert!(limits(&format!("CH1 lowest >= 0 V\n{bad}\n")).unwrap_err().starts_with("line 2,"), "{bad}");
    }
}

/// How a DS1054Z wrote a square wave: steps of 40 mV. Its own readout said 3.00 V where its file has 2.94 V at most.
#[test]
fn a_value_closer_to_its_limit_than_the_file_can_tell_is_not_called() {
    let t: String = (0..400).fold("Time (s),CH1 (V)\n".into(), |a, i| a + &format!("{:e},{:.2}\n", f64::from(i) * 1e-5, if i % 100 < 50 { 0.02 + 0.04 * f64::from(i % 3) } else { 2.86 + 0.04 * f64::from(i % 3) }));
    let f = [("a.csv", t.as_str())];
    assert!((held(&f, "CH1 highest <= 9 V").rows[0].step - 0.04).abs() < 1e-9);
    let (v, a) = one(&f, "CH1 highest <= 3 V");
    assert!(v == Some(2.94) && matches!(&a, Answer::NotChecked(w) if w.contains("Too close to the limit to call") && w.contains("40.0 mV")), "{v:?} {a:?}");
    assert!(matches!(one(&f, "CH1 highest <= 2.9 V").1, Answer::NotChecked(_)), "too close from above too");
    assert_eq!(one(&f, "CH1 highest <= 3.1 V").1, Answer::Held);
    assert_eq!(one(&f, "CH1 highest <= 2.8 V").1, Answer::Crossed);
    // One sample is 10 µs, and the period 1 ms: 1 % of the frequency over one period, less over three.
    assert!(matches!(one(&f, "CH1 frequency >= 999 Hz").1, Answer::NotChecked(_)));
    assert_eq!(one(&f, "CH1 frequency 980..1020 Hz").1, Answer::Held);
}

#[test]
fn a_capture_holds_or_crosses() {
    let f = [("a.csv", square("V", 1.))];
    let f: Vec<(&str, &str)> = f.iter().map(|(a, b)| (*a, b.as_str())).collect();
    assert_eq!(one(&f, "CH1 highest <= 3.4 V"), (Some(3.3), Answer::Held));
    assert_eq!(one(&f, "CH1 highest <= 3.2 V"), (Some(3.3), Answer::Crossed));
    assert_eq!(one(&f, "CH1 lowest >= -0.1 V").1, Answer::Held);
    let (v, a) = one(&f, "CH1 frequency 0.99..1.01 kHz");
    assert!((v.unwrap() - 1000.).abs() < 1. && a == Answer::Held, "{v:?}");
    assert_eq!(one(&f, "CH1 duty 48..52 %").1, Answer::Held);
    // The same capture in millivolts is the same capture.
    let m = square("mV", 1000.);
    assert_eq!(one(&[("a.csv", &m)], "CH1 highest 3.2..3.4 V").1, Answer::Held);
}

#[test]
fn what_cannot_be_judged_is_not_checked() {
    let good = square("V", 1.);
    let why = |files: &[(&str, &str)], limit: &str| match one(files, limit).1 { Answer::NotChecked(w) => w, a => panic!("{limit}: {a:?}") };
    assert!(why(&[("a.csv", &good)], "CH2 highest <= 9 V").contains("has CH 1, no CH2"));
    assert!(why(&[("a.csv", &good)], "b*.csv: CH1 highest <= 9 V").contains("No file here"));
    assert!(why(&[("a.csv", &good), ("b.csv", "hello\n")], "b.csv: CH1 highest <= 9 V").contains("Not read: b.csv"));
    assert!(why(&[("a.csv", &good)], "CH1 highest <= 9 A").contains("in V, the limit in A"));
    assert!(why(&[("a.csv", "Time (s),CH1\n0,1\n1,2\n2,3\n")], "CH1 highest <= 9 V").contains("gives no unit"));
    // Beyond the screen: the highest was higher than anybody knows.
    assert!(why(&[("a.csv", "Time (s),CH1 (V)\n0,1\n1,9.9E+37\n2,3\n")], "CH1 highest <= 9 V").contains("beyond the screen"));
    // A file without a time for its samples has no frequency, but it has a highest value.
    let bare: String = (0..300).fold("X,CH1\nSequence,Volt\n".into(), |a, i| a + &format!("{i},{}\n", i % 100 / 50));
    assert!(why(&[("a.csv", &bare)], "CH1 frequency >= 1 Hz").contains("no sample interval"));
    assert_eq!(one(&[("a.csv", &bare)], "CH1 highest <= 1.1 V").1, Answer::Held);
    // A flat line has no frequency.
    assert!(why(&[("a.csv", "Time (s),CH1 (V)\n0,1\n1,1\n2,1\n")], "CH1 frequency <= 9 Hz").contains("No steady frequency"));
    // An edge between two samples 10 µs apart is shorter than 1 ms for certain, and nobody knows about 1 µs.
    assert_eq!(one(&[("a.csv", &good)], "CH1 rise <= 1 ms"), (None, Answer::Held));
    assert!(why(&[("a.csv", &good)], "CH1 rise <= 1 us").contains("less than 10.0 µs"));
    assert!(why(&[("a.csv", &good)], "CH1 rise >= 1 us").contains("Too few samples"));
}

#[test]
fn a_file_that_was_cut_off_is_not_checked() {
    let good = square("V", 1.);
    let cut = &good[..good.rfind(',').unwrap()];
    let head = "Record Length,500\nSample Interval,1e-5\n";
    let short: String = head.to_string() + &good.lines().take(300).collect::<Vec<_>>().join("\n");
    let beside = "Record Length,2.5e+03,,0.000,1.0,\nSource,CH1,,0.002,1.1,\nVertical Units,V,,0.004,1.2,\n,,,0.006,1.1,\n";
    // Cut inside the time: what is left is a number too, and it must not count as a moment.
    let inside = &good[..good.rfind('e').unwrap() - 1];
    for text in [cut, inside, &short, beside] {
        let (_, a) = one(&[("a.csv", text)], "CH1 highest <= 9 V");
        assert!(matches!(&a, Answer::NotChecked(w) if w.contains("cut off")), "{a:?}");
    }
    // The half of a row is no sample: 4.9 of 4.99e-3 would be a moment five seconds later.
    let b = held(&[("a.csv", inside)], "CH1 highest <= 9 V");
    assert_eq!((b.rows[0].samples.len(), b.files[0].time.last().copied()), (499, Some(498e-5)));
    // The whole file of the same kind is checked.
    let whole = head.to_string() + &good;
    assert_eq!(one(&[("a.csv", &whole)], "CH1 highest <= 9 V").1, Answer::Held);
}

#[test]
fn the_exit_code_says_the_worst() {
    let good = square("V", 1.);
    assert_eq!(held(&[("a.csv", &good)], "CH1 highest <= 9 V").exit(), 0);
    assert_eq!(held(&[("a.csv", &good)], "CH1 highest <= 9 V\nCH2 highest <= 9 V").exit(), 5);
    assert_eq!(held(&[("a.csv", &good)], "CH1 highest <= 1 V\nCH2 highest <= 9 V").exit(), 3);
    let b = held(&[("a.csv", &good), ("b.csv", "hello\n"), ("c.png", "x"), ("limits.txt", "x")], "CH1 highest <= 9 V");
    assert_eq!((b.exit(), b.refused(), b.others.len()), (5, 2, 0), "a table that was not read, and a picture of a trace, are not passed in silence");
}

#[test]
fn the_report_has_the_answers_the_numbers_and_the_files() {
    let good = square("V", 1.);
    let b = held(&[("a.csv", &good), ("b.csv", "hello\n")], "# Supply\nCH1 highest <= 1 V\nCH1 rise <= 1 ms");
    let r = bench_out::report(&b, "My company");
    assert_eq!((r.title.as_str(), r.company.as_str(), r.verdicts.len(), r.not_read.len(), r.sources.len()), ("Supply", "My company", 2, 1, 2));
    assert_eq!((r.exit_code(), r.verdicts[0].found.as_str(), r.verdicts[1].found.as_str()), (3, "3.30 V", "< 10.0 µs, all 5 edges"));
    assert_eq!(r.exit_code(), b.exit());
    let table = bench_out::measurements(&b);
    assert!(table.rows.iter().all(|row| row.len() == table.head.len()));
}

/// Random damage: an answer, "not checked" or a refusal, and never a panic.
#[test]
fn damaged_files_never_stop_the_others() {
    let good = square("V", 1.);
    let mut seed = 7u64;
    let mut next = |n: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % n };
    let files: Vec<(String, String)> = (0..60).map(|i| {
        let mut b = good.clone().into_bytes();
        for _ in 0..1 + next(8) {
            if b.is_empty() {
                break;
            }
            let at = next(b.len());
            match next(3) { 0 => b[at] = b",\n\";-9eE. x"[next(11)], 1 => { b.remove(at); } _ => b.truncate(at.max(1)) }
        }
        (format!("{i}.csv"), String::from_utf8_lossy(&b).into_owned())
    }).collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let b = held(&files, "* highest <= 3.4 V\n* rise <= 1 s");
    assert_eq!(b.files.len(), 60);
    let r = bench_out::report(&b, "");
    quarter_report::page::page(&r);
    quarter_report::book::book(&r).unwrap();
    bench_out::words(&b);
}

fn why(files: &[(&str, &str)], limit: &str) -> String {
    match one(files, limit) { (_, Answer::NotChecked(w)) => w, a => panic!("{limit}: {a:?}") }
}

/// One channel, one sample every microsecond.
fn curve(head: &str, n: usize, y: impl Fn(usize) -> f64) -> String {
    (0..n).fold(head.to_string(), |a, i| a + &format!("{:e},{:.6}\n", i as f64 * 1e-6, y(i)))
}

/// A DS1074Z wrote one over its whole 8 bits, from code -127 to 128, with 20 samples at the top: what lies above is lost.
#[test]
fn a_curve_that_reaches_the_end_of_the_converter_has_no_highest() {
    let wave = |size: f64| curve("Time (s),CH1 (V)\n", 2000, |i| 0.04 * (size * (i as f64 / 80.).sin()).round().clamp(-127., 128.));
    let (over, good) = (wave(140.), wave(100.));
    for limit in ["highest <= 6 V", "lowest >= -6 V", "peak to peak <= 12 V", "mean <= 3 V", "RMS <= 5 V", "rise <= 1 s", "duty <= 90 %"] {
        assert!(why(&[("a.csv", &over)], &format!("CH1 {limit}")).contains("ADC full scale"), "{limit}");
        assert_eq!(one(&[("a.csv", &good)], &format!("CH1 {limit}")).1, Answer::Held, "{limit}");
    }
    // When it repeats is seen all the same.
    assert_eq!(one(&[("a.csv", &over)], "CH1 frequency <= 1 MHz").1, Answer::Held);
    let page = quarter_report::page::page(&bench_out::report(&held(&[("a.csv", &over)], "CH1 highest <= 6 V"), ""));
    assert!(page.contains("ADC full scale") && !page.contains(">5.12 V<"), "the number may not stand there as if it were one");
}

/// A step of 1/60 V (500 mV/div in 30 codes) is no round number, so a file with four digits has gaps of 16.6 and 16.7 mV. Its cut
/// top passed: 255 steps are 256.02 of the smallest gap. And a curve over 256 steps has 257 values, one more than 8 bits have,
/// so nothing of it is cut.
#[test]
fn the_codes_are_counted_through_the_rounding_of_a_file() {
    let wave = |top: f64, step: f64| curve("Time (s),CH1 (V)\n", 4000, |i| (step * (150. + 150. * (i as f64 / 90.).sin()).round().min(top) * 1e4).round() / 1e4);
    for limit in ["highest <= 6 V", "mean <= 5 V", "rise <= 1 s"] {
        for (top, step) in [(255., 1. / 60.), (255., 0.0157), (255., 0.02)] {
            assert!(why(&[("a.csv", &wave(top, step))], &format!("CH1 {limit}")).contains("ADC full scale"), "{limit} {top} {step}");
        }
        for (top, step) in [(254., 1. / 60.), (256., 0.02), (250., 0.02)] {
            assert_eq!(one(&[("a.csv", &wave(top, step))], &format!("CH1 {limit}")).1, Answer::Held, "{limit} {top} {step}");
        }
        // siglent-2.csv: 85 steps of 40 mV, which are 255 of a third of it.
        let coarse = curve("Time (s),CH1 (V)\n", 4000, |i| 0.04 * (42.5 + 42.5 * (i as f64 / 90.).sin()).round());
        assert_eq!(one(&[("a.csv", &coarse)], &format!("CH1 {limit}")).1, Answer::Held, "{limit}");
    }
}

/// tek-tds-0001.csv: 1 V/div, and 249 samples in a row at -5.12 V, code -128. The signal lies between 1.84 and 2.48 V.
#[test]
fn the_scale_in_the_head_says_where_the_converter_ends() {
    let y = |i: usize| if (500..700).contains(&i) { -5.12 } else { 2.16 + 0.04 * (i % 8) as f64 };
    let top = "Vertical Units,V\nVertical Scale,1.0e+00\nVertical Offset,0.0e+00\nTime (s),CH1\n";
    let siglent = "Vertical Scale,CH1:+1.000000E+00 CH3:+1.0E+00\nVertical Offset,CH1:+0.0E+00 CH3:+0.0E+00\nSource,CH1\nSecond,Volt\n";
    for head in [top, siglent] {
        let t = curve(head, 2000, y);
        assert!(why(&[("a.csv", &t)], "CH1 mean <= 2 V").contains("ADC full scale"), "{head}");
        assert!(why(&[("a.csv", &t)], "CH1 lowest >= -6 V").contains("ADC full scale"));
        assert_eq!(one(&[("a.csv", &t)], "CH1 highest <= 3 V").1, Answer::Held, "the other end is whole");
    }
    // With the offset of this one the same value lies in the middle.
    let t = curve(&top.replace("Offset,0.0", "Offset,3.0"), 2000, y);
    assert_eq!(one(&[("a.csv", &t)], "CH1 mean <= 2 V").1, Answer::Held);
}

/// keysight-2.csv has rises of 18, 15, 85, 85, 92 and 88 ns. The first one alone was judged.
#[test]
fn a_rise_is_judged_by_all_its_edges() {
    // Up in 10 µs, down at once, up in 100 µs.
    let y = |i: usize| match i { 0..=99 => 0., 100..=109 => 0.5 * (i - 99) as f64, 110..=399 => 5., 400..=599 => 0., 600..=699 => 0.05 * (i - 599) as f64, _ => 5. };
    let t = curve("Time (s),CH1 (V)\n", 1000, y);
    let f = [("a.csv", t.as_str())];
    assert_eq!(one(&f, "CH1 rise <= 50 us").1, Answer::Crossed);
    assert_eq!(one(&f, "CH1 rise <= 200 us").1, Answer::Held);
    assert_eq!(one(&f, "CH1 rise >= 20 us").1, Answer::Crossed, "the fast one is too fast");
    assert_eq!(one(&f, "CH1 rise >= 4 us").1, Answer::Held);
    assert_eq!(one(&f, "CH1 rise 4..50 us").1, Answer::Crossed);
    let b = held(&f, "CH1 rise <= 50 us");
    let said = bench_out::verdicts(&b)[0].1.found.clone();
    assert!(said.starts_with("80") && said.ends_with("slowest of 2 edges"), "{said}");
    // An edge with no sample on it says only what it is shorter than, and does not hide the slow one.
    let y = |i: usize| match i { 0..=99 => 0., 100..=399 => 5., 400..=599 => 0., 600..=699 => 0.05 * (i - 599) as f64, _ => 5. };
    let t = curve("Time (s),CH1 (V)\n", 1000, y);
    assert_eq!(one(&[("a.csv", &t)], "CH1 rise <= 50 us").1, Answer::Crossed);
}

/// rigol-DS4024-A.csv, CH2: nothing but -6.25, 6.25 and 12.5 mV.
#[test]
fn noise_has_no_rise() {
    let mut seed = 3u32;
    let mut noise: Vec<f64> = vec![];
    for _ in 0..3000 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        noise.push(f64::from(seed >> 16) / 65536.);
    }
    let few = curve("Time (s),CH1 (V)\n", 3000, |i| 0.00625 * [-1., 1., 1., 2.][(noise[i] * 4.) as usize]);
    // Many steps of noise, and noise that a filter made slow.
    let many = curve("Time (s),CH1 (V)\n", 2990, |i| 0.01 * (noise[i..i + 4].iter().sum::<f64>() * 20.).round());
    let slow = curve("Time (s),CH1 (V)\n", 2900, |i| 0.001 * (noise[i..i + 50].iter().sum::<f64>() * 20.).round());
    for t in [&few, &many, &slow] {
        assert!(why(&[("a.csv", t)], "CH1 rise <= 1 s").contains("No complete edge"), "{}", &t[..60]);
    }
    // A square wave with that noise on it has one.
    let square = curve("Time (s),CH1 (V)\n", 2990, |i| if i / 500 % 2 == 1 { 3.3 } else { 0. } + 0.01 * (noise[i] * 8.).round());
    assert_eq!(one(&[("a.csv", &square)], "CH1 rise <= 100 us").1, Answer::Held);
}

/// The worse the clipping, the quieter: from half of the samples on, the whole channel was taken for a remark.
#[test]
fn a_channel_that_is_mostly_beyond_the_screen_is_still_a_channel() {
    let t = (0..100).fold("x-axis,1,2\nsecond,Volt,Volt\n".to_string(), |a, i| a + &format!("{:e},{},1.0\n", f64::from(i) * 1e-6, if i % 10 < 6 { "+9.9E+37" } else { "0.5" }));
    let b = held(&[("a.csv", &t)], "* highest <= 5 V");
    assert_eq!((b.rows.len(), b.exit()), (2, 5));
    assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("60 samples")), "{:?}", b.verdicts);
}

#[test]
fn every_file_that_a_limit_is_for_gets_an_answer() {
    let (one, two) = (square("V", 1.), square("V", 1.).replace("CH 1", "CH 2"));
    let b = held(&[("a.csv", &one), ("b.csv", &two)], "CH1 highest <= 4 V\na*.csv: CH1 lowest >= -1 V");
    assert_eq!((b.verdicts.len(), b.exit()), (3, 5), "{:?}", b.verdicts);
    let v = bench_out::verdicts(&b);
    assert!(v[1].1.place[0] == "b.csv" && matches!(&v[1].1.answer, Answer::NotChecked(w) if w.contains("CH 2") && w.contains("no CH1")), "{:?}", v[1]);
    // Two limits and three answers.
    assert!(quarter_report::page::page(&bench_out::report(&b, "")).contains("Not everything was checked"));
    let b = held(&[("a.csv", &one), ("c.csv", &square("V", 0.9))], "CH1 highest <= 4 V");
    assert!(quarter_report::page::page(&bench_out::report(&b, "")).contains("1 limit, 2 checks"));
    // Keysight calls it "1".
    let key = one.replace("CH 1 (V)", "1 (V)");
    let b = held(&[("a.csv", &key)], "CH1 highest <= 4 V");
    assert_eq!((b.verdicts.len(), b.exit()), (1, 0), "{:?}", b.verdicts);
}

/// siglent-1.csv says "Record Length,Analog:2800", LeCroy "Segments,1,SegmentSize,2502", a DS1052E "Number of Data points =",8192.
#[test]
fn every_way_to_promise_a_number_of_samples_is_read() {
    let head = "Vertical Units,V\nTime (s),CH1\n";
    let heads = ["Record Length,Analog:500\n", "Record Length,,Analog:500\n", "Segments,1,SegmentSize,500\n", "Segments,2,SegmentSize,250\n", "\"Number of Data points =\",500,\n"];
    for h in heads {
        let t = |n| curve(&format!("{h}{head}"), n, |i| (i % 7) as f64 * 0.1);
        assert!(why(&[("a.csv", &t(300))], "CH1 highest <= 3.6 V").contains("cut off"), "{h}");
        assert_eq!(one(&[("a.csv", &t(500))], "CH1 highest <= 3.6 V").1, Answer::Held, "{h}");
    }
}

/// "-5.999994" of "-5.999994E-02" is a number too, a hundred times as large.
#[test]
fn the_last_row_without_a_line_break_is_no_sample() {
    let good: String = (0..300).fold("Time (s),CH1 (V)\n".into(), |a, i| a + &format!("{:e},-5.999994E-0{}\n", f64::from(i) * 1e-6, 2 + i % 3));
    let cut = &good[..good.len() - 5];
    assert!(cut.ends_with("-5.999994"));
    let b = held(&[("a.csv", cut)], "CH1 lowest >= -1 V");
    assert!(b.rows[0].samples.len() == 299 && matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("line break") && w.contains("empty line at its end")), "{:?}", b.verdicts);
    // The file said how many there are, and they are all there.
    let whole = format!("Record Length,300\n{cut}");
    let b = held(&[("a.csv", &whole)], "CH1 lowest >= -1 V");
    assert_eq!((b.rows[0].samples.len(), &b.verdicts[0].answer), (299, &Answer::Held));
}

#[test]
fn a_time_in_an_unknown_unit_is_not_taken_as_seconds() {
    // It repeats every 90 rows.
    let t = |head: &str| (0..400).fold(head.to_string(), |a, i| a + &format!("{i},{}\n", if i % 90 < 45 { 0. } else { 3.3 }));
    for head in ["Time (MS),CH1 (V)\n", "Time (\u{fffd}s),CH1 (V)\n", "Time_xy,CH1 (V)\n", "Logger 5,,\nTime,CH1\nweeks,V\n"] {
        let t = t(head);
        assert!(why(&[("a.csv", &t)], "CH1 period <= 120 s").contains("no sample interval"), "{head}");
        assert_eq!(one(&[("a.csv", &t)], "CH1 highest <= 4 V").1, Answer::Held, "{head}");
    }
    for (head, period) in [("Time (min),CH1 (V)\n", 5400.), ("Time [h],CH1 (V)\n", 324000.), ("time_ms,CH1 (V)\n", 0.09), ("Time,CH1\nmin,V\n", 5400.), ("Time,CH1 (V)\n", 90.)] {
        let b = held(&[("a.csv", &t(head))], "CH1 period <= 120 s");
        let bare = head == "Time,CH1 (V)\n";
        // Where nothing is said, seconds are a guess: the page says so, and no time limit passes or fails on it (audit A14).
        assert_eq!(b.files[0].notes.iter().any(|n| n.contains("gives no time unit")), bare, "{head}");
        if bare {
            assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("no time unit")), "{head} {:?}", b.verdicts);
            continue;
        }
        assert!(b.verdicts[0].value.is_some_and(|v| (v / period - 1.).abs() < 0.01), "{head} {:?}", b.verdicts);
    }
}

/// keysight-2.csv: 633.16584378 and 613.06534149 mV are one step apart, 613.06534148 and 613.06534149 are the same.
#[test]
fn a_last_digit_that_was_rounded_is_no_step() {
    let t = (0..400).fold("Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:e},{:.12}\n", f64::from(i) * 1e-6, 0.0201005 * f64::from(i % 90) + 1e-11 * f64::from(i % 4)));
    let b = held(&[("a.csv", &t)], "CH1 highest <= 1.8 V");
    assert!((b.rows[0].step - 0.0201).abs() < 1e-4, "{}", b.rows[0].step);
    assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("Too close to the limit")), "{:?}", b.verdicts);
}

/// "Save All" on a Tektronix TDS2000 makes a folder of each capture.
#[test]
fn a_folder_with_tables_in_it_is_not_passed_in_silence() {
    let good = square("V", 1.);
    let b = held(&[("a.csv", &good), ("ALL0004/F0004CH1.csv", &good), ("photos/board.jpg", "x")], "CH1 highest <= 4 V");
    assert_eq!((b.exit(), b.refused()), (5, 1));
    let words = bench_out::words(&b);
    assert!(words.contains("ALL0004") && words.contains("photos"), "{words}");
    let b = held(&[("a.csv", &good), ("photos/board.jpg", "x")], "CH1 highest <= 4 V");
    assert_eq!(b.exit(), 0, "pictures are no measurement that is missing");
}

#[test]
fn the_same_capture_twice_is_told() {
    let good = square("V", 1.);
    let b = held(&[("board3.csv", &good), ("board4.csv", &good), ("board5.csv", &square("V", 0.9))], "CH1 highest <= 4 V");
    assert!(b.files[0].notes.iter().any(|n| n.contains("board4.csv")) && b.files[1].notes.iter().any(|n| n.contains("board3.csv")) && b.files[2].notes.is_empty(), "{:?}", b.files.iter().map(|f| &f.notes).collect::<Vec<_>>());
    assert!(bench_out::line(&b, false).1.contains("2 of the files are duplicates"), "{:?}", bench_out::line(&b, false));
}

#[test]
fn the_page_says_what_the_doubt_leaves_out() {
    let r = bench_out::report(&held(&[("a.csv", &square("V", 1.))], "CH1 highest <= 4 V"), "");
    let how = r.how.join(" ");
    assert!(how.contains("Scope and probe accuracy") && how.contains("probe attenuation") && how.contains("between samples"), "{how}");
}

/// LeCroy names no unit, so no voltage could be judged. A person knows it.
#[test]
fn what_the_file_does_not_say_can_be_given_with_the_limits() {
    let bare = square("V", 1.).replace("CH 1 (V)", "Ampl");
    let f = [("lecroy.csv", bare.as_str())];
    assert!(why(&f, "Ampl highest <= 4 V").contains("Ampl unit V"), "the way out stands in the reason");
    let b = held(&f, "lecroy*.csv: Ampl unit V\nAmpl highest <= 4 V");
    assert_eq!((b.verdicts.len(), b.exit(), b.rows[0].given), (1, 0, true));
    let page = quarter_report::page::page(&bench_out::report(&b, ""));
    assert!(page.contains("set in the limits") && page.contains("Unit of Ampl"), "nobody may think that the file says it");
    // What the file says stands.
    assert!(why(&[("a.csv", &square("V", 1.))], "CH1 unit A\nCH1 highest <= 4 A").contains("in V, the limit in A"));
    // Given and taken away again, with every key in the window.
    let mut b = held(&f, "Ampl unit V\nAmpl highest <= 4 V");
    b.hold(limits("Ampl highest <= 4 V").unwrap());
    assert_eq!(b.exit(), 5);
    for bad in ["Ampl unit mV", "Ampl unit foot", "accuracy 3", "accuracy -1 %", "accuracy much %"] {
        assert!(limits(&format!("# Title\n{bad}\nCH1 lowest >= 0 V\n")).unwrap_err().starts_with("line 2,"), "{bad}");
    }
}

/// 3 % of 8 divisions is how a data sheet says it. Without the full scale, the largest value stands for it.
#[test]
fn an_accuracy_that_is_given_counts_as_doubt() {
    let good = square("V", 1.);
    let f = [("a.csv", good.as_str())];
    assert_eq!(one(&f, "CH1 highest <= 3.38 V").1, Answer::Held);
    assert!(why(&f, "accuracy 3 %\nCH1 highest <= 3.38 V").contains("3 %"));
    assert_eq!(one(&f, "accuracy 3 %\nCH1 highest <= 3.5 V").1, Answer::Held);
    assert_eq!(one(&f, "accuracy 3 %\nCH1 frequency 0.95..1.05 kHz").1, Answer::Held, "a time is not less sure by it");
}

/// From -5 V to 5 V: 3 % of the 10 V between them is 0.30 V, so 10.2 V is too close to call. Taken of the 5 V, it passed.
#[test]
fn the_accuracy_of_a_peak_to_peak_is_of_the_peak_to_peak() {
    let sine = (0..4000).map(|i| format!("{:e},{:e}\n", f64::from(i) * 1e-6, 5. * (f64::from(i) * 0.01234).sin())).fold("Time (s),CH 1 (V)\n".to_string(), |a, l| a + &l);
    let f = [("a.csv", sine.as_str())];
    assert!(why(&f, "accuracy 3 %\nCH1 peak to peak <= 10.2 V").contains("3 %"));
    assert_eq!(one(&f, "accuracy 3 %\nCH1 peak to peak <= 10.4 V").1, Answer::Held);
    assert_eq!(one(&f, "accuracy 3 %\nCH1 peak to peak <= 9.6 V").1, Answer::Crossed);
    assert_eq!(one(&f, "accuracy 3 %\nCH1 highest <= 5.2 V").1, Answer::Held, "3 % of 5 V is 0.15 V");
}

/// Saved by an editor in Windows-1252. It opened as empty, and the next Save wrote over it.
#[test]
fn a_list_that_cannot_be_read_is_never_written_over() {
    let f = Folder::new("lists", &[]);
    let list = f.0.join("limits.txt");
    assert_eq!(read_limits(&f.0), Ok(String::new()));
    save_limits(&f.0, "", "CH1 highest <= 4 V\n").unwrap();
    assert_eq!(read_limits(&f.0).unwrap(), "CH1 highest <= 4 V\n");
    // Somebody else wrote it since.
    std::fs::write(&list, "CH1 highest <= 5 V\n").unwrap();
    assert!(save_limits(&f.0, "CH1 highest <= 4 V\n", "").unwrap_err().contains("another program"));
    std::fs::write(&list, b"CH1 rise <= 5 \xb5s\n").unwrap();
    assert!(read_limits(&f.0).unwrap_err().contains("UTF-8"));
    assert!(save_limits(&f.0, "", "CH1 highest <= 4 V\n").is_err());
    assert_eq!(std::fs::read(&list).unwrap(), b"CH1 rise <= 5 \xb5s\n");
    assert_eq!(std::fs::read_dir(&f.0).unwrap().count(), 1, "nothing is left behind");
}

/// A Save replaced a list that is write-protected, and turned a link to a shared list into a copy.
#[test]
fn a_read_only_list_is_refused_and_a_link_stays_a_link() {
    let f = Folder::new("read-only", &[("limits.txt", "CH1 highest <= 4 V\n")]);
    let list = f.0.join("limits.txt");
    #[cfg(unix)]
    {
        let shared = f.0.join("shared.txt");
        std::fs::rename(&list, &shared).unwrap();
        std::os::unix::fs::symlink(&shared, &list).unwrap();
        save_limits(&f.0, "CH1 highest <= 4 V\n", "CH1 highest <= 5 V\n").unwrap();
        assert!(std::fs::symlink_metadata(&list).unwrap().is_symlink());
        assert_eq!(std::fs::read_to_string(&shared).unwrap(), "CH1 highest <= 5 V\n");
        std::fs::remove_file(&list).unwrap();
        std::fs::write(&list, "CH1 highest <= 4 V\n").unwrap();
    }
    let mut rights = std::fs::metadata(&list).unwrap().permissions();
    rights.set_readonly(true);
    std::fs::set_permissions(&list, rights).unwrap();
    assert!(save_limits(&f.0, "CH1 highest <= 4 V\n", "CH1 highest <= 5 V\n").unwrap_err().contains("read-only"));
    assert_eq!(std::fs::read_to_string(&list).unwrap(), "CH1 highest <= 4 V\n");
}

/// A list saved by Notepad has CRLF lines. The editor holds it with LF, so leaving the folder said "not saved" at once.
/// Line endings are not a change, and saving does not rewrite the ones the file has.
#[test]
fn line_endings_are_not_a_change_and_are_kept_on_save() {
    assert!(same_limits("CH1 highest <= 4 V\r\nCH2 lowest >= 0 V\r\n", "CH1 highest <= 4 V\nCH2 lowest >= 0 V\n"));
    assert!(!same_limits("CH1 highest <= 4 V\r\n", "CH1 highest <= 5 V\n"));
    let f = Folder::new("crlf", &[]);
    let list = f.0.join("limits.txt");
    std::fs::write(&list, "CH1 highest <= 4 V\r\n").unwrap();
    let was = read_limits(&f.0).unwrap();
    save_limits(&f.0, &was, "CH1 highest <= 5 V\nCH2 lowest >= 0 V\n").unwrap();
    assert_eq!(std::fs::read(&list).unwrap(), b"CH1 highest <= 5 V\r\nCH2 lowest >= 0 V\r\n");
    // An LF file stays LF.
    std::fs::write(&list, "CH1 highest <= 4 V\n").unwrap();
    let was = read_limits(&f.0).unwrap();
    save_limits(&f.0, &was, "CH1 highest <= 6 V\n").unwrap();
    assert_eq!(std::fs::read(&list).unwrap(), b"CH1 highest <= 6 V\n");
}

/// siglent-3.csv: "Horizontal Units,us" is what the screen showed, and the column is called "Second". Its times were taken
/// a million times too short.
#[test]
fn a_column_that_is_called_second_is_in_seconds() {
    let head = "Record Length,,Digital:400\nHorizontal Units,us,,,\nSource,D1~D0\nSecond,D0,D1\n";
    let t = (0..400).fold(head.to_string(), |a, i| a + &format!("{:e},{},1\n", f64::from(i) * 1e-6, i / 50 % 2));
    let (v, a) = one(&[("a.csv", &t)], "D0 frequency 9..11 kHz");
    assert!(v.is_some_and(|v| (v - 1e4).abs() < 100.) && a == Answer::Held, "{v:?} {a:?}");
}

/// lecroy-1.csv: two pulses that look alike, 213 ns apart, in a microsecond of quiet. That is no 4.7 MHz.
#[test]
fn two_pulses_in_a_quiet_capture_are_no_frequency() {
    let two = curve("Time (s),CH1 (V)\n", 2000, |i| if (800..830).contains(&i) || (900..930).contains(&i) { 3.3 } else { 0. });
    assert!(why(&[("a.csv", &two)], "CH1 frequency >= 1 Hz").contains("No steady frequency"));
    // The same two pulses, when they fill the capture.
    let full = curve("Time (s),CH1 (V)\n", 200, |i| if (i + 50) % 100 < 30 { 3.3 } else { 0. });
    assert_eq!(one(&[("a.csv", &full)], "CH1 frequency 9..11 kHz").1, Answer::Held);
}

/// QA of 23 December: a current that pulses and then stays on passed a mean of 200 mA with 100 mA. It is 705 mA.
#[test]
fn a_current_that_stops_pulsing_is_held_with_its_whole_mean() {
    let t = curve("Time (s),I(3V3) (A)\n", 2001, |i| if i >= 650 || (i >= 50 && (i - 50) % 100 < 10) { 1. } else { 0. });
    let (v, a) = one(&[("a.csv", &t)], "I(3V3) mean <= 200 mA");
    assert!(a == Answer::Crossed && v.is_some_and(|v| (v - 0.70525).abs() < 1e-9), "{v:?} {a:?}");
    assert!(matches!(one(&[("a.csv", &t)], "I(3V3) duty <= 90 %").1, Answer::NotChecked(_)));
}

/// 4 ns apart, values as a DS1054Z writes them at 1 V/div.
fn at_4ns(y: impl Fn(usize) -> f64) -> String {
    (0..1200).fold("Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:e},{:.2}\n", i as f64 * 4e-9, y(i)))
}

/// A clock that is stuck: a quiet line between two values of the converter, which flips its last bit now and then.
#[test]
fn a_line_that_flickers_between_two_values_is_no_clock() {
    for (low, gap) in [(3.28, 0.04), (0., 0.04), (0., 0.2)] {
        let many = at_4ns(|i| if i % 37 == 5 || i % 101 == 50 { low + gap } else { low });
        let few = at_4ns(|i| if i == 300 || i == 800 { low + gap } else { low });
        assert!(why(&[("a.csv", &few)], "CH1 frequency >= 1 Hz").contains("No steady"));
        for t in [&many, &few] {
            assert!(matches!(one(&[("a.csv", t)], "CH1 rise <= 50 ns").1, Answer::NotChecked(_)), "{low} {gap}");
        }
        // Its gap is the step: 20 mV beside the limit is closer than the file can tell.
        let near = format!("CH1 mean <= {} V", low + 0.02);
        assert!(why(&[("a.csv", &many)], &near).contains("Too close to the limit"), "{low} {gap}");
    }
    // rigol-DS1054Z-A.csv, CH2: five values 80 mV apart, each for some samples. Noise too, and no edge.
    let wide = at_4ns(|i| 0.88 + 0.08 * [1, 1, 3, 3, 2, 2, 2, 3, 3, 3, 2, 1, 1, 2, 2, 4, 4, 2, 2, 0, 1, 2, 2, 2][i / 2 % 24] as f64);
    let b = held(&[("a.csv", &wide)], "CH1 rise <= 50 ns");
    assert!(b.rows[0].rises.is_empty() && (b.rows[0].step - 0.08).abs() < 1e-9 && b.exit() == 5, "{:?}", b.verdicts);
    // One clean edge and a clock have two values too.
    assert_eq!(one(&[("a.csv", &at_4ns(|i| if i > 600 { 5. } else { 0. }))], "CH1 rise <= 50 ns").1, Answer::Held);
    assert_eq!(one(&[("a.csv", &at_4ns(|i| if i % 100 > 50 { 3.28 } else { 0. }))], "CH1 rise <= 50 ns").1, Answer::Held);
}

#[test]
fn a_flat_line_says_that_nobody_knows_its_step() {
    let flat = at_4ns(|_| 3.32);
    assert!(why(&[("a.csv", &flat)], "CH1 mean <= 3.34 V").contains("only one value"));
    assert_eq!(one(&[("a.csv", &flat)], "CH1 mean 3.1..3.5 V").1, Answer::Held, "with room enough it is clear");
    assert_eq!(one(&[("a.csv", &flat)], "accuracy 0.5 %\nCH1 mean <= 3.34 V").1, Answer::Held, "0.5 % of 3.32 V is 17 mV, and somebody said so");
    // The volts of a division say it as well.
    let t = flat.replace("Time (s)", "Vertical Scale,1.0\nVertical Offset,0.0\nTime (s)");
    assert!(why(&[("a.csv", &t)], "CH1 mean <= 3.34 V").contains("One step is 40.0 mV"));
}

/// One reset edge: 0 V, 3.28 and 3.32 V. "The file has steps of 3.28 V" stood there, and no edge.
#[test]
fn a_clean_edge_has_the_step_of_its_flat_parts() {
    let t = at_4ns(|i| if i < 600 { 0. } else if i % 5 == 0 { 3.28 } else { 3.32 });
    let b = held(&[("a.csv", &t)], "CH1 highest <= 3.6 V\nCH1 rise <= 10 us");
    assert!((b.rows[0].step - 0.04).abs() < 1e-9, "{}", b.rows[0].step);
    assert_eq!(b.exit(), 0, "{:?}", b.verdicts);
    // At 5 V/div the two levels are clean, and one sample lies on the edge.
    let b = held(&[("a.csv", &at_4ns(|i| match i { 0..=599 => 0., 600 => 4.4, _ => 5. }))], "CH1 highest <= 5.5 V\nCH1 rise <= 10 us\nCH1 lowest >= -0.3 V");
    assert_eq!((b.rows[0].step, b.exit()), (0., 0), "{:?}", b.verdicts);
}

#[test]
fn a_column_that_counts_samples_is_no_time() {
    let clock = |head: &str, by: usize| (0..1000).fold(format!("{head},CH1 (V)\n"), |a, i| a + &format!("{},{}\n", i * by, if i % 250 < 125 { 0. } else { 3.3 }));
    for head in ["Sample", "Index", "Point", "n", ""] {
        assert!(why(&[("a.csv", &clock(head, 1))], "CH1 frequency <= 2 MHz").contains("no sample interval"), "{head}");
    }
    // An X that does not count is a time, as older Rigol scopes write it. It gives no unit, so what is measured of the
    // voltage stands, and a limit of time is not held against seconds that were a guess (audit A14).
    let x = clock("X", 1).replace(",0\n", ".5,0\n").replace(",3.3\n", ".5,3.3\n");
    assert_eq!(one(&[("a.csv", &x)], "CH1 highest <= 3.6 V").1, Answer::Held);
    assert!(why(&[("a.csv", &x)], "CH1 period 249..251 s").contains("no time unit"));
}

/// 5.08 V on the edge of the screen is at least 5.08 V, and that is over 3.6 V.
#[test]
fn what_was_seen_beyond_a_limit_is_crossed_also_at_the_end_of_the_screen() {
    let rail = |i: usize| if (900..950).contains(&i) { 5.08 } else { 3.28 + 0.04 * (i % 2) as f64 };
    let tek = curve("Vertical Units,V\nVertical Scale,1.0\nVertical Offset,0.0\nTime (s),CH1\n", 2000, rail);
    let b = held(&[("a.csv", &tek)], "CH1 highest <= 3.6 V\nCH1 peak to peak <= 1 V\nCH1 highest <= 5.5 V\nCH1 highest >= 4 V\nCH1 mean <= 3 V");
    let said: Vec<&str> = b.verdicts.iter().map(|v| v.answer.word()).collect();
    assert_eq!(said, ["FAIL", "FAIL", "Not checked", "Not checked", "Not checked"]);
    assert_eq!((b.verdicts[0].found.as_str(), b.exit()), ("at least 5.08 V", 3));
    let key = (0..100).fold("x-axis,1\nsecond,Volt\n".to_string(), |a, i| a + &format!("{:e},{}\n", f64::from(i) * 1e-6, match i { 50..=60 => "+9.9E+37".into(), 49 => "4.4".to_string(), _ => format!("{:.2}", 3.28 + 0.04 * f64::from(i % 2)) }));
    assert_eq!(held(&[("a.csv", &key)], "CH1 highest <= 3.6 V").exit(), 3);
    assert_eq!(held(&[("a.csv", &key)], "CH1 highest <= 5 V").exit(), 5);
    let cut = format!("Record Length,9000\n{tek}");
    assert_eq!(held(&[("a.csv", &cut)], "CH1 highest <= 3.6 V").exit(), 3);
}

/// A DHO800 as one was posted (EEVblog, "Hacking the Rigol DHO800/900 Scope", reply 3705): the time is only in the head.
#[test]
fn a_time_that_stands_only_in_the_head_is_read() {
    let one_ch = (0..500).fold("CH1V,t0 =-5.000000e-04, tInc = 2.000000e-06,\n".to_string(), |a, i| a + &format!("{:e},,\n", if i % 100 < 50 { 0.0046 } else { 3.3 }));
    let b = held(&[("a.csv", &one_ch)], "CH1 frequency 4.9..5.1 kHz\nCH1 highest <= 3.6 V");
    assert_eq!((b.exit(), b.files[0].time[0]), (0, -5e-4), "{:?} {:?}", b.files[0].refused, b.verdicts);
    let two = (0..500).fold("CH1V,CH2V,t0 =-5.0e-04, tInc = 2.0e-06,\n".to_string(), |a, i| a + &format!("{:e},{:e},,\n", if i % 100 < 50 { 0.0046 } else { 3.3 }, 1.2 + f64::from(i % 3) * 0.01));
    let b = held(&[("a.csv", &two)], "CH1 frequency 4.9..5.1 kHz\nCH2 highest <= 1.5 V");
    assert_eq!((b.exit(), b.rows.len()), (0, 2), "{:?} {:?}", b.files[0].refused, b.verdicts);
}

#[test]
fn a_file_without_the_channel_says_how_to_ask_only_some() {
    let (one, two) = (square("V", 1.), square("V", 1.).replace("CH 1", "CH 2"));
    let b = held(&[("board1_CH1.csv", &one), ("board1_CH2.csv", &two)], "CH1 highest <= 4 V");
    assert!(b.verdicts[1].answer.why().contains("*CH1*.csv: CH1 max"), "{:?}", b.verdicts);
    assert_eq!(held(&[("board1_CH1.csv", &one), ("board1_CH2.csv", &two)], "*CH1*.csv: CH1 highest <= 4 V").exit(), 0);
}

/// rigol-DS2072A-1.csv: "shorter than 5.00 µs" against "at most 5.00 µs" was not checked, by the last bit of a sum.
#[test]
fn an_edge_that_is_shorter_than_its_limit_is_held_at_the_limit_itself() {
    let t = (0..1400).fold("Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:.7},{:.2}\n", -3.5e-3 + f64::from(i) * 5e-6, if i % 200 < 100 { 0. } else { 3. + 0.04 * f64::from(i % 3) }));
    assert_eq!(one(&[("a.csv", &t)], "CH1 rise <= 5 us").1, Answer::Held);
}

/// "Mean 3.60 V, at most 3.60 V, Crossed" stood on a page.
#[test]
fn a_value_is_written_so_that_it_differs_from_its_limit() {
    let t = curve("Time (s),CH1 (V)\n", 3000, |i| 3.6035 + 0.000001 * (i % 2000) as f64);
    let b = held(&[("a.csv", &t)], "CH1 mean <= 3.6 V\nCH1 mean <= 4 V");
    let found: Vec<&str> = b.verdicts.iter().map(|v| v.found.as_str()).collect();
    assert_eq!(found, ["3.604 V", "3.60 V"]);
}

#[test]
fn a_folder_of_folders_is_refused_with_their_names() {
    let good = square("V", 1.);
    let f = Folder::new("tds", &[("ALL0001/F0001CH1.CSV", &good), ("ALL0002/F0002CH1.CSV", &good)]);
    let e = bench(&f.0, limits("CH1 highest <= 4 V").unwrap()).unwrap_err();
    assert!(e.contains("ALL0001 (1), ALL0002 (1)") && e.contains("each by itself"), "{e}");
}

/// 14.4 V and 13.6 V are two codes of one converter. What a straight line between them passes was never measured.
#[test]
fn a_level_is_a_value_that_the_scope_measured() {
    let mut t = String::from("Time,CH4\ns,V\n");
    for k in 0..4000 {
        let v = if (k / 500) % 2 == 0 { -15.2 } else if k % 17 < 9 { 14.4 } else { 13.6 };
        t += &format!("{:e},{v}\n", k as f64 * 1e-6);
    }
    let b = held(&[("a.csv", &t)], "CH4 high level <= 20 V\nCH4 low level >= -20 V");
    let found: Vec<f64> = b.verdicts.iter().filter_map(|v| v.value).collect();
    assert!(found.len() == 2 && (found[0] - 14.4).abs() < 1e-9 && (found[1] + 15.2).abs() < 1e-9, "{found:?}");
}

#[test]
fn the_first_line_says_the_worst_and_the_second_what_the_doubt_is_made_of() {
    let (good, high) = (square("V", 1.), square("V", 3.));
    let b = held(&[("a.csv", &good), ("b.csv", &high)], "CH1 highest <= 5 V\nCH2 highest <= 5 V");
    let (first, second) = bench_out::line(&b, false);
    assert!(first.contains("failed") && first.contains("b.csv") && !first.contains("read"), "{first}");
    let count = |w: &str| second.split(w).next().unwrap().rsplit(' ').find_map(|x| x.parse::<usize>().ok()).unwrap();
    assert_eq!(count(" passed") + count(" failed") + count(" not checked"), b.verdicts.len(), "{second}");
    assert!(second.contains("accuracy not included"), "{second}");
    let b = held(&[("a.csv", &good)], "CH1 highest <= 5 V\naccuracy 3 %");
    assert!(bench_out::line(&b, false).1.contains("ADC steps and 3 % scope"), "{:?}", bench_out::line(&b, false));
    // Limits that cannot be read: nothing was held, and it never says that there are none.
    let b = held(&[("a.csv", &good)], "");
    assert!(bench_out::line(&b, true).0.starts_with("Nothing checked") && !bench_out::line(&b, true).0.contains("No limits"));
}

/// In a window a line is half written most of the time.
#[test]
fn a_limit_with_a_mistake_leaves_the_others_checked_but_a_line_that_changes_them_does_not() {
    use voltage::bench::limits_so_far;
    let (ask, bad) = limits_so_far("# Title\nCH1 highest <= 4 V\nCH1 freqency 0.95..1.05 kHz\n\nCH2 highest <= 4 parsec").unwrap();
    assert_eq!((ask.limits.all.len(), bad.iter().map(|b| b.0).collect::<Vec<_>>()), (1, vec![3, 5]), "{bad:?}");
    assert!(bad.iter().all(|b| !b.1.starts_with("line")), "{bad:?}");
    // Without its accuracy a value too close to call would pass.
    for line in ["accuracy 3", "acuracy 3 %", "CH1 unit parsec", "CH1 highest"] {
        let e = limits_so_far(&format!("CH1 highest <= 4 V\n{line}")).unwrap_err();
        assert!(e.contains("line 2") && !e.contains("line 1"), "{line}: {e}");
    }
    assert_eq!(limits_so_far("CH1 highest <= 4 V\naccuracy 3 %").unwrap(), (limits("CH1 highest <= 4 V\naccuracy 3 %").unwrap(), vec![]));
    let mut b = held(&[("a.csv", &square("V", 1.))], "CH1 highest <= 4 V");
    b.unread = vec![4];
    let (first, _) = bench_out::line(&b, false);
    assert!(first.contains("1 limit not read (line 4)") && !first.contains("All") && b.exit() == 5, "{first}");
}

#[test]
fn the_example_captures_have_one_failure_and_say_that_they_are_made_up() {
    let place = std::env::temp_dir().join(format!("voltage-captures-sample-{}", std::process::id()));
    std::fs::create_dir_all(&place).unwrap();
    let f = voltage::captures_sample::put(&place).unwrap();
    let b = bench(&f, limits(&voltage::bench::read_limits(&f).unwrap()).unwrap()).unwrap();
    assert!((1..=4).all(|n| std::fs::read_to_string(f.join(format!("board-{n}.csv"))).unwrap().starts_with("Made up")));
    assert_eq!((b.verdicts.len(), b.crossed(), b.open(), b.refused(), b.twins()), (12, 1, 0, 0, 0), "{}", bench_out::words(&b));
    assert!(bench_out::line(&b, false).0.contains("board-3.csv CH1 max"), "{:?}", bench_out::line(&b, false));
    // What somebody did with it stays when it is asked for again.
    std::fs::write(f.join("limits.txt"), "CH1 max <= 9 V").unwrap();
    assert_eq!(voltage::captures_sample::put(&place).unwrap(), f);
    assert_eq!(std::fs::read_to_string(f.join("limits.txt")).unwrap(), "CH1 max <= 9 V");
    // A file that is gone is written again, and the changed one still stays. Without board 3 the card showed no failure.
    std::fs::remove_file(f.join("board-3.csv")).unwrap();
    voltage::captures_sample::put(&place).unwrap();
    assert_eq!(std::fs::read_to_string(f.join("board-3.csv")).unwrap(), voltage::captures_sample::capture(3));
    assert_eq!(std::fs::read_to_string(f.join("limits.txt")).unwrap(), "CH1 max <= 9 V");
    // The same when only the empty folder is left.
    for file in std::fs::read_dir(&f).unwrap().flatten() {
        std::fs::remove_file(file.path()).unwrap();
    }
    voltage::captures_sample::put(&place).unwrap();
    let b = bench(&f, limits(&voltage::bench::read_limits(&f).unwrap()).unwrap()).unwrap();
    assert_eq!((b.verdicts.len(), b.crossed()), (12, 1), "{}", bench_out::words(&b));
    std::fs::remove_dir_all(&place).unwrap();
}

/// Audit A8: CH1 within 3.6 V, CH2 mostly blank or over range. Two columns, one limit for every channel.
fn two_columns(second: impl Fn(usize) -> String) -> String {
    (0..100).fold("Time (s),CH1 (V),CH2 (V)\n".into(), |a, i| a + &format!("{:e},{},{}\n", f64::from(i as u32) * 1e-5, if i % 20 < 10 { 0.1 } else { 3.2 }, second(i)))
}

/// A channel that is mostly blank or beyond the screen was dropped by the reader, so `*` held only the other one, and the
/// folder passed with exit 0. Whatever cannot be read from a channel is Not checked, with the reason.
#[test]
fn a_channel_that_is_mostly_beyond_the_screen_is_not_checked_and_not_passed() {
    let text = two_columns(|i| if i < 3 { "1.0".into() } else { "\u{221e}".into() });
    let b = held(&[("a.csv", text.as_str())], "* highest <= 3.6 V");
    let open: Vec<_> = b.verdicts.iter().filter(|v| matches!(v.answer, Answer::NotChecked(_))).collect();
    assert_eq!(b.verdicts.len(), 2, "one verdict for each channel: {:?}", b.verdicts);
    assert_eq!(open.len(), 1, "{:?}", b.verdicts);
    assert!(matches!(&open[0].answer, Answer::NotChecked(w) if w.contains("no number")), "{:?}", open[0].answer);
    assert_eq!(b.exit(), 5, "not all passed");
}

/// A spare column with a name and no number in the whole file (CH3 on a two-channel capture) is no channel to hold a limit
/// against, but it is not passed over either: a limit for every channel lists it by name as empty and Not checked (so the
/// answer is 5, not 0), and what the other channel gives still stands.
#[test]
fn a_named_column_with_no_number_at_all_is_listed_as_empty_and_not_checked_under_a_star_limit() {
    let text = (0..100).fold("Time (s),CH1 (V),CH3 (V)\n".to_string(), |a, i| a + &format!("{:e},{},\n", f64::from(i as u32) * 1e-5, if i % 20 < 10 { 0.1 } else { 3.2 }));
    let b = held(&[("a.csv", text.as_str())], "* highest <= 3.6 V");
    assert_eq!(b.verdicts.len(), 2, "{:?}", b.verdicts);
    assert!(matches!(b.verdicts[0].answer, Answer::Held), "{:?}", b.verdicts);
    assert!(matches!(&b.verdicts[1].answer, Answer::NotChecked(w) if w.contains("CH3") && w.contains("empty") && w.contains("To check only some channels, name them in the limit instead of *.")), "{:?}", b.verdicts);
    // The same words stand on the page and in the command line, since both print the answer as it is.
    assert!(bench_out::words(&b).contains("To check only some channels, name them in the limit instead of *."));
    assert!(quarter_report::page::page(&bench_out::report(&b, "")).contains("To check only some channels, name them in the limit instead of *."));
    assert!(b.files[0].notes.iter().any(|n| n.contains("CH3") && n.contains("empty, not checked")), "{:?}", b.files[0].notes);
    assert_eq!(b.exit(), 5);
}

/// Not blank is not empty: a column that is beyond the screen in every row (text, no number) was measured and found out of
/// range, so it is Not checked and does not pass.
#[test]
fn a_column_that_is_beyond_the_screen_in_every_row_is_not_checked_and_not_called_empty() {
    let text = two_columns(|_| "\u{221e}".into());
    let b = held(&[("a.csv", text.as_str())], "* highest <= 3.6 V");
    assert_eq!(b.verdicts.len(), 2, "{:?}", b.verdicts);
    assert!(b.verdicts.iter().any(|v| matches!(v.answer, Answer::NotChecked(_))));
    assert_eq!(b.exit(), 5);
}

/// A level of a few picovolts on a 5 V step: the page says 0, and the JSON keeps what was worked out, which is what a
/// second program holds (tools/check/bench.py).
#[test]
fn a_tiny_level_reads_zero_on_the_page_and_stays_raw_in_the_json() {
    let csv = (0..500).map(|i| format!("{:e},{}\n", f64::from(i) * 1e-5, if i < 250 { 1.25e-12 } else { 5. })).fold("Time (s),CH 1 (V)\n".to_string(), |a, l| a + &l);
    let b = held(&[("tiny.csv", &csv)], "* max <= 6 V\n");
    let low = bench_out::json(&b)["channels"][0]["measured"]["low_level"].as_f64().unwrap();
    assert!((low - 1.25e-12).abs() < 1e-14, "{low}");
    let page = bench_out::facts(&b, 0).into_iter().find(|f| f.0 == "Low level").unwrap().1;
    assert!(page.starts_with("0 ") || page == "0", "{page}");
    let cell = format!("{:?}", bench_out::measurements(&b).rows[0]);
    assert!(cell.contains("1.25"), "the workbook cell keeps the number: {cell}");
}

/// A limit that names the empty column says that it is empty, and not that the file has other channels.
#[test]
fn a_named_limit_on_an_empty_column_says_that_it_is_empty() {
    let text = (0..100).fold("Time (s),CH1 (V),CH3 (V)\n".to_string(), |a, i| a + &format!("{:e},0.5,\n", f64::from(i as u32) * 1e-5));
    let b = held(&[("a.csv", text.as_str())], "CH3 highest <= 3.6 V");
    assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("CH3 is empty in this file, not checked") && !w.contains("This file has")), "{:?}", b.verdicts);
    assert_eq!(b.exit(), 5);
}

/// One stray number does not make a column empty: it is a channel, and it is Not checked.
#[test]
fn one_stray_number_in_a_blank_column_is_a_channel_that_is_not_checked() {
    let text = two_columns(|i| if i == 50 { "1.0".into() } else { String::new() });
    let b = held(&[("a.csv", text.as_str())], "* highest <= 3.6 V");
    assert_eq!(b.verdicts.len(), 2, "{:?}", b.verdicts);
    assert!(b.verdicts.iter().any(|v| matches!(v.answer, Answer::NotChecked(_))), "{:?}", b.verdicts);
    assert_eq!(b.exit(), 5);
}

/// A file with a time and only empty columns is refused, and the refusal still names them.
#[test]
fn a_file_with_only_empty_columns_is_refused_and_names_them() {
    // The unnamed column has a number in two rows: it is taken for metadata, so nothing is left but the empty CH3.
    let text = (0..100).fold("Time (s),,CH3 (V)\n".to_string(), |a, i| a + &format!("{:e},{},\n", f64::from(i as u32) * 1e-5, if i < 2 { "1" } else { "" }));
    let b = held(&[("a.csv", text.as_str())], "* highest <= 3.6 V");
    let why = b.files[0].refused.clone().unwrap_or_default();
    assert!(why.contains("CH3") && why.contains("empty, not checked"), "{why:?} {:?}", b.files[0].notes);
}

/// Not checked is never a pass: a channel with no values cannot make a limit pass, and it is never left out of the answer
/// without a word. The whole file answers Not checked (exit 5), however many other channels held.
#[test]
fn a_blank_channel_is_never_a_pass() {
    let rows = |c3: &str| (0..100).fold("Time (s),CH1 (V),CH3 (V)\n".to_string(), |a, i| a + &format!("{:e},0.5,{c3}\n", f64::from(i as u32) * 1e-5));
    // Every cell of CH3 is blank, and the limit is for every channel.
    let b = held(&[("a.csv", rows("").as_str())], "* highest <= 3.6 V");
    assert_ne!(b.exit(), 0, "{:?} {:?}", b.verdicts, b.files[0].notes);
    let said = format!("{:?} {:?}", b.verdicts, b.files[0].notes);
    assert!(said.contains("CH3"), "the blank channel is named: {said}");
    // Named by the limit: Not checked.
    let b = held(&[("a.csv", rows("").as_str())], "CH3 highest <= 3.6 V");
    assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(_)), "{:?}", b.verdicts);
    // A file with a time and no samples at all is not read, and says so.
    let b = held(&[("a.csv", "Time (s),CH1 (V)\n")], "* highest <= 3.6 V");
    assert_ne!(b.exit(), 0, "{:?}", b.verdicts);
    assert!(b.verdicts.iter().all(|v| !matches!(v.answer, Answer::Held)), "{:?}", b.verdicts);
}

/// A capture a scope saved as `run2.txt` was listed as "not used" while the folder read as all checked. It is Not checked,
/// and named in the not-read lines; a picture is still only listed.
#[test]
fn a_capture_that_is_not_named_csv_is_not_passed_in_silence() {
    let good = square("V", 1.);
    let b = held(&[("a.csv", &good), ("run2.txt", &good), ("shot.png", "x")], "CH1 highest <= 9 V");
    assert_eq!(b.exit(), 5, "{:?}", b.verdicts);
    assert_eq!(b.unnamed(), ["run2.txt"]);
    assert!(voltage::bench_out::words(&b).contains("run2.txt: not named .csv"), "{}", voltage::bench_out::words(&b));
    // Only a notes file beside: nothing was left out. A picture is refused since the .isf step, so it is not "other" any more.
    let b = held(&[("a.csv", &good), ("README.txt", "x")], "CH1 highest <= 9 V");
    assert_eq!((b.exit(), b.unnamed().len()), (0, 0));
}

/// A capture with a 12 V rail and no 1.2 V rail: the limit of the 1.2 V rail is not held against it.
#[test]
fn a_limit_of_the_1_2_volt_rail_is_not_held_against_the_12_volt_rail() {
    let t = (0..100).fold("Time (s),VDD_12V (V)\n".to_string(), |a, i| a + &format!("{:e},12.0\n", f64::from(i) * 1e-5));
    let f = [("a.csv", t.as_str())];
    let (_, a) = one(&f, "VDD_1.2V min >= 1.14 V");
    assert!(matches!(&a, Answer::NotChecked(w) if w.starts_with("This file has VDD_12V, no VDD_1.2V.")), "{a:?}");
    assert_eq!(one(&f, "VDD_12V min >= 11.4 V").1, Answer::Held);
}

/// A sine of 4 V, 2000 samples of 1 us, and the same without those from 400 to 799 us.
fn whole_and_holed() -> (String, String) {
    let whole = curve("Time (s),CH1 (V)\n", 2000, |i| 0.04 * (100. * (i as f64 / 80.).sin()).round());
    let holed = whole.lines().enumerate().filter(|(i, _)| !(401..=800).contains(i)).map(|(_, l)| format!("{l}\n")).collect();
    (whole, holed)
}

/// Nobody knows what the channel did in the hole, so nothing over the whole time can pass. What was seen beyond its limit
/// has failed all the same.
#[test]
fn nothing_passes_over_a_hole_in_a_capture() {
    let (whole, holed) = whole_and_holed();
    for limit in ["mean <= 3 V", "mean -3..3 V", "RMS <= 5 V", "highest <= 6 V", "lowest >= -6 V", "peak to peak <= 12 V"] {
        assert_eq!(one(&[("a.csv", &whole)], &format!("CH1 {limit}")).1, Answer::Held, "{limit}");
        let said = why(&[("a.csv", &holed)], &format!("CH1 {limit}"));
        assert!(said.contains("There is no sample from 399 µs to 800 µs"), "{limit}: {said}");
    }
    let b = held(&[("a.csv", holed.as_str())], "CH1 mean <= 3 V");
    assert_eq!(b.exit(), 5);
    assert!(b.files[0].notes.iter().any(|n| n.contains("There is no sample from")), "{:?}", b.files[0].notes);
    assert_eq!(one(&[("a.csv", &holed)], "CH1 highest <= 1 V").1, Answer::Crossed);
    assert_eq!(one(&[("a.csv", &holed)], "CH1 lowest >= -1 V").1, Answer::Crossed);
}

/// A window into a capture has the holes of its own time, also one that began before it, and not those of another time.
#[test]
fn a_window_knows_the_holes_that_touch_it() {
    let (_, holed) = whole_and_holed();
    let b = held(&[("a.csv", holed.as_str())], "CH1 mean <= 3 V");
    for (from, to, hole) in [(1e-6, 390e-6, false), (100e-6, 900e-6, true), (600e-6, 1500e-6, true), (100e-6, 600e-6, true), (900e-6, 1900e-6, false)] {
        let mut w = b.window(0, from, to).unwrap();
        w.hold(limits("CH1 mean <= 3 V").unwrap());
        assert_eq!(matches!(w.verdicts[0].answer, Answer::NotChecked(_)), hole, "{from} to {to}: {:?}", w.verdicts);
    }
}

/// Three readings of 3.3 V, a second apart: what the rail did in those seconds is not in the file. A reading over the limit is over it.
#[test]
fn a_few_samples_inside_a_limit_are_no_pass() {
    let of = |n: usize| (0..n).fold("Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{i},{}\n", if i % 2 == 0 { 3.3 } else { 3.29 }));
    let few = one(&[("a.csv", &of(3))], "CH1 max <= 3.6 V").1;
    assert!(matches!(&few, Answer::NotChecked(w) if w.contains("3 samples, too few")), "{few:?}");
    assert_eq!(one(&[("a.csv", &of(3))], "CH1 max <= 3.0 V").1, Answer::Crossed);
    assert!(matches!(one(&[("a.csv", &of(15))], "CH1 max <= 3.6 V").1, Answer::NotChecked(_)));
    assert_eq!(one(&[("a.csv", &of(16))], "CH1 max <= 3.6 V").1, Answer::Held);
}

/// 1 kHz is a thousand times under 1 MHz. "1 mhz" was read as a thousandth of a hertz, and the clock passed.
#[test]
fn a_limit_in_small_mhz_is_refused_and_not_a_thousandth_of_a_hertz() {
    let e = limits("CH1 frequency >= 1 mhz\n").unwrap_err();
    assert!(e.contains("mhz") && e.contains("not recognized"), "{e}");
    let good = square("V", 1.);
    assert_eq!(one(&[("a.csv", &good)], "CH1 frequency >= 1 MHz").1, Answer::Crossed);
    assert_eq!(one(&[("a.csv", &good)], "CH1 frequency >= 0.9 kHz").1, Answer::Held);
}

/// A scope's own file that Voltage does not read is a capture that nobody judged. Beside a good table the folder read as all
/// passed with exit code 0. Now it is not read, with what to do about it, in the words, on the page and in the JSON alike.
#[test]
fn a_scope_file_that_is_not_read_is_never_passed_over() {
    let good = square("V", 1.);
    assert_eq!(held(&[("a.csv", &good)], "CH1 highest <= 9 V").exit(), 0);
    for name in ["b.trc", "B.TSS", "b.psdata", "b.tdms", "b.h5", "b.mat"] {
        let b = held(&[("a.csv", &good), (name, "x")], "CH1 highest <= 9 V");
        assert_eq!((b.exit(), b.refused(), b.crossed(), b.open()), (5, 1, 0, 0), "{name}");
        let page = bench_out::report(&b, "");
        assert_eq!(page.exit_code(), 5, "{name}");
        assert!(page.not_read.iter().any(|n| n.starts_with(name) && n.contains("save each waveform as .csv")), "{name}: {:?}", page.not_read);
        let words = bench_out::words(&b);
        assert!(words.contains(&format!("[not read]    {name}: ")) && !words.starts_with("All"), "{name}: {words}");
        let json = bench_out::json(&b);
        assert_eq!(json["exit_code"], 5, "{name}");
        assert!(json["files"][1]["not_read"].as_str().is_some_and(|w| w.contains("save each waveform as .csv")) || json["files"][0]["not_read"].as_str().is_some(), "{name}: {json}");
    }
    // Under another name, or under none, its first bytes say what it is.
    for head in ["\u{f}\u{f}:WFM#001 and the rest", "#9000000346WAVEDESC and the rest"] {
        let b = held(&[("a.csv", &good), ("tek0001", head)], "CH1 highest <= 9 V");
        assert_eq!((b.exit(), b.refused()), (5, 1), "{head}: {:?}", b.others);
    }
    // A folder with nothing else in it says so too, and a failure stays one.
    assert_eq!(held(&[("only.trc", "x")], "CH1 highest <= 9 V").exit(), 5);
    assert_eq!(held(&[("a.csv", &good), ("b.trc", "x")], "CH1 highest <= 1 V").exit(), 3);
    // One in a folder inside is no more judged than one beside the tables.
    let b = held(&[("a.csv", &good), ("old/b.trc", "x")], "CH1 highest <= 9 V");
    assert_eq!((b.exit(), b.refused()), (5, 1), "{:?}", b.others);
    // What is no capture does not count: a data sheet and a word that only ends like one.
    let b = held(&[("a.csv", &good), ("sheet.pdf", "x"), ("format", "x")], "CH1 highest <= 9 V");
    assert_eq!((b.exit(), b.others.len()), (0, 2), "{:?}", b.others);
}

/// Fifteen codes of the converter, `step` apart from `low` on, each as often as the others: the mean is `low` + 7 steps.
fn codes(low: f64, step: f64, many: usize) -> String {
    (0..3000).fold("Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:e},{:.3}\n", i as f64 * 1e-6, low + step * ((i * 7) % many) as f64))
}

/// Steps of 40 mV around 3.30 V, 3.58 V at most. Two steps and 1 % are 80 + 36 mV, more than the 100 mV to either limit. With
/// the offset named, half a step is left of the rounding: 20 + 36 + 10 mV. No sample is rounded by more than half a step,
/// so neither is their mean.
#[test]
fn a_mean_over_many_codes_is_judged_with_half_a_step_when_the_offset_is_given() {
    let t = codes(3.02, 0.04, 15);
    let f = [("a.csv", t.as_str())];
    assert!((held(&f, "CH1 mean <= 9 V").rows[0].step - 0.04).abs() < 1e-9);
    let (v, a) = one(&f, "accuracy 1 % + 10 mV\nCH1 mean 3.2..3.4 V");
    assert!((v.unwrap() - 3.3).abs() < 0.01 && a == Answer::Held, "{v:?} {a:?}");
    assert_eq!(one(&f, "accuracy 1 % + 10 mV\nCH1 RMS 3.2..3.4 V").1, Answer::Held);
    let d = held(&f, "accuracy 1 % + 10 mV\nCH1 mean 3.2..3.4 V").verdicts[0].doubt.unwrap();
    assert!((d - 0.0658).abs() < 1e-6, "20 + 35.8 + 10 mV: {d}");
    // Not without the offset, not for a single highest sample, and not over three codes only.
    assert!(why(&f, "accuracy 1 %\nCH1 mean 3.2..3.4 V").contains("Too close"));
    let d = held(&f, "accuracy 1 % + 10 mV\nCH1 max <= 9 V").verdicts[0].doubt.unwrap();
    assert!((d - 0.1258).abs() < 1e-6, "80 + 35.8 + 10 mV: {d}");
    let few = codes(3.26, 0.04, 3);
    assert!(why(&[("a.csv", few.as_str())], "accuracy 1 % + 10 mV\nCH1 mean 3.2..3.4 V").contains("1 % + 10.0 mV"));
    // An offset is in both ends of a peak to peak: 80 mV and 1 % of 3.58 V, and no 10 mV.
    let d = held(&f, "accuracy 1 % + 10 mV\nCH1 peak to peak <= 9 V").verdicts[0].doubt.unwrap();
    assert!((d - 0.1158).abs() < 1e-6, "{d}");
}

/// Steps of 10 mV, a mean of 3.37 V, 30 mV under its limit. The doubt is 5 + 34.4 + 5 mV, and four times that is under the
/// 200 mV between the limits, so the cap of UKAS LAB 48 example 13 holds and a typed `rule simple` may decide.
#[test]
fn the_simple_rule_is_typed_printed_and_only_used_under_its_cap() {
    let (inside, outside) = (codes(3.30, 0.01, 15), codes(3.34, 0.01, 15));
    let f = [("a.csv", inside.as_str())];
    let of = |rest: &str| held(&f, &format!("accuracy 1 % + 5 mV\n{rest}"));
    // Strict is the default, and typing it changes nothing.
    for b in [of("CH1 mean 3.2..3.4 V"), of("rule strict\nCH1 mean 3.2..3.4 V")] {
        assert_eq!((b.exit(), b.open()), (5, 1));
        assert!(bench_out::report(&b, "").how.iter().any(|h| h.starts_with("Decision rule: strict")));
        assert_eq!(bench_out::json(&b)["rule"], "strict");
    }
    let b = of("rule simple\nCH1 mean 3.2..3.4 V");
    assert_eq!((b.verdicts[0].answer.clone(), b.exit()), (Answer::Held, 0));
    assert!(b.verdicts[0].found.contains("up to 50 % risk"), "{}", b.verdicts[0].found);
    let r = bench_out::report(&b, "");
    assert!(r.settings.contains(&("Decision rule".to_string(), "simple".to_string())) && r.how.iter().any(|h| h.contains("LAB 48")), "{:?}", r.settings);
    assert!(bench_out::words(&b).contains("Decision rule: simple.") && bench_out::json(&b)["limits"][0]["inside_the_doubt"] == true);
    // 3.41 V is over 3.4 V: a fail, and just as unsure.
    let b = held(&[("a.csv", outside.as_str())], "rule simple\naccuracy 1 % + 5 mV\nCH1 mean 3.2..3.4 V");
    assert!(b.exit() == 3 && b.verdicts[0].found.contains("up to 50 % risk"), "{:?}", b.verdicts);
    // Too wide a doubt for the limits, a limit with one end, and no accuracy: still not checked, each with its reason.
    for (text, says) in [("rule simple\naccuracy 1 % + 5 mV\nCH1 mean 3.3..3.4 V", "not allowed here"), ("rule simple\naccuracy 1 % + 5 mV\nCH1 mean <= 3.4 V", "needs a range"), ("rule simple\nCH1 mean 3.2..3.38 V", "needs the accuracy")] {
        assert!(why(&f, text).contains(says), "{text}: {}", why(&f, text));
    }
    // Far from its limit nothing is said of a risk.
    assert!(!held(&f, "rule simple\naccuracy 1 % + 5 mV\nCH1 mean 3..4 V").verdicts[0].found.contains("risk"));
}

#[test]
fn the_accuracy_in_two_parts_and_the_rule_are_read_or_refused() {
    let l = limits("accuracy 1.5 % + 10 mV\nCH1 max <= 3 V").unwrap();
    assert_eq!((l.accuracy, l.offset, l.rule), (0.015, Some((0.01, "V")), voltage::bench::Rule::Strict));
    assert_eq!(limits("accuracy 2 % + 0.1 A\nCH1 max <= 3 V").unwrap().offset, Some((0.1, "A")));
    for bad in ["accuracy 1.5 % + 10", "accuracy 1.5 % + 10 ms", "accuracy 1.5 % + -10 mV", "accuracy 0 % + 10 mV", "accuracy 10 mV", "accuracy 1.5 % +", "rule simpel", "rule"] {
        assert!(limits(&format!("CH1 max <= 3 V\n{bad}")).unwrap_err().contains("line 2"), "{bad}");
        assert!(voltage::bench::limits_so_far(&format!("CH1 max <= 3 V\n{bad}")).is_err(), "{bad}: nothing is held without it");
    }
}

/// The step response of (s^2 + 5s + 5) / (s^4 + 1.65 s^3 + 5 s^2 + 6.5 s + 2), 60 s in steps of 10 ms. Published for it are a
/// peak of 2.6873 at 8.0530 s, and that it stays within 2 % of its final value, 2.5, from 27.9762 s on:
/// https://www.mathworks.com/help/control/ref/dynamicsystem.stepinfo.html
fn settling() -> String {
    let slope = |x: [f64; 4]| [x[1], x[2], x[3], 1. - 2. * x[0] - 6.5 * x[1] - 5. * x[2] - 1.65 * x[3]];
    let add = |x: [f64; 4], k: [f64; 4], h: f64| [x[0] + h * k[0], x[1] + h * k[1], x[2] + h * k[2], x[3] + h * k[3]];
    let (mut x, h) = ([0f64; 4], 0.01);
    let mut text = "Time (s),CH1 (V)\n".to_string();
    for i in 0..=6000 {
        text += &format!("{:.2},{:.6}\n", f64::from(i) * h, 5. * x[0] + 5. * x[1] + x[2]);
        let a = slope(x);
        let b = slope(add(x, a, h / 2.));
        let c = slope(add(x, b, h / 2.));
        let d = slope(add(x, c, h));
        for n in 0..4 {
            x[n] += h / 6. * (a[n] + 2. * b[n] + 2. * c[n] + d[n]);
        }
    }
    text
}

#[test]
fn a_limit_for_a_part_of_the_time_leaves_out_the_rest() {
    let t = settling();
    let f = [("a.csv", t.as_str())];
    // The whole of it goes over 2.55 V, as published: 2.6873 on their coarser grid of times, 2.6878 at 8.08 s here.
    let (v, a) = one(&f, "CH1 max <= 2.55 V");
    assert!((v.unwrap() - 2.6873).abs() < 0.001 && a == Answer::Crossed, "{v:?}");
    assert_eq!(one(&f, "CH1 max <= 2.55 V from 0 s to 20 s").1, Answer::Crossed);
    // Settled to 2 % at 27.9762 s: from 28 s on it is within 2.45 to 2.55 V, and from 27.9 s on it is not.
    for text in ["CH1 max <= 2.55 V from 28 s to 60 s", "CH1 min >= 2.45 V from 28 s to 60 s", "CH1 max <= 2.55 V FROM 28 s TO 60 s [SET-1]"] {
        assert_eq!(one(&f, text).1, Answer::Held, "{text}");
    }
    let (v, a) = one(&f, "CH1 min >= 2.45 V from 27.9 s to 60 s");
    assert!((v.unwrap() - 2.446685).abs() < 1e-5 && a == Answer::Crossed, "{v:?}");
    let b = held(&f, "CH1 max <= 2.55 V from 28 s to 60 s [SET-1]");
    assert_eq!(b.exit(), 0);
    assert_eq!(bench_out::report(&b, "").verdicts[0].what, "Max from 28 s to 60 s (SET-1)");
    assert!(bench_out::words(&b).contains("from 28 s to 60 s"));
}

#[test]
fn a_time_with_no_or_few_samples_or_beyond_the_capture_is_not_checked() {
    let t = settling();
    let f = [("a.csv", t.as_str())];
    assert!(why(&f, "CH1 max <= 2.55 V from 28 s to 70 s").contains("goes from"));
    assert!(why(&f, "CH1 max <= 2.55 V from 70 s to 80 s").contains("no sample"));
    assert!(why(&f, "CH1 max <= 2.55 V from 40.001 s to 40.009 s").contains("no sample"));
    assert!(why(&f, "CH1 max <= 2.55 V from 40 s to 40.05 s").contains("Only 6 samples"));
    // What was seen beyond the limit fails, also where the capture ends too early.
    let b = held(&f, "CH1 max <= 2.55 V from 5 s to 70 s");
    assert!(b.exit() == 3 && b.verdicts[0].found.contains("at least"), "{:?}", b.verdicts);
    // A hole in that time, and none in it.
    let hole: String = t.lines().filter(|l| !(l.starts_with("35.") || l.starts_with("36."))).map(|l| format!("{l}\n")).collect();
    assert!(!why(&[("a.csv", hole.as_str())], "CH1 max <= 2.55 V from 28 s to 60 s").is_empty());
    assert_eq!(one(&[("a.csv", hole.as_str())], "CH1 max <= 2.55 V from 40 s to 60 s").1, Answer::Held);
    // A time without a unit is a guess, and a line that cannot be read refuses the list.
    assert!(why(&[("a.csv", t.replace("Time (s)", "Time").as_str())], "CH1 max <= 2.55 V from 28 s to 60 s").contains("unit"));
    for bad in ["CH1 max <= 3 V from 5 ms to 20 us", "CH1 max <= 3 V from 5 ms", "CH1 max <= 3 V from 5 to 20", "CH1 max <= 3 V from 1 V to 2 V"] {
        assert!(limits(bad).unwrap_err().contains("line 1"), "{bad}");
    }
}

/// 0 V, and 5 V from 200 us on: two values, so nobody knows the step. The scope measured the quiet part on the range of the 5 V,
/// so 2 % of that is its doubt, 0.1 V, and not 2 % of the 0 V in that time.
#[test]
fn a_quiet_part_beside_a_high_one_keeps_the_doubt_of_the_whole_range() {
    let t = curve("Time (s),CH1 (V)\n", 400, |i| if i < 200 { 0. } else { 5. });
    let f = [("a.csv", t.as_str())];
    assert!(why(&f, "CH1 max <= 0.05 V from 10 us to 150 us").contains("2 %"));
    assert_eq!(one(&f, "CH1 max <= 0.2 V from 10 us to 150 us").1, Answer::Held);
    // The other way to say it is refused with the way that works, and not taken for two channels.
    assert!(limits("CH1 max <= 3 V after 20 us").unwrap_err().contains("from 20 us to 5 ms"));
}

/// Two gates of a bridge, one sample a nanosecond, one cycle of 2 us for each of `gaps`. CH6 begins to fall 500 ns into its
/// cycle and CH5 begins to rise `gap` later. Both go 0.1 V in a nanosecond between 0 and 3.3 V: CH6 is at 2.0 V after 13 ns
/// and CH5 after 20 ns, so the time between them at 2.0 V is `gap` + 7 ns. CH5 falls at 1200 ns and CH6 rises at 1600 ns.
fn bridge(gaps: &[i32]) -> String {
    let ramp = |n: i32| (0.1 * f64::from(n)).clamp(0., 3.3);
    let mut text = "Time (s),CH5 (V),CH6 (V)\n".to_string();
    for (k, gap) in gaps.iter().enumerate() {
        for n in 0..2000 {
            let (five, six) = (ramp(n - 500 - gap).min(ramp(1233 - n)), ramp(533 - n).max(ramp(n - 1600)));
            text += &format!("{:e},{five:.1},{six:.1}\n", (k as f64 * 2000. + f64::from(n)) * 1e-9);
        }
    }
    text
}

const DEAD: &str = "time from CH6 falling through 2.0 V to CH5 rising through 2.0 V >= 200 ns [DT-1]";

#[test]
fn the_time_between_two_edges_is_the_worst_of_all_pairs() {
    let t = bridge(&[300, 153, 280]);
    let b = held(&[("a.csv", t.as_str())], DEAD);
    let v = &b.verdicts[0];
    // 153 + 7 ns in the second cycle, whose CH5 is at 2.0 V at 2000 + 500 + 153 + 20 ns.
    assert!((v.value.unwrap() - 160e-9).abs() < 1e-12 && v.answer == Answer::Crossed && b.exit() == 3, "{v:?}");
    assert_eq!(v.found, "160 ns, shortest of 3, at 2.673 µs");
    // One step is 0.1 V, and two of them are 2 ns on each edge, with 1 ns for the samples.
    assert!((v.doubt.unwrap() - 5e-9).abs() < 1e-12, "{:?}", v.doubt);
    let what = &bench_out::report(&b, "").verdicts[0].what;
    assert_eq!(what, "Time from CH6 falling through 2.0 V to CH5 rising through 2.0 V (DT-1)");
    assert!(bench_out::words(&b).contains("time from CH6 falling through 2.0 V"));
    // All of them long enough, and one within 5 ns of the limit.
    let t = bridge(&[300, 213, 280]);
    assert_eq!(one(&[("a.csv", t.as_str())], DEAD).1, Answer::Held);
    let t = bridge(&[300, 196, 280]);
    assert!(why(&[("a.csv", t.as_str())], DEAD).contains("Too close"));
    // The other half of the bridge: 1600 + 20 - 1200 - 13 ns.
    let (v, a) = one(&[("a.csv", t.as_str())], "a.csv: time from CH5 falling through 2.0 V to CH6 rising through 2.0 V 300..500 ns");
    assert!((v.unwrap() - 407e-9).abs() < 1e-12 && a == Answer::Held, "{v:?} {a:?}");
    // The width of a pulse: CH5 is at 1 V 10 ns after it begins to rise and 23 ns after it begins to fall.
    let (v, a) = one(&[("a.csv", t.as_str())], "time from CH5 rising through 1 V to CH5 falling through 1 V <= 1 us");
    assert!((v.unwrap() - (1223. - 706.) * 1e-9).abs() < 1e-12 && a == Answer::Held, "{v:?} {a:?}");
}

#[test]
fn a_bridge_with_both_sides_on_fails_and_unclear_edges_never_pass() {
    // CH5 begins to rise 40 ns before CH6 begins to fall: -33 ns.
    let t = bridge(&[300, -40, 300]);
    let (v, a) = one(&[("a.csv", t.as_str())], DEAD);
    assert!((v.unwrap() + 33e-9).abs() < 1e-12 && a == Answer::Crossed, "{v:?} {a:?}");
    let t = bridge(&[-40]);
    assert_eq!(one(&[("a.csv", t.as_str())], DEAD).1, Answer::Crossed);
    let t = bridge(&[300, 300]);
    let f = [("a.csv", t.as_str())];
    // A level at the top of the curve is come to and not clearly passed; one above it is never reached.
    assert!(why(&f, "time from CH6 falling through 3.2 V to CH5 rising through 2.0 V >= 200 ns").contains("does not clearly pass"));
    assert!(why(&f, "time from CH6 falling through 5 V to CH5 rising through 2.0 V >= 200 ns").contains("No pair"));
    // CH5 comes 307 ns after CH6, and this line gives it 100 ns: seen, and too long.
    assert_eq!(one(&f, "time from CH6 falling through 2.0 V to CH5 rising through 2.0 V <= 100 ns").1, Answer::Crossed);
    // A bump on CH6 up to 2.0 V inside the pause may be an edge or none.
    let bump: String = t.lines().enumerate().map(|(i, l)| if i == 650 { l.rsplit_once(',').map_or(String::new(), |x| format!("{},2.0\n", x.0)) } else { format!("{l}\n") }).collect();
    assert!(why(&[("a.csv", bump.as_str())], DEAD).contains("does not clearly pass"));
    assert!(why(&f, "time from CH7 falling through 2.0 V to CH5 rising through 2.0 V >= 200 ns").contains("no CH7"));
    assert!(why(&f, "time from CH6 falling through 2.0 A to CH5 rising through 2.0 V >= 200 ns").contains("is in V"));
    assert!(why(&[("a.csv", t.replace("Time (s)", "Time").as_str())], DEAD).contains("unit"));
    for bad in ["time from CH6 falling through 2.0 V to CH5 rising through 2.0 V", "time from CH6 to CH5 >= 200 ns", "time from CH6 falling through 2 to CH5 rising through 2 >= 200 ns", "time from CH6 falling through 2.0 V to CH5 rising through 2.0 V >= 2 V"] {
        assert!(limits(bad).unwrap_err().contains("line 1"), "{bad}");
    }
}

/// CH5 is at 2.0 V 2 ns before CH6, which is within the 5 ns that these edges may be off. That is a pair 2 ns apart, and not
/// one with the edge of the next cycle, 1998 ns later.
#[test]
fn edges_that_come_together_are_one_pair_and_a_line_with_a_hash_is_none() {
    let t = bridge(&[-9, -9, -9]);
    let f = [("a.csv", t.as_str())];
    let (v, a) = one(&f, "time from CH6 falling through 2.0 V to CH5 rising through 2.0 V <= 20 ns");
    assert!((v.unwrap() + 2e-9).abs() < 1e-12 && a == Answer::Held, "{v:?} {a:?}");
    // As a dead time it is far too short.
    assert_eq!(one(&f, DEAD).1, Answer::Crossed);
    // Taken out with #, also with a file in front.
    assert_eq!(limits(&format!("# a.csv: {DEAD}\nCH5 max <= 4 V")).unwrap().limits.all.len(), 1);
}

/// Two channels as straight lines between corners at (ns, V), one sample each nanosecond up to `end`.
fn two(end: u32, five: &[(f64, f64)], six: &[(f64, f64)]) -> String {
    let at = |c: &[(f64, f64)], t: f64| match c.iter().position(|p| p.0 > t) {
        None => c[c.len() - 1].1,
        Some(0) => c[0].1,
        Some(i) => c[i - 1].1 + (c[i].1 - c[i - 1].1) * (t - c[i - 1].0) / (c[i].0 - c[i - 1].0),
    };
    (0..end).map(f64::from).fold("Time (s),CH5 (V),CH6 (V)\n".to_string(), |s, t| s + &format!("{:e},{:.2},{:.2}\n", t * 1e-9, at(five, t), at(six, t)))
}

/// Edges of 20 ns between 0 and 10 V: a fall is at 2 V after 16 ns and a rise after 4 ns. Steps of 0.5 V, so each edge may be
/// off by 2 ns, and a sample is 1 ns.
const FIVE: [(f64, f64); 5] = [(0., 10.), (500., 10.), (520., 0.), (1500., 0.), (1520., 10.)];
const SIX: [(f64, f64); 3] = [(0., 10.), (1000., 10.), (1020., 0.)];

/// The same limit as [`DEAD`], written as the dead time of a bridge.
const BRIDGE: &str = "dead time from CH6 falling through 2.0 V to CH5 rising through 2.0 V >= 200 ns [DT-1]";

/// CH5 and CH6 are both on up to 516 ns, where CH5 turns off. CH6 goes at 1016 ns and CH5 comes at 1504 ns: 488 ns, and that
/// alone passed.
#[test]
fn both_channels_on_from_the_start_of_the_capture_fail_a_dead_time() {
    let t = two(2000, &FIVE, &SIX);
    let f = [("a.csv", t.as_str())];
    let b = held(&f, BRIDGE);
    let v = &b.verdicts[0];
    assert!((v.value.unwrap() + 516e-9).abs() < 1e-12 && v.answer == Answer::Crossed && b.exit() == 3, "{v:?}");
    assert_eq!(v.found, "-516 ns, shortest of 2, at 0 s, where both channels are on");
    let r = bench_out::report(&b, "");
    assert_eq!(r.verdicts[0].what, "Dead time from CH6 falling through 2.0 V to CH5 rising through 2.0 V (DT-1)");
    assert!(bench_out::words(&b).contains(" dead time from CH6 falling through 2.0 V"));
    // With a limit for the longest time only the least is 0. A row that fails shows how far it is below that, and no room.
    let b = held(&f, "a.csv: dead time from CH6 falling through 2 V to CH5 rising through 2 V <= 600 ns");
    let v = &bench_out::report(&b, "").verdicts[0];
    assert!(v.answer == Answer::Crossed && b.exit() == 3 && v.least == Some(0.), "{v:?}");
    assert!((v.margin().unwrap().amount + 516e-9).abs() < 1e-12, "{v:?}");
    // A delay between the same edges has its answer, and says what it does not look at.
    let b = held(&f, DEAD);
    let v = &b.verdicts[0];
    assert!((v.value.unwrap() - 488e-9).abs() < 1e-12 && v.answer == Answer::Held && v.found.contains("both high at the start") && v.found.contains("write dead time from"), "{v:?}");
    // Gates that are on when they are low: the same curves upside down.
    let turned = |c: &[(f64, f64)]| c.iter().map(|p| (p.0, 10. - p.1)).collect::<Vec<_>>();
    let t = two(2000, &turned(&FIVE), &turned(&SIX));
    let (v, a) = one(&[("a.csv", t.as_str())], "dead time from CH6 rising through 8 V to CH5 falling through 8 V >= 200 ns");
    assert!((v.unwrap() + 516e-9).abs() < 1e-12 && a == Answer::Crossed, "{v:?} {a:?}");
    // The same capture with CH5 off at its start is a good one, and so is one that begins with CH5 on alone.
    let t = two(2000, &FIVE[2..], &SIX);
    let (v, a) = one(&[("a.csv", t.as_str())], BRIDGE);
    assert!((v.unwrap() - 488e-9).abs() < 1e-12 && a == Answer::Held, "{v:?} {a:?}");
    let t = two(2000, &FIVE, &[(0., 0.), (700., 0.), (720., 10.), (1000., 10.), (1020., 0.)]);
    assert_eq!(one(&[("a.csv", t.as_str())], BRIDGE).1, Answer::Held);
}

/// The first pair is 488 ns. Then CH6 comes back at 2004 ns with CH5 still on, and both stay on up to the last sample at 2499 ns.
#[test]
fn both_channels_on_at_the_end_of_the_capture_fail_a_dead_time() {
    let back = [&SIX[..], &[(2000., 0.), (2020., 10.)]].concat();
    let t = two(2500, &FIVE[2..], &back);
    let (v, a) = one(&[("a.csv", t.as_str())], BRIDGE);
    assert!((v.unwrap() + 495e-9).abs() < 1e-12 && a == Answer::Crossed, "{v:?} {a:?}");
    // The other way round: CH5 comes while CH6 is on, and none of them goes.
    let t = two(2500, &[&FIVE[2..], &[(1700., 10.), (1720., 0.), (2200., 0.), (2220., 10.)]].concat(), &back);
    let (v, a) = one(&[("a.csv", t.as_str())], BRIDGE);
    assert!((v.unwrap() + 295e-9).abs() < 1e-12 && a == Answer::Crossed, "{v:?} {a:?}");
    // CH5 goes 300 ns before CH6 comes back: a good file.
    let t = two(2500, &[&FIVE[2..], &[(1700., 10.), (1720., 0.)]].concat(), &back);
    assert_eq!(one(&[("a.csv", t.as_str())], BRIDGE).1, Answer::Held);
    // CH5 goes as CH6 comes, within the doubt of the two edges. That edge is not the one that the line asks for.
    let t = two(2500, &[&FIVE[2..], &[(1989., 10.), (2009., 0.)]].concat(), &back);
    assert_eq!(one(&[("a.csv", t.as_str())], BRIDGE).1, Answer::Held);
}

/// CH5 is at 2 V in the first sample, so whether it was on there is not in the file. It never passes. CH6 is on for longer than
/// that, and when CH5 is clearly on before CH6 goes, both are.
#[test]
fn a_capture_that_begins_in_the_middle_of_an_edge_never_passes() {
    // Going down, off for 1000 ns and on 488 ns after CH6.
    let down = [(0., 2.), (4., 0.), (1500., 0.), (1520., 10.)];
    let t = two(2000, &down, &SIX);
    assert!(why(&[("a.csv", t.as_str())], BRIDGE).contains("does not clearly pass"));
    // Going up, and off at 516 ns with CH6 still on: from 3 ns on, where it is clearly above 3 V.
    let up = [(0., 2.), (16., 10.), (500., 10.), (520., 0.), (1500., 0.), (1520., 10.)];
    let t = two(2000, &up, &SIX);
    let (v, a) = one(&[("a.csv", t.as_str())], BRIDGE);
    assert!((v.unwrap() + 513e-9).abs() < 1e-12 && a == Answer::Crossed, "{v:?} {a:?}");
}

/// A good inverter of 3.2 V, whose OUT follows IN by 12 ns. IN is CH6 and OUT is CH5. Both are high for these 12 ns after each
/// rise of IN, and that failed a line for its delay. An edge goes 0.2 V in each nanosecond, so the doubt is 5 ns as above.
#[test]
fn a_delay_says_nothing_of_both_channels_high() {
    const DELAY: &str = "time from CH6 falling through 1.6 V to CH5 rising through 1.6 V >= 5 ns";
    let edge = |at: f64, up: bool| if up { [(at - 8., 0.), (at + 8., 3.2)] } else { [(at - 8., 3.2), (at + 8., 0.)] };
    let line = |start: f64, first_up: bool, at: &[f64]| std::iter::once((0., start)).chain(at.iter().enumerate().flat_map(|(i, t)| edge(*t, first_up == (i % 2 == 0)))).collect::<Vec<_>>();
    let t = two(800, &line(3.2, false, &[112., 512.]), &line(0., true, &[100., 500.]));
    let b = held(&[("a.csv", t.as_str())], DELAY);
    let v = &b.verdicts[0];
    assert!((v.value.unwrap() - 12e-9).abs() < 1e-12 && v.answer == Answer::Held && b.exit() == 0 && !v.found.contains("both"), "{v:?}");
    // It is held all the same: 12 ns are not 20.
    assert_eq!(one(&[("a.csv", t.as_str())], &DELAY.replace(">= 5", ">= 20")).1, Answer::Crossed);
    // The answer comes after the pulse: IN is low for 40 ns and OUT rises 100 ns after its fall.
    let t = two(800, &line(0., true, &[200.]), &line(3.2, false, &[100., 140.]));
    let (v, a) = one(&[("a.csv", t.as_str())], DELAY);
    assert!((v.unwrap() - 100e-9).abs() < 1e-12 && a == Answer::Held, "{v:?} {a:?}");
    // Select and clock of a bus in mode 3 rest high. CH6 is the select and falls at 100 ns, the clock rises first at 200 ns.
    let clock: Vec<f64> = (0..16).map(|i| 150. + 50. * f64::from(i)).collect();
    let t = two(1200, &line(3.2, false, &clock), &line(3.2, false, &[100., 1000.]));
    let b = held(&[("a.csv", t.as_str())], DELAY);
    let v = &b.verdicts[0];
    assert!((v.value.unwrap() - 100e-9).abs() < 1e-12 && v.answer == Answer::Held && !v.found.contains("both"), "{v:?}");
    // The clock also runs for something else before the select: its edge at 80 ns is no proof of a fault, and none of a pass.
    let more: Vec<f64> = [&[60., 80.][..], &clock].concat();
    let t = two(1200, &line(3.2, false, &more), &line(3.2, false, &[100., 1000.]));
    assert!(why(&[("a.csv", t.as_str())], DELAY).contains("something else"));
}

/// Whether both are on can be asked of two channels only, of which one goes and the other comes.
#[test]
fn a_dead_time_is_between_two_channels_that_go_opposite_ways() {
    for bad in ["dead time from CH6 falling through 2 V to CH5 falling through 2 V >= 200 ns", "dead time from CH5 rising through 2 V to CH5 falling through 2 V >= 200 ns"] {
        assert!(limits(bad).unwrap_err().contains("write time from, without dead"), "{bad}");
        assert_eq!(limits(bad.trim_start_matches("dead ")).unwrap().limits.all.len(), 1, "{bad}");
    }
}

/// A probe of 100 mV for one ampere: 0.44 V in the file are 4.4 A.
#[test]
fn a_current_probe_makes_amperes_of_volts() {
    let volts = |i: usize| if i < 20 { 0.44 } else { 0.10 + 0.01 * (i % 5) as f64 };
    let t = curve("Time (s),CH4 (V)\n", 400, volts);
    let f = [("a.csv", t.as_str())];
    for probe in ["CH4 probe 100 mV per A", "CH4 probe 0.1 V/A", "CH4 probe 10 A per V", "a*.csv: CH4 Probe 100 mV/A"] {
        let b = held(&f, &format!("CH4 max <= 5 A\n{probe}"));
        assert!((b.verdicts[0].value.unwrap() - 4.4).abs() < 1e-9 && b.exit() == 0, "{probe}: {:?}", b.verdicts);
        assert!(b.rows[0].unit == "A" && (b.rows[0].step - 0.1).abs() < 1e-6, "{probe}: {}", b.rows[0].step);
    }
    let b = held(&f, "CH4 probe 100 mV per A\nCH4 max <= 4 A\nCH4 max <= 2 A from 30 us to 390 us");
    assert_eq!((b.verdicts[0].answer.clone(), b.verdicts[1].answer.clone(), b.exit()), (Answer::Crossed, Answer::Held, 3));
    let r = bench_out::report(&b, "");
    assert!(r.settings.contains(&("Current probe on CH4".to_string(), "100 mV per A".to_string())), "{:?}", r.settings);
    assert!(bench_out::json(&b)["channels"][0]["probe_volts_per_ampere"].as_f64().is_some_and(|v| (v - 0.1).abs() < 1e-12));
    // The offset of the scope is in volts: 10 mV are 0.1 A here, beside two steps of 0.1 A and 1 % of 4.4 A.
    let b = held(&f, "CH4 probe 100 mV per A\naccuracy 1 % + 10 mV\nCH4 max <= 5 A");
    assert!((b.verdicts[0].doubt.unwrap() - 0.344).abs() < 1e-6, "{:?}", b.verdicts[0].doubt);
    // Held again without the line it is in volts as before.
    let mut b = b;
    b.hold(limits("CH4 max <= 0.5 V").unwrap());
    assert!(b.rows[0].unit == "V" && b.verdicts[0].value == Some(0.44) && b.exit() == 0, "{:?}", b.verdicts);
}

#[test]
fn a_probe_is_never_counted_twice_and_never_guessed() {
    let t = curve("Time (s),CH4 (A)\n", 400, |i| 1. + 0.01 * (i % 5) as f64);
    let f = [("a.csv", t.as_str())];
    let b = held(&f, "CH4 probe 100 mV per A\nCH4 max <= 5 A");
    assert!(b.exit() == 5 && b.verdicts[0].answer.why().contains("scale it twice"), "{:?}", b.verdicts);
    let t = curve("Time (s),CH4 (V)\n", 400, |i| 0.1 + 0.01 * (i % 5) as f64);
    let f = [("a.csv", t.as_str())];
    assert!(why(&f, "CH4 probe 100 mV per A\nCH4 probe 10 mV per A\nCH4 max <= 50 A").contains("two current probes"));
    // Without the line a limit in amperes has nothing to hold.
    assert!(why(&f, "CH4 max <= 5 A").contains("The channel is in V"));
    for bad in ["CH4 probe 100 mV", "CH4 probe 100 per A", "CH4 probe 0 V per A", "CH4 probe 10 A per A", "CH4 probe x10"] {
        assert!(limits(&format!("CH4 max <= 5 A\n{bad}")).unwrap_err().contains("line 2"), "{bad}");
        assert!(voltage::bench::limits_so_far(&format!("CH4 max <= 5 A\n{bad}")).is_err(), "{bad}");
    }
}

/// A clamp the wrong way round on a rail that draws 0.86 to 0.90 A: 0.88 A in the mean, twice its limit. The file says -0.90 to
/// -0.86 A, which is under every max. With the sign turned the max is 0.90 A, the min 0.86 A and both levels lie between them,
/// all over 0.45 A by far more than two steps of 0.01 A.
#[test]
fn a_current_below_zero_does_not_pass_a_limit_with_only_an_upper_end() {
    let t = curve("Time (s),I(3V3) (A)\n", 400, |i| -0.9 + 0.01 * (i % 5) as f64);
    let f = [("a.csv", t.as_str())];
    for what in ["max", "min", "mean", "high level", "low level"] {
        for time in ["", " from 30 us to 390 us"] {
            let (value, answer) = one(&f, &format!("I(3V3) {what} <= 450 mA{time}"));
            assert!(value.is_some_and(|v| (-0.9001..-0.8599).contains(&v)), "{what}{time}: what was read is shown as it is: {value:?}");
            assert!(matches!(&answer, Answer::NotChecked(w) if w.contains("reads below zero") && w.contains("the wrong way round") && w.contains("-1..0.45 A")), "{what}{time}: {answer:?}");
        }
        // 0.90 A the other way round is under 2 A as well, so nothing hangs on the probe.
        assert_eq!(one(&f, &format!("I(3V3) {what} <= 2 A")).1, Answer::Held, "{what}");
        // Somebody whose current may flow back says so.
        assert_eq!(one(&f, &format!("I(3V3) {what} -1..0.45 A")).1, Answer::Held, "{what}");
    }
    // These have no sign: 0.04 A from peak to peak, and an RMS of 0.88 A.
    assert_eq!(one(&f, "I(3V3) peak to peak <= 450 mA").1, Answer::Held);
    assert_eq!(one(&f, "I(3V3) rms <= 450 mA").1, Answer::Crossed);
    // A voltage may be below zero.
    let volts = t.replace("(A)", "(V)");
    assert_eq!(one(&[("a.csv", &volts)], "I(3V3) max <= 450 mV").1, Answer::Held);
}

/// 0.6 A for 20 samples of 400 and about -0.9 A after them: the mean is -0.8 A, and the max of 0.6 A is over 0.45 A as it stands.
#[test]
fn a_current_below_zero_that_is_over_its_limit_still_fails() {
    let t = curve("Time (s),I(3V3) (A)\n", 400, |i| if i < 20 { 0.6 } else { -0.9 + 0.01 * (i % 5) as f64 });
    assert_eq!(one(&[("a.csv", &t)], "I(3V3) max <= 450 mA").1, Answer::Crossed);
}

/// A current that goes both ways, 0.90 A and -1.00 A for ten samples each, has a mean of -0.05 A. With an accuracy of 5.5 % that is
/// within the doubt, 5.5 % of 1.00 A = 0.055 A, so nothing says that it is turned. 0.90 A + 0.055 A is under 0.98 A, and 1.00 A is
/// not.
#[test]
fn an_alternating_current_is_judged_as_before() {
    let t = curve("Time (s),I(L1) (A)\n", 400, |i| if i % 20 < 10 { 0.9 } else { -1. });
    assert_eq!(one(&[("a.csv", &t)], "accuracy 5.5 %\nI(L1) max <= 0.98 A").1, Answer::Held);
}

/// 10 A for five samples at the start, then 4 A for 20 samples of 100, all read with the wrong sign. The periods alone have a mean
/// of 0.8 A. With the five samples it is (45 + 9 x 80 + 78) / 999 = 0.844 A, over 0.82 A and under 0.9 A.
#[test]
fn a_turned_current_is_held_with_the_samples_that_were_left_out_too() {
    let t = curve("Time (s),I(3V3) (A)\n", 1000, |i| if i < 5 { -10. } else if i % 100 >= 80 { -4. } else { 0. });
    let f = [("a.csv", t.as_str())];
    let b = held(&f, "accuracy 0.001 %\nI(3V3) mean <= 0.82 A\nI(3V3) mean <= 0.9 A");
    assert!(b.rows[0].measured.is_some_and(|m| m.left_out.is_some() && (m.mean + 0.8).abs() < 1e-3), "{:?}", b.rows[0].measured);
    assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("the wrong way round")), "{:?}", b.verdicts[0]);
    assert_eq!(b.verdicts[1].answer, Answer::Held);
}

/// One sweep in 2001 steps of 10 mA: too many values to tell a step of the converter, and no accuracy is given. From -10.05 to 9.95 A
/// the mean is -0.05 A. 1 % of the largest sample is 0.1005 A, so that is a hair of offset, and 9.95 A is under 10 A. From -10.2 to
/// 9.8 A the mean is -0.2 A, more than 0.102 A: with the sign turned the max is 10.2 A. With an accuracy of 0.1 % the doubt is known,
/// 0.01 A, and -0.05 A is below zero by more.
#[test]
fn an_alternating_current_with_a_hair_of_offset_is_judged_as_before() {
    let from = |low: f64| curve("Time (s),I(L1) (A)\n", 2001, |i| low + 0.01 * i as f64);
    let hair = from(-10.05);
    let b = held(&[("a.csv", &hair)], "I(L1) max <= 10 A");
    assert!(b.rows[0].step == 0. && b.rows[0].unsure.is_empty() && b.rows[0].measured.is_some_and(|m| (m.mean + 0.05).abs() < 1e-6), "{} {:?}", b.rows[0].step, b.rows[0].measured);
    assert_eq!(b.verdicts[0].answer, Answer::Held);
    for (t, text) in [(&from(-10.2), "I(L1) max <= 10 A"), (&hair, "accuracy 0.1 %\nI(L1) max <= 10 A")] {
        let answer = one(&[("a.csv", t)], text).1;
        assert!(matches!(&answer, Answer::NotChecked(w) if w.contains("the wrong way round")), "{text}: {answer:?}");
    }
}

/// Pulses of -10 A for 3 samples of 400, and nothing between them: a mean of -0.075 A, which is near zero. But the current never goes
/// above zero, so it is 10 A the wrong way round. With only two values in the file 2 % of 10 A = 0.2 A is the doubt. With a drift of
/// -0.04 to 0.04 A there are thousands of values, and near zero is up to 1 % of 10 A = 0.1 A: the drift is no current either.
#[test]
fn short_pulses_below_zero_are_a_reversed_probe() {
    let pulses = |rest: fn(usize) -> f64| curve("Time (s),I(3V3) (A)\n", 4000, |i| if (200..203).contains(&(i % 400)) { -10. } else { rest(i) });
    for (name, t) in [("two values", pulses(|_| 0.)), ("a drift", pulses(|i| 0.00002 * (i as f64 - 2000.)))] {
        let f = [("a.csv", t.as_str())];
        let b = held(&f, "I(3V3) max <= 5 A");
        assert!(b.rows[0].step == 0. && b.rows[0].measured.is_some_and(|m| (m.mean + 0.075).abs() < 1e-3), "{name}: {} {:?}", b.rows[0].step, b.rows[0].measured);
        for what in ["max", "high level"] {
            let answer = one(&f, &format!("I(3V3) {what} <= 5 A")).1;
            assert!(matches!(&answer, Answer::NotChecked(w) if w.contains("reads below zero") && w.contains("the wrong way round")), "{name} {what}: {answer:?}");
        }
        // 10 A is under 11 A either way round, 0.075 A is under 5 A, and a range says that the current may flow back.
        for text in ["I(3V3) max <= 11 A", "I(3V3) mean <= 5 A", "I(3V3) max -11..5 A"] {
            assert_eq!(one(&f, text).1, Answer::Held, "{name} {text}");
        }
    }
}

/// A battery that gives 80 mA with noise of 350 mA to each side, and 20 A for 4 samples of 1000, read the wrong way round: the mean is
/// -(0.996 x 0.08 + 0.004 x 20) = -0.16 A. 1 % of 20 A = 0.2 A is near zero, and the noise goes up to 0.27 A, so neither the mean nor
/// the pulses say that it is turned. But 0.16 A is over 50 mA. It is under 200 mA either way round, and there are thousands of values,
/// so no step of the converter adds to it.
#[test]
fn a_mean_near_zero_is_held_with_its_sign_turned_too() {
    let t = curve("Time (s),I(BAT) (A)\n", 4000, |i| if (500..504).contains(&(i % 1000)) { -20. } else { 0.7 * ((i * 7919 % 4001) as f64 / 4000. - 0.5) - 0.08 });
    let f = [("a.csv", t.as_str())];
    let b = held(&f, "I(BAT) mean <= 50 mA");
    assert!(b.rows[0].step == 0. && b.rows[0].unsure.is_empty() && b.rows[0].measured.is_some_and(|m| (m.mean + 0.16).abs() < 0.005 && m.max > 0.2), "{} {:?}", b.rows[0].step, b.rows[0].measured);
    assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("with a mean of") && w.contains("the wrong way round")), "{:?}", b.verdicts[0]);
    assert_eq!(b.exit(), 5);
    for text in ["I(BAT) mean <= 200 mA", "I(BAT) mean -1..0.05 A"] {
        assert_eq!(one(&f, text).1, Answer::Held, "{text}");
    }
}

/// The same battery, and its peak. The noise goes up to 0.27 A, which is under 1 A, but the current goes down to -20 A. An alternating
/// current goes about as far up as down, and 20 A is over 70 times 0.27 A, so this is a peak of 20 A the wrong way round.
#[test]
fn a_noisy_current_with_its_peaks_below_zero_does_not_pass_a_max() {
    let t = curve("Time (s),I(BAT) (A)\n", 4000, |i| if (500..504).contains(&(i % 1000)) { -20. } else { 0.7 * ((i * 7919 % 4001) as f64 / 4000. - 0.5) - 0.08 });
    let f = [("a.csv", t.as_str())];
    let answer = one(&f, "I(BAT) max <= 1 A").1;
    assert!(matches!(&answer, Answer::NotChecked(w) if w.contains("down to -20") && w.contains("the wrong way round") && w.contains("such as I(BAT) max -1..0.45 A")), "{answer:?}");
    // 20 A is under 21 A either way round, a range says that the current may flow back, and 0.27 A is over 0.1 A as it stands.
    for text in ["I(BAT) max <= 21 A", "I(BAT) max -21..1 A"] {
        assert_eq!(one(&f, text).1, Answer::Held, "{text}");
    }
    assert_eq!(one(&f, "I(BAT) max <= 0.1 A").1, Answer::Crossed);
    // 0.5 A the right way round, with 3 samples of 4000 at -3 A when the load goes off: the mean of 0.497 A says how the probe stands.
    let t = curve("Time (s),I(BAT) (A)\n", 4000, |i| if (2000..2003).contains(&i) { -3. } else { 0.5 + 0.00001 * (i % 100) as f64 });
    assert_eq!(one(&[("a.csv", &t)], "I(BAT) max <= 1 A").1, Answer::Held);
}

/// From -10.05 to 9.95 A in 2001 steps of 10 mA the mean is -0.05 A, a hair of offset. The other way round it is 0.05 A: that is under
/// 0.1 A, and over 40 mA.
#[test]
fn the_mean_of_an_alternating_current_passes_unless_its_limit_is_as_tight_as_the_offset() {
    let t = curve("Time (s),I(L1) (A)\n", 2001, |i| -10.05 + 0.01 * i as f64);
    let f = [("a.csv", t.as_str())];
    assert_eq!(one(&f, "I(L1) mean <= 100 mA").1, Answer::Held);
    let answer = one(&f, "I(L1) mean <= 40 mA").1;
    assert!(matches!(&answer, Answer::NotChecked(w) if w.contains("the wrong way round")), "{answer:?}");
}

/// One capture named by itself is judged as in a folder that holds only it: the same numbers, answers and exit code, with the
/// limits, the setup and the mask beside it. Otherwise one of the two ways would be a wrong PASS.
#[test]
fn one_capture_is_judged_as_in_a_folder_of_its_own() {
    let (good, high) = (square("V", 1.), square("V", 2.));
    let mask = "on each rise\ntime us\nlevel V\nzones 1\nzone 0 4, 100 4, 100 9, 0 9\n";
    let beside = [("setup.txt", "Equipment: DS1054Z\nOperator: A. Tester\nUnit: SN-7\n"), ("box.mask", mask)];
    for (capture, text) in [(&good, "CH1 max <= 4 V"), (&high, "CH1 max <= 4 V"), (&good, "CH1 max <= 4 V\nCH2 max <= 4 V"), (&good, "b*.csv: CH1 max <= 4 V"), (&good, "CH1 max <= 3.3 V"), (&good, "CH1 mask box.mask >= 3 cycles"), (&high, "CH1 mask box.mask >= 3 cycles"), (&good, "CH1 frequency 0.9..1.1 kHz\naccuracy 3 %"), (&good, "")] {
        let files: Vec<(&str, &str)> = std::iter::once(("a.csv", capture.as_str())).chain(beside).collect();
        let f = Folder::new("one-alone", &files);
        let (whole, alone) = (bench(&f.0, limits(text).unwrap()).unwrap(), bench(&f.0.join("a.csv"), limits(text).unwrap()).unwrap());
        assert_eq!(bench_out::json(&whole), bench_out::json(&alone), "{text}");
        assert_eq!((whole.exit(), &whole.masks, whole.alone, alone.alone), (alone.exit(), &alone.masks, false, true), "{text}");
        assert_eq!(alone.setup.unit, "SN-7");
        assert_eq!(alone.masks.len(), 1);
    }
}

/// What else lies in its folder is not its business, as in a folder of downloads: a broken table, a text, a folder of captures.
#[test]
fn one_capture_leaves_its_neighbours_alone() {
    let good = square("V", 1.);
    let f = Folder::new("one-neighbours", &[("a.csv", &good), ("bank.csv", "Date,Amount\nMonday,3\n"), ("log.txt", "x"), ("old/b.csv", &good)]);
    let ask = || limits("CH1 max <= 4 V").unwrap();
    assert_eq!(bench(&f.0, ask()).unwrap().exit(), 5);
    let at = f.0.join("a.csv");
    let b = bench(&at, ask()).unwrap();
    assert_eq!((b.exit(), b.files.len(), b.others.len()), (0, 1, 0));
    assert_eq!(bench_out::report(&b, "").title, "a.csv", "the page is of the file and not of its folder");
    // The window asks this when it comes back: a change beside it is none, and a change of the capture is one.
    let now = || prints_on_disk(&at, &std::sync::atomic::AtomicBool::new(false), &|_, _| {}).unwrap();
    std::fs::write(f.0.join("log.txt"), "more").unwrap();
    assert_eq!(now(), prints(&b));
    std::fs::write(&at, square("V", 2.)).unwrap();
    assert_ne!(now(), prints(&b));
    std::fs::remove_file(&at).unwrap();
    assert!(bench(&at, ask()).is_err(), "a file that is gone never becomes its folder");
}

/// A capture that a scope named .txt is read when a person names it. In a folder it is only told that it may be one.
#[test]
fn a_file_that_is_named_is_read_whatever_its_ending() {
    let f = Folder::new("one-ending", &[("run1.txt", &square("V", 1.)), ("photo.txt", "no table at all")]);
    assert_eq!(bench(&f.0.join("run1.txt"), limits("CH1 max <= 4 V").unwrap()).unwrap().exit(), 0);
    let b = bench(&f.0.join("photo.txt"), limits("CH1 max <= 4 V").unwrap()).unwrap();
    assert!(b.exit() == 5 && b.refused() == 1, "{:?}", b.verdicts);
}

/// Without a limit nothing passed: the numbers are listed, the exit code is 5, and it says how a limit is written.
#[test]
fn without_a_limit_the_numbers_are_listed_and_nothing_passes() {
    let b = held(&[("a.csv", &square("V", 1.))], "");
    let words = bench_out::words(&b);
    assert_eq!(b.exit(), 5, "{words}");
    let line = |name: &str| words.lines().find(|l| l.trim_start().starts_with(name)).unwrap_or_else(|| panic!("{name}: {words}")).to_string();
    assert!(line("a.csv, ").contains("CH 1") && line("Max ").contains("3.3") && line("Frequency").contains("kHz"), "{words}");
    assert!(words.contains("Nothing was checked.") && words.contains("limits.txt") && words.contains("CH 1 max <= NUMBER V") && !words.contains("[PASS]"), "{words}");
    // A made-up number in the hint would be taken for a real one.
    assert!(limits("CH 1 max <= NUMBER V").is_err());
    assert!(limits("CH 1 max <= 4 V").is_ok(), "with a number the hint is a limit");
    // Many channels have one line each, and it says where the rest is.
    let many: Vec<(String, String)> = (0..7).map(|i| (format!("{i}.csv"), square("V", 1.))).collect();
    let words = bench_out::words(&held(&many.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect::<Vec<_>>(), ""));
    assert_eq!(words.lines().filter(|l| l.contains(".csv, CH 1: max 3.3")).count(), 7, "{words}");
    assert!(words.contains("--to TABLE.xlsx"), "{words}");
    // Without a unit in the file the hint has a line for it, and with a number the two lines are a limit that is held.
    let bare = square("V", 1.).replace("(V)", "");
    let words = bench_out::words(&held(&[("a.csv", &bare)], ""));
    assert!(words.contains("CH 1 unit V") && words.contains("CH 1 max <= NUMBER V"), "{words}");
    assert_eq!(held(&[("a.csv", &bare)], "CH 1 unit V\nCH 1 max <= 4 V").exit(), 0);
    // With a limit there is no such list.
    assert!(!bench_out::words(&held(&[("a.csv", &square("V", 1.))], "CH1 max <= 4 V")).contains("Nothing was checked"));
}

/// The command as a stranger types it.
#[test]
fn the_command_takes_one_capture() {
    let f = Folder::new("one-command", &[("c.csv", &square("V", 1.)), ("sub/d.csv", &square("V", 1.)), ("supply.txt", "CH1 max <= 4 V\n")]);
    let run = |args: &[&str]| {
        let o = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).arg("bench").args(args).current_dir(&f.0).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    };
    let (code, out, err) = run(&["c.csv"]);
    assert!(code == 5 && out.contains("Frequency") && !format!("{out}{err}").contains("os error"), "{code} {out} {err}");
    assert_eq!(run(&["c.csv", "--limits", "supply.txt"]).0, 0);
    // A list between the captures of a folder is no capture that was left out, whichever way it is named.
    std::fs::rename(f.0.join("c.csv"), f.0.join("sub/c.csv")).unwrap();
    std::fs::rename(f.0.join("supply.txt"), f.0.join("sub/supply.txt")).unwrap();
    for list in ["sub/supply.txt".to_string(), f.0.join("sub/../sub/supply.txt").display().to_string()] {
        let (code, out, err) = run(&["sub", "--limits", &list]);
        assert!(code == 0 && !out.contains("supply.txt"), "{code} {out} {err}");
    }
    // Another text there may still be a capture.
    std::fs::write(f.0.join("sub/run9.txt"), "x").unwrap();
    assert_eq!(run(&["sub", "--limits", "sub/supply.txt"]).0, 5);
    std::fs::remove_file(f.0.join("sub/run9.txt")).unwrap();
    // The limits beside it are used, and a name that is nearly right is said.
    std::fs::rename(f.0.join("sub/supply.txt"), f.0.join("sub/limits.txt.txt")).unwrap();
    let (code, out, _) = run(&["sub/c.csv"]);
    assert!(code == 5 && out.contains("limits.txt.txt: no limit in it was checked"), "{code} {out}");
    std::fs::rename(f.0.join("sub/limits.txt.txt"), f.0.join("sub/limits.txt")).unwrap();
    assert_eq!(run(&["sub/c.csv"]).0, 0);
    std::fs::write(f.0.join("sub/limits.txt"), "CH1 max <= 3 V\n").unwrap();
    assert_eq!(run(&["sub/c.csv"]).0, 3);
    // One capture is no board.
    let (code, _, err) = run(&["sub/c.csv", "--hand-over"]);
    assert!(code == 2 && err.contains("Name the folder") && !f.0.join("sub/measured.quarter.txt").exists(), "{code} {err}");
}
