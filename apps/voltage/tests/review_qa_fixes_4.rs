//! Independent re-check of voltage/qa-fixes-4 (no diode scale, input outside the range, dead time that must rest).
//! A red test here is a break that is still open.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use quarter_report::limits::Answer;
use voltage::converter::{converter, Found};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-rv-qa4-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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

struct Rng(u64);
impl Rng {
    /// Roughly +-s (sum of four uniforms, so it has tails).
    fn next(&mut self, s: f64) -> f64 {
        let mut a = 0.;
        for _ in 0..4 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            a += ((self.0 >> 33) as f64 / (1u64 << 31) as f64) - 0.5;
        }
        a * s * 1.5
    }
}

#[derive(Clone, Copy, Debug)]
enum P {
    /// Rests this far below zero for the 40 ns before the rise.
    Diode(f64),
    /// Dead time of this many ns, resting 0.7 V down.
    Dead(f64),
    /// No dead time.
    Overlap,
    /// A half sine of this depth and 24 ns that ends where the rise begins.
    Spike(f64),
    /// Overlap with a half sine of this depth and this many ns.
    Dip(f64, f64),
    /// A diode drop that droops from the first depth to the second.
    Droop(f64, f64),
}

struct W {
    hi: f64,
    step: f64,
    noise: f64,
    periods: Vec<P>,
    vin: Box<dyn Fn(f64) -> f64>,
}

fn capture(w: &W) -> String {
    let mut s = "Time (s),SW (V),VIN (V)\n".to_string();
    let mut r = Rng(7);
    let n = (w.periods.len() as f64 * 1000. / w.step) as usize;
    for i in 0..n {
        let t = i as f64 * w.step;
        let k = (t / 1000.) as usize;
        let n = (t + 1e-6) % 1000.;
        let p = w.periods[k];
        let mut y = match n {
            n if n < 200. => 0.,
            n if n < 204. => w.hi * (n - 200.) / 4.,
            n if n < 800. => w.hi,
            n if n < 804. => w.hi - w.hi / 4. * (n - 800.),
            _ => 0.,
        };
        if n >= 204. && n < 800. {
            y += 0.01 * w.hi * (n / 7.).sin() * (-(n - 204.) / 150.).exp();
        }
        let low = y == 0. || (n >= 200. && n < 204.) || n >= 800.;
        match p {
            P::Diode(d) if n >= 160. && n < 200. => y = -d,
            P::Dead(l) if n >= 200. - l && n < 200. => y = -0.7,
            P::Spike(d) if n >= 176. && n < 200. => y = -d * (std::f64::consts::PI * (n - 176.) / 24.).sin(),
            P::Dip(d, len) if n >= 200. - len && n < 200. => y = -d * (std::f64::consts::PI * (n - 200. + len) / len).sin(),
            P::Droop(a, b) if n >= 160. && n < 200. => y = -(a + (b - a) * (n - 160.) / 40.),
            _ => {}
        }
        if low && !(n >= 200. && n < 804.) {
            y += r.next(w.noise.max(0.004));
        }
        s += &format!("{:e},{y:.6},{:.6}\n", t * 1e-9, (w.vin)(t));
    }
    s
}

/// Not Held, and when Not checked, for the reason of the rule under test and not for some other (a resolution, no edges).
fn refused(f: &Found, words: &[&str]) -> bool {
    match &f.answer {
        Answer::Held => false,
        Answer::Crossed => true,
        Answer::NotChecked(w) => words.iter().any(|x| w.contains(x)),
    }
}

fn flat(v: f64) -> Box<dyn Fn(f64) -> f64> {
    Box::new(move |_| v)
}

fn run(spec: &str, w: &W, what: &str) -> Found {
    let c = converter(&Folder::new(&[("converter.txt", spec), ("s.csv", &capture(w))]).0).unwrap();
    c.found[c.spec.wants.iter().position(|x| x.text.starts_with(what)).unwrap()].clone()
}

fn steady(hi: f64, vin: f64) -> W {
    W { hi, step: 0.5, noise: 0., periods: vec![P::Diode(0.); 10], vin: flat(vin) }
}

const WIDE: &str = "vin 4.5..60 V nominal 24 V\nvout 5 V ±2 %\nrated 4 A\n";

/// A probe of x0.1 with a believable `vin 24 V` given: the node reads 2.4 V, a tenth of the real 24 V, and the rating is 20 V
/// (the real node crosses it). It must never be Held.
#[test]
fn x01_probe_with_a_believable_vin_given_is_not_held() {
    let spec = format!("{WIDE}switch rating 20 V\nfile switch s.csv node SW vin 24 V\n");
    let f = run(&spec, &steady(2.4, 24.), "switch rating");
    assert!(refused(&f, &["Probe scale", "outside the specified range", "Give the input"]), "{f:?}");
}

/// The same sweep over input, output and topology: the real node always crosses the rating, the probe is a tenth, the vin is
/// the true one. Nothing may be Held.
#[test]
fn x01_probe_sweep_never_held() {
    let mut bad = vec![];
    for vin in [5., 12., 24., 36., 48., 60.] {
        for vout in [1.8, 3.3, 5., 12., 24., 48.] {
            for (what, real) in [("buck", vin), ("boost", vout + 0.7), ("sepic", vin + vout), ("flyback", vin + 3. * vout), ("fwd", 2. * vin)] {
                let spec = format!("vin 4.5..60 V nominal 24 V\nvout {vout} V ±2 %\nrated 4 A\nswitch rating {} V\nfile switch s.csv node SW vin {vin} V\n", real * 0.9);
                let f = run(&spec, &steady(real / 10., vin), "switch rating");
                if !refused(&f, &["Probe scale", "outside the specified range", "Give the input"]) {
                    bad.push(format!("{what} vin {vin} vout {vout} real {real}: {f:?}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} held: {bad:#?}", bad.len());
}

/// Same, ten times too high (a 1:1 probe on a channel set to 10:1) with a rating the real node does not cross: must not FAIL.
#[test]
fn x10_probe_sweep_never_crossed() {
    let mut bad = vec![];
    for vin in [5., 12., 24., 48., 60.] {
        for vout in [3.3, 5., 12.] {
            for (what, real) in [("buck", vin), ("sepic", vin + vout)] {
                let spec = format!("vin 4.5..60 V nominal 24 V\nvout {vout} V ±2 %\nrated 4 A\nswitch rating {} V\nfile switch s.csv node SW vin {vin} V\n", real * 1.2);
                let f = run(&spec, &steady(real * 10., vin), "switch rating");
                if f.answer == Answer::Crossed {
                    bad.push(format!("{what} vin {vin} vout {vout} real {real}: {f:?}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} crossed: {bad:#?}", bad.len());
}

/// A range only, no vin: Not checked, with the reason that names the input.
#[test]
fn range_only_is_not_checked_with_the_reason() {
    let spec = format!("{WIDE}switch rating 70 V\nfile switch s.csv node SW\n");
    let f = run(&spec, &steady(24., 24.), "switch rating");
    match &f.answer {
        Answer::NotChecked(why) => assert!(why.contains("input voltage"), "{why}"),
        a => panic!("{a:?} {f:?}"),
    }
}

/// A diode drop of a plausible size does not stand in for the input any more.
#[test]
fn a_diode_drop_does_not_stand_in_for_the_input() {
    let spec = format!("{WIDE}switch rating 20 V\nfile switch s.csv node SW\n");
    let mut w = steady(2.4, 24.);
    w.periods = vec![P::Diode(0.7); 10];
    let f = run(&spec, &w, "switch rating");
    assert!(refused(&f, &["Probe scale", "outside the specified range", "Give the input"]), "{f:?}");
}

/// A vin exactly at either edge of the believed range is believed (15 % outside the specified range); just over is not.
#[test]
fn vin_at_the_edge_of_the_range() {
    let head = "vin 10..30 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\nswitch rating 60 V\n";
    let mut bad = vec![];
    for (vin, believed) in [(34.5_f64, true), (8.5, true), (34.51, false), (8.49, false), (30., true), (10., true)] {
        let spec = format!("{head}file switch s.csv node SW vin {vin} V\n");
        let f = run(&spec, &steady(vin.min(34.5), vin), "switch rating");
        let out = matches!(&f.answer, Answer::NotChecked(w) if w.contains("outside the specified range"));
        if out == believed {
            bad.push(format!("vin {vin}: believed {believed}, got {f:?}"));
        }
    }
    // The same through the input channel, whose mean is a hair under or over the edge by rounding of the file.
    for (vin, believed) in [(34.5_f64, true), (8.5, true), (34.6, false), (8.4, false)] {
        let spec = format!("{head}file switch s.csv node SW input VIN\n");
        let f = run(&spec, &steady(vin.min(34.5), vin), "switch rating");
        let out = matches!(&f.answer, Answer::NotChecked(w) if w.contains("outside the specified range"));
        if out == believed {
            bad.push(format!("channel {vin}: believed {believed}, got {f:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// An input channel with ringing and a droop: its mean is 24 V, and a real node of 24 V is judged, not refused.
#[test]
fn a_ringing_input_channel_is_judged_by_its_mean() {
    let spec = format!("{WIDE}switch rating 70 V\nfile switch s.csv node SW probe x10 input VIN probe x10\n");
    let mut w = steady(24., 0.);
    w.vin = Box::new(|t| 24. + 6. * (-t / 3000.).exp() * (t / 40.).sin());
    let f = run(&spec, &w, "switch rating");
    assert_eq!(f.answer, Answer::Held, "{f:?}");
}

/// The same channel with ringing, both read through x0.1: 2.4 V and a ringing of 0.6 V. Not Held for a rating of 20 V.
#[test]
fn a_ringing_input_channel_at_a_tenth_is_not_believed() {
    let spec = format!("{WIDE}switch rating 20 V\nfile switch s.csv node SW input VIN\n");
    let mut w = steady(2.4, 0.);
    w.vin = Box::new(|t| 2.4 + 0.6 * (-t / 3000.).exp() * (t / 40.).sin());
    let f = run(&spec, &w, "switch rating");
    assert!(refused(&f, &["Probe scale", "outside the specified range", "Give the input"]), "{f:?}");
}

/// Real input 40..60 V on a range of 4.5..60 V, both channels read a tenth: the VIN channel says 4..6 V, which is inside the
/// range, and the node is a buck at that input. The real node (60 V + ringing) crosses a rating of 50 V. A false PASS if Held.
#[test]
fn both_channels_at_a_tenth_with_the_input_still_inside_a_wide_range() {
    let spec = format!("{WIDE}switch rating 50 V\nfile switch s.csv node SW input VIN\n");
    let f = run(&spec, &steady(6., 6.), "switch rating");
    assert!(refused(&f, &["Probe scale", "outside the specified range", "Give the input"]), "{f:?}");
}

const DEAD: &str = "vin 10..14 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\ndead time 10..60 ns\nfile switch s.csv node SW\n";

fn w(step: f64, noise: f64, periods: Vec<P>) -> W {
    W { hi: 12., step, noise, periods, vin: flat(12.) }
}

/// A slow sample rate (5 ns): the dead time of 12 ns has two samples below the line. Real ones must not be Crossed, an
/// overlap in one period must not be Held.
#[test]
fn slow_rate_dead_time_and_one_overlap() {
    let mut bad = vec![];
    for step in [2., 4., 5., 6., 8.] {
        let mut p = vec![P::Dead(14.); 10];
        let f = run(DEAD, &w(step, 0., p.clone()), "dead time");
        if f.answer == Answer::Crossed {
            bad.push(format!("step {step} real dead time called crossed: {f:?}"));
        }
        p[3] = P::Overlap;
        let f = run(DEAD, &w(step, 0., p), "dead time");
        if f.answer == Answer::Held {
            bad.push(format!("step {step} overlap held: {f:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// At a slow rate, a spike of 20 ns in a converter with no dead time at all: two or three samples. Not Held.
#[test]
fn slow_rate_spike_is_not_a_dead_time() {
    let mut bad = vec![];
    for step in [4., 5., 8., 10.] {
        let mut p = vec![P::Overlap; 10];
        p[2] = P::Dip(0.6, 24.);
        p[5] = P::Dip(0.6, 24.);
        let f = run(DEAD, &w(step, 0., p), "dead time");
        if f.answer == Answer::Held {
            bad.push(format!("step {step}: {f:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A real overlap with noise, the other periods with a real diode of 0.7 V: every noise level and every ring depth, one
/// period an overlap that rings. Not Held.
#[test]
fn an_overlap_that_rings_with_noise_is_not_held() {
    let mut bad = vec![];
    for noise in [0.05, 0.1, 0.2, 0.28] {
        for depth in [0.3, 0.4, 0.6, 0.9, 1.5] {
            for len in [10., 24., 60.] {
                let mut p = vec![P::Dead(40.); 10];
                p[2] = P::Dip(depth, len);
                let f = run(DEAD, &w(0.5, noise, p), "dead time");
                if f.answer == Answer::Held {
                    bad.push(format!("noise {noise} ring {depth} V {len} ns: {f:?}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} held: {bad:#?}", bad.len());
}

/// The same with a plain overlap: the node rests at the low level up to the rise.
#[test]
fn a_plain_overlap_with_noise_is_not_held() {
    let mut bad = vec![];
    for noise in [0., 0.05, 0.1, 0.2, 0.28] {
        let mut p = vec![P::Dead(40.); 10];
        p[2] = P::Overlap;
        let f = run(DEAD, &w(0.5, noise, p), "dead time");
        if f.answer == Answer::Held {
            bad.push(format!("noise {noise}: {f:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A spike with noise and no diode anywhere: the room for noise (twice it) must not make a half sine count as resting.
#[test]
fn a_spike_with_noise_is_not_held() {
    let mut bad = vec![];
    for noise in [0.02, 0.05, 0.1, 0.2] {
        for depth in [0.4, 0.6, 1.0] {
            let f = run(DEAD, &w(0.5, noise, vec![P::Spike(depth); 10]), "dead time");
            if f.answer == Answer::Held {
                bad.push(format!("noise {noise} depth {depth}: {f:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A real dead time that is not perfectly flat: the diode drops 0.8 to 0.6 V over the 40 ns, and with noise. It is a real
/// dead time of 40 ns inside 10..60 ns: PASS is right, Not checked is a loss, FAIL is wrong (only FAIL is asserted).
#[test]
fn a_real_drooping_dead_time_is_still_judged() {
    let mut bad = vec![];
    for noise in [0., 0.05, 0.1] {
        for (a, b) in [(0.7, 0.7), (0.8, 0.6), (0.9, 0.5), (1.0, 0.6)] {
            let f = run(DEAD, &w(0.5, noise, vec![P::Droop(a, b); 10]), "dead time");
            if f.answer == Answer::Crossed {
                bad.push(format!("noise {noise} droop {a}->{b}: {f:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Exit codes and --json: every Not checked of the new rules exits 5, with the word in the JSON; a FAIL is 3.
#[test]
fn exit_codes_and_json() {
    let cases: Vec<(&str, String, W, i32)> = vec![
        ("range only", format!("{WIDE}switch rating 70 V\nfile switch s.csv node SW\n"), steady(24., 24.), 5),
        ("vin outside", format!("{WIDE}switch rating 70 V\nfile switch s.csv node SW vin 2.4 V\n"), steady(2.4, 2.4), 5),
        ("tenth", format!("{WIDE}switch rating 70 V\nfile switch s.csv node SW vin 24 V\n"), steady(2.4, 24.), 5),
        ("spike", DEAD.to_string(), w(0.5, 0., vec![P::Spike(0.6); 10]), 5),
        ("real fail", format!("{WIDE}switch rating 20 V\nfile switch s.csv node SW probe x10 vin 24 V\n"), steady(24., 24.), 3),
    ];
    let mut bad = vec![];
    for (n, spec, wv, want) in cases {
        let f = Folder::new(&[("converter.txt", &spec), ("s.csv", &capture(&wv))]);
        let code = voltage::converter::cli([f.0.to_string_lossy().into_owned(), "--json".into()].into_iter());
        if code != want {
            bad.push(format!("{n}: exit {code}, wanted {want}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
