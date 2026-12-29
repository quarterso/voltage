//! QA of `voltage converter`, written by a tester who did not write it. Each expected number comes from outside the code: a
//! sum worked out by hand (the working is beside it), Python on the example files, or ngspice (`tests/qa_conv/ring.cir`).
//! A test that is red on this branch is a fault in the converter report, and is kept for the fixer.
//! Red on b8c7172f when run on 21 December: a_reversed_current_probe_is_never_a_pass_for_the_inrush,
//! a_table_cut_off_inside_a_number_does_not_pass, the_ringing_of_an_ngspice_node_has_the_period_of_its_circuit. All three are
//! repaired since.

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

use quarter_report::limits::Answer;
use voltage::converter::{converter, spec, waves, Converter, Data, Found};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-converter-qa-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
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

const HEAD: &str = "vin 10..14 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\n";

fn read(lines: &str, files: &[(&str, &str)]) -> Converter {
    let text = format!("{HEAD}{lines}");
    let f = Folder::new(&[files, &[("converter.txt", text.as_str())]].concat());
    converter(&f.0).unwrap()
}

fn one<'a>(c: &'a Converter, line: &str) -> &'a Found {
    let i = c.spec.wants.iter().position(|w| w.text.starts_with(line)).unwrap_or_else(|| panic!("no line {line}"));
    &c.found[i]
}

fn near(f: &Found, want: f64, by: f64) {
    assert!(f.value.is_some_and(|v| (v - want).abs() <= by), "{f:?} is not {want}");
}

fn wave(n: usize, dt: f64, cols: &[(&str, &dyn Fn(f64) -> f64)]) -> String {
    let head = cols.iter().fold("Time (s)".to_string(), |a, c| format!("{a},{}", c.0));
    (0..n).fold(head + "\n", |a, i| a + &format!("{:e}", i as f64 * dt) + &cols.iter().map(|c| format!(",{:.6}", (c.1)(i as f64 * dt))).collect::<String>() + "\n")
}

/// A ramp from 1 ms, 4 ms long, to 5 V.
fn ramp(t: f64) -> f64 {
    ((t - 1e-3) / 4e-3).clamp(0., 1.) * 5.
}

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/converter")
}

// Row 165: inrush. LTspice shows the current of a source, I(VIN), as a negative number. The highest sample of that is 0 A.
#[test]
fn a_reversed_current_probe_is_never_a_pass_for_the_inrush() {
    let amps = |t: f64| if (1e-3..5e-3).contains(&t) { -(1. + 4. * (-(t - 1e-3) / 1e-4).exp()) } else if t < 1e-3 { 0. } else { -0.1 };
    let text = wave(2000, 5e-6, &[("VOUT (V)", &ramp), ("I(VIN) (A)", &amps)]);
    let c = read("inrush <= 3 A\nfile start s.csv output VOUT input I(VIN)\n", &[("s.csv", &text)]);
    // The current swings to 5 A in size at 1 ms. By size it is over 3 A.
    let f = one(&c, "inrush");
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}

// Rows 160 and 161: a table that stops in the middle of a number in its last row. The row was `12,5,4,1.893939`, which is
// 20 / (12 x 1.893939) = 88.0 %, under 90 %. Cut at `1.8` it reads 20 / 21.6 = 92.6 %, and passes.
#[test]
fn a_table_cut_off_inside_a_number_does_not_pass() {
    let cut = "Vin (V),Vout (V),Iout (A),Iin (A)\n12,5,2,0.925926\n12,5,4,1.8";
    let c = read("efficiency >= 90 % at 4 A\nfile table t.csv\n", &[("t.csv", cut)]);
    let f = one(&c, "efficiency");
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}

// Row 168: a node of ngspice. 12 V through 5 nH and 0.6 ohm into 1 nF: zeta = 0.6 / 2 x sqrt(1 nF / 5 nH) = 0.13416, and it
// rings at f0 sqrt(1 - zeta^2) = 70.5328 MHz, a period of 14.178 ns (the closed form of an RLC step). ngspice 47 (run on the Mac) at
// 10 ps steps gives a highest value of 19.5839 V, and the file holds every 50th point: 0.5 ns apart, 28 in a period.
#[test]
fn the_ringing_of_an_ngspice_node_has_the_period_of_its_circuit() {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/qa_conv/ring.csv")).unwrap();
    let c = read("switch rating 30 V\nfile switch s.csv node SW probe x10\n", &[("s.csv", &text)]);
    let src = c.sources.iter().find(|s| s.file.name == "s.csv").unwrap();
    let Ok(Data::Wave(cap)) = &src.data else { panic!("not read: {:?}", src.data) };
    let n = waves::node(cap, &src.file).unwrap();
    eprintln!("low {} high {} peak {} ring {:?} on_edge {}", n.low, n.high, n.peak, n.ring, n.on_edge);
    let ring = n.ring.expect("a ringing that has 20 swings was not seen");
    assert!((ring.period / 14.178e-9 - 1.).abs() < 0.03, "period {} s, not 14.178 ns", ring.period);
    let f = one(&c, "switch rating");
    let truth = 19.5839;
    near(f, truth, 0.06);
    // The real peak lies between two samples, and the doubt has to reach it.
    assert!(f.value.unwrap() <= truth + 1e-9 && truth <= f.value.unwrap() + f.doubt, "{f:?}");
}

/// A sweep with 20 points a decade from 100 Hz to 1 MHz. The gain falls 20 dB a decade through 0 dB at 100 kHz.
fn sweep(phase: impl Fn(f64) -> f64, head: &str) -> String {
    (0..=80).fold(format!("Frequency (Hz),Gain (dB),{head}\n"), |a, i| {
        let f = 100. * 10f64.powf(f64::from(i) / 20.);
        a + &format!("{f:e},{},{}\n", 60. - 20. * (f / 100.).log10(), phase(f))
    })
}

// Row 163: a margin that starts above 180 degrees on a screen that wraps at 180. The margin falls on a line over log f from
// 185 degrees at 100 Hz to 185 - 125 x 3 / 3 = 60 degrees at 100 kHz, which is where the gain is 0 dB. By hand: 60.
#[test]
fn a_phase_margin_that_starts_beyond_the_wrap_is_followed() {
    let truth = |f: f64| 185. - 125. * (f / 100.).log10() / 3.;
    let wrap = |d: f64| (d + 180.).rem_euclid(360.) - 180.;
    let ask = "phase margin >= 45 °\nfile loop l.csv phase margin\n";
    let text = sweep(|f| wrap(truth(f)), "Phase margin (deg)");
    let c = read(ask, &[("l.csv", &text)]);
    near(one(&c, "phase margin"), 60., 0.01);
    assert_eq!(one(&c, "phase margin").answer, Answer::Held);
    // The same file, written from the highest frequency down.
    let mut lines: Vec<&str> = text.lines().collect();
    let head = lines.remove(0);
    lines.reverse();
    let back = format!("{head}\n{}\n", lines.join("\n"));
    let c = read(ask, &[("l.csv", &back)]);
    near(one(&c, "phase margin"), 60., 0.01);
    // The phase of the loop gain itself: 180 degrees less, which stays between -180 and 180 without a wrap.
    let c = read("phase margin >= 45 °\nfile loop l.csv phase raw\n", &[("l.csv", &sweep(|f| truth(f) - 180., "Phase (deg)"))]);
    near(one(&c, "phase margin"), 60., 0.01);
}

// Row 163: the gain crosses 0 dB three times. By hand, with the margin on a straight line over log f between points:
// 1 Hz (20 dB, 80 deg), 10 Hz (-5, 60), 100 Hz (5, 20), 1 kHz (-10, -5).
//   crossovers: 0.8 of the way to 10 Hz: 64 deg; 0.5 of the way from 10 to 100 Hz: 40 deg; 1/3 of the way from 100 to 1000 Hz:
//   20 - 25 / 3 = 11.667 deg. The smallest is 11.667.
//   The margin goes through 0 at 0.8 of the way from 100 to 1000 Hz, where the gain is 5 - 15 x 0.8 = -7 dB: gain margin 7 dB.
#[test]
fn of_three_crossovers_the_smallest_margin_counts() {
    let file = "Frequency (Hz),Gain (dB),Phase margin (deg)\n1,20,80\n10,-5,60\n100,5,20\n1000,-10,-5\n";
    let c = read("phase margin >= 45 °\ngain margin >= 10 dB\nfile loop l.csv phase margin\n", &[("l.csv", file)]);
    near(one(&c, "phase margin"), 11.6667, 0.01);
    assert!(one(&c, "phase margin").found.contains("3 crossovers"), "{:?}", one(&c, "phase margin"));
    assert_eq!(one(&c, "phase margin").answer, Answer::Crossed);
    near(one(&c, "gain margin"), 7., 0.01);
    assert_eq!(one(&c, "gain margin").answer, Answer::Crossed);
}

// Row 163: the example loop, worked out in Python from loop.csv (a straight line over log f between points):
// the gain goes through 0 dB at 47504.37 Hz with 67.8704 degrees, and the phase goes through 0 at 300001.08 Hz where the
// gain is -23.5313 dB.
#[test]
fn the_example_loop_has_the_margins_python_finds() {
    let c = converter(&example()).unwrap();
    near(one(&c, "phase margin"), 67.8704, 0.001);
    near(one(&c, "gain margin"), 23.5313, 0.001);
}

// Rows 160 and 161: the uncertainty with a part and a sum in an accuracy. 2 A at 12 V: 5 x 2 / (12 x 0.925926) = 89.99996 %.
// Iin 0.5 % + 2 mA of 0.925926 A is 0.0046296 + 0.002 = 0.0066296 A, a part of 0.0071600.
#[test]
fn the_uncertainty_counts_a_sum_added_to_a_meter() {
    let ask = "efficiency >= 80 % at 2 A\naccuracy vin 0.1 % iin 0.5 % + 2 mA vout 0.1 % iout 0.5 %\nfile table t.csv\n";
    let c = read(ask, &[("t.csv", "Vin (V),Iin (A),Vout (V),Iout (A)\n12,0.925926,5,2\n12,1.9,5,4\n")]);
    let f = one(&c, "efficiency");
    let iin = (0.005 * 0.925926 + 0.002) / 0.925926;
    let eff = 5. * 2. / (12. * 0.925926) * 100.;
    let want = eff * ((1.001 * 1.005) / ((1. - 0.001) * (1. - iin)) - 1.);
    assert!((f.doubt - want).abs() < 1e-6, "{} is not {want}", f.doubt);
}

// Row 160: exactly on the limit, with nothing in doubt, passes: 9 x 1 / (12 x 1) is 75 % to the last bit. And a limit a
// hair above fails.
#[test]
fn a_value_exactly_on_its_limit_passes_and_one_hair_over_fails() {
    let t = "Vin (V),Iin (A),Vout (V),Iout (A)\n12,1,9,1\n";
    let c = read("efficiency >= 75 % at 1 A\nefficiency >= 75.000000001 % at 1 A\nfile table t.csv\n", &[("t.csv", t)]);
    assert_eq!(one(&c, "efficiency >= 75 %").answer, Answer::Held);
    assert_eq!(one(&c, "efficiency >= 75.000000001").answer, Answer::Crossed);
}

// Rows 165 and 167: a capture whose axes are in ms, mV and mA is the same capture. The soft start is 3.56 ms and the highest
// input current 3 A, as in the capture in seconds, volts and amps. A start with a peak of 5.2 V at 5 V settles over by 4 %.
#[test]
fn a_start_in_milliseconds_and_millivolts_reads_the_same() {
    let text = (0..2000).fold("Time (ms),VOUT (mV),I(VIN) (mA)\n".to_string(), |a, i| {
        let t = f64::from(i) * 5e-6;
        let amps = if (1e-3..5e-3).contains(&t) { 1. + 2. * (-(t - 1e-3) / 1e-4).exp() } else if t < 1e-3 { 0. } else { 0.1 };
        a + &format!("{:e},{:.6},{:.6}\n", t * 1e3, ramp(t) * 1e3, amps * 1e3)
    });
    let c = read("soft-start 2..5 ms\ninrush <= 9 A\nfile start s.csv output VOUT input I(VIN)\n", &[("s.csv", &text)]);
    near(one(&c, "soft-start"), 3.56e-3, 1e-5);
    near(one(&c, "inrush"), 3., 1e-5);
    let over = |t: f64| ramp(t) + if t >= 5e-3 { 0.2 * (-(t - 5e-3) / 3e-4).exp() } else { 0. };
    let c = read("start overshoot <= 9 %\nfile start s.csv output VOUT\n", &[("s.csv", &wave(2000, 5e-6, &[("VOUT (V)", &over)]))]);
    near(one(&c, "start overshoot"), 4., 0.05);
}

// Row 162 and every row: a line of the specification that asks for nonsense is refused, and never read as a limit.
#[test]
fn nonsense_in_a_limit_is_refused() {
    assert!(spec::parse(&format!("{HEAD}efficiency >= 90 % at 2.5 A\n")).is_ok());
    for bad in ["efficiency >= inf %", "efficiency >= nan % at 1 A", "ripple <= 1e999 V", "ripple <= -1 mV", "efficiency >= 101 % at 1 A", "dead time 60..10 ns", "phase margin >= 45 V", "inrush <= 3 V", "switch rating 0 V", "efficiency >= 90 % at 0 A", "file table ../x.csv", "file table /etc/passwd", "file table a\\b.csv"] {
        assert!(spec::parse(&format!("{HEAD}{bad}\n")).is_err(), "{bad:?} was read");
    }
}

// Row 167: a ripple with `bandwidth full` and a capture that cannot hold it. 500 kHz, 40 mV peak to peak, one sample every
// 1 us: 2 in a period, always 45 degrees from the zero crossings, so the samples read 14.14 mV and -14.14 mV: 28.3 mV, which
// passes 30 mV, and the real 40 mV does not.
#[test]
fn a_ripple_sampled_twice_a_period_is_not_a_pass() {
    let y = |t: f64| 0.02 * (TAU * 5e5 * t + std::f64::consts::FRAC_PI_4).sin();
    let text = wave(1000, 1e-6, &[("VOUT (V)", &y)]);
    let c = read("ripple <= 30 mV\nfile ripple r.csv bandwidth full\n", &[("r.csv", &text)]);
    let f = one(&c, "ripple");
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}
