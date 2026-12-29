//! The response of a rail to a load step: `3V3 dip <= 100 mV`, `3V3 overshoot <= 80 mV`, `3V3 recover <= 50 us [within 2 %]`.
//! What cannot be judged is Not checked, with the reason. The captures are made up here: 10 us between samples, 600
//! samples (6 ms), 3V3 at 3.3 V, and the load current going from 0.1 A to 0.5 A between 1.00 and 1.02 ms.
//!
//! The step is where the current crosses 0.3 A: 1.01 ms. The rail leaves 3.3 V at 1.00 ms, is at its lowest (or highest)
//! at 1.10 ms, and comes back in a straight line to 3.3 V in `rec` ms.

use std::path::PathBuf;

use voltage::bench::{bench, limits, Answer, Bench};
use voltage::bench_out;

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-load-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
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

/// 3V3, with `delta` volts added in a triangle: from `from` ms it goes `down` ms to the peak, and in `rec` ms back.
fn rail(from: f64, down: f64, rec: f64, delta: f64) -> impl Fn(f64) -> f64 {
    move |t| {
        let tri = if t < from {
            0.
        } else if t < from + down {
            (t - from) / down
        } else if t < from + down + rec {
            1. - (t - from - down) / rec
        } else {
            0.
        };
        round(3.3 + delta * tri)
    }
}

/// 0.1 A, then 0.5 A from 1.02 ms: the middle of the edge, 0.3 A, is at 1.01 ms.
fn load(t: f64) -> f64 {
    round(0.1 + 0.4 * ((t - 1.) / 0.02).clamp(0., 1.))
}

/// A load that is released again at 3.0 ms: a second step as large as the first.
fn pulse(t: f64) -> f64 {
    round(load(t) - 0.4 * ((t - 3.) / 0.02).clamp(0., 1.))
}

fn csv(names: &[&str], curves: &[&dyn Fn(f64) -> f64]) -> String {
    let head = names.iter().fold("Time (s)".to_string(), |a, n| format!("{a},{n}"));
    (0..600).fold(head + "\n", |a, i| {
        let ms = f64::from(i) * 0.01;
        a + &format!("{:e}", ms * 1e-3) + &curves.iter().map(|c| format!(",{}", c(ms))).collect::<String>() + "\n"
    })
}

/// 3V3 and its current I(3V3), the rail changing by `delta` at the step and taking `rec` ms to come back.
fn board(delta: f64, rec: f64) -> String {
    csv(&["3V3 (V)", "I(3V3) (A)"], &[&rail(1., 0.1, rec, delta), &load])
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

fn near(v: Option<f64>, want: f64, tolerance: f64) {
    assert!(v.is_some_and(|v| (v - want).abs() < tolerance), "{v:?} is not {want}");
}

fn margin(b: &Bench) -> f64 {
    bench_out::verdicts(b)[0].1.margin().expect("a margin").amount
}

fn says(a: &Answer, part: &str) -> bool {
    matches!(a, Answer::NotChecked(w) if w.contains(part))
}

/// Volts to the nearest 10 uV, seconds to the nearest 10 ns.
const V: f64 = 1e-5;
const S: f64 = 1e-8;

#[test]
fn a_dip_within_its_limit_passes_with_its_margin() {
    // The rail is at 3.3 V and goes down to 3.22 V: a dip of 0.08 V. The limit is 0.1 V, so 0.02 V is left.
    let (v, a, b) = one(&[("a.csv", &board(-0.08, 0.5))], "accuracy 0.1 %\n3V3 dip <= 100 mV");
    near(v, 0.08, V);
    assert_eq!(a, Answer::Held);
    assert!((margin(&b) - 0.02).abs() < V);
    let table = bench_out::verdicts(&b)[0].1.clone();
    assert_eq!((table.what.as_str(), table.place[1].as_str(), table.unit.as_str()), ("Load dip", "3V3", "V"));
    assert!(table.found.contains("step from I(3V3)"), "{}", table.found);
}

#[test]
fn a_dip_over_its_limit_fails_with_its_margin() {
    // 3.3 V down to 3.15 V: 0.15 V, which is 0.05 V over the limit of 0.1 V.
    let (v, a, b) = one(&[("a.csv", &board(-0.15, 0.5))], "accuracy 0.1 %\n3V3 dip <= 100 mV");
    near(v, 0.15, V);
    assert_eq!(a, Answer::Crossed);
    assert!((margin(&b) + 0.05).abs() < V);
}

/// Before the step the rail has a glitch down to 3.1 V (0.2 V) at 0.3 ms. That is not a response to the step: the dip is
/// the 0.08 V after it, and the limit of 0.1 V is held.
#[test]
fn the_dip_is_counted_from_the_step_on_not_from_the_whole_capture() {
    let (g, d) = (rail(0.2, 0.1, 0.1, -0.2), rail(1., 0.1, 0.5, -0.08));
    let both = move |t: f64| round(g(t) + d(t) - 3.3);
    let c = csv(&["3V3 (V)", "I(3V3) (A)"], &[&both, &load]);
    let (v, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 dip <= 100 mV");
    near(v, 0.08, V);
    assert_eq!(a, Answer::Held);
}

#[test]
fn an_overshoot_is_counted_above_the_settled_level() {
    // 3.3 V up to 3.36 V: 0.06 V. The limit of 80 mV leaves 0.02 V. The same capture has no dip.
    let c = board(0.06, 0.5);
    let (v, a, b) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 overshoot <= 80 mV");
    near(v, 0.06, V);
    assert_eq!(a, Answer::Held);
    assert!((margin(&b) - 0.02).abs() < V);
    assert_eq!(bench_out::verdicts(&b)[0].1.what, "Load overshoot");
    let (v, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 overshoot <= 40 mV");
    near(v, 0.06, V);
    assert_eq!(a, Answer::Crossed);
    let (v, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 dip <= 40 mV");
    near(v, 0., V);
    assert_eq!(a, Answer::Held);
}

/// 3V3 comes back in a line from 3.1 V at 1.10 ms to 3.3 V at 1.60 ms. The band is 1 % of 3.3 V: 0.033 V. At 1.51 ms the
/// rail is 0.036 V under, at 1.52 ms 0.032 V: it enters the band at 1.51 + 0.01 * (0.036 - 0.033) / (0.036 - 0.032) =
/// 1.5175 ms. The step is at 1.01 ms. Recovery: 1.5175 - 1.01 = 0.5075 ms.
#[test]
fn recovery_within_its_limit_passes_with_its_margin() {
    let (v, a, b) = one(&[("a.csv", &board(-0.2, 0.5))], "3V3 recover <= 600 us");
    near(v, 5.075e-4, S);
    assert_eq!(a, Answer::Held);
    // 600 us - 507.5 us = 92.5 us.
    assert!((margin(&b) - 92.5e-6).abs() < S);
    assert_eq!(bench_out::verdicts(&b)[0].1.what, "Load recovery");
}

#[test]
fn recovery_over_its_limit_fails_with_its_margin() {
    let (v, a, b) = one(&[("a.csv", &board(-0.2, 0.5))], "3V3 recover <= 400 us");
    near(v, 5.075e-4, S);
    assert_eq!(a, Answer::Crossed);
    assert!((margin(&b) + 107.5e-6).abs() < S);
}

/// `within 2 %`: the band is 0.066 V. At 1.43 ms the rail is 0.068 V under, at 1.44 ms 0.064 V: it enters at
/// 1.43 + 0.01 * (0.068 - 0.066) / (0.068 - 0.064) = 1.435 ms. Recovery: 1.435 - 1.01 = 0.425 ms.
#[test]
fn a_wider_band_recovers_sooner() {
    let (v, a, _) = one(&[("a.csv", &board(-0.2, 0.5))], "3V3 recover <= 600 us within 2 %");
    near(v, 4.25e-4, S);
    assert_eq!(a, Answer::Held);
}

#[test]
fn a_margin_within_one_sample_is_not_checked() {
    // 507.5 us against 510 us: 2.5 us is less than the 10 us between two samples.
    let (v, a, _) = one(&[("a.csv", &board(-0.2, 0.5))], "3V3 recover <= 510 us");
    near(v, 5.075e-4, S);
    assert!(says(&a, "within one sample interval"), "{a:?}");
}

/// A dip of 200 mV at 1.01 ms that decays with 100 us to `end`, one sample each us, through a converter with steps of `step`.
/// It is back within 1 % after 100 us x ln(0.2 / (0.01 x end)).
fn decays(end: f64, step: f64) -> String {
    (0..3000).fold("Time (s),3V3 (V),I(3V3) (A)\n".to_string(), |a, i| {
        let us = f64::from(i);
        let v = if us < 1010. { end } else { end - 0.2 * (-(us - 1010.) / 100.).exp() };
        a + &format!("{:e},{},{}\n", us * 1e-6, round((v / step).round() * step), if us < 1010. { 0.1 } else { 0.5 })
    })
}

/// Steps of 40 mV and a band of 33 mV: the true times are 180 us and 179 us, and 230 us and 163 us were read. The one failed
/// a limit of 200 us that it keeps, the other passed one of 170 us that it misses.
#[test]
fn a_band_narrower_than_two_steps_of_the_converter_is_not_checked() {
    for (end, limit) in [(3.32, "200 us"), (3.339, "170 us")] {
        let (v, a, _) = one(&[("a.csv", &decays(end, 0.04))], &format!("3V3 recover <= {limit}"));
        assert_eq!(v, None, "{end}");
        assert!(says(&a, "under two ADC steps"), "{end}: {a:?}");
    }
    // The dip does not ask for the band.
    assert_eq!(one(&[("a.csv", &decays(3.32, 0.04))], "3V3 dip <= 400 mV").1, Answer::Held);
}

/// Steps of 10 mV: the edge of the band, 33 mV, may be at 23 or 43 mV, which it passes after 216 us and 154 us. The true time
/// is 180 us, so 190 us is too close to call, and 100 us and 400 us are not.
#[test]
fn a_step_of_the_converter_is_a_doubt_of_the_recovery_time() {
    let c = decays(3.3, 0.01);
    assert!(says(&one(&[("a.csv", &c)], "3V3 recover <= 190 us").1, "one ADC step"));
    assert_eq!(one(&[("a.csv", &c)], "3V3 recover <= 100 us").1, Answer::Crossed);
    assert_eq!(one(&[("a.csv", &c)], "3V3 recover <= 400 us").1, Answer::Held);
}

#[test]
fn the_step_comes_from_the_current_channel_and_the_row_says_so() {
    // "3V3 current" is the current of 3V3 as well.
    let c = csv(&["3V3 (V)", "3V3 current (A)"], &[&rail(1., 0.1, 0.5, -0.2), &load]);
    let (v, a, b) = one(&[("a.csv", &c)], "3V3 recover <= 600 us");
    near(v, 5.075e-4, S);
    assert_eq!(a, Answer::Held);
    assert!(bench_out::verdicts(&b)[0].1.found.contains("step from 3V3 current"), "{}", bench_out::verdicts(&b)[0].1.found);
}

/// No current: the step is the rail's own largest drop, and the row says that. The rail goes from 3.3 V to 3.1 V.
#[test]
fn without_a_current_the_step_is_the_rails_own_largest_drop() {
    let c = csv(&["3V3 (V)"], &[&rail(1., 0.1, 0.5, -0.2)]);
    let (v, a, b) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 dip <= 300 mV");
    near(v, 0.2, V);
    assert_eq!(a, Answer::Held);
    assert!(bench_out::verdicts(&b)[0].1.found.contains("own largest drop"), "{}", bench_out::verdicts(&b)[0].1.found);
}

#[test]
fn a_capture_without_a_step_is_not_checked() {
    let c = csv(&["3V3 (V)", "I(3V3) (A)"], &[&|_| 3.3, &|_| 0.1]);
    let (v, a, _) = one(&[("a.csv", &c)], "3V3 dip <= 100 mV");
    assert_eq!(v, None);
    assert!(says(&a, "no clear step"), "{a:?}");
    // A rail that does not drop either.
    let c = csv(&["3V3 (V)"], &[&|_| 3.3]);
    let (v, a, _) = one(&[("a.csv", &c)], "3V3 dip <= 100 mV");
    assert_eq!(v, None);
    assert!(says(&a, "no clear drop"), "{a:?}");
}

#[test]
fn two_steps_of_similar_size_are_not_checked() {
    // The load goes up by 0.4 A at 1 ms and down by 0.4 A at 3 ms.
    let c = csv(&["3V3 (V)", "I(3V3) (A)"], &[&rail(1., 0.1, 0.5, -0.2), &pulse]);
    let (v, a, _) = one(&[("a.csv", &c)], "3V3 dip <= 300 mV");
    assert_eq!(v, None);
    assert!(says(&a, "two steps of similar size"), "{a:?}");
}

#[test]
fn a_recovery_that_runs_past_the_end_of_the_capture_is_not_checked() {
    // It comes back in 8 ms and the capture is 6 ms long.
    let (v, a, _) = one(&[("a.csv", &board(-0.2, 8.))], "3V3 recover <= 600 us");
    assert_eq!(v, None);
    assert!(says(&a, "past the capture end"), "{a:?}");
}

#[test]
fn a_rail_in_another_file_than_its_current_does_not_borrow_the_step() {
    // Two files have clocks of their own, but a rail alone in its file still has its own drop: the current in the other
    // file is not used, and the row says the step is from the rail.
    let rail_only = csv(&["3V3 (V)"], &[&rail(1., 0.1, 0.5, -0.2)]);
    let current_only = csv(&["I(3V3) (A)"], &[&load]);
    let b = held(&[("a.csv", &rail_only), ("b.csv", &current_only)], "accuracy 0.1 %\n3V3 dip <= 300 mV");
    let found = bench_out::verdicts(&b).into_iter().find(|(_, v)| v.place[0] == "a.csv").unwrap().1.found;
    assert!(found.contains("own largest drop"), "{found}");
}

#[test]
fn the_rows_are_in_the_json_and_the_page() {
    let b = held(&[("a.csv", &board(-0.08, 0.5))], "accuracy 0.1 %\n3V3 dip <= 100 mV\n3V3 recover <= 600 us");
    let json = bench_out::json(&b).to_string();
    assert!(json.contains("Load dip") && json.contains("Load recovery"), "{json}");
    assert_eq!(b.exit(), 0);
    let worse = held(&[("a.csv", &board(-0.15, 0.5))], "accuracy 0.1 %\n3V3 dip <= 100 mV");
    assert_ne!(worse.exit(), 0);
}

#[test]
fn a_line_that_cannot_be_read_names_its_line() {
    for (text, line) in [
        ("3V3 dip <= 100 mV\n3V3 dip 100 mV", "line 2"),
        ("3V3 recover <= 50 us within 200 %", "line 1"),
        ("# load\n3V3 recover <= 50 us within lots", "line 2"),
        ("3V3 dip <= 100 mV within 2 %", "line 1"),
        ("3V3 dip <= 100 ms", "line 1"),
        ("3V3 recover <= 50 mV", "line 1"),
    ] {
        let e = limits(text).expect_err(text);
        assert!(e.contains(line), "{text}: {e}");
    }
}

/// Load regulation: 3.300 V before the step, down to 3.180 V at 1.10 ms, and back to 3.260 V, where it stays. `plus` is
/// added to it.
fn droops(plus: impl Fn(f64) -> f64) -> String {
    let y = move |t: f64| round(plus(t) + if t < 1. { 3.3 } else if t < 1.1 { 3.3 - 0.12 * (t - 1.) / 0.1 } else if t < 1.5 { 3.18 + 0.08 * (t - 1.1) / 0.4 } else { 3.26 });
    csv(&["3V3 (V)", "I(3V3) (A)"], &[&y, &load])
}

/// The level before the step is where the rail came from, not a rise above where it settles.
#[test]
fn the_level_before_the_step_is_no_overshoot() {
    let c = droops(|_| 0.);
    let (v, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 overshoot <= 20 mV");
    near(v, 0., V);
    assert_eq!(a, Answer::Held);
    let (v, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 dip <= 100 mV");
    near(v, 0.08, V);
    assert_eq!(a, Answer::Held);
    // With 1 mV of noise on every other sample, before the step and after it.
    let c = droops(|t| if (t * 100.).round() as i64 % 2 == 0 { 0.001 } else { -0.001 });
    let (v, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 overshoot <= 20 mV");
    assert!(v.is_some_and(|v| v <= 0.0021), "no more than the noise: {v:?}");
    assert_eq!(a, Answer::Held);
}

/// A spike above where the rail started, right after the step and before it comes down, is an overshoot: 3.35 V over a
/// settled 3.26 V is 90 mV.
#[test]
fn a_spike_above_the_start_is_still_an_overshoot() {
    let c = droops(|t| if (t - 1.).abs() < 0.005 { 0.05 } else { 0. });
    let (v, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 overshoot <= 20 mV");
    near(v, 0.09, V);
    assert_eq!(a, Answer::Crossed);
}

/// The load is let go: 3.260 V before, up to 3.380 V at 1.10 ms, and back to 3.300 V. There is no dip.
#[test]
fn the_level_before_a_load_release_is_no_dip() {
    let y = |t: f64| round(if t < 1. { 3.26 } else if t < 1.1 { 3.26 + 0.12 * (t - 1.) / 0.1 } else if t < 1.5 { 3.38 - 0.08 * (t - 1.1) / 0.4 } else { 3.3 });
    let let_go = |t: f64| round(0.5 - 0.4 * ((t - 1.) / 0.02).clamp(0., 1.));
    let c = csv(&["3V3 (V)", "I(3V3) (A)"], &[&y, &let_go]);
    let (v, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 dip <= 20 mV");
    near(v, 0., V);
    assert_eq!(a, Answer::Held);
    let (v, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 overshoot <= 100 mV");
    near(v, 0.08, V);
    assert_eq!(a, Answer::Held);
}

/// Down from 3.300 V to 3.270 V, up again to `top`, and then 3.260 V, where it stays. The rail never got to 3.260 V before
/// it turned, so all of `top` over 3.260 V is overshoot.
#[test]
fn a_rebound_before_the_rail_is_down_is_an_overshoot() {
    for (top, over) in [(3.325, 0.065), (3.299, 0.039)] {
        let y = |t: f64| round(if t < 1. { 3.3 } else if t < 1.1 { 3.3 - 0.03 * (t - 1.) / 0.1 } else if t < 1.2 { 3.27 + (top - 3.27) * (t - 1.1) / 0.1 } else if t < 1.5 { top - (top - 3.26) * (t - 1.2) / 0.3 } else { 3.26 });
        let c = csv(&["3V3 (V)", "I(3V3) (A)"], &[&y, &load]);
        let (v, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 overshoot <= 20 mV");
        near(v, over, V);
        assert_eq!(a, Answer::Crossed, "{top}");
    }
}

/// Keysight writes 9.9E+37 for a sample beyond the screen. 3V3 goes from 3.3 V down to 3.0 V and the screen ends at 3.2 V.
/// The lowest sample that is left is 3.204 V (3.0 + 34 x 0.006), so the dip is known to be at least 96 mV and no more.
fn off_screen() -> String {
    let r = rail(1., 0.1, 0.5, -0.3);
    let cut = move |t: f64| {
        let v = r(t);
        if v < 3.2 { 9.9e37 } else { v }
    };
    csv(&["3V3 (V)", "I(3V3) (A)"], &[&cut, &load])
}

#[test]
fn a_dip_that_runs_off_the_screen_is_never_a_pass() {
    let c = off_screen();
    for line in ["3V3 dip <= 150 mV", "3V3 overshoot <= 80 mV", "3V3 recover <= 600 us"] {
        let (v, a, _) = one(&[("a.csv", &c)], &format!("accuracy 0.1 %\n{line}"));
        assert_eq!(v, None, "{line}");
        assert!(says(&a, "no number"), "{line}: {a:?}");
    }
}

/// What was seen is over the limit already, and what was not seen can only be further out. The last sample that is seen
/// outside the band of 33 mV is 3.264 V at 1.54 ms, 530 us after the step at 1.01 ms.
#[test]
fn what_was_seen_beside_the_lost_samples_can_still_fail() {
    let c = off_screen();
    for (line, want, tolerance) in [("3V3 dip <= 50 mV", 0.096, V), ("3V3 recover <= 400 us", 5.3e-4, S)] {
        let (v, a, b) = one(&[("a.csv", &c)], &format!("accuracy 0.1 %\n{line}"));
        near(v, want, tolerance);
        assert_eq!(a, Answer::Crossed, "{line}");
        let found = bench_out::verdicts(&b)[0].1.found.clone();
        assert!(found.starts_with("at least "), "{found}");
    }
}

#[test]
fn blank_cells_at_the_end_of_the_rail_or_in_the_current_are_not_checked() {
    // The end of the capture says where the rail settles. Blank there, and there is no level to count a dip from.
    let r = rail(1., 0.1, 0.5, -0.3);
    let tail = move |t: f64| if t > 5.395 { 9.9e37 } else { r(t) };
    let c = csv(&["3V3 (V)", "I(3V3) (A)"], &[&tail, &load]);
    let (v, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 dip <= 150 mV");
    assert_eq!(v, None);
    assert!(says(&a, "no number"), "{a:?}");
    // One sample of the current is off the screen: it may be the step, so where the step is is not known.
    let holed = |t: f64| if (t - 0.5).abs() < 0.005 { 9.9e37 } else { load(t) };
    let c = csv(&["3V3 (V)", "I(3V3) (A)"], &[&rail(1., 0.1, 0.5, -0.08), &holed]);
    let (v, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 dip <= 100 mV");
    assert_eq!(v, None);
    assert!(says(&a, "no number"), "{a:?}");
}

/// 3V3 as `rail` gives it for the samples since the step, one each us, with the load going from 0.1 A to 0.5 A at sample `at`.
fn sampled(n: i32, at: i32, before: f64, mut rail: impl FnMut(f64) -> f64, mut also: impl FnMut(f64) -> f64) -> String {
    (0..n).fold("Time (s),3V3 (V),I(3V3) (A)\n".to_string(), |a, i| {
        let since = f64::from(i - at);
        let v = also(if i < at { before } else { rail(since) });
        a + &format!("{:e},{v:.6},{}\n", f64::from(i) * 1e-6, if i < at { 0.1 } else { 0.5 })
    })
}

/// The same noise for the same `seed`, up to 1.5 mV to each side, and then the 0.5 mV steps of a converter.
fn noisy(mut seed: u64) -> impl FnMut(f64) -> f64 {
    move |v| {
        seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648;
        ((v + 0.0015 * (seed as f64 / 1_073_741_824. - 1.)) / 0.0005).round() * 0.0005
    }
}

/// A slow swing around 1 V, cut 124 us after the step just past a crest. The rail goes 3.9 mV over 1 V, but the end of the file is
/// 2.3 mV over it, so 1.6 mV are read. The first and the last of the last three stretches are only 0.8 mV apart, and the one
/// between them is higher than both: the rail turned there, and nobody knows where it settles.
#[test]
fn a_rail_that_turns_back_at_the_end_has_no_settled_level() {
    let swing = |us: f64| 1. - 0.025337 * (-us / 50.057).exp() * (0.0383378 * us + 0.87493).sin();
    let c = sampled(200, 76, 1., swing, |v| v);
    for line in ["3V3 overshoot <= 3 mV", "3V3 dip <= 30 mV"] {
        let (_, a, _) = one(&[("a.csv", &c)], &format!("accuracy 0.001 %\n{line}"));
        assert!(says(&a, "still moving"), "{line}: {a:?}");
    }
}

/// A rail that stands still between two steps of 2 mV: the middle sample of one stretch is on the other step. That is no turn, and
/// the 80 mV dip keeps its PASS.
#[test]
fn a_still_rail_between_two_steps_of_the_converter_is_judged() {
    let dips = rail(1., 0.1, 0.5, -0.08);
    let between = move |t: f64| {
        let i = (t * 100.).round() as i64;
        let up = if (480..540).contains(&i) { i % 3 != 0 } else { i % 3 == 0 };
        round((dips(t) / 0.002).round() * 0.002 + if up { 0.002 } else { 0. })
    };
    let c = csv(&["3V3 (V)", "I(3V3) (A)"], &[&between, &load]);
    let (_, a, _) = one(&[("a.csv", &c)], "accuracy 0.1 %\n3V3 dip <= 100 mV");
    assert_eq!(a, Answer::Held);
}

/// 1.02 V drops by 50 mV, is back to 1.00 V with 10 us and climbs the last 20 mV with 10 ms. In the noise this looks like a rail that
/// settles at 1.00 V under load. The dip reads 32 mV or less and is 50 mV, so the 20 mV stay in the doubt.
#[test]
fn a_way_back_in_two_parts_never_passes() {
    for seed in [3, 15, 24] {
        let c = sampled(500, 100, 1.02, |us| 1.02 - 0.02 * (-us / 10000.).exp() - 0.03 * (-us / 10.).exp(), noisy(seed));
        for line in ["3V3 dip <= 45 mV", "3V3 recover <= 100 us"] {
            let (_, a, _) = one(&[("a.csv", &c)], &format!("accuracy 0.1 %\n{line}"));
            assert!(matches!(a, Answer::NotChecked(_)), "{seed}: {line}: {a:?}");
        }
    }
}

/// The same noise on a rail that drops by 20 mV and climbs back to 1.02 V with 20 ms: 0.4 mV of it in this capture. The noise can
/// hide such a climb, so the 20 mV stay in the doubt.
#[test]
fn a_slow_way_back_that_the_noise_hides_never_passes() {
    for seed in [1, 2, 3, 8, 11] {
        let c = sampled(500, 100, 1.02, |us| 1.02 - 0.02 * (-us / 20000.).exp(), noisy(seed));
        for line in ["3V3 dip <= 12 mV", "3V3 recover <= 100 us"] {
            let (_, a, _) = one(&[("a.csv", &c)], &format!("accuracy 0.1 %\n{line}"));
            assert!(matches!(a, Answer::NotChecked(_)), "{seed}: {line}: {a:?}");
        }
    }
}
