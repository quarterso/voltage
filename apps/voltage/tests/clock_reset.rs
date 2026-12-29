//! A clock's start-up and amplitude, and a reset's release after the rails: `CLK startup <= 2 ms after 3V3`,
//! `CLK amplitude >= 2.8 V`, `NRST release after 3V3 >= 1 ms`. What cannot be judged is Not checked, with the reason.
//! The captures are made up here: 0.05 ms between samples, 400 samples (20 ms), straight ramps on the 0.05 ms grid.

use std::path::PathBuf;

use voltage::bench::{bench, limits, Answer, Bench};
use voltage::bench_out;

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-clock-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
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

/// A rail or a reset: 0 V until `from` ms, then a straight rise to `v` volts in `over` ms.
fn up(from: f64, over: f64, v: f64) -> impl Fn(f64) -> f64 {
    move |t| round(v * ((t - from) / over).clamp(0., 1.))
}

/// One cycle of a clock at `phase` ms: high for the first half of `period`, edges of 0.1 ms, between `lo` and `top`.
fn cycle(phase: f64, period: f64, lo: f64, top: f64) -> f64 {
    let (rise, fall) = ((phase / 0.1).clamp(0., 1.), ((phase - period / 2.) / 0.1).clamp(0., 1.));
    round(lo + (top - lo) * (rise - fall))
}

/// A clock of period 0.5 ms that starts at `from` ms. Its first cycle is a runt that only reaches `runt` of the swing.
fn clock(from: f64, lo: f64, hi: f64, runt: f64) -> impl Fn(f64) -> f64 {
    move |t| {
        if t < from - 1e-9 {
            return lo;
        }
        let (n, phase) = (((t - from) / 0.5 + 1e-9).floor(), ((t - from) / 0.5 + 1e-9).fract() * 0.5);
        cycle(phase, 0.5, lo, if n == 0. { lo + runt * (hi - lo) } else { hi })
    }
}

/// A clock whose period grows by 12 % with every cycle: it never settles.
fn chirp(t: f64) -> f64 {
    let (mut start, mut period) = (2.4, 0.4);
    if t < start {
        return 0.;
    }
    while start + period <= t + 1e-9 {
        start += period;
        period *= 1.12;
    }
    cycle(t - start, period, 0., 3.3)
}

fn csv(names: &[&str], curves: &[&dyn Fn(f64) -> f64]) -> String {
    let head = names.iter().fold("Time (s)".to_string(), |a, n| format!("{a},{n} (V)"));
    (0..400).fold(head + "\n", |a, i| {
        let ms = f64::from(i) * 0.05;
        a + &format!("{:e}", ms * 1e-3) + &curves.iter().map(|c| format!(",{}", c(ms))).collect::<String>() + "\n"
    })
}

/// 3V3 reaches 90 % at 1.9 ms, 1V2 reaches 90 % at 1.4 ms. The reset reaches 50 % at 2.5 ms and 70 % at 2.7 ms.
/// The clock begins at 2.4 ms with a runt cycle (70 % of the swing, which is not a full cycle). Its second cycle is the
/// first full one, and its rising edge crosses the middle at 2.9 + 0.05 = 2.95 ms. Start-up: 2.95 - 1.9 = 1.05 ms.
/// Amplitude: 3.3 - 0.4 = 2.9 V.
fn board() -> String {
    csv(&["3V3", "1V2", "NRST", "CLK"], &[&up(1., 1., 3.3), &up(0.5, 1., 1.2), &up(2., 1., 3.3), &clock(2.4, 0.4, 3.3, 0.7)])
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

fn says(a: &Answer, part: &str) -> bool {
    matches!(a, Answer::NotChecked(w) if w.contains(part))
}

#[test]
fn startup_within_its_limit_passes_with_its_margin() {
    let (v, a, b) = one(&[("a.csv", &board())], "CLK startup <= 2 ms after 3V3");
    near(v, 1.05e-3);
    assert_eq!(a, Answer::Held);
    // The limit is 2 ms and the start-up 1.05 ms: 0.95 ms to spare.
    assert!((margin(&b) - 0.95e-3).abs() < 1e-6);
    let table = bench_out::verdicts(&b)[0].1.clone();
    assert_eq!((table.what.as_str(), table.place[1].as_str(), table.unit.as_str()), ("Clock start-up", "CLK", "s"));
    assert!(table.found.contains("after 3V3"), "{}", table.found);
}

#[test]
fn startup_over_its_limit_fails() {
    let (v, a, b) = one(&[("a.csv", &board())], "CLK startup <= 0.8 ms after 3V3");
    near(v, 1.05e-3);
    assert_eq!(a, Answer::Crossed);
    assert!((margin(&b) + 0.25e-3).abs() < 1e-6);
    // The rail's level can be named: 50 % of 3V3 is at 1.5 ms, so the start-up is 1.45 ms.
    let (v, a, _) = one(&[("a.csv", &board())], "CLK startup <= 2 ms after 3V3 at 50 %");
    near(v, 1.45e-3);
    assert_eq!(a, Answer::Held);
}

#[test]
fn a_startup_range_from_zero_keeps_its_lower_end() {
    // 3V3 reaches 90 % at 1.9 ms. The clock runs full cycles from 1 ms: its first edge crosses the middle at 1.05 ms,
    // 0.85 ms before its rail is up.
    let early = csv(&["3V3", "CLK"], &[&up(1., 1., 3.3), &clock(1., 0.4, 3.3, 1.)]);
    for range in ["0..2 ms", "0 ms..2 ms", "0 .. 2 ms"] {
        let (v, a, _) = one(&[("a.csv", &early)], &format!("CLK startup {range} after 3V3"));
        near(v, -0.85e-3);
        assert_eq!(a, Answer::Crossed, "{range}");
        assert_eq!(one(&[("a.csv", &board())], &format!("CLK startup {range} after 3V3")).1, Answer::Held);
    }
    // Written as an upper end only, a clock that starts early is not late.
    assert_eq!(one(&[("a.csv", &early)], "CLK startup <= 2 ms after 3V3").1, Answer::Held);
}

#[test]
fn amplitude_passes_and_fails_by_its_two_levels() {
    // 3.3 V high and 0.4 V low: 2.9 V, not 3.3 V.
    let (v, a, b) = one(&[("a.csv", &board())], "CLK amplitude >= 2.8 V");
    near(v, 2.9);
    assert_eq!(a, Answer::Held);
    assert!((margin(&b) - 0.1).abs() < 1e-6);
    let (v, a, b) = one(&[("a.csv", &board())], "CLK amplitude >= 3.1 V");
    near(v, 2.9);
    assert_eq!(a, Answer::Crossed);
    assert!((margin(&b) + 0.2).abs() < 1e-6);
}

/// 2.6 V high and 0 V low, with 0.3 V over and under after each edge: 3.2 V from peak to peak. The amplitude is 2.6 V.
#[test]
fn ringing_is_no_part_of_the_amplitude() {
    // 2 ms a cycle, 40 samples: the middle, two of overshoot, 17 at the level, and the same down.
    let ring = |t: f64| match (t / 0.05).round() as i64 % 40 { 0 | 20 => 1.3, 1 | 2 => 2.9, 3..=19 => 2.6, 21 | 22 => -0.3, _ => 0. };
    let c = csv(&["CLK"], &[&ring]);
    let (v, a, _) = one(&[("a.csv", &c)], "CLK amplitude >= 2.8 V");
    near(v, 2.6);
    assert_eq!(a, Answer::Crossed);
    let (v, a, _) = one(&[("a.csv", &c)], "CLK amplitude >= 2.4 V");
    near(v, 2.6);
    assert_eq!(a, Answer::Held);
}

/// A crystal or a TCXO gives a sine. From 0 to 3 V its amplitude is 3 V, as a data sheet has it.
#[test]
fn the_amplitude_of_a_sine_is_its_peak_to_peak() {
    let sine = |t: f64| round(1.5 - 1.5 * (std::f64::consts::PI * t).cos());
    let c = csv(&["CLK"], &[&sine]);
    for (limit, want) in [(">= 0.8 V", Answer::Held), (">= 2.8 V", Answer::Held), ("<= 3.5 V", Answer::Held), (">= 3.5 V", Answer::Crossed), ("<= 2.8 V", Answer::Crossed)] {
        let (v, a, _) = one(&[("a.csv", &c)], &format!("CLK amplitude {limit}"));
        near(v, 3.);
        assert_eq!(a, want, "{limit}");
    }
    // 0.03 V of its third harmonic: how far it is from a sine counts as doubt, so a limit 0.01 V away is not called.
    let bent = |t: f64| round(1.5 + 1.5 * (std::f64::consts::PI * t).sin() + 0.03 * (3. * std::f64::consts::PI * t).cos());
    let c = csv(&["CLK"], &[&bent]);
    let (v, a, _) = one(&[("a.csv", &c)], "CLK amplitude >= 2.8 V");
    assert!(a == Answer::Held && (v.unwrap() - 3.).abs() < 0.01, "{v:?} {a:?}");
    let (_, a, _) = one(&[("a.csv", &c)], "CLK amplitude >= 2.99 V");
    assert!(says(&a, "no exact sine"), "{a:?}");
}

/// The same sine from a converter with steps of 0.12 V: the limit 0.1 V away is closer than its two steps.
#[test]
fn a_sine_in_real_steps_keeps_the_doubt_of_its_steps() {
    let coarse = |t: f64| round(((1.5 - 1.5 * (std::f64::consts::PI * t).cos()) / 0.12).round() * 0.12);
    let c = csv(&["CLK"], &[&coarse]);
    assert!(matches!(one(&[("a.csv", &c)], "CLK amplitude >= 2.9 V").1, Answer::NotChecked(_)));
}

/// 1 V of sine with half as much of its fifth harmonic, ringing that never dies away: 0 to 3 V, and it stays nowhere. 3 V is
/// the most that its amplitude can be, so 3.5 V is missed, and 2.8 V is not known.
#[test]
fn a_clock_without_levels_is_only_failed_and_never_passed_by_its_peaks() {
    let rings = |t: f64| round(1.5 + (std::f64::consts::PI * t).sin() + 0.5 * (5. * std::f64::consts::PI * t).sin());
    let c = csv(&["CLK"], &[&rings]);
    let (v, a, _) = one(&[("a.csv", &c)], "CLK amplitude >= 3.5 V");
    near(v, 3.);
    assert_eq!(a, Answer::Crossed);
    let (_, a, _) = one(&[("a.csv", &c)], "CLK amplitude >= 2.8 V");
    assert!(says(&a, "stays at no high and low level"), "{a:?}");
    assert_eq!(one(&[("a.csv", &c)], "CLK amplitude <= 3.5 V").1, Answer::Held);
}

/// -5 V to 5 V: 3 % of 10 V is 0.30 V, more than the 0.2 V to the limit.
#[test]
fn the_accuracy_of_an_amplitude_is_of_the_amplitude() {
    let wide = |t: f64| match (t / 0.05).round() as i64 % 40 { 0 | 20 => 0., 1..=19 => 5., _ => -5. };
    let c = csv(&["CLK"], &[&wide]);
    let (_, a, _) = one(&[("a.csv", &c)], "accuracy 3 %\nCLK amplitude <= 10.2 V");
    assert!(says(&a, "accuracy of 3 %"), "{a:?}");
    assert_eq!(one(&[("a.csv", &c)], "accuracy 3 %\nCLK amplitude <= 10.4 V").1, Answer::Held);
}

/// The reset reaches 50 % at 2.5 ms: 0.6 ms after 3V3 (1.9 ms) and 1.1 ms after 1V2 (1.4 ms).
#[test]
fn a_reset_released_too_early_fails_with_its_margin() {
    let b = held(&[("a.csv", &board())], "NRST release after 3V3 >= 1 ms\nNRST release after 1V2 >= 0 ms");
    assert_eq!(b.verdicts.len(), 2);
    near(b.verdicts[0].value, 0.6e-3);
    assert_eq!(b.verdicts[0].answer, Answer::Crossed);
    near(b.verdicts[1].value, 1.1e-3);
    assert_eq!(b.verdicts[1].answer, Answer::Held);
    let table = bench_out::verdicts(&b);
    assert!((table[0].1.margin().unwrap().amount + 0.4e-3).abs() < 1e-6);
    assert_eq!(table[0].1.what, "Reset release");
}

/// 3V3 is held at 1.0 V and rises to 3.3 V between 1 and 2 ms. 90 % of the way is 1.0 + 0.9 x 2.3 = 3.07 V, at 1.9 ms, 0.6 ms
/// before the reset. 90 % of 3.3 V is 2.97 V, at 1.857 ms. The report says which of the two it is.
#[test]
fn a_rail_that_does_not_start_at_0_counts_from_its_low_level_and_the_report_says_so() {
    let held_up = |t: f64| round(1. + 2.3 * (t - 1.).clamp(0., 1.));
    let c = csv(&["3V3", "NRST"], &[&held_up, &up(2., 1., 3.3)]);
    let (v, a, b) = one(&[("a.csv", &c)], "NRST release after 3V3 >= 0.4 ms");
    near(v, 0.6e-3);
    assert_eq!(a, Answer::Held);
    assert!(bench_out::report(&b, "").how.iter().any(|h| h.contains("of the way from the low level of a channel to its settled level")));
}

#[test]
fn a_reset_released_before_a_rail_is_up_fails() {
    // The reset rises at 0.3 ms to 50 % at 0.8 ms, long before 3V3 is at 90 %.
    let early = csv(&["3V3", "NRST"], &[&up(1., 1., 3.3), &up(0.3, 1., 3.3)]);
    let (v, a, b) = one(&[("a.csv", &early)], "NRST release after 3V3 >= 0 ms");
    near(v, -1.1e-3);
    assert_eq!(a, Answer::Crossed);
    assert!((margin(&b) + 1.1e-3).abs() < 1e-6);
}

#[test]
fn a_reset_already_released_when_the_capture_began_is_not_checked() {
    let high = |t: f64| round(3.3 - up(3., 1., 3.3)(t) + up(6., 1., 3.3)(t));
    let c = csv(&["3V3", "NRST"], &[&up(1., 1., 3.3), &high]);
    let (v, a, _) = one(&[("a.csv", &c)], "NRST release after 3V3 >= 1 ms");
    assert_eq!(v, None);
    assert!(says(&a, "NRST was already released when the capture began"), "{a:?}");
}

#[test]
fn a_reset_that_never_rises_is_not_checked() {
    let c = csv(&["3V3", "NRST"], &[&up(1., 1., 3.3), &|_| 0.]);
    let (v, a, _) = one(&[("a.csv", &c)], "NRST release after 3V3 >= 1 ms");
    assert!(v.is_none() && matches!(a, Answer::NotChecked(_)), "{a:?}");
}

#[test]
fn a_clock_that_never_settles_is_not_checked() {
    let c = csv(&["3V3", "CLK"], &[&up(1., 1., 3.3), &chirp]);
    let (v, a, _) = one(&[("a.csv", &c)], "CLK startup <= 4 ms after 3V3");
    assert_eq!(v, None);
    assert!(says(&a, "CLK never settles"), "{a:?}");
    let (v, a, _) = one(&[("a.csv", &c)], "CLK amplitude >= 2 V");
    assert_eq!(v, None);
    assert!(says(&a, "CLK never settles"), "{a:?}");
}

#[test]
fn a_rail_that_never_reaches_90_percent_is_not_checked() {
    let c = csv(&["3V3", "CLK"], &[&up(5., 60., 3.3), &clock(2.4, 0., 3.3, 0.7)]);
    let (v, a, _) = one(&[("a.csv", &c)], "CLK startup <= 4 ms after 3V3");
    assert_eq!(v, None);
    assert!(says(&a, "3V3 never reaches"), "{a:?}");
}

#[test]
fn channels_in_different_files_are_not_checked() {
    let rail = csv(&["3V3"], &[&up(1., 1., 3.3)]);
    let clk = csv(&["CLK"], &[&clock(2.4, 0., 3.3, 0.7)]);
    let rst = csv(&["NRST"], &[&up(2., 1., 3.3)]);
    for text in ["CLK startup <= 4 ms after 3V3", "NRST release after 3V3 >= 1 ms"] {
        let b = held(&[("a.csv", &rail), ("b.csv", &clk), ("c.csv", &rst)], text);
        let mine: Vec<_> = b.verdicts.iter().filter(|v| v.value.is_none() && matches!(&v.answer, Answer::NotChecked(w) if w.contains("3V3 is in a.csv, not in this file"))).collect();
        assert_eq!(mine.len(), 1, "{text}: {:?}", b.verdicts);
        assert!(b.verdicts.iter().all(|v| v.value.is_none() && matches!(v.answer, Answer::NotChecked(_))), "{:?}", b.verdicts);
    }
}

#[test]
fn the_level_of_the_reset_can_be_named() {
    // 50 % of the reset at 2.5 ms is 0.6 ms after 3V3. 70 % is at 2.7 ms, 0.8 ms after 3V3.
    let (v, a, b) = one(&[("a.csv", &board())], "NRST release after 3V3 >= 0.7 ms");
    near(v, 0.6e-3);
    assert_eq!(a, Answer::Crossed);
    assert!((margin(&b) + 0.1e-3).abs() < 1e-6);
    let (v, a, b) = one(&[("a.csv", &board())], "NRST release after 3V3 >= 0.7 ms at 70 %");
    near(v, 0.8e-3);
    assert_eq!(a, Answer::Held);
    assert!((margin(&b) - 0.1e-3).abs() < 1e-6);
}

#[test]
fn a_value_too_close_to_the_limit_is_not_called() {
    // 1.05 ms against 1.05 ms: closer than one sample.
    let (_, a, _) = one(&[("a.csv", &board())], "CLK startup <= 1.05 ms after 3V3");
    assert!(says(&a, "within one sample interval"), "{a:?}");
}

#[test]
fn the_lines_sit_beside_other_limits_in_one_table_and_in_the_json() {
    let b = held(&[("a.csv", &board())], "# Bring-up\n3V3 highest <= 5 V\nCLK startup <= 2 ms after 3V3 [CLK-001]\nCLK amplitude >= 2.8 V\nNRST release after 3V3 >= 0.5 ms\n");
    assert_eq!((b.limits.title.as_str(), b.verdicts.len()), ("Bring-up", 4));
    let r = bench_out::report(&b, "");
    assert_eq!(r.verdicts.iter().filter(|v| v.answer == Answer::Held).count(), 4, "{:?}", r.verdicts.iter().map(|v| (&v.what, &v.answer)).collect::<Vec<_>>());
    assert!(r.verdicts.iter().any(|v| v.what == "Clock start-up (CLK-001)"));
    let json = bench_out::json(&b).to_string();
    for part in ["Clock start-up", "Clock amplitude", "Reset release", "CLK startup <= 2 ms after 3V3"] {
        assert!(json.contains(part), "{part}: {json}");
    }
}

#[test]
fn a_line_that_cannot_be_read_names_its_line() {
    for bad in [
        "CLK startup <= 2 ms",
        "CLK startup after 3V3",
        "CLK startup <= fast after 3V3",
        "CLK startup <= 2 ms after 3V3 at 150 %",
        "CLK amplitude 2.8 V",
        "CLK amplitude >= 2.8 kg",
        "NRST release 3V3 >= 1 ms",
        "NRST release after 3V3 >= 1 ms at 150 %",
        "NRST release after NRST >= 1 ms",
    ] {
        let e = limits(&format!("CH1 highest <= 3 V\n{bad}\n")).unwrap_err();
        assert!(e.starts_with("line 2,") && e.contains(bad), "{bad}: {e}");
    }
    let (ask, bad) = voltage::bench::limits_so_far("CH1 highest <= 3 V\nCLK startup <= 2 ms\n").unwrap();
    assert_eq!((ask.limits.all.len(), bad.iter().map(|b| b.0).collect::<Vec<_>>()), (1, vec![2]), "{bad:?}");
}
