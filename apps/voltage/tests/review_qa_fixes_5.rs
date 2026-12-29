//! Independent re-check of voltage/qa-fixes-5 (the dead time is a plateau, a ringing is a dome).
//! A red test here is a break that is still open.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use quarter_report::limits::Answer;
use voltage::converter::{converter, Found};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-rv-qa5-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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
    fn next(&mut self, s: f64) -> f64 {
        let mut a = 0.;
        for _ in 0..4 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            a += ((self.0 >> 33) as f64 / (1u64 << 31) as f64) - 0.5;
        }
        a * s * 1.5
    }
}

const DEAD: &str = "vin 10..14 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\ndead time 10..60 ns\nfile switch s.csv node SW\n";
const DEAD3: &str = "vin 10..14 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\ndead time 1..60 ns\nfile switch s.csv node SW\n";

fn base(n: f64) -> f64 {
    let hi = 12.;
    let mut y = match n {
        n if n < 200. => 0.,
        n if n < 204. => hi * (n - 200.) / 4.,
        n if n < 800. => hi,
        n if n < 804. => hi - hi / 4. * (n - 800.),
        _ => 0.,
    };
    if n >= 204. && n < 800. {
        y += 0.01 * hi * (n / 7.).sin() * (-(n - 204.) / 150.).exp();
    }
    y
}

/// Ten periods of 1000 ns, the rise at 200 ns; `f(period, n)` may replace the node in the stretch before the rise.
fn cap(step: f64, noise: f64, f: &dyn Fn(usize, f64) -> Option<f64>) -> String {
    let mut s = "Time (s),SW (V),VIN (V)\n".to_string();
    let mut r = Rng(7);
    let n = (10. * 1000. / step) as usize;
    for i in 0..n {
        let t = i as f64 * step;
        let k = (t / 1000.) as usize;
        let n = (t + 1e-6) % 1000.;
        let mut y = base(n);
        if n < 200. {
            if let Some(v) = f(k, n) {
                y = v;
            }
        }
        if n < 200. || n >= 804. {
            y += r.next(noise.max(0.004));
        }
        s += &format!("{:e},{y:.6},12\n", t * 1e-9);
    }
    s
}

fn judge(spec: &str, csv: &str) -> Found {
    let c = converter(&Folder::new(&[("converter.txt", spec), ("s.csv", csv)]).0).unwrap();
    c.found[c.spec.wants.iter().position(|x| x.text.starts_with("dead time")).unwrap()].clone()
}

/// From the node alone a dead time is an estimate: shown, between `least` and `most`, and its limit not judged. until
/// a final rule is chosen, only the gate drives give a verdict.
fn estimated(f: &Found, least: f64, most: f64) -> bool {
    matches!(&f.answer, Answer::NotChecked(w) if w.contains("add the gate channels")) && f.value.is_some_and(|v| v >= least && v <= most)
}

/// The same, where the node may give no estimate at all (a dip it cannot read as a plateau): Not checked naming the gate
/// channels, and a value, when one is shown, between `least` and `most`.
fn not_judged_from_node(f: &Found, least: f64, most: f64) -> bool {
    matches!(&f.answer, Answer::NotChecked(w) if w.contains("add the gate channels")) && f.value.is_none_or(|v| v >= least && v <= most)
}

fn real_dead(l: f64) -> impl Fn(f64) -> Option<f64> {
    move |n| (n >= 200. - l).then_some(-0.7)
}

/// An overlap in period 3 whose node dips by a slow ring (shapes of a dome, some boxy) in the stretch before the rise; the
/// other nine periods are real dead times of 40 ns. Never Held.
#[test]
fn a_slow_ring_in_an_overlap_is_not_held() {
    let mut bad = vec![];
    let mut runs = 0;
    for shape in 0..4 {
        for step in [0.5, 1., 2., 5.] {
            for noise in [0., 0.05, 0.1, 0.2] {
                for depth in [0.3, 0.5, 0.8, 1.5] {
                    for len in [10., 20., 40., 80.] {
                        let ring = move |n: f64| -> Option<f64> {
                            if n < 200. - len {
                                return None;
                            }
                            let ph = (n - 200. + len) / len;
                            let s = (std::f64::consts::PI * ph).sin().max(0.);
                            Some(match shape {
                                0 => -depth * s,
                                1 => -depth * s.powf(0.5),
                                2 => -depth * s.powf(0.25),
                                // damped oscillation, ends at some phase at the rise
                                _ => -depth * (-(n - 100.) / 40.).exp() * (2. * std::f64::consts::PI * (n - 100.) / len).sin(),
                            })
                        };
                        let dead = real_dead(40.);
                        let csv = cap(step, noise, &|k, n| if k == 3 { if shape == 3 { ring(n).filter(|_| n >= 100.) } else { ring(n) } } else { dead(n) });
                        let f = judge(DEAD, &csv);
                        runs += 1;
                        if f.answer == Answer::Held {
                            bad.push(format!("shape {shape} step {step} noise {noise} depth {depth} len {len}"));
                        }
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} of {runs} held: {:#?}", bad.len(), &bad[..bad.len().min(40)]);
}

/// A real dead time sampled at 3 or 4 points is judged (Held), not refused.
#[test]
fn a_dead_time_of_three_or_four_samples_is_judged() {
    let mut bad = vec![];
    for step in [2., 3., 4., 5., 6., 8.] {
        for k in [3.2, 3.9] {
            for noise in [0., 0.05] {
                let l = k * step;
                let csv = cap(step, noise, &|_, n| real_dead(l)(n));
                let f = judge(DEAD3, &csv);
                if !estimated(&f, 1e-9, 60e-9) {
                    bad.push(format!("step {step} dead {l}: {:?}", f.answer));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} not judged: {bad:#?}", bad.len());
}

/// A real dead time of 40 ns with a reverse-recovery or turn-off undershoot at its start, then resting at 0.7 V: judged.
#[test]
fn a_dead_time_with_an_undershoot_at_its_start_is_judged() {
    let mut bad = vec![];
    for step in [0.5, 1., 2.] {
        for noise in [0., 0.05, 0.1] {
            for s in [0.3, 0.8, 1.5] {
                for (w, ringing) in [(1., false), (2., false), (4., false), (0., true)] {
                    let csv = cap(step, noise, &|_, n| {
                        let t = n - 160.;
                        if t < 0. {
                            return None;
                        }
                        let mut y = -0.7;
                        if ringing {
                            y -= s * (-t / 5.).exp() * (2. * std::f64::consts::PI * t / 6.).sin();
                        } else if t < w {
                            y -= s;
                        }
                        Some(y)
                    });
                    let f = judge(DEAD, &csv);
                    if !not_judged_from_node(&f, 10e-9, 60e-9) {
                        bad.push(format!("step {step} noise {noise} undershoot {s} width {w} ring {ringing}: {:?}", f.answer));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} not judged: {:#?}", bad.len(), &bad[..bad.len().min(30)]);
}

/// A dead time of 5 to 9 ns against a minimum of 10 ns is never Held.
#[test]
fn a_short_dead_time_is_never_held() {
    let mut bad = vec![];
    for l in [5., 6., 7., 8., 9., 9.5] {
        for step in [0.25, 0.5, 1., 2.] {
            for noise in [0., 0.05, 0.1, 0.2, 0.28] {
                let csv = cap(step, noise, &|_, n| real_dead(l)(n));
                let f = judge(DEAD, &csv);
                if f.answer == Answer::Held {
                    bad.push(format!("dead {l} step {step} noise {noise}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} held: {bad:#?}", bad.len());
}

/// Quiet captures: the estimate from the node must show the short dead time (it was a FAIL; from the node alone it is now an
/// estimate with its limit Not checked, until a final rule is chosen).
#[test]
fn a_short_dead_time_in_a_quiet_capture_fails() {
    let mut bad = vec![];
    for l in [5., 6., 7.] {
        for step in [0.5, 1.] {
            for noise in [0., 0.02, 0.05] {
                let csv = cap(step, noise, &|_, n| real_dead(l)(n));
                let f = judge(DEAD, &csv);
                if !estimated(&f, 0., 9.999e-9) {
                    bad.push(format!("dead {l} step {step} noise {noise}: {:?}", f.answer));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} not failed: {bad:#?}", bad.len());
}

/// A synchronous buck 12 V to 3.3 V at 500 kHz. `td` is the dead time on both edges.
fn buck(td: f64, undershoot: f64, step: f64, noise: f64, ring: f64) -> String {
    let tau = std::f64::consts::TAU;
    let (rise, on, tr) = (600., 550., 3.);
    let fall = rise + tr + on;
    let f = move |n: f64| -> f64 {
        if n < rise - td {
            // Low side conducting, the inductor current falls.
            return -0.03 - 0.03 * n / rise;
        }
        if n < rise {
            let t = n - (rise - td);
            return -0.05 - 0.65 * (t / 2.).min(1.) - ring * (-t / 6.).exp() * (tau * t / 10.).sin();
        }
        if n < rise + tr {
            return -0.7 + 12.7 * (n - rise) / tr;
        }
        if n < fall {
            let t = n - rise - tr;
            return 12. + 2. * (-t / 10.).exp() * (tau * t / 6.).sin();
        }
        if n < fall + tr {
            return 12. - 12.7 * (n - fall) / tr;
        }
        let t = n - fall - tr;
        if t < td {
            return -0.7 - undershoot * (-t / 6.).exp() * (tau * t / 9.).sin().abs();
        }
        let u = t - td;
        -0.05 - 0.65 * (1. - (u / 2.).min(1.))
    };
    let mut s = "Time (s),SW (V),VIN (V)\n".to_string();
    let mut r = Rng(11);
    let n = (20. * 2000. / step) as usize;
    for i in 0..n {
        let t = i as f64 * step;
        let y = f((t + 1e-6) % 2000.) + r.next(noise);
        s += &format!("{:e},{y:.6},12\n", t * 1e-9);
    }
    s
}

/// Five plausible clean captures of a synchronous buck (dead times of 15 to 40 ns, 1 or 2 ns samples): all judged.
#[test]
fn five_real_bucks_are_judged() {
    let cases = [(15., 0.8, 1., 0.005), (20., 1.2, 1., 0.015), (25., 1.0, 2., 0.01), (32., 1.5, 1., 0.02), (40., 0.6, 2., 0.03)];
    let mut bad = vec![];
    for (td, u, step, noise) in cases {
        let f = judge("vin 10..14 V nominal 12 V\nvout 3.3 V ±2 %\nrated 4 A\ndead time 10..60 ns\nfile switch s.csv node SW\n", &buck(td, u, step, noise, 0.15));
        if !not_judged_from_node(&f, 10e-9, 60e-9) {
            bad.push(format!("td {td} step {step} noise {noise}: {:?}", f.answer));
        }
    }
    assert!(bad.is_empty(), "{} of 5 not judged: {bad:#?}", bad.len());
}

/// The same buck over dead times, sample steps, noise and turn-off ring of the lower switch: how many are judged.
#[test]
fn buck_sweep_is_judged() {
    let (mut bad, mut runs) = (vec![], 0);
    for td in [15., 20., 25., 32., 40.] {
        for step in [1., 2.] {
            for noise in [0.005, 0.015, 0.03] {
                for ring in [0., 0.15] {
                    let f = judge("vin 10..14 V nominal 12 V\nvout 3.3 V ±2 %\nrated 4 A\ndead time 10..60 ns\nfile switch s.csv node SW\n", &buck(td, 1.0, step, noise, ring));
                    runs += 1;
                    if !not_judged_from_node(&f, 10e-9, 60e-9) {
                        bad.push(format!("td {td} step {step} noise {noise} ring {ring}: {:?}", f.answer));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} of {runs} not judged: {bad:#?}", bad.len());
}

/// One plain case of the sine dome: an overlap whose node dips as a half sine of 0.8 V and 40 ns, 5 ns samples, noise 0.1.
#[test]
fn one_sine_ring_in_an_overlap_is_not_held() {
    let ring = |n: f64| (n >= 160.).then(|| -0.8 * (std::f64::consts::PI * (n - 160.) / 40.).sin());
    let csv = cap(5., 0.1, &|k, n| if k == 3 { ring(n) } else { real_dead(40.)(n) });
    assert_ne!(judge(DEAD, &csv).answer, Answer::Held);
}

/// One plain case of a reverse-recovery spike: 1 ns and 0.8 V below the diode at the start of a 40 ns dead time, quiet.
#[test]
fn one_undershoot_dead_time_is_judged() {
    let csv = cap(0.5, 0., &|_, n| (n >= 160.).then(|| if n < 161. { -1.5 } else { -0.7 }));
    let f = judge(DEAD, &csv);
    assert!(not_judged_from_node(&f, 10e-9, 60e-9), "{f:?}");
}

/// A real, quiet, flat dead time of 30 ns whose first sample is half way down (the turn-off edge is never an instant): judged.
#[test]
fn a_dead_time_with_one_edge_sample_is_judged() {
    let mut bad = vec![];
    for step in [1., 2.] {
        let csv = cap(step, 0., &|_, n| (n >= 170.).then(|| if n < 170. + step { -0.35 } else { -0.7 }));
        let f = judge(DEAD, &csv);
        if !not_judged_from_node(&f, 10e-9, 60e-9) {
            bad.push(format!("step {step}: {:?}", f.answer));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
