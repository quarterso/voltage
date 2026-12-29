//! The header of a capture against its columns. A file says "Sample Interval 1.0 us" and its times step by 0.1 us: "CH1 rise
//! time <= 5 us" passed with 4 us, and by the header it is 40 us. Every file here is made up, and each bad one has a good
//! twin that has to keep its verdict.

use std::path::PathBuf;
use std::process::Command;

use voltage::against::untimed;
use voltage::bench::{bench, limits, Answer, Bench};
use voltage::converter::converter;
use voltage::scope::{compare, read_table_text, time_differs, Tolerance};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-header-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        files.iter().for_each(|(n, t)| std::fs::write(dir.join(n), t).unwrap());
        Folder(dir)
    }

    fn voltage(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

const WRONG: &str = "Record Length,2000\nSample Interval,1.0e-06\n";
const GOOD: &str = "Record Length,2000\nSample Interval,1.0e-07\n";

/// Four periods of 50 us, a sample every 0.1 us: up from 0 to 5 V in 5 us, so 4 us from 10 to 90 %, down at once.
fn pulse(i: usize) -> f64 {
    match i % 500 { k if k < 100 => 0., k if k < 150 => 0.1 * (k - 99) as f64, k if k < 400 => 5., _ => 0. }
}

fn pulses(head: &str, title: &str) -> String {
    (0..2000).fold(format!("{head}{title}\n"), |a, i| a + &format!("{:.9},{:.1}\n", i as f64 * 1e-7, pulse(i)))
}

fn held(text: &str, ask: &str) -> Bench {
    let f = Folder::new(&[("a.csv", text)]);
    let b = bench(&f.0, limits(ask).unwrap()).unwrap();
    assert!(b.files[0].refused.is_none(), "{:?}", b.files[0].refused);
    b
}

fn answers(text: &str, ask: &str) -> Vec<Answer> {
    held(text, ask).verdicts.into_iter().map(|v| v.answer).collect()
}

fn both_numbers(a: &Answer) -> bool {
    matches!(a, Answer::NotChecked(w) if w.contains("1.00 µs") && w.contains("100 ns"))
}

const ON_TIME: [&str; 6] = ["CH1 rise time <= 5 us", "CH1 fall time <= 5 us", "CH1 frequency 19..21 kHz", "CH1 period 48..52 us", "CH1 max <= 5.5 V from 10 us to 60 us", "bandwidth 1 MHz\nCH1 RMS <= 5 V"];

#[test]
fn a_limit_on_time_is_not_checked_when_the_header_has_another_sample_interval() {
    for ask in ON_TIME {
        let (wrong, good) = (answers(&pulses(WRONG, "Time (s),CH1 (V)"), ask), answers(&pulses(GOOD, "Time (s),CH1 (V)"), ask));
        assert!(wrong.len() == 1 && both_numbers(&wrong[0]), "{ask}: {wrong:?}");
        assert_eq!(good, [Answer::Held], "{ask}");
    }
}

#[test]
fn a_limit_on_voltage_keeps_its_verdict_beside_a_wrong_sample_interval() {
    let ask = "CH1 max <= 5.5 V\nCH1 mean <= 3.5 V\nCH1 duty 45..65 %\nCH1 max <= 4 V";
    let b = held(&pulses(WRONG, "Time (s),CH1 (V)"), ask);
    let words: Vec<&str> = b.verdicts.iter().map(|v| v.answer.word()).collect();
    assert_eq!((words, b.exit()), (vec!["PASS", "PASS", "PASS", "FAIL"], 3), "{:?}", b.verdicts);
    assert_eq!(held(&pulses(WRONG, "Time (s),CH1 (V)"), "CH1 max <= 5.5 V\nCH1 rise time <= 5 us").exit(), 5);
    // The report names it, and a good file has no note at all.
    assert!(time_differs(&b.files[0].notes).is_some());
    assert!(held(&pulses(GOOD, "Time (s),CH1 (V)"), ask).files[0].notes.is_empty());
}

/// CH1 comes up in 5 us from 50 us on, and CH2 4 us later.
fn power_up(head: &str) -> String {
    let up = |i: usize, at: usize| 3.3 * (i.saturating_sub(at) as f64 / 50.).min(1.);
    (0..2000).fold(format!("{head}Time (s),CH1 (V),CH2 (V)\n"), |a, i| a + &format!("{:.9},{:.4},{:.4}\n", i as f64 * 1e-7, up(i, 500), up(i, 540)))
}

#[test]
fn the_order_of_two_rails_is_not_checked_by_a_time_that_the_header_contradicts() {
    for ask in ["CH2 after CH1 <= 10 us", "time from CH1 rising through 1.7 V to CH2 rising through 1.7 V <= 10 us"] {
        let wrong = answers(&power_up(WRONG), ask);
        assert!(wrong.len() == 1 && both_numbers(&wrong[0]), "{ask}: {wrong:?}");
        assert_eq!(answers(&power_up(GOOD), ask), [Answer::Held], "{ask}");
    }
}

/// A dip is volts and is found by counting samples. Only the recovery is a time.
#[test]
fn a_dip_keeps_its_verdict_beside_a_wrong_sample_interval_and_the_recovery_does_not() {
    // 10 us a sample. A load step at 1 ms, and 3V3 sags by `deep` volts, back after 0.5 ms.
    let step = |head: &str, deep: f64| (0..600).fold(format!("{head}Time (s),3V3 (V),I(3V3) (A)\n"), |a, i| {
        let ms = f64::from(i) * 0.01;
        let sag = if ms < 1. { 0. } else if ms < 1.1 { (ms - 1.) / 0.1 } else if ms < 1.6 { 1. - (ms - 1.1) / 0.5 } else { 0. };
        let load = 0.1 + 0.4 * ((ms - 1.) / 0.02).clamp(0., 1.);
        a + &format!("{:e},{:.5},{load:.5}\n", ms * 1e-3, 3.3 - deep * sag)
    });
    let (wrong, good) = ("Sample Interval,1.0e-04\n", "Sample Interval,1.0e-05\n");
    let dip = "accuracy 0.1 %\n3V3 dip <= 100 mV";
    for head in [wrong, good] {
        assert_eq!(answers(&step(head, 0.08), dip), [Answer::Held], "{head}");
        assert_eq!(answers(&step(head, 0.15), dip), [Answer::Crossed], "{head}");
    }
    let back = "accuracy 0.1 %\n3V3 recover <= 1 ms";
    let said = answers(&step(wrong, 0.08), back);
    assert!(matches!(&said[0], Answer::NotChecked(w) if w.contains("100 µs") && w.contains("10.0 µs")), "{said:?}");
    assert_eq!(answers(&step(good, 0.08), back), [Answer::Held]);
}

/// A TDS writes the settings in the first cells of the rows of data.
#[test]
fn settings_beside_the_data_are_compared_with_it_too() {
    let tds = |every: &str| {
        let set = ["Record Length,2.0e+03".to_string(), format!("Sample Interval,{every}"), "Source,CH1".into(), "Vertical Units,V".into(), "Horizontal Units,s".into()];
        (0..2000).fold(String::new(), |a, i| a + &format!("{},,{:.12},{:.5},\n", set.get(i).map_or(",", String::as_str), i as f64 * 1e-7, pulse(i)))
    };
    let ask = "CH1 rise time <= 5 us";
    let wrong = answers(&tds("1.0e-06"), ask);
    assert!(wrong.len() == 1 && both_numbers(&wrong[0]), "{wrong:?}");
    assert_eq!(answers(&tds("1.0e-07"), ask), [Answer::Held]);
}

/// The rate of the instrument stands over an export of the screen, or a tool thinned the file out: honest, and told.
#[test]
fn a_header_that_can_honestly_differ_is_a_warning_and_no_verdict_changes() {
    for head in ["Sample Rate,1.0 GSa/s\n", "Record Length,20000\nSample Interval,1.0e-08\n"] {
        let b = held(&pulses(head, "Time (s),CH1 (V)"), "CH1 rise time <= 5 us");
        assert!(b.files[0].notes.iter().any(|n| n.starts_with("Warning: the header ")), "{:?}", b.files[0].notes);
        assert!(time_differs(&b.files[0].notes).is_none());
    }
    let rate = |head: &str| answers(&pulses(head, "Time (s),CH1 (V)"), "CH1 rise time <= 5 us");
    assert_eq!(rate("Sample Rate,1.0 GSa/s\n"), [Answer::Held]);
    // More rows than the header lists are all used.
    assert_eq!(rate("Record Length,1000\nSample Interval,1.0e-07\n"), [Answer::Held]);
    // With the number of its own samples a rate has to agree.
    assert!(both_numbers(&rate("#Sample rate: 1000000Hz\n#Samples: 2000\n")[0]));
    assert_eq!(rate("#Sample rate: 10000000Hz\n#Samples: 2000\n"), [Answer::Held]);
}

#[test]
fn a_unit_in_the_header_and_another_over_the_column_pass_no_limit_in_volts() {
    // 0 to 5 of the file are mV by the title and V by the header.
    let clash = pulses("Vertical Units,V\n", "Time (s),CH1 (mV)");
    let said = answers(&clash, "CH1 max <= 1 V\nCH1 rise time <= 5 us");
    assert!(matches!(&said[0], Answer::NotChecked(w) if w.contains("the unit V") && w.contains("mV")), "{said:?}");
    assert_eq!(said[1], Answer::Held, "a time does not need the unit");
    // The person can say it, and then the numbers of the file are volts.
    assert_eq!(answers(&clash, "CH1 unit V\nCH1 max <= 5.5 V\nCH1 max <= 1 V"), [Answer::Held, Answer::Crossed]);
    // A current probe is not guessed onto such a channel.
    assert!(matches!(&answers(&clash, "CH1 probe 100 mV per A\nCH1 max <= 60 A")[0], Answer::NotChecked(w) if w.contains("the unit V")));
    // The same unit twice, and a title without one.
    for (head, title) in [("Vertical Units,V\n", "Time (s),CH1 (V)"), ("Vertical Units,V\n", "Time (s),CH1"), ("Vertical Units,CH1:V\n", "Time (s),CH1 (V)"), ("Vertical Units,mV\n", "Time (s),CH1 (mV)")] {
        assert_eq!(answers(&pulses(head, title), "CH1 max <= 5.5 V"), [Answer::Held], "{head} {title}");
    }
}

/// "Vertical Units,V,A" stands over two channels. The first one was taken for both, and 3.3 A passed a limit in volts.
#[test]
fn each_channel_has_the_unit_over_its_own_column() {
    let text = power_up("Vertical Units,V,A\n").replace("CH1 (V),CH2 (V)", "CH1,CH2");
    let said = answers(&text, "CH1 max <= 3.6 V\nCH2 max <= 3.6 V\nCH2 max <= 3.6 A");
    assert!(said[0] == Answer::Held && matches!(&said[1], Answer::NotChecked(w) if w.contains("is in A")) && said[2] == Answer::Held, "{said:?}");
    // One unit alone is for all of them, as an MSO64 writes it.
    let text = power_up("Vertical Units,V\n").replace("CH1 (V),CH2 (V)", "CH1,CH2");
    assert_eq!(answers(&text, "CH2 max <= 3.6 V"), [Answer::Held]);
}

#[test]
fn a_capture_laid_over_a_run_or_beside_another_one_says_that_its_times_are_not_known() {
    let read = |head: &str| read_table_text(&pulses(head, "Time (s),CH1 (V)")).unwrap().0;
    assert!(untimed(&read(WRONG)).is_some_and(|w| w.contains("1.00 µs")) && untimed(&read(GOOD)).is_none());
    let unchecked = |a: &str, b: &str| compare(&read(a), &read(b), &Tolerance::default()).unwrap().not_checked;
    assert!(unchecked(GOOD, WRONG).iter().any(|n| n.contains("1.00 µs") && n.contains("100 ns")));
    // A warning is no difference between two files.
    assert!(unchecked(GOOD, "Sample Rate,1.0 GSa/s\n").is_empty() && unchecked(GOOD, "").is_empty());
}

#[test]
fn a_converter_is_not_timed_by_a_contradicted_time() {
    // 0 to 5 V in 4 ms from 1 ms on, and a ripple of 500 kHz.
    let start = |head: &str| (0..2000).fold(format!("{head}Time (s),VOUT (V)\n"), |a, i| a + &format!("{:.6},{:.4}\n", f64::from(i) * 5e-6, ((f64::from(i) * 5e-6 - 1e-3) / 4e-3).clamp(0., 1.) * 5.));
    let ripple = |head: &str| (0..1000).fold(format!("{head}Time (s),VOUT (V)\n"), |a, i| a + &format!("{:.9},{:.6}\n", f64::from(i) * 1e-8, 0.02 * (f64::from(i) * 1e-8 * 5e5 * std::f64::consts::TAU).sin()));
    let ask = |lines: &str, capture: &str| {
        let text = format!("vin 10..14 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\n{lines}");
        let f = Folder::new(&[("converter.txt", text.as_str()), ("c.csv", capture)]);
        converter(&f.0).unwrap().found[0].answer.clone()
    };
    let timed = "soft-start <= 9 ms\nfile start c.csv output VOUT\n";
    assert!(matches!(ask(timed, &start("Sample Interval,5.0e-05\n")), Answer::NotChecked(w) if w.contains("50.0 µs") && w.contains("5.00 µs")));
    assert_eq!(ask(timed, &start("Sample Interval,5.0e-06\n")), Answer::Held);
    // How many samples a period of the bandwidth has is not known, so a peak may lie between two of them. What was seen fails.
    let with = |most: &str| format!("ripple <= {most}\nfile ripple c.csv bandwidth 20 MHz\n");
    assert!(matches!(ask(&with("50 mV"), &ripple("Sample Interval,1.0e-07\n")), Answer::NotChecked(w) if w.contains("100 ns")));
    assert_eq!(ask(&with("30 mV"), &ripple("Sample Interval,1.0e-07\n")), Answer::Crossed);
    assert_eq!(ask(&with("50 mV"), &ripple("Sample Interval,1.0e-08\n")), Answer::Held);
}

/// A switch node as in tests/converter.rs: a diode drop, up to 12 V in 4 ns, and a ringing up to 17.5 V. The peak is volts.
#[test]
fn a_switch_node_over_its_rating_still_fails_beside_a_wrong_sample_interval() {
    let volts = |t: f64| match t * 1e9 {
        n if n < 200. => 0.,
        n if n < 240. => -0.7,
        n if n < 244. => -0.7 + 12.7 * (n - 240.) / 4.,
        n if n < 800. => { let u = t - 244e-9; 12. + 6. * (-u / 30e-9).exp() * (std::f64::consts::TAU * 100e6 * u).sin() }
        n if n < 804. => 12. - 12. * (n - 800.) / 4.,
        _ => 0.,
    };
    let node = |head: &str| (0..4800).fold(format!("{head}Time (s),SW (V)\n"), |a, i| a + &format!("{:e},{:.6}\n", f64::from(i) * 0.25e-9, volts(f64::from(i) * 0.25e-9)));
    let ask = |rating: &str, capture: &str| {
        let text = format!("vin 10..14 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\nswitch rating {rating}\nfile switch s.csv node SW probe x10\n");
        let f = Folder::new(&[("converter.txt", text.as_str()), ("s.csv", capture)]);
        converter(&f.0).unwrap().found[0].answer.clone()
    };
    let (wrong, good) = (node("Sample Interval,2.5e-09\n"), node("Sample Interval,2.5e-10\n"));
    assert_eq!(ask("15 V", &good), Answer::Crossed);
    assert_eq!(ask("15 V", &wrong), Answer::Crossed);
    assert_eq!(ask("20 V", &good), Answer::Held);
    let said = ask("20 V", &wrong);
    assert!(matches!(&said, Answer::NotChecked(w) if w.contains("250 ps")), "{said:?}");
}

#[test]
fn the_eye_the_fit_and_align_do_not_use_a_contradicted_time() {
    // 80 bits of 10 ns, a sample every 0.1 ns, edges of 1 ns.
    let bits: Vec<f64> = "00000110000101000111100100010110011101010011111010000111000100100110110101101111".bytes().map(|c| f64::from(c - b'0')).collect();
    let eye = |head: &str| (0..8000).fold(format!("{head}Time (s),CH1 (V)\n"), |a, i| {
        let t = f64::from(i) * 0.1;
        let v = (1..80).fold(bits[0], |v, k| v + (bits[k] - bits[k - 1]) * (t - k as f64 * 10. + 0.5).clamp(0., 1.));
        a + &format!("{:e},{v:.6}\n", t * 1e-9)
    });
    // 220 nF through 4.7 kohm: tau = 1.034 ms.
    let decay = |head: &str| (0..=800).fold(format!("{head}Time (s),CH1 (V)\n"), |a, k| { let t = f64::from(k) * 1e-5; a + &format!("{t:.6},{:.5}\n", (5. * (-t / 1.034e-3).exp() / 0.03125).round() * 0.03125) });
    let trigger = |head: &str, first: f64, rail: &str| (0..10).fold(format!("{head}Time (s),EN (V),{rail} (V)\n"), |a, i| a + &format!("{:.3},{},{}\n", first + f64::from(i) * 0.001, if i >= 4 { 3.3 } else { 0. }, if i >= 6 { 1.8 } else { 0. }));
    let f = Folder::new(&[
        ("eye.csv", &eye("Sample Interval,1.0e-10\n")), ("eye10.csv", &eye("Sample Interval,1.0e-09\n")),
        ("fit.csv", &decay("Sample Interval,1.0e-05\n")), ("fit10.csv", &decay("Sample Interval,1.0e-04\n")),
        ("a.csv", &trigger("Sample Interval,1.0e-03\n", 0., "1V8")), ("b.csv", &trigger("Sample Interval,1.0e-03\n", 10., "3V3")), ("b10.csv", &trigger("Sample Interval,1.0e-02\n", 10., "3V3")),
    ]);
    let eye = |file: &str| f.voltage(&["eye", file, "--channel", "CH1", "--rate", "100", "--level", "0.5", "--height", "0.5"]);
    let (code, said) = eye("eye10.csv");
    assert!(code == 5 && said.contains("The header and the time column are different"), "{code} {said}");
    let (code, said) = eye("eye.csv");
    assert_eq!(code, 0, "{said}");
    let fit = |file: &str| f.voltage(&["fit", file, "--x", "Time (s)", "--y", "CH1 (V)", "--model", "exp", "--x-from", "0", "--r", "4.7 kohm +- 1 %", "--c", "220 nF +- 5 %"]);
    let (code, said) = fit("fit10.csv");
    assert!(code == 5 && said.contains("The header and the time column are different"), "{code} {said}");
    let (code, said) = fit("fit.csv");
    assert_eq!(code, 0, "{said}");
    let align = |b: &str, to: &str| f.voltage(&["align", "a.csv", b, "--on", "EN", "--level", "1.65", "--to", to]);
    let (code, said) = align("b10.csv", "no.csv");
    assert!(code == 2 && said.contains("The header and the time column are different") && !f.0.join("no.csv").exists(), "{code} {said}");
    let (code, said) = align("b.csv", "yes.csv");
    assert_eq!(code, 0, "{said}");
}
