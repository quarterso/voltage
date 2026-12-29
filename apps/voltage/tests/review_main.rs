//! Adversarial review of clock and reset lines.

use std::path::PathBuf;

use voltage::bench::{bench, limits, Answer, Bench};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-review-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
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

fn csv(names: &[&str], curves: &[&dyn Fn(f64) -> f64]) -> String {
    let head = names.iter().fold("Time (s)".to_string(), |a, n| format!("{a},{n} (V)"));
    (0..400).fold(head + "\n", |a, i| {
        let ms = f64::from(i) * 0.05;
        a + &format!("{:e}", ms * 1e-3) + &curves.iter().map(|c| format!(",{}", c(ms))).collect::<String>() + "\n"
    })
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

/// `CLK startup 0..2 ms after 3V3` names a lower end of 0: a clock that is running 0.85 ms before its rail is up is
/// outside it. The line reader dropped every lower end of 0, as if `<= 2 ms` had been written, and it passed.
#[test]
fn review_startup_range_from_zero_keeps_its_lower_end() {
    // 3V3 reaches 90 % at 1.9 ms. The clock runs full cycles from 1.0 ms: its first edge crosses the middle at 1.05 ms.
    let file = csv(&["3V3", "CLK"], &[&up(1., 1., 3.3), &clock(1.0, 0.4, 3.3, 1.0)]);
    let (v, a, _) = one(&[("a.csv", &file)], "CLK startup 0..2 ms after 3V3");
    near(v, -0.85e-3);
    assert_eq!(a, Answer::Crossed);
    // Written as an upper bound only, a clock that starts early is not late: that stays as it was.
    let (_, a, _) = one(&[("a.csv", &file)], "CLK startup <= 2 ms after 3V3");
    assert_eq!(a, Answer::Held);
}
