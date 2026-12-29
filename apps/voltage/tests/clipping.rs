//! A signal that was cut off at the end of the scope's range. Where the file shows that end, nothing passes on what lies beyond
//! it. Where it does not, a clean square wave and a clipped one look the same: the clean one passes, with one line that says
//! what to look at on the scope.

use std::path::PathBuf;

use voltage::bench::{bench, limits, read_limits, read_list, Answer, Bench, NotRead};
use quarter_link::handover;
use voltage::bench_out;

struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("voltage-clipping-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn held_file(name: &str, bytes: &[u8], text: &str) -> Bench {
    let f = Folder::new();
    std::fs::write(f.0.join(name), bytes).unwrap();
    bench(&f.0, limits(text).unwrap()).unwrap()
}

fn held(csv: &str, text: &str) -> Bench {
    held_file("a.csv", csv.as_bytes(), text)
}

/// One channel, a sample every 10 us, with four digits behind the point.
fn curve(n: usize, y: impl Fn(usize) -> f64) -> String {
    (0..n).fold("Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:e},{:.4}\n", i as f64 * 1e-5, y(i)))
}

/// 1 kHz between 0 and 3.28 V, clean.
fn square() -> String {
    curve(500, |i| if i % 100 < 50 { 0. } else { 3.28 })
}

/// The same with the volts in a division, as a Tektronix TDS writes them: 25 steps in each, and the range ends at 127 steps.
fn with_scale(csv: &str) -> String {
    csv.replacen("Time (s),CH1 (V)", "Vertical Units,V\nVertical Scale,1.0\nVertical Offset,0.0\nTime (s),CH1", 1)
}

/// The warning of the only limit.
fn warning(b: &Bench) -> Option<String> {
    assert_eq!(b.verdicts.len(), 1, "{:?}", b.verdicts);
    bench_out::look_at(b, &b.verdicts[0])
}

/// A square wave that goes over `steps` steps of the converter, with `few` levels at each end. It is on its highest one most of
/// the time, as a top that is cut off is.
fn cut(steps: usize, few: usize, step: f64) -> String {
    curve(1000, |i| {
        let code = if i % 100 < 50 { i % few } else if i % 4 == 0 { steps - (i / 4) % few } else { steps };
        step * code as f64
    })
}

/// The hole: under 32 different values nobody asked whether they lie on 255 steps, and the cut top passed.
#[test]
fn a_clipped_square_wave_with_few_values_does_not_pass() {
    for (few, step) in [(5, 1. / 30.), (8, 1. / 30.), (8, 1. / 60.)] {
        for limit in ["max <= 9 V", "peak to peak <= 9 V", "mean <= 9 V", "high level <= 9 V"] {
            let b = held(&cut(255, few, step), &format!("CH1 {limit}"));
            assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("ADC full scale")), "{few} {step} {limit}: {:?}", b.verdicts);
            assert_eq!((b.rows[0].ends, b.rows[0].flat, warning(&b)), ((true, true), (false, false), None), "it is said once");
        }
        // Another number of steps is no whole range of 8 bits, and is judged.
        for steps in [250, 256, 260] {
            let b = held(&cut(steps, few, step), "CH1 max <= 9 V");
            assert_eq!((&b.verdicts[0].answer, b.rows[0].ends), (&Answer::Held, (false, false)), "{few} {step} {steps}");
            assert!(warning(&b).is_some(), "{few} {step} {steps}: it stays on its highest value");
        }
    }
}

/// A clean signal passes, and the one line of warning stands in the row, the report, the workbook, the terminal and the JSON.
#[test]
fn a_clean_square_wave_passes_with_a_line_on_what_to_look_at() {
    let b = held(&square(), "CH1 max <= 3.6 V");
    assert_eq!((b.exit(), &b.verdicts[0].answer, b.verdicts[0].found.as_str()), (0, &Answer::Held, "3.28 V"));
    let said = warning(&b).unwrap();
    assert_eq!(said, "CH1 stays flat at its highest value, and the file does not say where the range of the scope ends. Look at CH1 on the scope: the top of the curve must not be cut off at the edge of the screen.");
    let report = bench_out::report(&b, "");
    assert_eq!(report.exit_code(), 0);
    let page = quarter_report::page::page(&report);
    assert_eq!(page.matches(said.as_str()).count(), 1, "under the curve");
    assert!(quarter_report::book::csv(&bench_out::measurements(&b)).contains(&said));
    assert!(bench_out::words(&b).contains(&format!("[note]        a.csv: {said}")), "{}", bench_out::words(&b));
    assert_eq!(bench_out::json(&b)["limits"][0]["warning"], said.as_str());
}

/// Only what the end of the curve could change has the line.
#[test]
fn the_line_stands_only_with_a_result_that_the_cut_could_change() {
    let of = |limit: &str| {
        let b = held(&square(), &format!("accuracy 3 %\nCH1 {limit}"));
        assert_eq!(b.verdicts[0].answer, Answer::Held, "{limit}: {:?}", b.verdicts);
        warning(&b)
    };
    for (limit, top, bottom) in [("max <= 4 V", true, false), ("high level <= 4 V", true, false), ("max 3..4 V", true, false), ("min >= -1 V", false, true), ("low level >= -1 V", false, true), ("peak to peak <= 4 V", true, true), ("mean <= 3 V", true, true), ("RMS <= 3 V", true, true)] {
        let said = of(limit).unwrap_or_else(|| panic!("{limit}: no line"));
        assert_eq!((said.contains("highest"), said.contains("lowest")), (top, bottom), "{limit}: {said}");
    }
    // What was cut off is further out, so these hold all the same. And when it repeats is seen in any case.
    for limit in ["max >= 3 V", "min <= 1 V", "peak to peak >= 3 V", "frequency 0.9..1.1 kHz", "period 0.9..1.1 ms"] {
        assert_eq!(of(limit), None, "{limit}");
    }
    // A FAIL stays a FAIL whatever was cut off.
    let b = held(&square(), "CH1 max <= 2 V");
    assert_eq!((&b.verdicts[0].answer, warning(&b)), (&Answer::Crossed, None));
    assert!(bench_out::json(&b)["limits"][0]["warning"].is_null() && !bench_out::words(&b).contains("stays flat"));
}

/// With the volts in a division the file shows where the range ends: under it all is well, and at it nothing passes.
#[test]
fn a_file_that_says_its_range_needs_no_line() {
    let b = held(&with_scale(&square()), "CH1 max <= 3.6 V");
    assert_eq!((&b.verdicts[0].answer, warning(&b)), (&Answer::Held, None));
    let b = held(&with_scale(&curve(500, |i| if i % 100 < 50 { 0. } else { 5.08 })), "CH1 max <= 6 V");
    assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("ADC full scale")), "{:?}", b.verdicts);
    // Values between the steps are of a mean of several curves: its range is not that of one.
    let b = held(&with_scale(&curve(500, |i| if i % 100 < 50 { 0.005 * (i % 3) as f64 } else { 3.28 })), "CH1 max <= 3.6 V");
    assert_eq!((&b.verdicts[0].answer, warning(&b).is_some()), (&Answer::Held, true));
}

/// A file of a scope has its codes, so it says whether a flat top is at the end of them. A table of the same curve does not.
#[test]
fn a_flat_top_in_a_file_with_codes_is_known_to_be_whole() {
    let raw: Vec<i32> = (0..200).map(|i| i.min(100)).collect();
    let b = held_file("a.isf", &voltage::isf::write("CH1", 1e-5, 0., 0.02, 0., 0., 1, true, &raw), "CH1 max <= 3 V");
    assert_eq!((&b.verdicts[0].answer, warning(&b)), (&Answer::Held, None));
    let b = held(&curve(200, |i| 0.02 * i.min(100) as f64), "CH1 max <= 3 V");
    assert_eq!((&b.verdicts[0].answer, warning(&b).is_some()), (&Answer::Held, true));
}

/// A round top, a top with noise and a quiet rail are not flat, so a usual capture has no line.
#[test]
fn a_usual_curve_has_no_line() {
    for (name, csv) in [
        ("a sine", curve(2000, |i| 0.04 * (100. * (i as f64 / 80.).sin()).round())),
        ("a small sine", curve(2000, |i| 0.04 * (10. * (i as f64 / 80.).sin()).round())),
        ("a top with noise", curve(500, |i| if i % 100 < 50 { 0.04 * (i % 3) as f64 } else { 3.2 + 0.04 * (i % 3) as f64 })),
        ("a quiet rail", curve(500, |i| 3.28 + 0.04 * (i % 3) as f64)),
        // Low, a slow rise and a fast fall, as a line with a pull-up has them, with noise over three values. It is not cut off.
        ("a pull-up with noise", curve(2000, |i| {
            let k = i % 250;
            let rise: f64 = if k < 100 { 0. } else { 82. * (1. - (-((k - 100) as f64) / 50.).exp()) };
            0.04 * (rise.round() + [0., 1., 0., -1., 0., 0., 1., -1., 0., 0., -1.][i % 11])
        })),
    ] {
        let b = held(&csv, "CH1 max <= 6 V");
        assert_eq!((&b.verdicts[0].answer, b.rows[0].flat, warning(&b)), (&Answer::Held, (false, false), None), "{name}");
    }
}

/// A line that never moves can lie off the screen. A line of a logic analyzer has only 0 and 1, and nothing is cut off there.
#[test]
fn a_line_that_never_moves_has_the_line_and_logic_has_none() {
    let b = held(&curve(500, |_| 3.32), "CH1 max <= 4 V");
    assert_eq!((&b.verdicts[0].answer, warning(&b).is_some()), (&Answer::Held, true));
    let logic = square().replace("CH1 (V)", "D0").replace(",3.2800", ",1").replace(",0.0000", ",0");
    let b = held(&logic, "");
    assert_eq!(b.rows.first().map(|r| r.flat), Some((false, false)), "{:?}", b.files.iter().map(|f| (&f.name, &f.refused, &f.notes)).collect::<Vec<_>>());
}

/// A limit for a part of the time in which the curve is away from its flat top says nothing of that top.
#[test]
fn a_part_of_the_time_away_from_the_flat_top_has_no_line() {
    let csv = curve(600, |i| if i < 200 { 3. + 0.01 * (i % 10) as f64 } else { (3. + 0.1 * (i - 200) as f64).min(5.) });
    for (limit, line) in [("CH1 max <= 4 V from 0 ms to 1.5 ms", false), ("CH1 max <= 6 V from 3 ms to 5 ms", true), ("CH1 max <= 6 V", true)] {
        let b = held(&csv, limit);
        assert_eq!((&b.verdicts[0].answer, warning(&b).is_some()), (&Answer::Held, line), "{limit}: {:?}", b.verdicts);
    }
}

/// The warning goes on with the result to the next app, in both forms of the file, and changes no row. A curve without one says nothing.
#[test]
fn the_warning_is_in_the_handover_and_comes_back() {
    let made = |csv: &str| {
        let (f, list) = (Folder::new(), "CH1 max <= 3.6 V\n");
        std::fs::write(f.0.join("a.csv"), csv).unwrap();
        std::fs::write(f.0.join("limits.txt"), list).unwrap();
        let b = bench(&f.0, limits(list).unwrap()).unwrap();
        (warning(&b), bench_out::handover(&b, &f.0, &bench_out::UnitId::default()).unwrap())
    };
    let both = |h: &handover::Handover| [handover::text(h).unwrap(), quarter_report::record::text(&handover::result(h, "")).unwrap()];
    let (said, h) = made(&square());
    let said = said.unwrap();
    for text in both(&h) {
        let back = handover::parse(&text).unwrap();
        assert!(back.not_read.is_empty() && !back.edited, "{text}");
        assert_eq!(back.handover.warnings().collect::<Vec<_>>(), [("a.csv", said.as_str())], "{text}");
        let r = &back.handover.rows[0];
        assert_eq!((r.verdict, r.value), (handover::Verdict::Held, Some(3.28)), "{text}");
    }
    let (none, h) = made(&curve(500, |i| if i % 100 < 50 { 0.04 * (i % 3) as f64 } else { 3.2 + 0.04 * (i % 3) as f64 }));
    assert_eq!(none, None);
    assert!(both(&h).iter().all(|t| !t.contains(handover::WARNING)), "{:?}", h.notes);
}

/// The tables of several units, of the states and of the requirements hold the same limits, and showed the PASS without its warning.
#[test]
fn the_warning_is_beside_the_tables_of_units_states_and_requirements() {
    let said = warning(&held(&square(), "CH1 max <= 3.6 V")).unwrap();
    let noisy = curve(500, |i| if i % 100 < 50 { 0.04 * (i % 3) as f64 } else { 3.2 + 0.04 * (i % 3) as f64 });
    // One warning of any channel, and it is this one. "stays flat" alone also stands under Method on the page of conform.
    let once = |words: &str, line: &str| assert!(words.contains(line) && words.matches("does not say where the range of the scope ends").count() == 1, "{words}");

    let f = Folder::new();
    for (unit, csv) in [("one", &square()), ("two", &noisy)] {
        std::fs::create_dir(f.0.join(unit)).unwrap();
        std::fs::write(f.0.join(unit).join("a.csv"), csv).unwrap();
    }
    std::fs::write(f.0.join("limits.txt"), "CH1 max <= 3.6 V\n").unwrap();
    let u = voltage::units::units(&[f.0.clone()], None).unwrap();
    once(&u.words(), &format!("[note]        one, a.csv: {said}"));
    assert!(u.words().contains("[PASS]        one a.csv CH1 Max"), "{}", u.words());
    assert!(u.json()["notes"].as_array().unwrap().iter().any(|n| n.as_str() == Some(format!("one, a.csv: {said}").as_str())), "{}", u.json()["notes"]);
    once(&quarter_report::page::page(&u.report("")), &said);

    // The flat top lies in the first state only, and the second says nothing of it.
    let f = Folder::new();
    std::fs::write(f.0.join("a.csv"), curve(1000, |i| if i >= 500 { 1. + 0.01 * (i % 5) as f64 } else if i % 100 < 50 { 0. } else { 3.28 })).unwrap();
    std::fs::write(f.0.join("states.txt"), "state Run: a.csv from 1 ms to 4 ms\nCH1 max <= 3.6 V\nstate Quiet: a.csv from 6 ms to 9 ms\nCH1 max <= 3.6 V\n").unwrap();
    let s = voltage::states::states(&f.0).unwrap();
    once(&s.words(), &format!("[note]        Run, a.csv: {said}"));
    assert!(s.words().contains("[PASS]        Quiet a.csv CH1 Max"), "{}", s.words());

    let f = Folder::new();
    std::fs::create_dir(f.0.join("u")).unwrap();
    std::fs::write(f.0.join("u/a.csv"), square()).unwrap();
    std::fs::write(f.0.join("u/limits.txt"), "CH1 max <= 3.6 V [PWR-001]\n").unwrap();
    std::fs::write(f.0.join("req.csv"), "ID,Requirement\nPWR-001,The clock stays under 3.6 V\n").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).args(["conform", "req.csv", "u", "--to", "c.html"]).current_dir(&f.0).output().unwrap();
    let words = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{words}");
    once(&words, &format!("[note]        PWR-001, a.csv: {said}"));
    once(&std::fs::read_to_string(f.0.join("c.html")).unwrap(), &said);
}

/// A file that is locked for a moment is tried again. One that was opened and is no list stays so until somebody changes it.
#[test]
fn a_list_that_was_not_opened_is_told_from_one_that_is_no_text() {
    let f = Folder::new();
    let at = f.0.join("limits.txt");
    assert_eq!(read_list(&f.0), Ok(String::new()), "no list is an empty one");
    std::fs::write(&at, [0xff, 0xfe, 0x43, 0x00]).unwrap();
    assert!(matches!(read_list(&f.0), Err(NotRead::NotText(_))));
    assert!(read_limits(&f.0).unwrap_err().contains("not a UTF-8 file"));
    // A folder of that name cannot be opened as a file, as one that another program holds.
    std::fs::remove_file(&at).unwrap();
    std::fs::create_dir(&at).unwrap();
    assert!(matches!(read_list(&f.0), Err(NotRead::NotOpened(_))));
    assert!(read_limits(&f.0).unwrap_err().starts_with("Could not open limits.txt: "));
    std::fs::remove_dir(&at).unwrap();
    std::fs::write(&at, "CH1 max <= 4 V\n").unwrap();
    assert_eq!(read_list(&f.0), Ok("CH1 max <= 4 V\n".to_string()));
}
