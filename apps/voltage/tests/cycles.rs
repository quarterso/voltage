//! What a capture has many times: `CLK period std dev <= 12 us`, `CH1 overshoot <= 10 %`, `phase from CH1 to CH2 85..95 deg`.
//! The clocks are made here on the grid of their samples (1 us), in steps of 40 mV as an 8 bit scope writes them, so that each
//! width and each period is known by hand.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use voltage::bench::{bench, limits, Answer, Bench};
use voltage::bench_out;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn held(file: &str, text: &str) -> Bench {
    static N: AtomicUsize = AtomicUsize::new(0);
    let f = Folder(std::env::temp_dir().join(format!("voltage-cycles-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))));
    std::fs::create_dir_all(&f.0).unwrap();
    std::fs::write(f.0.join("a.csv"), file).unwrap();
    bench(&f.0, limits(text).unwrap()).unwrap()
}

fn one(file: &str, text: &str) -> (Option<f64>, Answer, String) {
    let b = held(file, text);
    assert_eq!(b.verdicts.len(), 1, "{:?}", b.verdicts);
    (b.verdicts[0].value, b.verdicts[0].answer.clone(), b.verdicts[0].found.clone())
}

fn why(file: &str, text: &str) -> String {
    match one(file, text).1 { Answer::NotChecked(w) => w, a => panic!("{text}: {a:?}") }
}

fn near(v: Option<f64>, want: f64, room: f64) {
    assert!(v.is_some_and(|v| (v - want).abs() <= room), "{v:?} is not {want}");
}

/// Pulses of 0 to 3.2 V that go through the middle at these samples, up and down, with straight ramps of 40 samples. `height`
/// makes one of them lower. The last bit moves while the clock stays at a level.
fn pulses(all: &[(i32, i32)], i: i32, height: impl Fn(usize) -> f64) -> f64 {
    let part = all.iter().enumerate().find(|(_, p)| i >= p.0 - 20 && i <= p.1 + 20).map_or(0., |(k, p)| height(k) * (f64::from((i - p.0 + 20).min(p.1 + 20 - i)) / 40.).clamp(0., 1.));
    let still = part == 0. || part == 1.;
    0.04 * ((part * 80. + 1e-9).round() + if still { f64::from(i % 3 - 1) } else { 0. })
}

/// 22 pulses, each high for 500 us, and low for 490 us and 510 us in turn: 21 periods of 990 us and 1010 us.
fn jittery() -> Vec<(i32, i32)> {
    let mut at = 300;
    (0..22).map(|k| { let p = (at, at + 500); at = p.1 + if k % 2 == 0 { 490 } else { 510 }; p }).collect()
}

const LONG: i32 = 22_500;

fn clock(all: &[(i32, i32)], height: impl Fn(usize) -> f64) -> String {
    (0..LONG).fold("Time (s),CLK (V)\n".to_string(), |a, i| a + &format!("{:.6},{:.2}\n", f64::from(i) * 1e-6, pulses(all, i, &height)))
}

/// By hand: 11 periods of 990 us and 10 of 1010 us have a mean of 20990 / 21 = 999.524 us and, over n - 1 = 20, a standard
/// deviation of sqrt((11 * 9.524^2 + 10 * 10.476^2) / 20) = 10.235 us.
#[test]
fn the_periods_of_a_clock_are_counted_and_their_spread_is_that_of_the_hand() {
    let c = clock(&jittery(), |_| 1.);
    let (v, a, said) = one(&c, "CLK period std dev <= 12 us");
    near(v, 10.235e-6, 0.02e-6);
    assert!(a == Answer::Held && said.contains("standard deviation of 21 cycles"), "{a:?} {said}");
    assert_eq!(one(&c, "CLK period std dev <= 9 us").1, Answer::Crossed);
    // One step of the converter is half a sample on these edges, so a limit beside the value is not called.
    assert!(why(&c, "CLK period std dev <= 10.3 us").contains("Too close to the limit to call"));

    let (v, a, said) = one(&c, "CLK period worst cycle <= 1015 us");
    near(v, 1010e-6, 0.1e-6);
    assert!(a == Answer::Held && said.contains("highest of 21 cycles"), "{a:?} {said}");
    assert_eq!(one(&c, "CLK period worst cycle <= 1005 us").1, Answer::Crossed);
    let (v, a, said) = one(&c, "CLK period worst cycle >= 995 us");
    near(v, 990e-6, 0.1e-6);
    assert!(a == Answer::Crossed && said.contains("lowest of 21 cycles"), "{a:?} {said}");

    let (v, a, said) = one(&c, "CLK period mean 0.999..1.001 ms");
    near(v, 999.524e-6, 0.05e-6);
    assert!(a == Answer::Held && said.contains("mean of 21 cycles"), "{a:?} {said}");
    assert_eq!(one(&c, "CLK period mean >= 1 ms").1, Answer::Crossed);
    // The bare word is what it was: one value over all whole periods.
    near(one(&c, "CLK period <= 2 ms").0, 999.524e-6, 0.05e-6);
    // 1 / 990 us is the fastest cycle.
    near(one(&c, "CLK frequency worst cycle <= 1.02 kHz").0, 1010.1, 0.1);
}

/// 500 us high out of 990 us is 50.505 %, out of 1010 us 49.505 %.
#[test]
fn widths_and_duty_are_held_on_every_pulse() {
    let c = clock(&jittery(), |_| 1.);
    let (v, a, said) = one(&c, "CLK positive width 495..505 us");
    near(v, 500e-6, 1e-6);
    assert!(a == Answer::Held && said.contains("22 pulses"), "{a:?} {said}");
    assert_eq!(one(&c, "CLK positive width <= 498 us").1, Answer::Crossed);
    let (v, a, _) = one(&c, "CLK negative width <= 505 us");
    near(v, 510e-6, 1e-6);
    assert_eq!(a, Answer::Crossed);
    // The last pulse ends at 21.79 ms and the capture at 22.5 ms: the low part after it is longer than 515 us already.
    assert!(why(&c, "CLK negative width 485..515 us").contains("is over the limit already"));
    assert_eq!(one(&c, "CLK negative width 485..515 us from 0 ms to 22.2 ms").1, Answer::Held);
    near(one(&c, "CLK duty worst cycle <= 52 %").0, 50.505, 0.1);
    near(one(&c, "CLK duty worst cycle >= 48 %").0, 49.505, 0.1);
}

/// A straight ramp of 40 samples from level to level takes 32 of them from 10 % to 90 %.
#[test]
fn a_fall_is_measured_as_a_rise_is() {
    let c = clock(&jittery(), |_| 1.);
    let (v, a, said) = one(&c, "CLK fall time <= 35 us");
    near(v, 32e-6, 1e-6);
    assert!(a == Answer::Held && said.contains("22 edges"), "{a:?} {said}");
    assert_eq!(one(&c, "CLK fall time <= 30 us").1, Answer::Crossed);
    near(one(&c, "CLK rise time mean <= 40 us").0, 32e-6, 1e-6);
}

/// The ninth pulse goes to 60 % only: over the middle and back.
#[test]
fn a_runt_never_passes() {
    let c = clock(&jittery(), |k| if k == 8 { 0.6 } else { 1. });
    for limit in ["CLK period worst cycle <= 1 s", "CLK period mean <= 1 s", "CLK period std dev <= 1 s", "CLK positive width >= 1 us", "CLK duty worst cycle <= 99 %"] {
        assert!(why(&c, limit).contains("(a runt)"), "{limit}");
    }
}

/// The ninth pulse stalls at 55 % and falls back. Its edge is the slowest one there is, and it is in no list of edges.
#[test]
fn a_stalled_edge_never_passes_as_a_fast_one() {
    let c = clock(&jittery(), |k| if k == 8 { 0.55 } else { 1. });
    for limit in ["CLK rise time <= 35 us", "CLK fall time <= 35 us", "CLK rise time mean <= 40 us", "CLK fall time std dev <= 9 us", "CLK overshoot <= 10 %"] {
        assert!(why(&c, limit).contains("(a runt)"), "{limit}: {}", why(&c, limit));
    }
    // One that is too slow was seen, whatever the others did. And the clock always came back to its low level.
    assert_eq!(one(&c, "CLK rise time <= 30 us").1, Answer::Crossed);
    assert_eq!(one(&c, "CLK undershoot <= 10 %").1, Answer::Held);
    // At 80 % it is a pulse with a width, and it has no rise time from 10 % to 90 %.
    let c = clock(&jittery(), |k| if k == 8 { 0.8 } else { 1. });
    for limit in ["CLK rise time <= 35 us", "CLK fall time <= 35 us", "CLK rise time mean <= 40 us"] {
        assert!(why(&c, limit).contains("does not go all of the way"), "{limit}: {}", why(&c, limit));
    }
    assert_eq!(one(&c, "CLK positive width 400..600 us").1, Answer::Held);
    // The clock without it.
    let c = clock(&jittery(), |_| 1.);
    for limit in ["CLK rise time <= 35 us", "CLK fall time <= 35 us", "CLK rise time mean <= 40 us", "CLK fall time std dev <= 9 us", "CLK overshoot <= 10 %"] {
        assert_eq!(one(&c, limit).1, Answer::Held, "{limit}");
    }
}

/// 40 good pulses with a sample each 1 us, and before and after them the samples that are given, as parts of the 3.2 V. Each good
/// edge has samples at 20, 40, 60 and 80 %, so it takes 4 us from 10 % to 90 %.
fn between(head: &[f64], tail: &[f64]) -> String {
    let good = (0..2000).map(|i| { let at = f64::from(i % 50); ((at - 10.) / 5.).clamp(0., 1.) - ((at - 35.) / 5.).clamp(0., 1.) });
    let all: Vec<f64> = head.iter().copied().chain(good).chain(tail.iter().copied()).collect();
    all.iter().enumerate().fold("Time (s),CLK (V)\n".to_string(), |a, (i, part)| {
        let still = *part == 0. || *part == 1.;
        a + &format!("{:.6},{:.2}\n", i as f64 * 1e-6, 0.04 * ((part * 80.).round() + if still { (i % 3) as f64 - 1. } else { 0. }))
    })
}

/// An edge that was seen from its start to its stall was not cut, however near the start or the end of the capture it is.
#[test]
fn a_first_or_last_edge_that_stalls_is_not_cut_by_the_capture() {
    let (up, down): ([f64; 4], [f64; 4]) = ([0.2, 0.4, 0.6, 0.8], [0.8, 0.6, 0.4, 0.2]);
    // It begins at the low level, and its first pulse goes to 80 % only.
    let stalls: Vec<f64> = [&[0., 0., 0., 0.4][..], &[0.8; 9], &[0.4]].concat();
    for limit in ["CLK rise time <= 10 us", "CLK rise time mean <= 10 us"] {
        let said = why(&between(&stalls, &[]), limit);
        assert!(said.contains("does not go all of the way"), "{limit}: {said}");
        // It begins on the way up, and still goes to 80 % only.
        let said = why(&between(&stalls[3..], &[]).replace("0.000000,1.28", "0.000000,0.64"), limit);
        assert!(said.contains("does not go all of the way"), "{limit}: {said}");
    }
    // A fall from the high level that stops at 20 %, and one at the end that comes from 80 %.
    let falls: Vec<f64> = [&[1., 1., 1., 0.6][..], &[0.2; 9], &[0.6], &[1.; 20], &down].concat();
    let ends: Vec<f64> = [&up[..], &[0.8; 9], &down[1..], &[0.; 3]].concat();
    for c in [between(&falls, &[]), between(&[], &ends)] {
        let said = why(&c, "CLK fall time <= 10 us");
        assert!(said.contains("does not go all of the way"), "{said}");
    }
    // Good edges that the capture does cut: it begins at 40 % or at 20 % of a rise, and ends at 20 % of a fall or 80 % of a rise.
    let begins: Vec<f64> = [&up[..], &[1.; 20], &down].concat();
    for c in [between(&begins[1..], &[]), between(&begins, &[]), between(&[], &begins), between(&[], &up)] {
        for limit in ["CLK rise time <= 10 us", "CLK rise time mean <= 10 us", "CLK fall time <= 10 us"] {
            assert_eq!(one(&c, limit).1, Answer::Held, "{limit}");
        }
    }
}

/// 1 MHz with a sample each 20 ns and ramps of 100 ns, high for 0.5 us: `n` pulses, and then low for the rest of 1 ms.
fn burst(n: i32) -> String {
    (0..50_000).fold("Time (s),CLK (V)\n".to_string(), |a, i| {
        let at = f64::from(i % 50);
        let part = if i / 50 < n { ((at - 10.) / 5. + 0.5).clamp(0., 1.) - ((at - 35.) / 5. + 0.5).clamp(0., 1.) } else { 0. };
        a + &format!("{:.8},{:.2}\n", f64::from(i) * 2e-8, 0.04 * ((part * 80.).round() + if part == 0. || part == 1. { f64::from(i % 3 - 1) } else { 0. }))
    })
}

/// Ten good pulses of a clock that then stops. Every pulse and every edge that is there is good.
#[test]
fn the_widths_and_the_overshoot_of_a_clock_that_stops_never_pass() {
    let c = burst(10);
    for limit in ["CLK positive width 0.48..0.52 us", "CLK positive width mean 0.48..0.52 us", "CLK overshoot <= 10 %", "CLK undershoot <= 10 %"] {
        assert!(why(&c, limit).contains("does not repeat after"), "{limit}: {}", why(&c, limit));
        assert_eq!(one(&burst(1000), limit).1, Answer::Held, "{limit}");
    }
    assert_eq!(one(&c, "CLK positive width <= 0.4 us").1, Answer::Crossed);
    // The part with the clock in it, two pulses that are no clock, and the time of the edges that are there.
    assert_eq!(one(&c, "CLK positive width 0.48..0.52 us from 0 us to 10 us").1, Answer::Held);
    assert_eq!(one(&burst(2), "CLK positive width 0.48..0.52 us").1, Answer::Held);
    assert_eq!(one(&c, "CLK rise time <= 120 ns").1, Answer::Held);
}

/// Twelve pulses, and then 11 ms of nothing. The part before it is measured when the limit names it.
#[test]
fn a_clock_that_stops_never_passes() {
    let c = clock(&jittery()[..12], |_| 1.);
    for limit in ["CLK period worst cycle <= 1 s", "CLK period mean <= 1 s", "CLK frequency worst cycle >= 1 Hz"] {
        assert!(why(&c, limit).contains("does not repeat after"), "{limit}: {}", why(&c, limit));
    }
    let (v, a, said) = one(&c, "CLK period worst cycle <= 1015 us from 0 ms to 11.5 ms");
    near(v, 1010e-6, 0.1e-6);
    assert!(a == Answer::Held && said.contains("of 11 cycles"), "{a:?} {said}");
    // It stays low for 11 ms: more than the limit, though the pulse has no end.
    assert!(why(&c, "CLK negative width <= 1 ms").contains("cut by the end of the capture"));
}

#[test]
fn a_spread_of_a_few_cycles_is_shown_and_not_judged() {
    let c = clock(&jittery()[..6], |_| 1.);
    let b = held(&c, "CLK period std dev <= 1 s from 0 ms to 6 ms");
    let v = &b.verdicts[0];
    assert!(v.value.is_some() && matches!(&v.answer, Answer::NotChecked(w) if w.contains("Only 5 cycles") && w.contains("at least 10")), "{v:?}");
}

/// The step response of (s^2 + 5 s + 5) / (s^4 + 1.65 s^3 + 5 s^2 + 6.5 s + 2), after 20 s at 0. The maker of a well known
/// program for control prints for it a peak of 2.6873, an end value of 2.5 and an overshoot of 7.4915 %.
fn step_response(down: bool) -> String {
    let slope = |x: [f64; 4]| [x[1], x[2], x[3], 1. - 2. * x[0] - 6.5 * x[1] - 5. * x[2] - 1.65 * x[3]];
    let add = |x: [f64; 4], k: [f64; 4], h: f64| [x[0] + h * k[0], x[1] + h * k[1], x[2] + h * k[2], x[3] + h * k[3]];
    let (mut x, h) = ([0f64; 4], 0.01);
    let mut text = "Time (s),CH1 (V)\n".to_string();
    for i in 0..8000 {
        let y = 5. * x[0] + 5. * x[1] + x[2];
        text += &format!("{:.2},{:.6}\n", f64::from(i) * h, if down { 2.5 - y } else { y });
        if i < 2000 {
            continue;
        }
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
fn an_overshoot_is_that_of_the_printed_step_response() {
    let up = step_response(false);
    let (v, a, _) = one(&up, "CH1 overshoot <= 9 %");
    near(v, 7.4915, 0.15);
    assert_eq!(a, Answer::Held);
    assert_eq!(one(&up, "CH1 overshoot <= 6 %").1, Answer::Crossed);
    // It rings on to the end of the file, so its level is known to about 1 %.
    assert!(matches!(one(&up, "CH1 overshoot <= 7.45 %").1, Answer::NotChecked(_)));
    // Turned upside down it is a fall with an undershoot. The first has no fall, so nothing to say of one.
    let down = step_response(true);
    near(one(&down, "CH1 undershoot <= 9 %").0, 7.4915, 0.15);
    near(one(&down, "CH1 fall time <= 5 s").0, 3.8456, 0.02);
    assert!(matches!(one(&up, "CH1 undershoot <= 9 %").1, Answer::NotChecked(_)));
}

/// Volts after the word overshoot are of a rail after its load step, as before. Percent is of an edge.
#[test]
fn the_unit_says_which_overshoot_is_meant() {
    assert_eq!(limits("3V3 overshoot <= 80 mV").unwrap().rails.len(), 1);
    let l = limits("CH1 overshoot <= 10 %\nCH1 overshoot mean <= 5 %").unwrap();
    assert!(l.rails.is_empty() && l.limits.all[0].what == "Overshoot" && l.limits.all[1].what == "Overshoot mean");
}

/// Edges between two samples: the peak after them can lie between two samples too.
#[test]
fn an_edge_without_samples_has_no_overshoot() {
    let c = (0..500).fold("Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:e},{}\n", f64::from(i) * 1e-5, if i % 100 < 50 { 0. } else { 3.3 }));
    assert!(why(&c, "CH1 overshoot <= 10 %").contains("fewer than two samples"));
}

/// Two sines of 2 V and 1 kHz, 12 ms long. The second one comes `late` us after the first, and has a frequency of its own.
fn sines(late: f64, hz: f64) -> String {
    let y = |t: f64, hz: f64| (2. * (std::f64::consts::TAU * t * hz).sin() * 25.).round() / 25.;
    (0..12_000).fold("Time (s),CH1 (V),CH2 (V)\n".to_string(), |a, i| {
        let t = f64::from(i) * 1e-6 - 1e-4;
        a + &format!("{:.6},{:.2},{:.2}\n", f64::from(i) * 1e-6, y(t, 1000.), y(t - late * 1e-6, hz))
    })
}

/// 250 us of a period of 1 ms are 90 degrees.
#[test]
fn a_phase_is_a_part_of_the_cycle() {
    let c = sines(250., 1000.);
    let (v, a, said) = one(&c, "phase from CH1 to CH2 80..100 deg");
    near(v, 90., 0.2);
    assert!(a == Answer::Held && said.contains("cycles"), "{a:?} {said}");
    assert_eq!(one(&c, "phase from CH1 to CH2 95..120 deg").1, Answer::Crossed);
    // The other way round it is -90 degrees, which is 270.
    near(one(&c, "phase from CH2 to CH1 -100..-80 deg").0, -90., 0.2);
    let (v, a, _) = one(&c, "phase from CH2 to CH1 260..280 deg");
    near(v, 270., 0.2);
    assert_eq!(a, Answer::Held);
    near(one(&c, "phase from CH1 to CH2 mean 80..100 deg").0, 90., 0.2);
    let (v, a, said) = one(&c, "phase from CH1 to CH2 std dev <= 10 deg");
    near(v, 0., 0.2);
    assert!(a == Answer::Held && said.contains("standard deviation"), "{a:?} {said}");
}

/// Two clocks of 1 MHz with a sample each 5 ns and ramps of 20 ns, 100 cycles, the second one 0.25 us later. With `spike` it goes
/// up once more in the fifty-first cycle, for 40 ns, 0.80 us after the rise of the first one.
fn two_clocks(spike: bool) -> String {
    let codes = |i: i32, at: f64, up: f64| {
        let edge = |t: f64| ((at - t) / 4. + 0.5).clamp(0., 1.);
        let part = edge(up) - edge(up + 100.) + if spike && up > 20. && i / 200 == 50 { edge(170.) - edge(178.) } else { 0. };
        0.04 * ((part * 80.).round() + if part == 0. || part == 1. { f64::from(i % 3 - 1) } else { 0. })
    };
    (0..20_000).fold("Time (s),CH1 (V),CH2 (V)\n".to_string(), |a, i| {
        let at = f64::from(i % 200);
        a + &format!("{:.9},{:.2},{:.2}\n", f64::from(i) * 5e-9, codes(i, at, 10.), codes(i, at, 60.))
    })
}

/// That is 0.55 us after the rise that belongs to the cycle: beside none that is looked for, and still a second rise.
#[test]
fn a_rise_too_many_leaves_no_phase() {
    for stat in ["", "mean "] {
        let line = format!("phase from CH1 to CH2 {stat}85..95 deg");
        let (v, a, _) = one(&two_clocks(false), &line);
        near(v, 90., 0.5);
        assert_eq!(a, Answer::Held);
        assert!(why(&two_clocks(true), &line).contains("a rise too many"), "{}", why(&two_clocks(true), &line));
    }
    // The other way round it is in the channel that the cycles are counted from.
    assert!(why(&two_clocks(true), "phase from CH2 to CH1 -95..-85 deg").contains("a rise too many"));
}

#[test]
fn a_phase_that_is_none_never_passes() {
    // 180 degrees read as 180 and -180 in turn would have a mean of 0.
    assert_ne!(one(&sines(500., 1000.), "phase from CH1 to CH2 mean -20..20 deg").1, Answer::Held);
    assert!(why(&sines(0., 1200.), "phase from CH1 to CH2 -20..20 deg").contains("same frequency"));
    assert!(why(&sines(0., 1000.), "phase from CH3 to CH2 -20..20 deg").contains("has no CH3"));
    // 1 % faster: the phase goes on and on.
    assert_ne!(one(&sines(0., 1010.), "phase from CH1 to CH2 -20..20 deg").1, Answer::Held);
    for bad in ["phase from CH1 to CH2 <= 5 deg", "phase from CH1 to CH2 0..360 deg", "phase from CH1 to CH2 80..100", "phase from CH1 80..100 deg", "phase from CH1 to CH2 1..2 V"] {
        assert!(limits(bad).is_err(), "{bad}");
    }
}

/// Two copies of one clock, 40 us apart: at half of the way each, whatever the volts are.
#[test]
fn a_delay_can_be_taken_at_a_part_of_the_way() {
    let all = jittery();
    let c = (0..LONG).fold("Time (s),CH1 (V),CH2 (V)\n".to_string(), |a, i| a + &format!("{:.6},{:.2},{:.2}\n", f64::from(i) * 1e-6, pulses(&all, i, |_| 1.), 0.5 * pulses(&all, i - 40, |_| 1.)));
    let line = |limit: &str| format!("time from CH1 rising through 50 % to CH2 rising through 50 % {limit}");
    let (v, a, _) = one(&c, &line("<= 45 us"));
    near(v, 40e-6, 1.5e-6);
    assert_eq!(a, Answer::Held);
    assert_eq!(one(&c, &line("<= 35 us")).1, Answer::Crossed);
    assert!(limits(&line("<= 35 us").replace("50 %", "99 %")).is_err());
    // A sine stays at no level, so there is no way to take a part of.
    assert!(why(&sines(250., 1000.), &line("<= 1 ms")).contains("where it stays"));
}

/// The count, the mean and the rest stand in the workbook and in the JSON, and a runt has none.
#[test]
fn the_cycles_are_in_the_workbook_and_the_json() {
    let b = held(&clock(&jittery(), |_| 1.), "CLK period mean <= 2 ms");
    let j = bench_out::json(&b);
    let p = &j["channels"][0]["cycles"]["period"];
    assert_eq!(p["count"], 21, "{p}");
    near(p["standard_deviation"].as_f64(), 10.235e-6, 0.02e-6);
    assert!(bench_out::cycle_table(&b).rows.len() >= 7);
    assert!(bench_out::facts(&b, 0).iter().any(|f| f.0 == "Positive width" && f.1.contains("mean of 22")));
    let b = held(&clock(&jittery(), |k| if k == 8 { 0.6 } else { 1. }), "CLK period mean <= 2 ms");
    assert!(bench_out::json(&b)["channels"][0]["cycles"]["period"].is_null());
}

/// The example that ships with the app: only the second clock goes too far over its level. Its periods were worked out by a
/// second program too: 99.26 ns to 100.79 ns, with a standard deviation of 0.570 ns.
#[test]
fn the_example_says_what_its_readme_says() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/clock-mask");
    let b = bench(&folder, limits(&voltage::bench::read_limits(&folder).unwrap()).unwrap()).unwrap();
    let answers: Vec<(&str, &str)> = b.verdicts.iter().map(|v| (b.limits.all[v.limit].text.as_str(), v.answer.word())).collect();
    for (text, word) in &answers {
        assert_eq!(*word, if text.starts_with("CLK90 overshoot") { "FAIL" } else { "PASS" }, "{:?}", b.verdicts);
    }
    assert_eq!((answers.len(), b.exit()), (7, 3));
    let dev = b.verdicts.iter().find(|v| b.limits.all[v.limit].text.contains("std dev")).unwrap();
    near(dev.value, 0.5705e-9, 0.005e-9);
}
