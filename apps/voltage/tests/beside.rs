//! `voltage beside`: a good capture laid under a second one. Every capture here is made up from a formula, in µs and V, and every
//! expected number is the sum written beside it. Most have a sample every 1 µs, so the time looked at around a sample is 2 µs.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use voltage::beside::{amount, compare, read, Beside, How, Lay, Pair, USAGE};
use voltage::bench::{Bench, Cycles, File, Row};

const GUIDE: &str = include_str!("../../../docs/guide/commands-voltage.md");

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-beside-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        files.iter().for_each(|(n, t)| std::fs::write(dir.join(n), t).unwrap());
        Folder(dir)
    }

    fn beside(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("beside").args(args).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// `n` samples, `step` µs apart from `from` µs on. A value that is no number is an empty cell.
fn csv(n: usize, step: f64, from: f64, mut y: impl FnMut(f64) -> f64) -> String {
    (0..n).fold("Time (s),CH1 (V)\n".to_string(), |a, i| {
        // To a thousandth of a µs, so that an edge at a whole µs is not moved by the last digit of a sum.
        let t = ((from + i as f64 * step) * 1000.).round() / 1000.;
        let v = y(t);
        a + &format!("{:.9},{}\n", t * 1e-6, if v.is_finite() { format!("{v:.5}") } else { String::new() })
    })
}

fn opened(text: &str) -> Result<Bench, String> {
    let f = Folder::new(&[("a.csv", text)]);
    read(&f.0.join("a.csv"), &AtomicBool::new(false))
}

fn laid(good: &str, this: &str, lay: Lay) -> Beside {
    compare(&opened(good).unwrap(), &opened(this).unwrap(), &How { lay, ..How::default() }, &AtomicBool::new(false)).unwrap()
}

/// On the first rising edge, as without any option.
fn on_edge(good: &str, this: &str) -> Beside {
    laid(good, this, Lay::Edge { on: None, fall: false })
}

fn only(b: &Beside) -> &Pair {
    assert_eq!((b.pairs.len(), b.open.len()), (1, 0), "{b:?}");
    &b.pairs[0]
}

fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() <= by, "{a} is not {b} to {by}");
}

/// Straight from 0 at `a` µs to `v` at `b` µs.
fn ramp(a: f64, b: f64, v: f64) -> impl Fn(f64) -> f64 {
    move |t| v * ((t - a) / (b - a)).clamp(0., 1.)
}

/// A rail that goes from 0 to 3.28 V between 1000 and 1010 µs.
fn rail(t: f64) -> f64 {
    ramp(1000., 1010., 3.28)(t)
}

/// The same rail at 2.10 V from 2410 µs for 40 µs: 3.28 - 2.10 = 1.18 V lower.
fn dipped(t: f64) -> f64 {
    if (2410. ..2450.).contains(&t) { 2.1 } else { rail(t) }
}

/// 3.3 V for the part `duty` of each `period`, from `late` on.
fn square(period: f64, duty: f64, late: f64) -> impl Fn(f64) -> f64 {
    move |t| if (t - late).rem_euclid(period) < duty * period { 3.3 } else { 0. }
}

/// Noise that is the same on every computer, nearly Gaussian with a deviation of 1: twelve numbers from 0 to 1 have a mean of 6
/// and a variance of 12 / 12.
fn noise(mut seed: u64) -> impl FnMut() -> f64 {
    move || {
        (0..12).map(|_| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as f64 / 2_147_483_648.
        }).sum::<f64>() - 6.
    }
}

fn noisy(y: impl Fn(f64) -> f64, deviation: f64, seed: u64) -> impl FnMut(f64) -> f64 {
    let mut n = noise(seed);
    move |t| y(t) + deviation * n()
}

#[test]
fn a_capture_beside_itself_has_no_difference_and_no_shift() {
    let a = csv(5000, 1., 0., rail);
    let b = on_edge(&a, &a);
    let p = only(&b);
    assert_eq!((b.laid.shift, p.most, p.first, p.over, b.exit()), (0., None, None, 0., 0), "{b:?}");
    // 0.1 % of 3.28 V: the curve shows no steps and no noise.
    near(p.floor, 0.00328, 1e-9);
    assert_eq!(p.main(&b.laid), "No difference over 3.28 mV in the time that both cover, with the good one not moved.");
    assert!(b.laid.words().starts_with("Lined up on the first rising edge of CH1 at 1.64 V: the good one was not moved."), "{}", b.laid.words());
}

/// The times are 1234 µs later, so the good one goes 1.234 ms later, and the first 1234 µs of the good one have no partner in
/// time. All of this capture is covered by the good one then, as they are equally long.
#[test]
fn a_capture_that_begins_later_is_lined_up_again() {
    let a = csv(5000, 1., 0., rail);
    let moved = csv(5000, 1., 1234., |t| rail(t - 1234.));
    let b = on_edge(&a, &moved);
    near(b.laid.shift, 1.234e-3, 1e-7);
    assert_eq!((only(&b).most, b.exit()), (None, 0), "{b:?}");
    assert_eq!(only(&b).main(&b.laid), "No difference over 3.28 mV in the time that both cover, with the good one moved 1.234 ms later.");
    // By their times: this one begins at 1234 µs, after the edge of the good one, and is at 0 until its own at 2234 µs.
    let t = laid(&a, &moved, Lay::Times);
    let most = only(&t).most.unwrap();
    near(most.apart, 3.28, 1e-9);
    // The good one ends at 4999 µs, and this one at 1234 + 4999 = 6233 µs.
    assert!(t.exit() == 5 && only(&t).open.iter().any(|o| o.contains("covers this capture from 1.234 ms to 4.999 ms only")), "{t:?}");
}

#[test]
fn a_dip_is_found_both_ways_round_with_its_time_and_size() {
    let (a, d) = (csv(5000, 1., 0., rail), csv(5000, 1., 0., dipped));
    let b = on_edge(&a, &d);
    let p = only(&b);
    let m = p.most.unwrap();
    near(m.at, 2410e-6, 1e-9);
    near(m.apart, 1.18, 1e-9);
    assert_eq!((m.sample_of_good, b.exit()), (false, 0));
    near(p.first.unwrap(), 2410e-6, 1e-9);
    // 40 samples of about 4995 are over the floor: 0.80 %.
    near(p.over, 0.008, 1e-4);
    assert_eq!(p.main(&b.laid), "Differs most at 2.41 ms: 2.10 V here, 3.28 V or more on the good one within 2.00 µs. That is 1.18 V apart.");
    assert!(p.share().starts_with("It is over 3.28 mV for 0.8 % of the time."), "{}", p.share());
    let turned = on_edge(&d, &a);
    let p = only(&turned);
    let m = p.most.unwrap();
    near(m.at, 2410e-6, 1e-9);
    near(m.apart, 1.18, 1e-9);
    assert!(m.sample_of_good);
    assert_eq!(p.main(&turned.laid), "Differs most at 2.41 ms: 3.28 V or more here within 2.00 µs, 2.10 V on the good one. That is 1.18 V apart.");
}

/// A window has the answer in one short sentence, what must not be missed beside it, and the rest in the details. The numbers are
/// those of the full text: the dip of the test above, and the same dip in the good one.
#[test]
fn a_window_gets_a_short_answer_and_the_rest_as_details() {
    let (a, d) = (csv(5000, 1., 0., rail), csv(5000, 1., 0., dipped));
    let b = on_edge(&a, &d);
    let (p, s) = (only(&b), b.said(only(&b)));
    assert_eq!(s.answer, "Differs most at 2.41 ms: 2.10 V here, 3.28 V on the good one, 1.18 V apart.");
    assert!(s.warnings.is_empty() && p.compared == 1., "{s:?}");
    assert_eq!(s.details[..2], ["Within 2.00 µs of that moment, the good one is at 3.28 V or more.", "The difference is over 3.28 mV for 0.8 % of the time."]);
    // How it was lined up, and what was measured of each.
    assert_eq!(s.details[2..], [b.laid.words(), format!("Here: {}.", p.here), format!("On the good one: {}.", p.good)]);
    let turned = on_edge(&d, &a);
    let s = turned.said(only(&turned));
    assert_eq!(s.answer, "Differs most at 2.41 ms: 3.28 V here, 2.10 V on the good one, 1.18 V apart.");
    assert_eq!(s.details[0], "Within 2.00 µs of that moment, this capture is at 3.28 V or more.");
    // The same capture twice: no difference, nothing moved, and all of it compared.
    let same = on_edge(&a, &a);
    let s = same.said(only(&same));
    assert_eq!((s.answer.as_str(), s.warnings.len()), ("No difference over 3.28 mV.", 0), "{s:?}");
    assert_eq!(s.details[0], same.laid.words());
}

/// "No difference" for a capture of which a part was not compared says how much was, in the sentence itself.
#[test]
fn no_difference_in_a_part_says_which_part() {
    let a = csv(5000, 1., 0., rail);
    // The rail rises 1 ms later in this file, which has 6000 samples: the moved good one covers 1 to 5.999 of its 5.999 ms.
    // 4.999 / 5.999 = 83.3 %. The 1 ms is not in the answer, so it is a warning.
    let b = on_edge(&a, &csv(6000, 1., 0., |t| rail(t - 1000.)));
    let s = b.said(only(&b));
    near(only(&b).compared, 4.999 / 5.999, 1e-6);
    assert_eq!(s.answer, "No difference over 3.28 mV in the 83.3 % that was compared.");
    assert_eq!(s.warnings, ["The good one was moved 1.00 ms later.", "Only 83.3 % of this capture was compared."]);
    assert!(s.details.iter().any(|d| d.starts_with("Not all was compared: the good one covers this capture from 1.00 ms to 5.999 ms only, 83.3 % of it")), "{s:?}");
    // Samples from 3001 to 3999 µs are missing in the good one: nothing from 3000 to 4000 µs. No sample of this one is compared
    // within 2 µs of that either, so 1004 of 4999 µs are not, and 79.9 % is left. Line i + 1 has i µs.
    let hole = |from: usize, to: usize| a.lines().enumerate().filter(|(i, _)| !(from + 1..=to + 1).contains(i)).map(|(_, l)| format!("{l}\n")).collect::<String>();
    let b = on_edge(&hole(3001, 3999), &a);
    near(only(&b).compared, 3995. / 4999., 1e-6);
    assert_eq!(b.said(only(&b)).answer, "No difference over 3.28 mV in the 79.9 % that was compared.");
    // This one lacks 3501 to 4499 µs too. From 2998 to 4500 µs is 1502 µs, and what both lack counts once.
    let b = on_edge(&hole(3001, 3999), &hole(3501, 4499));
    near(only(&b).compared, 3497. / 4999., 1e-6);
    // One cell without a number is 2 of 4999 µs. The part that is left is never written as 100 %.
    let b = on_edge(&a, &csv(5000, 1., 0., |t| if t == 1500. { f64::NAN } else { rail(t) }));
    let s = b.said(only(&b));
    assert_eq!(s.answer, "No difference over 3.28 mV in the 99.9 % that was compared.");
    assert!(s.details.iter().any(|d| d.contains("this capture has no value from 1.499 ms to 1.501 ms. The largest difference may be there")), "{s:?}");
    // A difference is said without the part. The second line has it.
    let b = on_edge(&a, &csv(5000, 1., 0., |t| if t == 1500. { f64::NAN } else { dipped(t) }));
    let s = b.said(only(&b));
    assert!(s.answer.starts_with("Differs most at 2.41 ms: ") && s.warnings == ["Only 99.9 % of this capture was compared."], "{s:?}");
    // The good one ends 3 µs before this one: 9996 of 9999 µs are 99.97 %, which the command does not write as 100 % either.
    let b = on_edge(&csv(9997, 1., 0., rail), &csv(10000, 1., 0., rail));
    assert!(b.words().contains("only, 99.9 % of it."), "{}", b.words());
}

/// What can change the answer is a warning: no edge to line up on, a curve at the ADC full scale, and a much slower file.
#[test]
fn what_can_change_the_answer_is_a_warning() {
    let a = csv(5000, 1., 0., rail);
    let low = on_edge(&a, &csv(5000, 1., 0., ramp(1000., 1010., 1.)));
    let s = low.said(only(&low));
    assert_eq!(s.warnings, ["Not lined up: the times are those in the files."]);
    assert!(s.details.iter().any(|d| *d == low.laid.words() && d.contains("CH1 does not go from under")), "{s:?}");
    let (mut g, h) = (opened(&a).unwrap(), opened(&a).unwrap());
    g.rows[0].ends = (false, true);
    let b = compare(&g, &h, &How::default(), &AtomicBool::new(false)).unwrap();
    let s = b.said(only(&b));
    assert_eq!((s.answer.as_str(), &s.warnings[..]), ("No difference over 3.28 mV.", &["The good one may be clipped, so the difference can be larger.".to_string()][..]));
    assert!(s.details.iter().any(|d| d.contains("the good one reaches the ADC full scale")), "{s:?}");
    // A sample every 1 ms beside one every 1 µs, both flat.
    let slow = laid(&csv(200, 1000., 0., |_| 3.3), &csv(100_000, 1., 0., |_| 3.3), Lay::Times);
    let s = slow.said(only(&slow));
    // A sample needs 2 ms of the slow one on both sides, so the first 2 of 99.999 ms are not compared: 98.0 % is left.
    assert_eq!(s.answer, "No difference over 3.30 nV in the 98.0 % that was compared.");
    assert_eq!(s.warnings, ["Only 98.0 % of this capture was compared.", "The good one has a sample only every 1.00 ms."]);
    assert!(s.details.iter().any(|d| d == "The good one has a sample every 1.00 ms. What is shorter than 2.00 ms cannot be seen in it."), "{s:?}");
}

/// The good one has a sample every 1 ms from 0 to 5 ms, and this one every 1 µs from 0 to 4.999 ms. A sample needs 2 ms of the good one
/// on both sides, so only 2 to 3 ms are compared: 1 of 4.999 ms, 20.0 %. A drop at 1 ms is not seen, and nothing says that all is the same.
#[test]
fn a_much_slower_good_one_leaves_most_of_a_short_capture_open() {
    let b = laid(&csv(6, 1000., 0., |_| 3.3), &csv(5000, 1., 0., |t| if (1100. ..1150.).contains(&t) { 2. } else { 3.3 }), Lay::Times);
    near(only(&b).compared, 1. / 4.999, 2e-3);
    let s = b.said(only(&b));
    assert!(s.answer.starts_with("No difference over ") && s.answer.ends_with(" in the 20.0 % that was compared."), "{s:?}");
    assert!(s.warnings.contains(&"Only 20.0 % of this capture was compared.".to_string()), "{s:?}");
    assert!(b.words().contains("[not compared] only the samples from 2.00 ms to 3.00 ms could be compared"), "{}", b.words());
}

/// The three numbers of the sentence are rounded, and still add up: 3.2843 - 2.1017 = 1.1826 V is 1.18 V, and so is 3.28 - 2.10.
#[test]
fn the_two_values_are_as_far_apart_as_the_third_one_says() {
    let a = csv(5000, 1., 0., |t| rail(t) / 3.28 * 3.2843);
    let d = csv(5000, 1., 0., |t| if (2410. ..2450.).contains(&t) { 2.1017 } else { rail(t) / 3.28 * 3.2843 });
    let b = on_edge(&a, &d);
    let said = only(&b).main(&b.laid);
    assert!(said.contains("2.10 V here, 3.28 V or more") && said.ends_with("That is 1.18 V apart."), "{said}");
}

/// Edges at 0.3 and at 0.7 µs after a sample: 0.4 µs apart, and the two files have the same samples.
#[test]
fn edges_less_than_a_sample_apart_are_no_difference() {
    let (a, b) = (csv(2000, 1., 0., square(100., 0.5, 0.3)), csv(2000, 1., 0., square(100., 0.5, 0.7)));
    // Ten times as fine, the same edges are at 0.3 and 0.7 µs in the file, and the coarse one has a sample every 1 µs.
    let fine = csv(20000, 0.1, 0., square(100., 0.5, 0.7));
    for this in [&b, &fine] {
        for lay in [Lay::Times, Lay::Edge { on: None, fall: false }] {
            let b = laid(&a, this, lay);
            assert_eq!(only(&b).most, None, "{b:?}");
        }
    }
}

/// 65 % of 3.3 V is 2.145 V, so a rail of 2.9 V has the edge. The level is 1.65 V in both. 3.3 - 2.9 = 0.4 V.
#[test]
fn a_rail_that_is_lower_is_lined_up_at_the_same_volts() {
    let b = on_edge(&csv(5000, 1., 0., ramp(1000., 1010., 3.3)), &csv(5000, 1., 0., ramp(1000., 1010., 2.9)));
    let on = b.laid.on.as_ref().unwrap();
    near(on.level, 1.65, 1e-6);
    // The good one is at 1.65 V after 5 of its 10 µs, and this one after 10 * 1.65 / 2.9 = 5.690 µs.
    near(b.laid.shift, 0.690e-6, 1e-9);
    let p = only(&b);
    near(p.most.unwrap().apart, 0.4, 1e-6);
    // From 1010 to 4999 µs of about 5000 it is lower: 80 %. The whole curve is 0.4 V lower.
    near(p.over, 0.8, 0.005);
    near(p.middle.unwrap(), -0.4, 1e-6);
    // The first moment is on the edge: the good sample of 9 * 0.33 = 2.97 V, moved to 1009.69 µs, is 0.07 V over all that this
    // one has up to 2 µs later, which is its 2.9 V.
    near(p.first.unwrap(), 1009.690e-6, 2e-9);
    assert!(p.share().ends_with("In the middle this curve is 400 mV lower."), "{}", p.share());
}

#[test]
fn what_cannot_be_lined_up_says_why_and_takes_the_times_of_the_files() {
    let a = csv(5000, 1., 0., rail);
    // 65 % of 3.28 V is 2.13 V, and this one stays at 1.0 V: 2.28 V lower.
    let low = on_edge(&a, &csv(5000, 1., 0., ramp(1000., 1010., 1.)));
    // Up from the start, down to 0 for 100 µs at 2000 µs: it is not lined up on its recovery at 2100 µs.
    let high = on_edge(&a, &csv(5000, 1., 0., |t| if (2000. ..2100.).contains(&t) { 0. } else { 3.28 }));
    // No samples from 1003 to 1008 µs, where the edge is at 1005 µs.
    let holed: String = a.lines().enumerate().filter(|(i, _)| !(1004..=1009).contains(i)).map(|(_, l)| format!("{l}\n")).collect();
    let hole = on_edge(&a, &holed);
    // One cell without a number on the edge.
    let blank = on_edge(&a, &csv(5000, 1., 0., |t| if t == 1005. { f64::NAN } else { rail(t) }));
    for (b, why) in [(&low, "CH1 does not go from under"), (&high, "this capture begins high on CH1 and the good one begins low"), (&hole, "samples are missing on the first rising edge of CH1 here"), (&blank, "samples are missing on the first rising edge of CH1 here")] {
        assert_eq!((b.laid.shift, b.laid.on.is_none(), b.exit()), (0., true, 5), "{b:?}");
        assert!(b.laid.words().starts_with("Not lined up: ") && b.laid.words().contains(why), "{}", b.laid.words());
        assert!(only(b).sentence(&b.laid).starts_with("Not lined up: ") && only(b).main(&b.laid).starts_with("By the times in the files "), "{}", only(b).sentence(&b.laid));
    }
    near(only(&low).most.unwrap().apart, 2.28, 1e-9);
    near(only(&high).most.unwrap().apart, 3.28, 1e-9);
    // The good one is the one that cannot be lined up on.
    let turned = on_edge(&holed, &a);
    assert!(turned.laid.words().contains("edge of CH1 on the good one"), "{}", turned.laid.words());
}

/// From 0 to 3.3 V in 5000 µs, a sample every 1 µs and every 0.7 µs: 7143 samples are 7142 * 0.7 = 4999.4 µs.
#[test]
fn different_sample_intervals_are_no_difference() {
    let b = laid(&csv(5001, 1., 0., ramp(0., 5000., 3.3)), &csv(7143, 0.7, 0., ramp(0., 5000., 3.3)), Lay::Times);
    assert_eq!((only(&b).most, b.exit()), (None, 0), "{b:?}");
    near(b.laid.within, 2e-6, 1e-12);
    // A sharp square wave of 100 µs, every 1 µs and every 0.9 µs, lined up on its edge.
    let b = on_edge(&csv(4000, 1., 0., square(100., 0.5, 0.33)), &csv(4444, 0.9, 0., square(100., 0.5, 0.33)));
    assert_eq!(only(&b).most, None, "{b:?}");
}

/// The rail rises 2 ms after the trigger in the good one and 3 ms after it here.
#[test]
fn a_rail_that_is_late_is_never_said_to_have_no_difference_without_the_shift() {
    let (a, late) = (csv(6000, 1., -1000., ramp(2000., 2010., 3.3)), csv(6000, 1., -1000., ramp(3000., 3010., 3.3)));
    let b = on_edge(&a, &late);
    near(b.laid.shift, 1e-3, 1e-9);
    let p = only(&b);
    assert_eq!(p.main(&b.laid), "No difference over 3.30 mV in the time that both cover, with the good one moved 1.00 ms later.");
    assert!(b.laid.words().contains("By the times in the files this edge is 1.00 ms later here."), "{}", b.laid.words());
    // This one covers -1 to 4.999 ms, and the good one 0 to 5.999 ms after the move: 1 ms is not covered.
    assert_eq!(b.exit(), 5, "{b:?}");
    let t = laid(&a, &late, Lay::Times);
    let p = only(&t);
    near(p.most.unwrap().apart, 3.3, 1e-9);
    // The good one is up from 2010 µs on, and the first moment over the floor is on its edge from 2000 to 2010 µs.
    assert!((2000e-6..2010e-6).contains(&p.first.unwrap()) && t.exit() == 0, "{t:?}");
    // The same shift, typed: the good one goes 1 ms later.
    let typed = laid(&a, &late, Lay::By(1e-3));
    assert!(only(&typed).most.is_none() && typed.laid.words() == "The good one was moved 1.00 ms later, as typed.", "{typed:?}");
}

/// Five pulses of 5 µs, one every 10 µs from 0 on. The good record begins at 6 µs and has no first pulse, so its first edge is at
/// 10 µs and the first here is at 0: moved by a whole pulse, which the counts show. By the times in the files the two agree.
#[test]
fn a_burst_without_its_first_pulse_says_how_many_edges_there_are() {
    let burst = |t: f64| if (0. ..50.).contains(&t) && t % 10. < 5. { 3.3 } else { 0. };
    let (a, this) = (csv(1000, 0.1, 6., burst), csv(1200, 0.1, -20., burst));
    let b = on_edge(&a, &this);
    near(b.laid.shift, -10e-6, 1e-9);
    assert_eq!(b.laid.on.as_ref().unwrap().of, (5, 4));
    assert!(b.laid.words().contains("moved 10.0 µs earlier") && b.laid.words().contains("It is the first of 5 such edges here, and of 4 on the good one."), "{}", b.laid.words());
    // The last pulse here is at 40 µs, and the last of the good one is at 40 - 10 = 30 µs now.
    near(only(&b).most.unwrap().at, 40e-6, 1e-9);
    assert!(only(&laid(&a, &this, Lay::Times)).most.is_none());
}

/// 10 mV of noise on 3.3 V: 6 times that of the good one is 60 mV.
#[test]
fn noise_is_no_edge_and_the_noise_of_the_good_one_is_no_difference() {
    let flat = |_: f64| 3.3;
    let b = on_edge(&csv(20000, 1., 0., noisy(flat, 0.01, 1)), &csv(20000, 1., 0., noisy(flat, 0.01, 2)));
    let p = only(&b);
    assert!(b.laid.words().contains("the good one has no edge on CH1") && b.laid.shift == 0. && p.most.is_none() && b.exit() == 5, "{b:?}");
    near(p.floor, 0.060, 0.005);
    // The good rail has 0.5 mV and this one 10 mV. 6 * 0.5 = 3 mV, and 0.1 % of the 3.28 V with the noise on it is 3.3 to 3.4 mV.
    // The noise of 20000 samples reaches about 4 * 10 = 40 mV, and no more than 6 * 10 by how it is made: that is a difference.
    let b = on_edge(&csv(20000, 1., 0., noisy(rail, 0.0005, 3)), &csv(20000, 1., 0., noisy(rail, 0.01, 4)));
    let p = only(&b);
    assert!(b.laid.on.is_some() && b.exit() == 0, "{b:?}");
    near(p.floor, 0.00335, 0.0001);
    let m = p.most.unwrap();
    assert!((0.025..=0.061).contains(&m.apart) && !m.sample_of_good, "{m:?}");
    // A floor that a person types: 10 mV of noise goes past 1 mV.
    let (g, h) = (opened(&csv(2000, 1., 0., noisy(flat, 0.01, 1))).unwrap(), opened(&csv(2000, 1., 0., flat)).unwrap());
    let how = |over| How { lay: Lay::Times, over, ..How::default() };
    let b = compare(&g, &h, &how(Some((0.001, "V"))), &AtomicBool::new(false)).unwrap();
    assert!(only(&b).most.is_some() && only(&b).floor == 0.001 && only(&b).floor_is == "as typed", "{b:?}");
    assert!(compare(&g, &h, &how(Some((0.001, "A"))), &AtomicBool::new(false)).unwrap_err().contains("--over"));
}

/// 10 mV of noise on the good one and 200 mV here: the noise of this capture does not raise the floor over itself.
#[test]
fn noise_that_only_this_capture_has_is_a_difference() {
    let b = laid(&csv(20000, 1., 0., noisy(|_| 3.3, 0.01, 1)), &csv(20000, 1., 0., noisy(|_| 3.3, 0.2, 2)), Lay::Times);
    let p = only(&b);
    // 6 * 10 mV. The 200 mV of noise reach about 4 * 200 = 800 mV.
    near(p.floor, 0.060, 0.005);
    assert!(p.most.is_some_and(|m| m.apart > 0.5 && !m.sample_of_good) && p.over > 0.5, "{p:?}");
}

/// The rail is gone from 2000 µs on: 3000 of 5000 µs, so more than half. The first moment is still that one, and a curve that is
/// lower for 60 % of the time is not lower as a whole.
#[test]
fn a_rail_that_drops_out_names_the_first_moment() {
    let b = on_edge(&csv(5000, 1., 0., rail), &csv(5000, 1., 0., |t| if t < 2000. { rail(t) } else { 0. }));
    let p = only(&b);
    near(p.first.unwrap(), 2000e-6, 1e-9);
    near(p.most.unwrap().apart, 3.28, 1e-9);
    near(p.over, 0.6, 0.002);
    assert!(p.middle.is_none() && !p.share().contains("In the middle"), "{p:?}");
}

/// Up where the good one is down: 3.3 V higher for half of the time and 3.3 V lower for the other half.
#[test]
fn a_clock_that_is_turned_round_is_not_said_to_be_higher_or_lower() {
    let b = laid(&csv(2000, 1., 0., square(100., 0.5, 20.)), &csv(2000, 1., 0., square(100., 0.5, 70.)), Lay::Times);
    let p = only(&b);
    assert!(p.over > 0.8 && p.middle.is_none(), "{p:?}");
}

/// Two dips on 3.3 V, of 1.01 V at 300 µs and of 1.5 V at 1500 µs, with a floor of 1 V: the second one is the largest.
#[test]
fn a_large_floor_does_not_make_an_earlier_smaller_difference_the_largest() {
    let dips = |t: f64| 3.3 - if (300. ..340.).contains(&t) { 1.01 } else if (1500. ..1540.).contains(&t) { 1.5 } else { 0. };
    let (g, h) = (opened(&csv(2000, 1., 0., |_| 3.3)).unwrap(), opened(&csv(2000, 1., 0., dips)).unwrap());
    let b = compare(&g, &h, &How { lay: Lay::Times, over: amount("1 V"), ..How::default() }, &AtomicBool::new(false)).unwrap();
    let m = only(&b).most.unwrap();
    near(m.at, 1500e-6, 1e-9);
    near(m.apart, 1.5, 1e-9);
    near(only(&b).first.unwrap(), 300e-6, 1e-9);
}

/// A line that has two values only. Its one sample at 0 V, or its three, are no step of a converter.
#[test]
fn a_glitch_on_a_line_of_two_values_is_found() {
    for at in [&[700.][..], &[700., 900., 1500.]] {
        let b = laid(&csv(2000, 1., 0., |_| 3.3), &csv(2000, 1., 0., |t| if at.contains(&t) { 0. } else { 3.3 }), Lay::Times);
        let p = only(&b);
        near(p.most.unwrap().apart, 3.3, 1e-9);
        near(p.first.unwrap(), 700e-6, 1e-9);
        // 0.1 % of 3.3 V.
        near(p.floor, 0.0033, 1e-9);
    }
}

/// 4 samples in a period, at 27°, 117°, 207° and 297°: 1.65 V times cos 27° = 0.891 is 1.47016 V around 1.65 V, from 0.17984 to
/// 3.12016 V. A line that stays at 1.65 V is 1.47016 V off, and the floor is a third of the 2.94032 V: 0.980 V.
#[test]
fn a_dead_line_beside_a_clock_of_few_samples_is_found() {
    let clock = |t: f64| 1.65 + 1.65 * (2. * std::f64::consts::PI * (t + 0.3) / 4.).cos();
    let a = csv(2000, 1., 0., clock);
    let b = laid(&a, &csv(2000, 1., 0., |_| 1.65), Lay::Times);
    let p = only(&b);
    near(p.floor, 0.98011, 1e-4);
    near(p.most.unwrap().apart, 1.47016, 2e-5);
    assert!(p.most.unwrap().sample_of_good && p.floor_is == "a third of the peak to peak value of the good one", "{p:?}");
    // It has edges to line up on.
    let same = on_edge(&a, &a);
    assert!(same.laid.on.is_some() && same.laid.shift == 0. && only(&same).most.is_none(), "{same:?}");
}

/// From 0 to 3.3 V between 100 and 1000 µs, so 1.65 V at 550 µs, and 0.5 V lower from 632 to 648 µs. There it is under 1.65 V
/// again, by 0.2 V. The edge is still the one at 550 µs, and the dip is found: 0.5 V less the 2 µs of the slope, 0.4927 V.
#[test]
fn a_dip_on_an_edge_moves_no_edge_and_is_found() {
    let slope = ramp(100., 1000., 3.3);
    let notched = |t: f64| slope(t) - if (632. ..648.).contains(&t) { 0.5 } else { 0. };
    let b = on_edge(&csv(1400, 1., 0., &slope), &csv(1400, 1., 0., notched));
    near(b.laid.shift, 0., 1e-9);
    near(b.laid.within, 2e-6, 1e-12);
    let m = only(&b).most.unwrap();
    assert!((632e-6 - 1e-9..648e-6).contains(&m.at), "{m:?}");
    near(m.apart, 0.49267, 1e-4);
}

/// The converter of an 8 bit scope with 40 mV a step, and noise that flips its last bit: 3 steps are 120 mV.
#[test]
fn three_steps_of_the_converter_are_no_difference_and_a_dip_is() {
    let steps = |mut y: Box<dyn FnMut(f64) -> f64>| move |t: f64| (y(t) / 0.04).round() * 0.04;
    let (a, d) = (csv(5000, 1., 0., steps(Box::new(noisy(rail, 0.02, 5)))), csv(5000, 1., 0., steps(Box::new(noisy(dipped, 0.02, 6)))));
    let b = on_edge(&a, &d);
    let p = only(&b);
    near(p.floor, 0.12, 1e-6);
    assert_eq!(p.floor_is, "3 ADC steps");
    // 1.18 V, and at most 3 steps more by the noise of the two.
    let m = p.most.unwrap();
    assert!((2410e-6 - 1e-9..2450e-6).contains(&m.at) && (1.06..=1.3).contains(&m.apart), "{m:?}");
}

/// From 1000 µs to 11000 µs up to 3.3 V with 20 mV of noise, and down at once at 15000 µs. The slope is 0.33 mV in a µs, so the
/// noise passes the middle many times. The fall at the end is no difference: how well the edge is known counts for it too.
#[test]
fn a_slow_edge_with_noise_makes_no_difference_at_a_fast_one() {
    let slow = |t: f64| if t < 15000. { ramp(1000., 11000., 3.3)(t) } else { 0. };
    let b = on_edge(&csv(18000, 1., 0., noisy(slow, 0.02, 7)), &csv(18000, 1., 0., noisy(slow, 0.02, 8)));
    assert!(b.laid.within > 2.5e-6 && b.laid.shift.abs() <= b.laid.within, "{:?}", b.laid);
    assert!(b.laid.words().contains("The edge is slow, so times are known to"), "{}", b.laid.words());
    assert_eq!(only(&b).most, None, "{b:?}");
}

/// 40 % of 100 µs at 3.3 V has a mean of 1.32 V, which AC coupling takes away. With 60 % it is 1.98 V: 0.66 V lower.
#[test]
fn a_curve_that_is_lower_as_a_whole_says_so_and_names_no_first_moment() {
    let forty = square(100., 0.4, 20.);
    let b = on_edge(&csv(2000, 1., 0., &forty), &csv(2000, 1., 0., |t| forty(t) - 1.32));
    let p = only(&b);
    // 1.98 V is under 65 % of 3.3 V.
    assert!(b.laid.words().contains("CH1 does not go from under"), "{}", b.laid.words());
    near(p.middle.unwrap(), -1.32, 1e-9);
    // From the first sample that has 2 µs of the good one before it, at 2 or 3 µs by the last digit of the times.
    assert!((1.5e-6..3.5e-6).contains(&p.first.unwrap()), "{p:?}");
    assert!(p.over > 0.9 && p.sentence(&b.laid).contains("In the middle this curve is 1.32 V lower."), "{}", p.sentence(&b.laid));
    let sixty = square(100., 0.6, 20.);
    let b = on_edge(&csv(2000, 1., 0., |t| forty(t) - 1.32), &csv(2000, 1., 0., |t| sixty(t) - 1.98));
    near(only(&b).middle.unwrap(), -0.66, 1e-9);
    assert!(b.laid.on.is_some() && only(&b).first.is_some_and(|t| t < 3.5e-6), "{b:?}");
}

/// 40 % and 60 % of 100 µs, both up at 20 µs: the good one falls at 60 µs and this one at 80 µs. In every cycle they are 3.3 V
/// apart in between, and noise does not choose the cycle.
#[test]
fn of_many_equal_differences_the_first_one_is_named() {
    for seed in 10..16 {
        let b = on_edge(&csv(2000, 1., 0., noisy(square(100., 0.4, 20.), 0.01, seed)), &csv(2000, 1., 0., noisy(square(100., 0.6, 20.), 0.01, seed + 10)));
        let m = only(&b).most.unwrap();
        assert!((59e-6..81e-6).contains(&m.at), "seed {seed}: {m:?}");
        near(m.apart, 3.3, 0.1);
        assert!(only(&b).here.contains("duty cycle 60") && only(&b).good.contains("duty cycle 40"), "{b:?}");
    }
}

/// 10 µs is 100 kHz, and 10 / 0.995 µs is 99.5 kHz.
#[test]
fn two_clocks_show_their_frequencies_beside_the_difference() {
    let b = on_edge(&csv(4000, 0.1, 0., square(10., 0.5, 2.)), &csv(4000, 0.1, 0., square(10. / 0.995, 0.5, 2.)));
    let p = only(&b);
    assert!(p.good.contains("frequency 100 kHz") && (p.here.contains("frequency 99.4") || p.here.contains("frequency 99.5")), "{p:?}");
    near(p.most.unwrap().apart, 3.3, 1e-9);
}

/// An edge of 1 µs against the same through one pole of 8 µs, which takes 2.2 * 8 = 17.6 µs from 10 to 90 %.
#[test]
fn a_slower_edge_shows_both_rise_times() {
    let b = on_edge(&csv(1000, 1., 0., ramp(99.5, 100.5, 3.3)), &csv(1000, 1., 0., |t| if t < 100. { 0. } else { 3.3 * (1. - (-(t - 100.) / 8.).exp()) }));
    let p = only(&b);
    assert!(p.most.is_some() && p.here.contains("first rise time 17.") && p.good.contains("first rise time under "), "{p:?}");
}

/// A sine with 20 samples in a period, sampled at its peak and half a step beside it. The highest sample of the second one is
/// cos(180° / 20) = 0.98769, so 0.01231 of the amplitude is from the sampling alone. With 4 samples it is 1 - cos(45°) = 0.29289.
/// The guide says so.
#[test]
fn ringing_differs_by_the_sampling_alone() {
    for (n, most) in [(20., 0.01231), (4., 0.29289)] {
        let sine = |by: f64| move |t: f64| (2. * std::f64::consts::PI * (t + by) / n).cos();
        let (g, h) = (opened(&csv(2000, 1., 0., sine(0.5))).unwrap(), opened(&csv(2000, 1., 0., sine(0.))).unwrap());
        let b = compare(&g, &h, &How { lay: Lay::Times, over: amount("1 mV"), ..How::default() }, &AtomicBool::new(false)).unwrap();
        near(only(&b).most.unwrap().apart, most, 2e-5);
        // Without a floor of a person nothing is over the calculated one.
        assert!(only(&laid(&csv(2000, 1., 0., sine(0.5)), &csv(2000, 1., 0., sine(0.)), Lay::Times)).most.is_none());
    }
}

/// A pulse of 100 µs that a sample every 1 ms, at 250 µs after each whole ms, does not see.
#[test]
fn a_much_slower_file_says_what_it_cannot_show() {
    let pulse = |t: f64| if (50000. ..50100.).contains(&t) { 1. } else { 0. };
    let b = laid(&csv(200, 1000., 250., pulse), &csv(100_000, 1., 0., pulse), Lay::Times);
    near(only(&b).most.unwrap().apart, 1., 1e-9);
    assert!(b.words().contains("The good one has a sample every 1.00 ms. What is shorter than 2.00 ms cannot be seen in it."), "{}", b.words());
}

#[test]
fn a_cell_without_a_number_is_said_and_the_rest_is_compared() {
    let a = csv(5000, 1., 0., rail);
    // A peak of 0.5 V in one sample, and the scope wrote that it is beyond the screen.
    let peak = |t: f64| if t == 1500. { f64::NAN } else { rail(t) };
    let b = on_edge(&a, &csv(5000, 1., 0., peak));
    let p = only(&b);
    assert!(b.laid.on.is_some() && p.most.is_none() && b.exit() == 5, "{b:?}");
    assert!(p.open[0].contains("this capture has no value from 1.499 ms to 1.501 ms. The largest difference may be there") && p.sentence(&b.laid).contains("Not all was compared"), "{p:?}");
    // Measured or not, the good one has its two levels.
    let b = on_edge(&csv(5000, 1., 0., peak), &csv(5000, 1., 0., dipped));
    near(only(&b).most.unwrap().apart, 1.18, 1e-9);
    assert!(only(&b).open[0].starts_with("the good one has no value"), "{b:?}");
    // Samples from 3000 to 3100 µs are missing: line i + 1 has the sample at i µs.
    let holed: String = a.lines().enumerate().filter(|(i, _)| !(3002..=3100).contains(i)).map(|(_, l)| format!("{l}\n")).collect();
    let b = on_edge(&a, &holed);
    assert!(only(&b).most.is_none() && only(&b).open[0].contains("no value from 3.00 ms to 3.10 ms") && b.exit() == 5, "{b:?}");
}

#[test]
fn channels_that_do_not_fit_together_are_not_compared() {
    let volts = csv(3000, 1., 0., rail);
    let named = |head: &str| volts.replacen("CH1 (V)", head, 1);
    // 3280 mV is 3.28 V.
    let milli = csv(3000, 1., 0., |t| 1000. * rail(t)).replacen("CH1 (V)", "ch 1 (mV)", 1);
    let b = on_edge(&volts, &milli);
    assert_eq!((only(&b).most, b.exit()), (None, 0), "{b:?}");
    for (head, why) in [("CH2 (V)", "this capture has no channel CH1. It has CH2"), ("CH1 (A)", "CH1 is in V on the good one and in A here"), ("CH1", "the unit of CH1 is not known in this capture")] {
        let b = on_edge(&volts, &named(head));
        assert!(b.pairs.is_empty() && b.exit() == 5 && b.open[0].0 == "CH1" && b.open[0].1.contains(why), "{head}: {b:?}");
    }
    // Two columns, "CH1" and "CH 1".
    let twice: String = volts.lines().enumerate().map(|(i, l)| if i == 0 { "Time (s),CH1 (V),CH 1 (V)\n".to_string() } else { format!("{l},{}\n", l.split(',').nth(1).unwrap()) }).collect();
    let b = on_edge(&volts, &twice);
    assert!(b.pairs.is_empty() && b.open.len() == 1 && b.open[0].1.contains("this capture has 2 channels called CH1"), "{b:?}");
    // One of two channels is in both, so it is compared, and the other is said.
    let two = twice.replacen("CH1 (V),CH 1 (V)", "CH1 (V),EN (V)", 1);
    let b = on_edge(&volts, &two);
    assert!(b.pairs.len() == 1 && b.open == [("EN".to_string(), "the good one has no channel EN. It has CH1".to_string())] && b.exit() == 5, "{b:?}");
    // A sign belongs to a name: +12V and -12V are two channels.
    let signs = twice.replacen("CH1 (V),CH 1 (V)", "+12V (V),-12V (V)", 1);
    let b = on_edge(&signs, &signs);
    assert_eq!(b.pairs.iter().map(|p| (p.good_row, p.this_row)).collect::<Vec<_>>(), [(0, 0), (1, 1)], "{b:?}");
}

/// EN rises at 500 µs in both. The rail follows 500 µs after it in the good one, and 700 µs after it here. The times of this file
/// begin 100 µs later, so both of its edges are 100 µs later too.
#[test]
fn one_shift_for_all_channels_keeps_a_delay_between_them() {
    let two = |from: f64, rail_at: f64| (0..4000).fold("Time (s),EN (V),3V3 (V)\n".to_string(), |a, i| {
        let t = i as f64;
        a + &format!("{:.9},{},{}\n", (t + from) * 1e-6, if t >= 500. { 5 } else { 0 }, if t >= rail_at { 3.3 } else { 0. })
    });
    let b = on_edge(&two(0., 1000.), &two(100., 1200.));
    near(b.laid.shift, 100e-6, 1e-9);
    assert_eq!((b.pairs.len(), b.laid.on.as_ref().unwrap().channel.as_str(), b.pairs[0].most), (2, "EN", None), "{b:?}");
    // The good rail is up from 1000 + 100 µs, and this one from 1200 + 100 µs.
    let p = &b.pairs[1];
    near(p.most.unwrap().apart, 3.3, 1e-9);
    near(p.first.unwrap(), 1100e-6, 3e-6);
    // Lined up on the rail itself, it is EN that differs.
    let b = laid(&two(0., 1000.), &two(100., 1200.), Lay::Edge { on: Some("3v3".into()), fall: false });
    near(b.laid.shift, 300e-6, 1e-9);
    assert!(b.pairs[0].most.is_some() && b.pairs[1].most.is_none(), "{b:?}");
    // A dead rail has no edge, and EN is taken: the channel that was not used is named when it stands first.
    let dead = two(0., 1e9).replacen("EN (V),3V3 (V)", "A (V),B (V)", 1);
    let swap = |s: &str| s.lines().map(|l| { let c: Vec<&str> = l.split(',').collect(); format!("{},{},{}\n", c[0], c[2], c[1]) }).collect::<String>();
    let b = on_edge(&swap(&two(0., 1000.).replacen("EN (V),3V3 (V)", "A (V),B (V)", 1)), &swap(&dead));
    assert!(b.laid.on.as_ref().unwrap().channel == "A" && b.laid.passed.len() == 1 && b.laid.passed[0].contains("B does not go from"), "{b:?}");
}

#[test]
fn files_that_cannot_be_laid_beside_another_are_refused() {
    let good = csv(3000, 1., 0., rail);
    let refused = [
        (good.replacen("Time (s)", "Time", 1), "gives no unit for its time"),
        (good.replacen("Time (s)", "sample", 1), "gives no times in seconds"),
        (good[..good.len() - 4].to_string(), "The last row has no line break"),
        (format!("Record Length,9000\n{good}"), "Nothing was compared"),
        (format!("Sample Interval,1.0e-05\n{good}"), "a.csv"),
        (format!("{good}0.000001,1\n"), "its time does not go forward"),
        ("Time (s),CH1 (V)\n0,1\n".to_string(), "1 sample, too few"),
        ("Time (s),CH1 (V)\n0,1\n0.001,2\n".to_string(), "2 samples, too few"),
        ("nothing\n".to_string(), "was not read"),
    ];
    for (text, why) in &refused {
        let e = opened(text).map(|_| ()).unwrap_err();
        assert!(e.contains(why), "{why}: {e}");
    }
    assert!(read(&std::env::temp_dir().join("voltage-beside-none.csv"), &AtomicBool::new(false)).is_err());
    // A person can stop it.
    let b = opened(&good).unwrap();
    assert!(compare(&b, &b, &How::default(), &AtomicBool::new(true)).is_err());
}

#[test]
fn flat_curves_times_below_zero_and_times_of_a_logger() {
    let flat = |v: f64| csv(100, 1., 0., move |_| v);
    let b = laid(&flat(3.3), &flat(3.3), Lay::Times);
    assert!(only(&b).most.is_none() && only(&b).floor > 0. && b.exit() == 0, "{b:?}");
    let b = laid(&flat(0.), &flat(0.), Lay::Times);
    assert!(only(&b).most.is_none() && only(&b).floor > 0., "{b:?}");
    near(only(&laid(&flat(3.3), &flat(3.301), Lay::Times)).most.unwrap().apart, 0.001, 1e-9);
    // From -3000 µs on, the dip is at 2410 - 3000 = -590 µs.
    let b = on_edge(&csv(2500, 1., -3000., |t| rail(t + 3000.)), &csv(2500, 1., -3000., |t| dipped(t + 3000.)));
    near(only(&b).most.unwrap().at, -590e-6, 1e-9);
    // Seconds since 1970, a sample every ms: the dip is 2410 samples after the start, at 1700000002.41 s.
    let logger = |y: fn(f64) -> f64| (0..5000).fold("Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:.3},{:.5}\n", 1.7e9 + f64::from(i) * 1e-3, y(f64::from(i))));
    let b = on_edge(&logger(rail), &logger(dipped));
    near(only(&b).most.unwrap().at, 1_700_000_002.41, 1e-5);
    assert!(only(&b).main(&b.laid).starts_with("Differs most at 1700000002.41 s: 2.10 V here"), "{}", only(&b).main(&b.laid));
    // No time in common.
    let b = laid(&csv(3000, 1., 0., rail), &csv(3000, 1., 9000., rail), Lay::Times);
    assert!(b.pairs.is_empty() && b.open[0].1.contains("no time in common") && b.exit() == 5, "{b:?}");
}

/// 2 million samples, 1 ns apart, straight into columns. The rail is up at sample 500 000, and the dip begins at 1 500 000.
#[test]
fn two_million_samples() {
    let big = |dip: bool| {
        let time: Vec<f64> = (0..2_000_000).map(|i| f64::from(i) * 1e-9).collect();
        let samples: Vec<f64> = (0..2_000_000).map(|i| if dip && (1_500_000..1_500_040).contains(&i) { 2.1 } else if i >= 500_000 { 3.28 } else { 0. }).collect();
        let measured = voltage::measure::capture(&time, &samples);
        let file = File { name: "big.csv".into(), sha256: String::new(), refused: None, time, notes: vec![], timed: true, assumed: false, cut: None, missing: None, empty: vec![], unproven: None };
        let row = Row { file: 0, channel: "CH1".into(), unit: "V".into(), given: false, measured, rises: vec![], cycles: Cycles::default(), ends: (false, false), flat: (false, false), step: 0., unsure: "", why: String::new(), samples, band: None, range: 0., probe: None };
        Bench { files: vec![file], rows: vec![row], ..Bench::default() }
    };
    let b = compare(&big(false), &big(true), &How::default(), &AtomicBool::new(false)).unwrap();
    let m = only(&b).most.unwrap();
    near(m.at, 1.5e-3, 1e-12);
    near(m.apart, 1.18, 1e-9);
}

#[test]
fn a_curve_at_the_end_of_the_converter_is_said() {
    let (mut g, h) = (opened(&csv(3000, 1., 0., rail)).unwrap(), opened(&csv(3000, 1., 0., rail)).unwrap());
    g.rows[0].ends = (false, true);
    let b = compare(&g, &h, &How::default(), &AtomicBool::new(false)).unwrap();
    assert!(only(&b).open[0].starts_with("the good one reaches the ADC full scale") && b.exit() == 5, "{b:?}");
}

#[test]
fn the_command_says_it_in_words_and_in_json() {
    let late = |t: f64| dipped(t - 500.);
    let f = Folder::new(&[("good.csv", &csv(5000, 1., 0., rail)), ("dip.csv", &csv(5000, 1., 0., dipped)), ("late.csv", &csv(5000, 1., 500., late)), ("down.csv", &csv(5000, 1., 0., |t| 3.28 - rail(t)))]);
    let (code, said) = f.beside(&["good.csv", "good.csv"]);
    assert!(code == 0 && said.contains("No difference over 3.28 mV in the time that both cover, with the good one not moved."), "{code}: {said}");
    // A difference is no failure.
    let (code, said) = f.beside(&["good.csv", "dip.csv"]);
    assert!(code == 0 && said.contains("\nCH1\n  Differs most at 2.41 ms: 2.10 V here,") && said.contains("  First difference at 2.41 ms.\n"), "{code}: {said}");
    assert!(said.contains("This capture: 5000 samples, one every 1.00 µs, from 0 s to 4.999 ms."), "{said}");
    // The edge is at 1005 µs and at 1505 µs, and the dip at 2410 + 500 µs.
    let (code, said) = f.beside(&["good.csv", "late.csv", "--channel", "ch1", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&said).expect("json");
    assert_eq!((code, v["exit_code"].as_i64()), (0, Some(0)), "{said}");
    near(v["lined_up"]["shift_s"].as_f64().unwrap(), 500e-6, 1e-9);
    near(v["channels"][0]["differs_most"]["at_s"].as_f64().unwrap(), 2910e-6, 1e-9);
    near(v["channels"][0]["differs_most"]["apart"].as_f64().unwrap(), 1.18, 1e-9);
    assert_eq!(v["good_file"]["sha256"].as_str().map(str::len), Some(64));
    // Typed: the good one 0.5 ms later is the same, and 0.5 ms earlier is not.
    assert!(f.beside(&["good.csv", "late.csv", "--shift", "0.5 ms"]).1.contains("Differs most at 2.91 ms"));
    assert!(!f.beside(&["good.csv", "late.csv", "--shift", "-0.5 ms"]).1.contains("Differs most at 2.91 ms"));
    // A curve that falls has a falling edge and no rising one.
    assert_eq!(f.beside(&["down.csv", "down.csv", "--fall"]).0, 0);
    let (code, said) = f.beside(&["down.csv", "down.csv"]);
    assert!(code == 5 && said.starts_with("Not lined up: "), "{said}");
    assert_eq!(f.beside(&["down.csv", "down.csv", "--as-triggered"]).0, 0);
    // A channel to line up on that is not there.
    let (code, said) = f.beside(&["good.csv", "dip.csv", "--on", "EN"]);
    assert!(code == 5 && said.contains("Not lined up: the good one has no channel EN. It has CH1"), "{said}");
    for bad in [&["good.csv"][..], &[], &["good.csv", "none.csv"], &["good.csv", "dip.csv", "--channel", "CH7"], &["good.csv", "dip.csv", "--shift", "1 V"], &["good.csv", "dip.csv", "--over", "50"], &["good.csv", "dip.csv", "--as-triggered", "--fall"], &["good.csv", "dip.csv", "--shift", "1 ms", "--on", "CH1"], &["good.csv", "dip.csv", "--limits"]] {
        assert_eq!(f.beside(bad).0, 2, "{bad:?}");
    }
}

/// It judges nothing, so no word of it is one of a judgement or of a cause.
#[test]
fn no_word_of_it_judges() {
    let (a, d) = (csv(3000, 1., 0., rail), csv(3000, 1., 0., dipped));
    let blank = csv(3000, 1., 0., |t| if t == 1005. { f64::NAN } else { dipped(t) });
    let all: Vec<String> = [on_edge(&a, &a), on_edge(&a, &d), on_edge(&a, &blank)].iter().map(Beside::words).chain([USAGE.to_string()]).collect();
    for text in &all {
        for word in text.split(|c: char| !c.is_alphanumeric()) {
            assert!(!["cause", "fault", "bad", "broken", "pass", "passed", "fail", "failed"].contains(&word.to_lowercase().as_str()), "{word}: {text}");
        }
        assert!(!text.contains('\u{2014}'), "{text}");
    }
}

/// The guide has the command as the program prints it.
#[test]
fn the_guide_has_the_help_word_for_word() {
    let guide = GUIDE.replace('\r', "");
    for line in USAGE.trim_start_matches("usage: ").lines() {
        assert!(guide.lines().any(|l| l == line), "the guide lacks: {line}");
    }
    assert!(guide.contains("`beside`"));
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("help").output().expect("run voltage");
    assert!(o.status.success() && String::from_utf8_lossy(&o.stdout).contains(USAGE.trim_start_matches("usage: ")));
}
