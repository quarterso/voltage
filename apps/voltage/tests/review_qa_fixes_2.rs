//! A second independent re-check, of voltage/qa-fixes-2 (probe scale, dead time, inrush, link spare). A red test is a break
//! that is still open.

use std::f64::consts::PI;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use quarter_report::limits::Answer;
use voltage::calc::cli::cli;
use voltage::converter::{converter, Converter, Found};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-review-qa2-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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


const HEAD: &str = "vin 10..14 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\n";

fn rating(vin: &str, vout: &str, hi: f64, scale: f64, ring: f64) -> Found {
    let nom = vin.split("..").next().unwrap();
    let spec = format!("vin {vin} V nominal {nom} V\nvout {vout} V ±2 %\nrated 4 A\nswitch rating 2000 V\nfile switch s.csv node SW probe x10\n");
    let y = node(hi, ring, 40., 4., 99);
    one(&bench(&spec, ("s.csv", &wave(10_000, 0.5e-9, &[("SW (V)", &|t| y(t) * scale)]))), "switch rating").clone()
}

fn held(f: &Found) -> bool {
    f.answer == Answer::Held
}

// ---------------------------------------------------------------- 3. probe scale: the ten to one hole

#[test]
fn hole_buck_5_to_60_in_3v3_out_probe_x10_at_the_top_of_the_range_is_not_judged() {
    let f = rating("5..60", "3.3", 60., 0.1, 0.3);
    assert!(!held(&f), "60 V node read as 6 V is Held: {f:?}");
}

#[test]
fn hole_buck_5_to_60_in_12v_out_probe_x10_at_the_top_of_the_range_is_not_judged() {
    let f = rating("5..60", "12", 60., 0.1, 0.3);
    assert!(!held(&f), "60 V node read as 6 V is Held: {f:?}");
}

#[test]
fn hole_telecom_9_to_36_in_5v_out_probe_x10_at_36v_is_not_judged() {
    let f = rating("9..36", "5", 36., 0.1, 0.3);
    assert!(!held(&f), "36 V node read as 3.6 V is Held: {f:?}");
}

#[test]
fn hole_18_to_36_in_5v_out_probe_x10_at_36v_is_not_judged() {
    let f = rating("18..36", "5", 36., 0.1, 0.3);
    assert!(!held(&f), "36 V node read as 3.6 V is Held: {f:?}");
}

#[test]
fn real_nodes_are_judged_not_refused() {
    // (vin, vout, node high): buck at both ends, boost, SEPIC (vin+vout), inverting buck-boost (vin+|vout|), flyback 3x, push-pull 2x.
    // The input of each capture is stated on the file switch line: the node is judged only at a known input.
    let cases = [
        ("5..60", "3.3", 5., 5., "buck at the bottom"),
        ("5..60", "3.3", 60., 60., "buck at the top"),
        ("3..4.2", "12", 12.7, 4.2, "boost"),
        ("3..4.2", "12", 16.2, 4.2, "sepic at 4.2"),
        ("10..14", "5", 19., 14., "inverting buck-boost"),
        ("10..14", "5", 42., 14., "flyback at 3x"),
        ("10..14", "5", 28., 14., "push-pull 2x"),
        ("36..75", "12", 225., 75., "flyback telecom 3x"),
        ("120..375", "12", 700., 375., "offline flyback with clamp"),
        ("3..15", "12", 15., 15., "four switch buck-boost at input"),
        ("1..3", "5", 5.7, 3., "low boost"),
        ("4.5..5.5", "0.9", 5.5, 5.5, "core rail buck"),
    ];
    let bad: Vec<String> = cases.iter().filter_map(|(i, o, h, at, w)| {
        let nom = i.split("..").next().unwrap();
        let spec = format!("vin {i} V nominal {nom} V\nvout {o} V ±2 %\nrated 4 A\nswitch rating 2000 V\nfile switch s.csv node SW probe x10 vin {at} V\n");
        let y = node(*h, 3., 40., 4., 99);
        let f = one(&bench(&spec, ("s.csv", &wave(10_000, 0.5e-9, &[("SW (V)", &y)]))), "switch rating").clone();
        (!held(&f)).then(|| format!("{w} vin {i} (at {at}) vout {o} high {h}: {f:?}"))
    }).collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_node_with_ringing_far_above_its_settled_high_is_judged_on_the_peak_not_refused() {
    // 12 V buck, 10 V of ringing on top: the peak is 22 V, the settled high 12 V.
    let f = rating("10..14", "5", 12., 1., 10.);
    assert!(matches!(f.answer, Answer::Held | Answer::Crossed), "{f:?}");
}

#[test]
fn a_boost_in_a_wide_range_with_a_ten_times_probe_is_not_judged() {
    // 5..24 V in, 48 V out boost read at 1:1 on a 10:1 channel: 480 V.
    let f = rating("5..24", "48", 48., 10., 0.3);
    assert!(matches!(f.answer, Answer::NotChecked(_)), "{f:?}");
}

// ---------------------------------------------------------------- 4. dead time

fn noise(i: f64, amp: f64) -> f64 {
    // A deterministic jitter in [-amp, amp].
    let h = ((i * 12.9898).sin() * 43758.5453).fract();
    (h - h.floor() - 0.5) * 2. * amp
}

fn dead(spec_line: &str, n: usize, dt: f64, y: &dyn Fn(f64) -> f64) -> Found {
    let spec = format!("{HEAD}{spec_line}\nfile switch s.csv node SW\n");
    one(&bench(&spec, ("s.csv", &wave(n, dt, &[("SW (V)", y)]))), "dead time").clone()
}

const LINE: &str = "dead time 10..60 ns";

/// From the node alone a dead time is an estimate: shown, inside the limits, and not judged.
fn estimate(f: &Found) -> bool {
    matches!(&f.answer, Answer::NotChecked(w) if w.contains("add the gate channels")) && f.value.is_some_and(|v| (10e-9..=60e-9).contains(&v))
}

#[test]
fn dead_time_of_40_ns_at_10_ns_samples_is_not_failed_and_a_missing_one_is_not_held() {
    let good = dead(LINE, 10_000, 0.5e-9, &node(12., 0.3, 40., 4., 99));
    // 1 ns samples are fine; the slow one is below.
    assert!(estimate(&good), "{good:?}");
    let slow = dead(LINE, 2_000, 5.3e-9, &node(12., 0.3, 40., 4., 99));
    assert!(!matches!(slow.answer, Answer::Crossed), "slow, good converter FAILED: {slow:?}");
    let slow_none = dead(LINE, 2_000, 5.3e-9, &node(12., 0.3, 0., 4., 99));
    assert!(!held(&slow_none), "slow, overlap Held: {slow_none:?}");
    let slow_one = dead(LINE, 2_000, 5.3e-9, &node(12., 0.3, 40., 4., 1));
    assert!(!held(&slow_one), "slow, one overlap period Held: {slow_one:?}");
}

#[test]
fn dead_time_with_a_noisy_low_level_is_still_seen_and_an_overlap_is_still_found() {
    for amp in [0.05, 0.1, 0.15, 0.25] {
        let y = node(12., 0., 40., 4., 99);
        let good = dead(LINE, 10_000, 0.5e-9, &|t| y(t) + noise(t * 1e10, amp));
        assert!(!matches!(good.answer, Answer::Crossed), "noise {amp}: good converter FAILED: {good:?}");
        let y = node(12., 0., 40., 4., 3);
        let bad = dead(LINE, 10_000, 0.5e-9, &|t| y(t) + noise(t * 1e10, amp));
        assert!(!held(&bad), "noise {amp}: overlap in period 3 Held: {bad:?}");
        let y = node(12., 0., 0., 4., 99);
        let none = dead(LINE, 10_000, 0.5e-9, &|t| y(t) + noise(t * 1e10, amp));
        assert!(!held(&none), "noise {amp}: overlap everywhere Held: {none:?}");
    }
}

#[test]
fn dead_time_with_ringing_after_the_fall_is_still_seen_and_an_overlap_is_still_found() {
    // The falling edge rings about 0 V for 40 ns (lower switch turning on), 100 MHz, amplitude 2 V decaying.
    let ringing = |base: &dyn Fn(f64) -> f64, t: f64| {
        let n = (t * 1e9 + 1e-3) % 1000.;
        let m = n - 804.;
        base(t) + if (0. ..80.).contains(&m) { 2. * (-m / 15.).exp() * (2. * PI * 0.1 * m).sin() } else { 0. }
    };
    let y = node(12., 0., 40., 4., 99);
    let good = dead(LINE, 10_000, 0.5e-9, &|t| ringing(&y, t));
    assert!(estimate(&good), "ringing, good: {good:?}");
    let y = node(12., 0., 0., 4., 99);
    let none = dead(LINE, 10_000, 0.5e-9, &|t| ringing(&y, t));
    assert!(!held(&none), "ringing, overlap Held: {none:?}");
    let y = node(12., 0., 40., 4., 2);
    let one_bad = dead(LINE, 10_000, 0.5e-9, &|t| ringing(&y, t));
    assert!(!held(&one_bad), "ringing, overlap in one period Held: {one_bad:?}");
}

#[test]
fn dead_time_with_a_slow_rising_edge_and_a_real_overlap_is_not_held() {
    // Rise over 100 ns; period 1 us; low rests 200 ns. Overlap in one period only, sample 0.5 ns.
    for edge in [50., 100., 150.] {
        let y = node(12., 0., 40., edge, 2);
        let f = dead(LINE, 10_000, 0.5e-9, &y);
        assert!(!held(&f), "edge {edge} ns, overlap in period 2 Held: {f:?}");
        let y = node(12., 0., 40., edge, 99);
        let f = dead(LINE, 10_000, 0.5e-9, &y);
        assert!(!matches!(f.answer, Answer::Crossed), "edge {edge} ns, good converter FAILED: {f:?}");
    }
}

#[test]
fn dead_time_with_a_short_rest_at_the_low_level_before_a_slow_edge_is_an_overlap() {
    // A node low for only 30 ns (a high duty) with a 100 ns rise and no dead time: rest 30 ns < edge 50 ns to half way.
    let y = |t: f64| {
        let n = (t * 1e9 + 1e-3) % 1000.;
        match n {
            n if n < 30. => 0.,
            n if n < 130. => 12. * (n - 30.) / 100.,
            n if n < 960. => 12.,
            n if n < 964. => 12. - 3. * (n - 960.),
            _ => 0.,
        }
    };
    let f = dead(LINE, 10_000, 0.5e-9, &y);
    assert!(!held(&f), "overlap with a short rest Held: {f:?}");
}

// ---------------------------------------------------------------- 5. inrush

fn start(limit: f64, volts: &dyn Fn(f64) -> f64, amps: &dyn Fn(f64) -> f64) -> Found {
    let text = wave(2000, 5e-6, &[("VOUT (V)", volts), ("I(VIN) (A)", amps)]);
    let c = bench(&format!("{HEAD}inrush <= {limit} A\nfile start s.csv output VOUT input I(VIN)\n"), ("s.csv", &text));
    one(&c, "inrush").clone()
}

#[test]
fn inrush_a_soft_start_ramp_from_the_first_sample_is_judged() {
    let volts = |t: f64| (t / 8e-3).min(1.) * 5.;
    // From 0 A at sample 0, up to 3 A at 6 ms, then settles to 1 A.
    let amps = |t: f64| if t < 6e-3 { 3. * t / 6e-3 } else { 1. + 2. * (-(t - 6e-3) / 1e-3).exp() };
    let f = start(4., &volts, &amps);
    assert_eq!(f.answer, Answer::Held, "{f:?}");
    let f = start(2.5, &volts, &amps);
    assert_eq!(f.answer, Answer::Crossed, "{f:?}");
}

#[test]
fn inrush_a_capture_that_is_all_decay_is_not_held() {
    let volts = |t: f64| (t / 4e-3).min(1.) * 5.;
    for k in [0., 1., 5., 20.] {
        let amps = |t: f64| 2.9 * (-(t + k * 5e-6) / 500e-6).exp() + 0.5;
        let f = start(3.1, &volts, &amps);
        assert!(!held(&f), "decay starting {k} samples late is Held: {f:?}");
    }
}

#[test]
fn inrush_a_capture_of_nothing_but_noise_on_the_current_is_not_held() {
    let volts = |t: f64| (t / 4e-3).min(1.) * 5.;
    let amps = |t: f64| noise(t * 2e5, 0.02);
    let f = start(3.1, &volts, &amps);
    assert!(!held(&f), "noise only, Held: {f:?}");
}

#[test]
fn inrush_a_noisy_ramp_from_zero_is_judged() {
    let volts = |t: f64| (t / 8e-3).min(1.) * 5.;
    let amps = |t: f64| (if t < 6e-3 { 3. * t / 6e-3 } else { 1. }) + noise(t * 2e5, 0.1);
    let f = start(4., &volts, &amps);
    assert_eq!(f.answer, Answer::Held, "{f:?}");
}

// ---------------------------------------------------------------- 7. link spare

fn link_at(sender: f64, json: bool) -> (String, i32) {
    let mut a = vec!["budget", "frequency=2.44GHz", "distance=100km", "gain=0", "other-losses=3", "noise-figure=6", "bandwidth=1MHz", "signal=10"];
    let s = format!("sender={sender:.17e}");
    a.push(&s);
    if json {
        a.push("--json");
    }
    cli(&a.iter().map(|s| (*s).to_string()).collect::<Vec<_>>())
}

fn spare_of(sender: f64) -> f64 {
    let j: serde_json::Value = serde_json::from_str(&link_at(sender, true).0).unwrap();
    j["outputs"].as_array().unwrap().iter().find(|o| o["key"] == "to-spare").unwrap()["value"].as_f64().unwrap()
}

fn zero_sender() -> f64 {
    let (mut lo, mut hi) = (10., 80.);
    for _ in 0..200 {
        let mid = (lo + hi) / 2.;
        if spare_of(mid) < 0. { lo = mid } else { hi = mid }
    }
    hi
}

#[test]
fn a_real_small_miss_of_the_link_fails_in_text_json_and_exit_code() {
    let z = zero_sender();
    for miss in [0.01, 1e-3, 1e-5, 1e-7, 1e-9] {
        let s = z - miss;
        let (text, code) = link_at(s, false);
        let (json, jcode) = link_at(s, true);
        assert_eq!(code, 3, "miss {miss} dB, text exit: {text}");
        assert_eq!(jcode, 3, "miss {miss} dB, json exit: {json}");
        assert!(json.contains("\"verdict\": \"FAIL\""), "miss {miss} dB: {json}");
        assert!(text.contains("does not reach"), "miss {miss} dB: {text}");
    }
    let (_, code) = link_at(z + 1e-3, false);
    assert_eq!(code, 0);
}
