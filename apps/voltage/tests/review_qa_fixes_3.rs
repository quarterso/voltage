//! Independent re-check of voltage/qa-fixes-3 (the probe scale rule with its diode drop, and dead time with noise).
//! A red test here is a break that is still open.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use quarter_report::limits::Answer;
use voltage::converter::{converter, Found};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-rv-qa3-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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

/// Repeatable noise of about a standard deviation `s` (sum of four uniforms, so it has tails).
struct Noise(u64);
impl Noise {
    fn next(&mut self, s: f64) -> f64 {
        let mut a = 0.;
        for _ in 0..4 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            a += ((self.0 >> 33) as f64 / (1u64 << 31) as f64) - 0.5;
        }
        a * s * 3.0 // sd of 4 uniforms is sqrt(4/12)=0.577; x3 -> 1.73 s... scaled below by caller
    }
}

struct Wave {
    hi: f64,
    /// Depth of the diode drop in the 40 ns before each rise (0: none).
    diode: f64,
    /// Periods (of 10) with no dead time at all.
    overlap: &'static [usize],
    noise: f64,
    /// A half sine of this depth and 24 ns, ending where the rise begins, in every period without a diode.
    spike: f64,
    vin: f64,
}

fn capture(w: &Wave) -> String {
    let mut s = "Time (s),SW (V),VIN (V)\n".to_string();
    let mut r = Noise(7);
    for i in 0..10_000 {
        let t = i as f64 * 0.5;
        let k = (t / 1000.) as usize;
        let n = (t + 1e-3) % 1000.;
        let d = if w.overlap.contains(&k) { 0. } else { w.diode };
        let mut y = match n {
            n if n < 200. => 0.,
            n if n < 204. => w.hi * (n - 200.) / 4.,
            n if n < 800. => w.hi,
            n if n < 804. => w.hi - w.hi / 4. * (n - 800.),
            _ => 0.,
        };
        if n >= 160. && n < 200. && d > 0. {
            y = -d;
        }
        if w.spike > 0. && n >= 176. && n < 200. {
            y = -w.spike * (std::f64::consts::PI * (n - 176.) / 24.).sin();
        }
        if y < w.hi * 0.1 || n >= 800. {
            if !(n >= 200. && n < 804.) {
                y += r.next(w.noise / 1.73);
            }
        }
        s += &format!("{:e},{y:.6},{:.6}\n", t * 1e-9, w.vin);
    }
    s
}

fn run(spec: &str, w: &Wave, what: &str) -> Found {
    let c = converter(&Folder::new(&[("converter.txt", spec), ("s.csv", &capture(w))]).0).unwrap();
    c.found[c.spec.wants.iter().position(|x| x.text.starts_with(what)).unwrap()].clone()
}

const WIDE_HEAD: &str = "vin 10..30 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\n";

/// A node of 90 V (a flyback at 30 V in) with a SiC-like body diode of 3.2 V, seen through a probe of x0.1 that the scope
/// does not know about: 9 V and a 0.32 V "diode drop". The real node is over the rating of 60 V.
#[test]
fn a_tenth_of_a_high_voltage_node_with_a_big_diode_drop_is_no_pass() {
    let spec = format!("{WIDE_HEAD}switch rating 60 V\nfile switch s.csv node SW\n");
    let f = run(&spec, &Wave { hi: 9., diode: 0.32, overlap: &[], noise: 0., spike: 0., vin: 24. }, "switch rating");
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}

/// A real node of 10 V (a buck at 10 V in) with a synchronous drop of 0.05 V, seen ten times too high: 100 V and 0.5 V.
/// The 60 V rating is not crossed by the real node, and it is called crossed.
#[test]
fn ten_times_a_synchronous_node_is_not_called_crossed() {
    let spec = format!("{WIDE_HEAD}switch rating 60 V\nfile switch s.csv node SW\n");
    let f = run(&spec, &Wave { hi: 100., diode: 0.5, overlap: &[], noise: 0., spike: 0., vin: 10. }, "switch rating");
    assert_ne!(f.answer, Answer::Crossed, "{f:?}");
}

/// Both the node and the input channel read a tenth (the same probe, the same setting): 2.4 V and 2.4 V. A input of 2.4 V
/// is under the 10 V the specification says it is: the channel must not be believed over the specification.
#[test]
fn an_input_channel_far_under_the_specified_range_is_not_believed() {
    let spec = format!("{WIDE_HEAD}switch rating 20 V\nfile switch s.csv node SW input VIN\n");
    let f = run(&spec, &Wave { hi: 2.4, diode: 0., overlap: &[], noise: 0., spike: 0., vin: 2.4 }, "switch rating");
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}

/// The same for `vin` on the file line, a tenth of the range that the specification gives.
#[test]
fn a_vin_on_the_file_line_far_under_the_specified_range_is_not_believed() {
    let spec = format!("{WIDE_HEAD}switch rating 20 V\nfile switch s.csv node SW vin 2.4 V\n");
    let f = run(&spec, &Wave { hi: 2.4, diode: 0., overlap: &[], noise: 0., spike: 0., vin: 2.4 }, "switch rating");
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}

const DEAD_HEAD: &str = "vin 10..14 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\n";

/// Period 2 has no dead time; the rest rest 0.7 V down for 40 ns. Noise with tails (about 0.12 V) is under what the code
/// refuses; it must not turn the overlap into a pass.
#[test]
fn noise_under_the_limit_does_not_hide_an_overlap() {
    let spec = format!("{DEAD_HEAD}dead time 10..60 ns\nfile switch s.csv node SW\n");
    for noise in [0.1, 0.2, 0.28] {
        let f = run(&spec, &Wave { hi: 12., diode: 0.7, overlap: &[2], noise, spike: 0., vin: 12. }, "dead time");
        assert_ne!(f.answer, Answer::Held, "noise {noise}: {f:?}");
    }
}

/// A negative-going spike of 0.6 V and 24 ns that ends where the rise begins, in a converter with no dead time at all
/// (an overlap in every period). A spike is not a diode.
#[test]
fn a_negative_spike_before_the_rise_is_not_a_dead_time() {
    let spec = format!("{DEAD_HEAD}dead time 10..60 ns\nfile switch s.csv node SW\n");
    let f = run(&spec, &Wave { hi: 12., diode: 0., overlap: &[], noise: 0., spike: 0.6, vin: 12. }, "dead time");
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}
