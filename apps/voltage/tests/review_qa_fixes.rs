//! An independent re-check of the seven fixes of the last Voltage test (branch voltage/qa-fixes, tests 1 to 7 of qa_final.rs).
//! Each test here is written to break one fix on the general case, and not on the numbers of the test that it came with. A red
//! test is a break that is still open.

use std::f64::consts::PI;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use quarter_report::limits::Answer;
use voltage::calc::cli::cli;
use voltage::converter::{converter, Converter, Found};
use voltage::rf::{mask, run};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-review-qa-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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

fn bench(spec: &str, file: (&str, &str)) -> Converter {
    converter(&Folder::new(&[("converter.txt", spec), file]).0).unwrap()
}

fn one<'a>(c: &'a Converter, line: &str) -> &'a Found {
    &c.found[c.spec.wants.iter().position(|w| w.text.starts_with(line)).unwrap_or_else(|| panic!("no line {line}"))]
}

fn wave(n: usize, dt: f64, cols: &[(&str, &dyn Fn(f64) -> f64)]) -> String {
    let head = cols.iter().fold("Time (s)".to_string(), |a, c| format!("{a},{}", c.0));
    (0..n).fold(head + "\n", |a, i| a + &format!("{:e}", i as f64 * dt) + &cols.iter().map(|c| format!(",{:.6}", (c.1)(i as f64 * dt))).collect::<String>() + "\n")
}

/// A switch node, period 1 us: 0 V, a diode drop below it for `dead` ns, a rise over `edge` ns to `hi`, a ringing of 100 MHz of
/// `ring` volts, and a fall in 4 ns. In the period `without` there is no dead time.
fn node(hi: f64, ring: f64, dead: f64, edge: f64, without: usize) -> impl Fn(f64) -> f64 {
    move |t| {
        let (k, n) = ((t * 1e6 + 1e-6).floor() as usize, (t * 1e9 + 1e-3) % 1000.);
        let (low, dead) = if k == without { (0., 0.) } else { (-0.7, dead) };
        let up = 200. + dead;
        match n {
            n if n < 200. => 0.,
            n if n < up => low,
            n if n < up + edge => low + (hi - low) * (n - up) / edge,
            n if n < 800. => hi + ring * (-(n - up - edge) / 30.).exp() * (2. * PI * 0.1 * (n - up - edge)).sin(),
            n if n < 804. => hi - (hi / 4.) * (n - 800.),
            _ => 0.,
        }
    }
}

fn word_of(file: &str, mask_line: &str) -> String {
    run(("a.csv", file.as_bytes()), None, Some(("m.txt", mask_line.as_bytes())), None).map_or("refused".to_string(), |r| r.found[0].answer.word().to_string())
}

// ---------------------------------------------------------------- 1. a limit without its minus

#[test]
fn every_way_to_write_a_noise_or_spur_limit_without_its_minus_is_refused() {
    let forms = [
        "phase noise <= 95 dBc/Hz 1..1000 kHz",
        "L(f) <= 0 dBc/Hz all",
        "L <= +95 dBc/Hz all",
        "L <= 95 dBc/Hz at 10 kHz",
        "L < 95 dBc/Hz all",
        "L ≤ 95 dBc/Hz all",
        "spurs <= 60 dBc all",
        "spur < 60 dBc all",
        "spur ≤ 60 dBc at 1 MHz",
        "spur <= 0 dBc all",
        "spur <= +3 dBc all",
        "integrated noise <= 40 dBc 1..1000 kHz",
        "integrated phase noise <= 0.5 dBc 1..1000 kHz",
        "spur <= 60 DBC all",
    ];
    let read: Vec<&str> = forms.iter().copied().filter(|f| mask::read(f).is_ok()).collect();
    assert!(read.is_empty(), "read without a minus: {read:#?}");
}

#[test]
fn a_noise_or_spur_limit_with_its_minus_is_still_read() {
    let forms = ["L <= -95 dBc/Hz at 10 kHz", "phase noise <= -95 dBc/Hz 1..1000 kHz", "spur <= -80 dBc all", "spur < -80 dBc at 1 MHz", "integrated <= -40 dBc 1..1000 kHz", "spur <= -0.5 dBc all"];
    let refused: Vec<(&str, String)> = forms.iter().filter_map(|f| mask::read(f).err().map(|e| (*f, e))).collect();
    assert!(refused.is_empty(), "refused with a minus: {refused:#?}");
}

// ---------------------------------------------------------------- 2. a file that was cut

/// Every cut of the file in the middle of a row (after the offset, after the comma, after a minus, inside the number of a later
/// row) is no PASS. A cut at the end of a whole row cannot be seen from the file and is not asked for.
fn cuts(whole: &str, line: &str, first_data_line: usize) -> Vec<String> {
    assert_eq!(word_of(whole, line), "FAIL", "the whole file has to fail the limit");
    let mut passed = vec![];
    for end in 1..whole.len() - 1 {
        let cut = &whole[..end];
        if cut.ends_with(char::is_whitespace) || !cut.contains('\n') {
            continue;
        }
        let last = cut.rsplit('\n').next().unwrap();
        let at = cut.matches('\n').count() + 1;
        let cells: Vec<&str> = last.split(',').collect();
        let (cell, mid_row) = (cells[cells.len() - 1], cells.len() < 2 || cells[cells.len() - 1].is_empty() || cells[cells.len() - 1].ends_with(['-', '.']));
        // The first row of numbers has no row before it to be compared with.
        if at <= first_data_line || whole.lines().nth(at - 1) == Some(last) {
            continue;
        }
        let _ = mid_row;
        if cell.is_empty() && cells.len() < 2 {
            continue;
        }
        if word_of(cut, line) == "PASS" {
            passed.push(format!("{cut:?}"));
        }
    }
    passed
}

#[test]
fn a_spur_file_cut_in_the_middle_of_any_row_is_no_pass() {
    let whole = "Spur offset (Hz),Spur (dBc)\n1000,-92.31\n5000,-90.25\n60000,-40.10\n";
    let passed = cuts(whole, "spur <= -80 dBc all", 2);
    assert!(passed.is_empty(), "passed: {passed:#?}");
}

#[test]
fn a_noise_curve_cut_in_the_middle_of_any_row_is_no_pass() {
    let whole = "Offset (Hz),Phase noise (dBc/Hz)\n1000,-90.12\n10000,-95.37\n100000,-60.55\n1000000,-70.11\n";
    let passed = cuts(whole, "L <= -85 dBc/Hz 1..1000 kHz", 2);
    assert!(passed.is_empty(), "passed: {passed:#?}");
}

// ---------------------------------------------------------------- 3. the probe scale

const HEAD: &str = "vin 10..14 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\n";

fn rating(spec: &str, hi: f64, scale: f64, ring: f64) -> Found {
    let y = node(hi, ring, 40., 4., 99);
    one(&bench(spec, ("s.csv", &wave(10_000, 0.5e-9, &[("SW (V)", &|t| y(t) * scale)]))), "switch rating").clone()
}

#[test]
fn a_wide_input_range_does_not_let_a_probe_of_ten_through() {
    // 4.5..60 V in, 24 V on the bench, and the node is read through a probe that divides by ten: 2.4 V. It is under 1.3 x 60 V
    // and over 0.7 x 4.5 V, so the range of any input of the converter takes it. The input of the capture is stated: the node
    // is judged only at a known input.
    let spec = "vin 4.5..60 V nominal 24 V\nvout 5 V ±2 %\nrated 4 A\nswitch rating 70 V\nfile switch s.csv node SW probe x10 vin 24 V\n";
    let real = rating(spec, 24., 1., 3.);
    assert_eq!(real.answer, Answer::Held, "{real:?}");
    let tenth = rating(spec, 24., 0.1, 3.);
    assert_ne!(tenth.answer, Answer::Held, "{tenth:?}");
}

#[test]
fn a_boost_read_through_a_wrong_probe_either_way_is_not_checked() {
    let spec = "vin 3..4.2 V nominal 3.7 V\nvout 12 V ±2 %\nrated 1 A\nswitch rating 20 V\nfile switch s.csv node SW probe x10\n";
    let real = rating(spec, 12., 1., 3.);
    assert_eq!(real.answer, Answer::Held, "{real:?}");
    for scale in [0.1, 10.] {
        let f = rating(spec, 12., scale, 3.);
        assert!(matches!(f.answer, Answer::NotChecked(_)), "x{scale}: {f:?}");
    }
}

#[test]
fn a_buck_read_ten_times_too_high_is_not_a_fail_or_a_pass_either() {
    let spec = format!("{HEAD}switch rating 14 V\nfile switch s.csv node SW\n");
    let f = rating(&spec, 12., 10., 3.);
    assert!(matches!(f.answer, Answer::NotChecked(_)), "{f:?}");
}

#[test]
fn a_node_of_a_flyback_over_its_input_and_the_reflected_voltage_is_still_judged() {
    // Vin 10..14 V, 12 V reflected: 24 V at the node, a rating of 36 V. The check has to take a node that is not the input.
    let spec = format!("{HEAD}switch rating 36 V\nfile switch s.csv node SW probe x10\n");
    let f = rating(&spec, 24., 1., 3.);
    assert_eq!(f.answer, Answer::Held, "{f:?}");
}

// ---------------------------------------------------------------- 4. dead time

fn dead(spec_line: &str, n: usize, dt: f64, y: &dyn Fn(f64) -> f64) -> Found {
    let spec = format!("{HEAD}{spec_line}\nfile switch s.csv node SW\n");
    one(&bench(&spec, ("s.csv", &wave(n, dt, &[("SW (V)", y)]))), "dead time").clone()
}

#[test]
fn a_period_with_no_dead_time_is_counted_in_every_period_it_is_found_in() {
    let line = "dead time 10..60 ns";
    for without in [0, 1, 3, 4] {
        let f = dead(line, 10_000, 0.5e-9, &node(12., 3., 40., 4., without));
        assert_ne!(f.answer, Answer::Held, "period {without}: {f:?}");
    }
    // Two periods
    let y = node(12., 3., 40., 4., 1);
    let z = node(12., 3., 40., 4., 3);
    let f = dead(line, 10_000, 0.5e-9, &|t| if t < 2e-6 { y(t) } else { z(t) });
    assert_ne!(f.answer, Answer::Held, "{f:?}");
    // None at all
    let f = dead(line, 10_000, 0.5e-9, &node(12., 3., 0., 4., 99));
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}

#[test]
fn a_good_converter_with_a_fast_edge_is_not_given_a_dead_time_of_0() {
    // Every period has its 40 ns, the edge takes 8 ns and a sample is 0.1013 ns: from one period to the next the samples fall
    // otherwise on the edge, and where two of them lie within 0.1 V of the low level, that is a rest, and "no dead time".
    let f = dead("dead time 10..60 ns", 118_000, 0.1013e-9, &node(12., 3., 40., 8., 99));
    // From the node alone it is an estimate, inside the limits and not judged.
    assert!(matches!(&f.answer, Answer::NotChecked(w) if w.contains("add the gate channels")) && f.value.is_some_and(|v| (10e-9..=60e-9).contains(&v)), "{f:?}");
}

// ---------------------------------------------------------------- 5. the inrush at the start of the capture

fn inrush(limit: f64, bump: &dyn Fn(f64) -> f64) -> Found {
    let volts = |t: f64| (t / 4e-3).min(1.) * 5.;
    let amps = |t: f64| 2.9 * (-t / 50e-6).exp() + 0.05 + bump(t);
    let text = wave(2000, 5e-6, &[("VOUT (V)", &volts), ("I(VIN) (A)", &amps)]);
    let c = bench(&format!("{HEAD}inrush <= {limit} A\nfile start s.csv output VOUT input I(VIN)\n"), ("s.csv", &text));
    one(&c, "inrush").clone()
}

#[test]
fn an_inrush_whose_second_sample_is_the_highest_is_no_pass_either() {
    // The same capture that was triggered too late, with a little ripple on the current: the second sample is 2.994 A, the first
    // 2.95 A. One sample before the capture it was 3.205 A, over the limit of 3.1 A.
    for (at, by) in [(1., 0.32), (2., 0.6), (3., 0.88)] {
        let f = inrush(3.1, &|t| if (t - at * 5e-6).abs() < 1e-7 { by } else { 0. });
        assert_ne!(f.answer, Answer::Held, "highest at sample {at}: {f:?}");
    }
}

// ---------------------------------------------------------------- 6. on the limit

#[test]
fn a_miss_by_a_part_in_ten_to_the_eleven_still_fails() {
    // 3.3 V less 3.333 V is 1 % exactly; 90 % exactly. A limit that is a hair beyond them is missed.
    let table = "Vin (V),Iin (A),Vout (V),Iout (A)\n12,0.056,3.333,0.1\n12,1.1,3.3,3.6\n";
    let spec = |reg: &str, eff: &str| format!("vin 10..14 V nominal 12 V\nvout 3.3 V ±2 %\nrated 3.6 A\nload regulation <= {reg} %\nefficiency >= {eff} % at 3.6 A\nfile table t.csv\n");
    let c = bench(&spec("0.99999999999", "90.0000000001"), ("t.csv", table));
    assert_eq!((&one(&c, "load").answer, &one(&c, "eff").answer), (&Answer::Crossed, &Answer::Crossed), "{:?} {:?}", one(&c, "load"), one(&c, "eff"));
}

#[test]
fn a_value_on_a_limit_of_zero_or_of_a_small_scale_does_not_fail() {
    // 0 % of load regulation: both rows give the same Vout.
    let table = "Vin (V),Iin (A),Vout (V),Iout (A)\n12,0.056,3.3,0.1\n12,1.1,3.3,3.6\n";
    let spec = "vin 10..14 V nominal 12 V\nvout 3.3 V ±2 %\nrated 3.6 A\nload regulation <= 0 %\nfile table t.csv\n";
    let c = bench(spec, ("t.csv", table));
    assert_ne!(one(&c, "load").answer, Answer::Crossed, "{:?}", one(&c, "load"));
}

// ---------------------------------------------------------------- 7. a link that falls short

fn say(line: &[&str]) -> (String, i32) {
    cli(&line.iter().map(|s| (*s).to_string()).collect::<Vec<_>>())
}

fn link(sender: &str, json: bool) -> (String, i32) {
    let mut a = vec!["budget", "frequency=2.44GHz", "distance=100km", "gain=0", "other-losses=3", "noise-figure=6", "bandwidth=1MHz", "signal=10"];
    let s = format!("sender={sender}");
    a.push(&s);
    if json {
        a.push("--json");
    }
    say(&a)
}

#[test]
fn a_link_that_falls_short_exits_3_in_text_and_in_json_and_one_that_reaches_does_not() {
    // 35.22 dB short at 10 dBm: 3 in both. 45.22 dBm sent: exactly enough to hear, and 55 dBm: 20 dB to spare.
    for json in [false, true] {
        assert_eq!(link("10", json).1, 3, "short, json {json}");
        assert_eq!(link("44", json).1, 3, "short by 1.2 dB, json {json}");
        assert_eq!(link("46", json).1, 0, "to spare, json {json}: {}", link("46", json).0);
        assert_eq!(link("55", json).1, 0, "to spare, json {json}");
    }
    let (text, _) = link("10", true);
    assert!(text.contains("\"verdict\": \"FAIL\""), "{text}");
}

#[test]
fn a_link_with_no_spare_at_all_is_not_a_fail_by_the_last_digits() {
    // Walk the sender over the point where "to spare" is 0 dB, one step of the last digit at a time.
    let spare = |s: f64, json: bool| {
        let (text, code) = link(&format!("{s:.17e}"), json);
        let j: serde_json::Value = serde_json::from_str(&link(&format!("{s:.17e}"), true).0).unwrap();
        let v = j["outputs"].as_array().unwrap().iter().find(|o| o["key"] == "to-spare").unwrap()["value"].as_f64().unwrap();
        (v, code, text)
    };
    // 10 dBm and 35.2243 dB short: find the sender that makes it 0 by bisection on the value itself.
    let (mut lo, mut hi) = (10., 60.);
    for _ in 0..200 {
        let mid = (lo + hi) / 2.;
        if spare(mid, true).0 < 0. { lo = mid } else { hi = mid }
    }
    let mut wrong = vec![];
    let mut s = lo;
    for _ in 0..6 {
        let (v, code, _) = spare(s, true);
        if v.abs() < 1e-9 && code == 3 {
            wrong.push(format!("sender {s:.17e}: spare {v:e}, exit {code}"));
        }
        s = f64::from_bits(s.to_bits() + 1);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
