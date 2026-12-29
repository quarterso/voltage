//! Tester's tests for voltage/b21-qa-sim, the app side: a rough answer held against a limit, and the clock start-up
//! range on its edges. A red test here is a fault unless its comment says the expectation is in doubt.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use quarter_schematic::{Item, Sheet};
use voltage::bench::{bench, limits, Answer, Bench};
use voltage::sim_check::{check, exit, limits as sim_limits};
use voltage::work::work;

fn drawing(lines: &[&str]) -> voltage::work::Answer {
    let mut s: Sheet = voltage::samples::SAMPLES.iter().find(|x| x.id == "rc").unwrap().sheet();
    for (k, l) in lines.iter().enumerate() {
        s.items.push(Item::Text { at: (96, 500 + 32 * k as i32), text: l.to_string(), command: true, look: "Left 2".into() });
    }
    work(&s, "t", None, &AtomicBool::new(false))
}

/// (The builder renamed its source from V1 to V9: the rc drawing has a V1.)
/// Lamps of a real board whose chip was left out (the case of spice/tests/silent.rs): its answer is taken before rest.
const LAMPS: [&str; 9] = ["R101 V5 0 2.2k", "D606 V5 n006 L", "R605 n002 n004 2.2k", "D605 V5 n002 L", "R705 M2 FB 10k", "D702 M2 n011 L", "R706 FB 0 2.2k", "V9 V5 0 5", ".model L D(Is=1e-22 N=1.9 Rs=4 Eg=2.2)"];

#[test]
fn qa_a_limit_inside_the_digits_that_were_not_checked_is_not_a_pass() {
    let a = drawing(&LAMPS);
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    let rough = a.doubts.iter().find(|d| d.text.contains("had come to rest")).unwrap_or_else(|| panic!("no rough doubt: {:?}", a.doubts));
    // "... the voltage of NAME still moved by X (within 0.1 % or 1 uV), so digits finer than that are not checked"
    let at = rough.text.find("the voltage of ").unwrap_or_else(|| panic!("the rough unknown is not a node (expectation does not apply): {}", rough.text)) + 15;
    let net = rough.text[at..].split_whitespace().next().unwrap().to_string();
    let rest = a.plots.iter().find(|p| p.title == "Operating point").unwrap();
    let v = rest.series.iter().find(|s| s.name.eq_ignore_ascii_case(&format!("V({net})"))).unwrap_or_else(|| panic!("no V({net}) at rest")).values[0];
    // Half of 0.1 % above the value: inside the digits that the doubt says are not checked.
    let limit = v + 0.5e-3 * v.abs() + 1e-6;
    let verdicts = check(&a, &sim_limits(&format!("V({net}) value <= {limit} V")).unwrap());
    assert_eq!(verdicts.len(), 1, "{verdicts:?}");
    assert_ne!(verdicts[0].answer.word(), "PASS", "V({net}) = {v}, limit {limit}: the answer is only good to 0.1 %, and this reads PASS ({})", rough.text);
    assert_eq!(exit(&verdicts), 5);
    // From here on by the builder. The doubt is the reason, a FAIL is not made of those digits either, and a limit that is
    // far away is still a pass or a fail.
    assert!(verdicts[0].answer.why().contains(&rough.text), "{}", verdicts[0].answer.why());
    let word = |limit: f64| check(&a, &sim_limits(&format!("V({net}) value <= {limit} V")).unwrap())[0].answer.word().to_string();
    assert_eq!(word(v - 0.5e-3 * v.abs() - 0.5e-6), "Not checked");
    assert_eq!((word(v + 1.).as_str(), word(v - 1.).as_str()), ("PASS", "FAIL"));
    // The same in every step.
    let mut lines = LAMPS.to_vec();
    lines.push(".temp 25 27");
    let a = drawing(&lines);
    let steps = check(&a, &sim_limits(&format!("V({net}) value <= {limit} V")).unwrap());
    assert!(a.rough.is_some() && steps.len() == 2, "{steps:?}");
    assert!(steps.iter().all(|v| v.answer.word() != "PASS" || v.value.unwrap() < limit - 1e-3 * limit.abs()), "{steps:?}");
}

#[test]
fn a_capture_is_not_judged_by_digits_that_the_run_doubts() {
    use voltage::against::{band, undecided, Tolerance};
    let (t, sim) = ([0., 1., 2.], [5., 5., 5.]);
    let tol = Tolerance { volts: 0.1, seconds: 0. };
    let doubted = voltage::work::Answer { rough: Some("V(a) still moved".into()), ..Default::default() };
    let sure = voltage::work::Answer::default();
    // 5 V is good to 5 mV here. 0.099 and 0.102 away of a band of 0.1 are within that; 0.05 and 0.2 are not.
    for (off, open) in [(0.099, true), (0.102, true), (0.05, false), (0.2, false)] {
        let cap = [5. + off; 3];
        assert_eq!(undecided(&doubted, (&t, &cap), (&t, &sim), 0., tol).is_some(), open, "{off}");
        assert_eq!(undecided(&sure, (&t, &cap), (&t, &sim), 0., tol), None);
        assert_eq!(band((&t, &cap), (&t, &sim), 0., tol).outside > 0, off > 0.1);
    }
    let why = undecided(&doubted, (&t, &[5.099; 3]), (&t, &sim), 0., tol).unwrap();
    assert!(why.starts_with("not checked") && why.contains("V(a) still moved"), "{why}");
}

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-qa-clock-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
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

fn round(v: f64) -> f64 {
    (v * 1e5).round() / 1e5
}

fn up(from: f64, over: f64, v: f64) -> impl Fn(f64) -> f64 {
    move |t| round(v * ((t - from) / over).clamp(0., 1.))
}

/// A clock of period 0.5 ms from `from` ms, edges of 0.1 ms, full cycles at once.
fn clock(from: f64) -> impl Fn(f64) -> f64 {
    move |t| {
        if t < from - 1e-9 {
            return 0.4;
        }
        let phase = (((t - from) / 0.5 + 1e-9).fract()) * 0.5;
        let (rise, fall) = ((phase / 0.1).clamp(0., 1.), ((phase - 0.25) / 0.1).clamp(0., 1.));
        round(0.4 + 2.9 * (rise - fall))
    }
}

fn csv(curves: &[(&str, &dyn Fn(f64) -> f64)]) -> String {
    let head = curves.iter().fold("Time (s)".to_string(), |a, (n, _)| format!("{a},{n} (V)"));
    (0..400).fold(head + "\n", |a, i| {
        let ms = f64::from(i) * 0.05;
        a + &format!("{:e}", ms * 1e-3) + &curves.iter().map(|(_, c)| format!(",{}", c(ms))).collect::<String>() + "\n"
    })
}

fn one(text: &str, from: f64) -> (Option<f64>, Answer, Bench) {
    let rail = up(1., 1., 3.3);
    let clk = clock(from);
    let f = Folder::new(&[("a.csv", &csv(&[("3V3", &rail), ("CLK", &clk)]))]);
    let b = bench(&f.0, limits(text).unwrap()).unwrap();
    assert_eq!(b.verdicts.len(), 1, "{:?}", b.verdicts);
    (b.verdicts[0].value, b.verdicts[0].answer.clone(), b)
}

#[test]
fn qa_a_startup_exactly_on_the_lower_end_is_not_called_a_pass() {
    // 3V3 is at 90 % at 1.9 ms. The clock's first edge crosses the middle at 1.85 + 0.05 = 1.9 ms: start-up 0, on the
    // lower end of 0..2 ms. Too close to call is Not checked, never a PASS (and never a FAIL by rounding).
    let (v, a, _) = one("CLK startup 0..2 ms after 3V3", 1.85);
    assert!(v.is_some_and(|v| v.abs() < 1e-6), "{v:?}");
    assert!(matches!(a, Answer::NotChecked(_)), "{a:?}");
}

#[test]
fn qa_the_range_with_other_spellings_keeps_its_lower_end() {
    // Clock from 1 ms: crossing at 1.05 ms, 0.85 ms before its rail is up (the case of the builder's test).
    for text in ["CLK startup 0..2 ms after 3V3", "CLK startup 0.0..2 ms after 3V3", "CLK startup 0 s..2 ms after 3V3", "CLK startup 0..2ms after 3V3", "CLK startup 0 ..2 ms after 3V3", "CLK startup >= 0 ms after 3V3"] {
        let (v, a, _) = one(text, 1.);
        assert!(v.is_some_and(|v| (v + 0.85e-3).abs() < 1e-6), "{text}: {v:?}");
        assert_eq!(a, Answer::Crossed, "{text}");
    }
}
