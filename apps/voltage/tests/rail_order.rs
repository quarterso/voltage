//! The order and the delay between rails, from captures in one folder: `CH2 after CH1 1..5 ms`. What cannot be judged is
//! Not checked, with the reason, and is never a pass. The captures are made up here: 0.1 ms between samples, 30 ms long,
//! each rail a straight rise from 0 to its level and flat after it.

use std::path::PathBuf;

use voltage::bench::{bench, limits, Answer, Bench};
use voltage::bench_out;

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-rails-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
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

/// A rail: 0 V until `from` ms, then a straight rise to `v` volts in `over` ms.
fn up(from: f64, over: f64, v: f64) -> impl Fn(f64) -> f64 {
    move |t| (v * ((t - from) / over).clamp(0., 1.) * 1e5).round() / 1e5
}

/// The curves as columns, 300 samples of 0.1 ms.
fn csv(names: &[&str], curves: &[&dyn Fn(f64) -> f64]) -> String {
    let head = names.iter().fold("Time (s)".to_string(), |a, n| format!("{a},{n} (V)"));
    (0..300).fold(head + "\n", |a, i| {
        let ms = f64::from(i) * 0.1;
        a + &format!("{:e}", ms * 1e-3) + &curves.iter().map(|c| format!(",{}", c(ms))).collect::<String>() + "\n"
    })
}

/// CH1 reaches 90 % of 3.3 V at 3.8 ms and 50 % at 3.0 ms, CH2 reaches 90 % of 1.8 V at 8.6 ms and 50 % at 7.0 ms: 4.8 ms
/// apart at 90 %, 4.0 ms at 50 %.
fn two() -> String {
    csv(&["CH1", "CH2"], &[&up(2., 2., 3.3), &up(5., 4., 1.8)])
}

fn held(files: &[(&str, &str)], text: &str) -> Bench {
    let f = Folder::new(files);
    bench(&f.0, limits(text).unwrap()).unwrap()
}

fn one(files: &[(&str, &str)], text: &str) -> (Option<f64>, Answer, Bench) {
    let b = held(files, text);
    assert_eq!(b.verdicts.len(), 1, "{:?}", b.verdicts);
    (b.verdicts[0].value, b.verdicts[0].answer.clone(), b)
}

fn near(v: Option<f64>, want: f64) {
    assert!(v.is_some_and(|v| (v - want).abs() < 1e-6), "{v:?} is not {want}");
}

fn margin(b: &Bench) -> f64 {
    bench_out::verdicts(b)[0].1.margin().expect("a margin").amount
}

#[test]
fn in_order_and_in_time_passes_with_its_margin() {
    let (v, a, b) = one(&[("a.csv", &two())], "CH2 after CH1 3..6 ms");
    near(v, 4.8e-3);
    assert_eq!(a, Answer::Held);
    // The nearer end of 3..6 ms is 6 ms, which is 1.2 ms away.
    assert!((margin(&b) - 1.2e-3).abs() < 1e-6);
    let table = bench_out::verdicts(&b)[0].1.clone();
    assert_eq!((table.what.as_str(), table.place[1].as_str(), table.unit.as_str()), ("Rail delay", "CH2", "s"));
    assert!(table.found.contains("after CH1"), "{}", table.found);
}

#[test]
fn too_late_fails_with_a_negative_margin() {
    let (v, a, b) = one(&[("a.csv", &two())], "CH2 after CH1 1..3 ms");
    near(v, 4.8e-3);
    assert_eq!(a, Answer::Crossed);
    assert!((margin(&b) + 1.8e-3).abs() < 1e-6);
}

#[test]
fn too_early_fails_and_at_least_and_at_most_are_read() {
    let (_, a, _) = one(&[("a.csv", &two())], "CH2 after CH1 >= 6 ms");
    assert_eq!(a, Answer::Crossed);
    let (_, a, _) = one(&[("a.csv", &two())], "CH2 after CH1 >= 0.5 ms");
    assert_eq!(a, Answer::Held);
    let (_, a, _) = one(&[("a.csv", &two())], "CH2 after CH1 <= 5 ms");
    assert_eq!(a, Answer::Held);
    let (_, a, _) = one(&[("a.csv", &two())], "CH2 after CH1 <= 4 ms");
    assert_eq!(a, Answer::Crossed);
}

/// CH2 comes up at 2 ms and CH1 at 5 ms: the other way round.
#[test]
fn the_wrong_order_fails() {
    let wrong = csv(&["CH1", "CH2"], &[&up(5., 2., 3.3), &up(2., 2., 1.8)]);
    let (v, a, b) = one(&[("a.csv", &wrong)], "CH2 after CH1 1..5 ms");
    near(v, -3e-3);
    assert_eq!(a, Answer::Crossed);
    assert!(margin(&b) < 0.);
    // Order only: CH1 should come first.
    let (v, a, _) = one(&[("a.csv", &wrong)], "CH1 before CH2");
    near(v, -3e-3);
    assert_eq!(a, Answer::Crossed);
    let (_, a, _) = one(&[("a.csv", &wrong)], "CH2 before CH1");
    assert_eq!(a, Answer::Held);
    // "At most" does not let a rail that came first pass.
    let (_, a, _) = one(&[("a.csv", &wrong)], "CH2 after CH1 <= 5 ms");
    assert_eq!(a, Answer::Crossed);
}

#[test]
fn order_only_lines_pass_in_order() {
    let (v, a, _) = one(&[("a.csv", &two())], "CH1 before CH2");
    near(v, 4.8e-3);
    assert_eq!(a, Answer::Held);
    let (_, a, _) = one(&[("a.csv", &two())], "CH2 after CH1");
    assert_eq!(a, Answer::Held);
}

#[test]
fn channels_in_different_files_are_not_checked() {
    let a = csv(&["CH1"], &[&up(2., 2., 3.3)]);
    let c = csv(&["CH2"], &[&up(5., 4., 1.8)]);
    let b = held(&[("a.csv", &a), ("b.csv", &c)], "CH2 after CH1 1..9 ms");
    assert!(!b.verdicts.is_empty() && b.verdicts.iter().all(|v| matches!(v.answer, Answer::NotChecked(_))), "{:?}", b.verdicts);
    let why: String = b.verdicts.iter().map(|v| v.answer.why().to_string()).collect();
    assert!(why.contains("CH1 is in a.csv, not in this file") && why.contains("clocks of their own"), "{why}");
    assert!(b.verdicts.iter().all(|v| v.value.is_none()));
}

/// A slow straight rise that never stops: it has no settled level, so there is no 90 % of it.
#[test]
fn a_rail_that_never_reaches_its_level_is_not_checked() {
    let slow = csv(&["CH1", "CH2"], &[&up(2., 2., 3.3), &up(5., 60., 1.8)]);
    let (v, a, _) = one(&[("a.csv", &slow)], "CH2 after CH1 1..50 ms");
    assert_eq!(v, None);
    assert!(matches!(&a, Answer::NotChecked(w) if w.contains("CH2 never reaches")), "{a:?}");
    // And a rail that does not move at all.
    let dead = csv(&["CH1", "CH2"], &[&up(2., 2., 3.3), &|_| 0.]);
    let (v, a, _) = one(&[("a.csv", &dead)], "CH2 after CH1 1..50 ms");
    assert!(v.is_none() && matches!(a, Answer::NotChecked(_)), "{a:?}");
}

#[test]
fn a_rail_already_up_when_the_capture_began_is_not_checked() {
    let down = |t: f64| (3.3 * (1. - ((t - 1.) / 2.).clamp(0., 1.)) * 1e5).round() / 1e5;
    let high = csv(&["CH1", "CH2"], &[&down, &up(5., 4., 1.8)]);
    let (v, a, _) = one(&[("a.csv", &high)], "CH2 after CH1 1..9 ms");
    assert_eq!(v, None);
    assert!(matches!(&a, Answer::NotChecked(w) if w.contains("CH1 was already up when the capture began")), "{a:?}");
}

#[test]
fn a_rail_that_rises_twice_is_not_checked() {
    let twice = |t: f64| up(5., 2., 1.8)(t) - up(12., 2., 1.8)(t) + up(18., 2., 1.8)(t);
    let two = csv(&["CH1", "CH2"], &[&up(2., 2., 3.3), &twice]);
    let (v, a, _) = one(&[("a.csv", &two)], "CH2 after CH1 1..30 ms");
    assert_eq!(v, None);
    assert!(matches!(&a, Answer::NotChecked(w) if w.contains("CH2 rises 2 times")), "{a:?}");
}

#[test]
fn the_level_can_be_named() {
    let t = two();
    let (v, a, _) = one(&[("a.csv", &t)], "CH2 after CH1 4.5..5.5 ms");
    near(v, 4.8e-3);
    assert_eq!(a, Answer::Held);
    let (v, a, b) = one(&[("a.csv", &t)], "CH2 after CH1 4.5..5.5 ms at 50 %");
    near(v, 4.0e-3);
    assert_eq!(a, Answer::Crossed);
    assert!((margin(&b) + 0.5e-3).abs() < 1e-6);
    let (_, a, _) = one(&[("a.csv", &t)], "CH2 after CH1 3.5..4.5 ms at 50 %");
    assert_eq!(a, Answer::Held);
}

#[test]
fn a_value_too_close_to_the_limit_is_not_called() {
    // 4.8 ms against a limit of 4.8 ms: closer than one sample.
    let (_, a, _) = one(&[("a.csv", &two())], "CH2 after CH1 4.8..9 ms");
    assert!(matches!(&a, Answer::NotChecked(w) if w.contains("within one sample interval")), "{a:?}");
}

#[test]
fn rails_sit_beside_other_limits_in_one_table_and_in_the_workbook() {
    let t = two();
    let b = held(&[("a.csv", &t)], "# Power up\nCH1 highest <= 4 V\nCH2 after CH1 3..6 ms [PWR-009]\nCH1 before CH2\n");
    assert_eq!(b.limits.title, "Power up");
    assert_eq!(b.verdicts.len(), 3);
    let r = bench_out::report(&b, "");
    assert_eq!(r.verdicts.len(), 3);
    assert_eq!(r.verdicts.iter().filter(|v| v.answer == Answer::Held).count(), 3, "{:?}", r.verdicts.iter().map(|v| (&v.what, &v.answer)).collect::<Vec<_>>());
    assert!(r.verdicts.iter().any(|v| v.what == "Rail delay (PWR-009)"));
    let json = bench_out::json(&b).to_string();
    assert!(json.contains("Rail delay") && json.contains("CH2 after CH1 3..6 ms"), "{json}");
}

#[test]
fn a_rail_line_alone_still_has_its_title_and_checks() {
    let b = held(&[("a.csv", &two())], "# Only order\nCH1 before CH2\n");
    assert_eq!((b.limits.title.as_str(), b.limits.all.len(), b.rails.len()), ("Only order", 1, 1));
}

#[test]
fn a_line_that_cannot_be_read_names_its_line() {
    for bad in ["CH2 after CH1 1..5", "CH2 after CH1 5..1 ms", "CH2 after CH1 1..5 ms at 150 %", "CH2 after CH1 1..5 kg", "CH2 after CH1 >= fast", "CH1 before CH2 1..5 ms", "CH2 after CH2", "CH2 after", "* after CH1 1..5 ms", "CH2 after CH1 1..5 ms at fifty"] {
        let e = limits(&format!("CH1 highest <= 3 V\n{bad}\n")).unwrap_err();
        assert!(e.starts_with("line 2,") && e.contains(bad), "{bad}: {e}");
    }
    // In the window the other lines still hold while a half written one has its number.
    let (ask, bad) = voltage::bench::limits_so_far("CH1 highest <= 3 V\nCH2 after CH1 1..\n").unwrap();
    assert_eq!((ask.limits.all.len(), bad.iter().map(|b| b.0).collect::<Vec<_>>()), (1, vec![2]), "{bad:?}");
}

/// Five example boards lie in tests/data/units, each with ONE channel in its file, so none has two rails to put in order.
#[test]
fn the_example_boards_have_one_rail_each_so_no_order_to_check() {
    let units = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/units");
    for n in 1..=5 {
        let b = voltage::bench::read(&units.join(format!("board-0{n}"))).unwrap();
        assert_eq!(b.rows.len(), 1, "board-0{n} now has {} channels in a file: add a rail order test for it", b.rows.len());
    }
    // The line is still read for them, and a rail that is not there is not checked.
    let b = held(&[("a.csv", &csv(&["CH1"], &[&up(2., 2., 3.3)]))], "CH2 after CH1 1..5 ms");
    assert!(b.verdicts.iter().all(|v| matches!(v.answer, Answer::NotChecked(_))));
}

/// "C1" is CH1 as other scopes write it. A rail held against itself is 0 ms late, inside every range around 0.
#[test]
fn a_rail_under_two_names_is_not_after_itself() {
    for line in ["C1 after CH1 -1..1 ms", "CH 1 after CH1 -1..1 ms"] {
        let (v, a, _) = one(&[("a.csv", &two())], line);
        assert!(v.is_none() && matches!(&a, Answer::NotChecked(w) if w.contains("the same channel")), "{line}: {v:?} {a:?}");
    }
    // Two rails under the other names are held as before: 4.8 ms apart.
    let (v, a, _) = one(&[("a.csv", &two())], "C2 after C1 3..6 ms");
    near(v, 4.8e-3);
    assert_eq!(a, Answer::Held);
}
