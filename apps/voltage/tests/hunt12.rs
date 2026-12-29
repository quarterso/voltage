//! Wrong PASSes that a hunt through the readers of captures found, 27 December. Each test failed before its fix, and beside each
//! stands a good file that is judged as before.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use voltage::bench::{bench, limits, Answer, Bench};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn held(name: &str, bytes: &[u8], ask: &str) -> Bench {
    static N: AtomicUsize = AtomicUsize::new(0);
    let f = Folder(std::env::temp_dir().join(format!("voltage-hunt12-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))));
    std::fs::create_dir_all(&f.0).unwrap();
    std::fs::write(f.0.join(name), bytes).unwrap();
    bench(&f.0, limits(ask).unwrap()).unwrap()
}

fn answers(b: &Bench) -> Vec<Answer> {
    b.verdicts.iter().map(|v| v.answer.clone()).collect()
}

fn open(a: &Answer, word: &str) -> bool {
    matches!(a, Answer::NotChecked(why) if why.contains(word))
}

/// 200 samples of 1 ms: a rail with a little ripple around `level`.
fn rail(level: f64) -> impl Fn(usize) -> f64 {
    move |i| level * (1. + 0.001 * [0., 1., 2., 3., 2., 1., 4., 5., 3., 0.][i % 10])
}

fn isf(unit: &str, level: f64) -> Vec<u8> {
    let raw: Vec<i32> = (0..200).map(|i| (rail(level)(i) / 0.01) as i32).collect();
    let b = voltage::isf::write("CH1", 1e-3, 0., 0.01, 0., 0., 2, true, &raw);
    let at = b.windows(9).position(|w| w == b"YUNIT \"V\"").unwrap();
    [&b[..at], format!("YUNIT \"{unit}\"").as_bytes(), &b[at + 9..]].concat()
}

/// 5 mV on a rail that has to have 3 V. The file says mV, and its numbers were taken as volts.
#[test]
fn a_scope_file_in_millivolts_is_no_file_in_volts() {
    let ask = "CH1 min >= 3 V";
    assert_eq!(answers(&held("a.isf", &isf("mV", 5.), ask)), [Answer::Crossed]);
    assert_eq!(answers(&held("a.isf", &isf("V", 5.), ask)), [Answer::Held]);
    assert_eq!(answers(&held("a.isf", &isf("mV", 200.), "CH1 max <= 0.3 V\nCH1 min >= 0.1 V")), [Answer::Held, Answer::Held]);
    let wfm = |unit: &str| {
        let codes: Vec<i16> = (0..200).map(|i| (rail(5.)(i) / 0.01) as i16).collect();
        voltage::wfm::write("CH1", unit, voltage::wfm::Scales { volts: 0.01, offset: 0., every: 1e-3, first: 0. }, &codes, 16)
    };
    assert_eq!(answers(&held("tek0000CH1.wfm", &wfm("mV"), ask)), [Answer::Crossed]);
    assert_eq!(answers(&held("tek0000CH1.wfm", &wfm("V"), ask)), [Answer::Held]);
}

/// Two channels that were asked for in one go stand behind each other in one file. Only the first was read, and nothing said so.
#[test]
fn a_scope_file_with_a_second_curve_does_not_pass_on_the_first() {
    let one = isf("V", 3.3);
    let two = [&one[..], b"\n", &isf("V", 9.)[..]].concat();
    let b = held("a.isf", &two, "* max <= 3.6 V");
    assert!(b.files[0].refused.as_deref().is_some_and(|w| w.contains("more than one")) && b.exit() == 5, "{:?} {:?}", b.files[0].refused, b.verdicts);
    // The line break at its end is no curve.
    for end in ["", "\n", ";\r\n"] {
        assert_eq!(answers(&held("a.isf", &[&one[..], end.as_bytes()].concat(), "* max <= 3.6 V")), [Answer::Held], "{end:?}");
    }
}

/// An inch sign in a remark opens a quotation that nobody closes: all rows behind it went into that one cell, with the 9 V.
#[test]
fn rows_that_a_quotation_mark_swallowed_are_missed() {
    let table = |remark: &str, late: f64| (0..200).fold("Time (s),CH1 (V),Note\n".to_string(), |a, i| a + &format!("{:.3},{:.4},{}\n", i as f64 * 1e-3, if i > 150 { late } else { rail(3.3)(i) }, if i == 100 { remark } else { "" }));
    let ask = "CH1 max <= 3.6 V";
    for remark in ["\"probe on J3", "19\" rack"] {
        let b = held("a.csv", table(remark, 9.).as_bytes(), ask);
        assert!(open(&b.verdicts[0].answer, "quotation mark"), "{remark}: {:?}", b.verdicts);
    }
    // One that is closed again later hides the rows between.
    let between = table("19\" rack", 3.3).replace("0.110,3.3000,\n", "0.110,3.3000,5\" cable\n");
    assert!(open(&held("a.csv", between.as_bytes(), ask).verdicts[0].answer, ""), "closed later");
    // What was seen before it still fails, and a remark over two lines is one remark.
    assert_eq!(answers(&held("a.csv", table("\"probe on J3", 9.).as_bytes(), "CH1 max <= 3 V")), [Answer::Crossed]);
    assert_eq!(answers(&held("a.csv", table("\"probe on J3\nmoved by 5 mm\"", 3.3).as_bytes(), ask)), [Answer::Held]);
    assert_eq!(answers(&held("a.csv", table("\"19\"\" rack\"", 3.3).as_bytes(), ask)), [Answer::Held]);
}

/// Each channel with a time of its own, as LabVIEW writes them. CH2 begins 20 ms later than its column says beside that of CH1.
fn own_times(title: &str, shift: f64) -> String {
    let up = |i: usize, at: usize| if i < at { 0. } else { 3.3 * (1. - (-((i - at) as f64) / 2.).exp()) };
    (0..400).fold(format!("{title}\n"), |a, i| a + &format!("{:.4},{:.4},{:.4},{:.4}\n", i as f64 * 1e-3, up(i, 100), i as f64 * 1e-3 + shift, up(i, 103)))
}

#[test]
fn a_channel_with_a_time_column_of_its_own_is_not_timed_by_another_one() {
    let ask = "CH2 after CH1 <= 5 ms\nCH2 max <= 3.6 V";
    for title in ["Time (s),CH1 (V),Time (s),CH2 (V)", "Time 1 (s),CH1 (V),Time 2 (s),CH2 (V)", "Time,CH1 (V),Time.1,CH2 (V)"] {
        let more = if title.contains("(s)") { "" } else { "\nTime unit s" };
        let b = held("a.csv", own_times(title, 0.02).as_bytes(), &format!("{ask}{more}"));
        assert!(open(&b.verdicts[1].answer, "time column") && b.verdicts[0].answer == Answer::Held, "{title}: {:?}", b.verdicts);
        // The same time twice is one time.
        assert_eq!(answers(&held("a.csv", own_times(title, 0.).as_bytes(), &format!("{ask}{more}"))), [Answer::Held, Answer::Held], "{title}");
    }
    // The time of day beside the time since the start is no time of another channel, and X, Y and Z are three channels.
    let stamps = (0..400).fold("Timestamp,Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:.3},{:.4},{:.4}\n", 1.7e9 + i as f64 * 1e-3, i as f64 * 1e-3, rail(3.3)(i)));
    let b = held("a.csv", stamps.as_bytes(), "CH1 max <= 3.6 V\nCH1 max <= 3.6 V from 1700000000.1 s to 1700000000.2 s\nTime unit s");
    assert_eq!(answers(&b), [Answer::Held, Answer::Held], "{:?}", b.verdicts);
    let axes = (0..400).fold("Time (s),X1,Y1,X2,Y2\n".to_string(), |a, i| a + &format!("{:.4},{i},{:.4},{},{:.4}\n", i as f64 * 1e-3, rail(3.3)(i), 2 * i, rail(3.3)(i)));
    let b = held("a.csv", axes.as_bytes(), "Y2 max <= 3.6 V from 0.1 s to 0.2 s\nY2 unit V");
    assert_eq!(answers(&b), [Answer::Held], "{:?}", b.verdicts);
}

/// The header says how many samples there are, in the words of other makers than Tektronix: 1000, and the file has 500.
#[test]
fn a_file_with_fewer_rows_than_its_header_counts_is_cut_off() {
    let rows = |head: &str, n: usize| (0..n).fold(format!("{head}\nTime (s),CH1 (V)\n"), |a, i| a + &format!("{:.4},{:.4}\n", i as f64 * 1e-3, rail(3.3)(i)));
    let ask = "CH1 max <= 3.6 V";
    for head in ["#Samples: 1000", "#Sample rate: 1000Hz\n#Samples: 1000", "Number of Samples,1000", "Memory Length,1000\nSampling Period,1.000E-03", "Points,1000\nSample Interval,0.001"] {
        let b = held("a.csv", rows(head, 500).as_bytes(), ask);
        assert!(open(&b.verdicts[0].answer, "cut off") && b.files[0].notes.iter().any(|n| n.contains("500 of the 1000")), "{head}: {:?} {:?}", b.verdicts, b.files[0].notes);
        assert_eq!(answers(&held("a.csv", rows(head, 1000).as_bytes(), ask)), [Answer::Held], "{head}");
    }
    // Thinned out: 1000 were recorded in the same time. And counts that are not of this file, or not clear.
    for head in ["Samples,1000\nSample Interval,5.0e-4", "Memory Length,1000", "Points,1000", "Samples,16 avg", "Samples,1000,Sample Rate,2.0kHz"] {
        assert_eq!(answers(&held("a.csv", rows(head, 500).as_bytes(), ask)), [Answer::Held], "{head}");
    }
}

/// The title says V and the row of units mV: 1000 apart, and nobody can tell which is right.
#[test]
fn a_title_and_a_row_of_units_that_differ_pass_nothing() {
    let table = |title: &str, units: &str| (0..200).fold(format!("{title}\n{units}\n"), |a, i| a + &format!("{:.3},{:.4}\n", i as f64, rail(5.)(i)));
    let ask = "CH1 min >= 3 V\nCH1 max <= 6 V from 0.01 s to 0.1 s";
    let b = held("a.csv", table("Time (s),CH1 (V)", "s,mV").as_bytes(), "CH1 min >= 3 V");
    assert!(open(&b.verdicts[0].answer, "mV"), "{:?}", b.verdicts);
    let b = held("a.csv", table("Time (s),CH1 (V)", "ms,V").as_bytes(), "CH1 min >= 3 V\nCH1 max <= 6 V from 10 s to 100 s");
    assert!(b.verdicts[0].answer == Answer::Held && open(&b.verdicts[1].answer, "ms"), "{:?}", b.verdicts);
    assert_eq!(answers(&held("a.csv", table("Time (ms),CH1 (V)", "(ms),(Volt)").as_bytes(), ask)), [Answer::Held, Answer::Held]);
}

/// A temperature called T beside a time called t is no time, and neither is a column of measured times.
#[test]
fn a_channel_that_is_called_like_a_time_is_no_second_time_column() {
    let ask = "Iout after Vout <= 5 ms\nVout max <= 3.6 V";
    let up = |i: usize, at: usize| if i < at { 0. } else { 3.3 * (1. - (-((i - at) as f64) / 2.).exp()) };
    let table = |title: &str, third: &dyn Fn(usize) -> f64| (0..400).fold(format!("{title}\n"), |a, i| a + &format!("{:.4},{:.4},{:.4},{:.4}\n", i as f64 * 1e-3, up(i, 100), third(i), up(i, 103)));
    let warm = |i: usize| 25. + i as f64 * 0.01;
    for (title, third) in [("t (s),Vout (V),T (degC),Iout (A)", &warm as &dyn Fn(usize) -> f64), ("t (s),Vout (V),Rise time (s),Iout (A)", &|i| 2. + (i % 7) as f64 * 0.1)] {
        let b = held("a.csv", table(title, third).as_bytes(), ask);
        assert_eq!(answers(&b), [Answer::Held, Answer::Held], "{title}: {:?}", b.verdicts);
    }
}

/// Each time column is named with its channel: the same fault as with two that are both called Time.
#[test]
fn a_time_column_named_with_its_channel_is_one_too() {
    let ask = "CH2 after CH1 <= 5 ms\nCH2 max <= 3.6 V";
    for title in ["CH1 Time (s),CH1 (V),CH2 Time (s),CH2 (V)", "Time CH1 (s),CH1 (V),Time CH2 (s),CH2 (V)"] {
        let b = held("a.csv", own_times(title, 0.02).as_bytes(), ask);
        assert!(open(&b.verdicts[1].answer, "time column") && b.verdicts[0].answer == Answer::Held, "{title}: {:?}", b.verdicts);
        assert_eq!(answers(&held("a.csv", own_times(title, 0.).as_bytes(), ask)), [Answer::Held, Answer::Held], "{title}");
    }
}
