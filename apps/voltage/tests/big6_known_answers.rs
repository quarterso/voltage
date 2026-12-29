//! Known answers beyond the limits of a bench: the report of a converter, a capture against its simulation, and the curves of
//! the simulator. Each expected number is worked out here by a closed form from a textbook or by hand, apart from the product.
//! Then the same data is written in another way, which changes nothing, or is damaged, which never gives PASS.

use std::f64::consts::{PI, TAU};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use quarter_report::limits::Answer;
use quarter_schematic::{Item, Placed, Sheet};
use voltage::against::{band, largest, shift, tolerance};
use voltage::converter::{converter, Converter, Found};
use voltage::sim_check;

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-big6-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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

/// A converter of 10 to 14 V in, 5 V and 4 A out, with these lines more and one file of measurements.
fn read(lines: &str, file: &str, text: &str) -> Converter {
    let spec = format!("vin 10..14 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\n{lines}");
    let f = Folder::new(&[("converter.txt", spec.as_str()), (file, text)]);
    converter(&f.0).unwrap()
}

/// The answer to the line that begins so.
fn one<'a>(c: &'a Converter, line: &str) -> &'a Found {
    let i = c.spec.wants.iter().position(|w| w.text.starts_with(line)).unwrap_or_else(|| panic!("no line {line}"));
    &c.found[i]
}

fn is(c: &Converter, line: &str, word: &str) {
    let f = one(c, line);
    assert_eq!(f.answer.word(), word, "{line}: {f:?}");
}

fn near(f: &Found, want: f64, by: f64) {
    assert!(f.value.is_some_and(|v| (v - want).abs() <= by), "{f:?} is not {want}");
}

/// A capture as a scope saves it: `n` samples, one every `dt` seconds.
fn wave(n: usize, dt: f64, cols: &[(&str, &dyn Fn(f64) -> f64)]) -> String {
    let head = cols.iter().fold("Time (s)".to_string(), |a, c| format!("{a},{}", c.0));
    (0..n).fold(head + "\n", |a, i| {
        let t = i as f64 * dt;
        a + &format!("{t:e}") + &cols.iter().map(|c| format!(",{:.6}", (c.1)(t))).collect::<String>() + "\n"
    })
}

const LOADS: &str = "Vin (V),Iin (A),Vout (V),Iout (A)\n";

/// 4 A was read twice, once cold and once warm: 4.99 V and 5.06 V. From the lowest to the highest reading that is 70 mV, and
/// 70 mV of 5 V is 1.4 %. Without the second reading it is 5.00 V less 4.99 V, 0.2 %.
#[test]
fn a_second_reading_at_the_rated_load_counts_in_the_load_regulation() {
    let ask = "load regulation <= 1 %\nfile table t.csv\n";
    let once = format!("{LOADS}12,0.2,5.00,0.4\n12,0.9,4.995,2\n12,1.85,4.99,4\n");
    let c = read(ask, "t.csv", &once);
    near(one(&c, "load regulation"), 0.2, 1e-9);
    is(&c, "load regulation", "PASS");
    is(&read(ask, "t.csv", &format!("{once}12,1.85,5.06,4\n")), "load regulation", "FAIL");
    // And 5.07 V at the lightest load: 80 mV, 1.6 %.
    is(&read(ask, "t.csv", &format!("{once}12,0.2,5.07,0.4\n")), "load regulation", "FAIL");
}

/// 2.70 A at 13.5 W / 15 W = 90 %, and 2.71 A at 13.55 W / 16.8 W = 80.7 %. Both are within 1 % of 2.7 A. And at 3 A, between 2 A at
/// 90 % and 4 A at 88 % and at 70 %: the middle is 89 % or 80 %, and the order of the rows does not choose.
#[test]
fn the_worse_of_two_readings_counts_in_the_efficiency() {
    let c = read("efficiency >= 85 % at 2.7 A\nfile table t.csv\n", "t.csv", &format!("{LOADS}12,1.25,5,2.7\n12,1.4,5,2.71\n"));
    near(one(&c, "efficiency"), 100. * 13.55 / 16.8, 1e-9);
    is(&c, "efficiency", "FAIL");
    let (good, bad) = ("12,1.893939,5,4\n", "12,2.380952,5,4\n");
    for rows in [format!("{good}{bad}"), format!("{bad}{good}")] {
        let c = read("efficiency >= 85 % at 3 A\nfile table t.csv\n", "t.csv", &format!("{LOADS}12,0.925926,5,2\n{rows}"));
        near(one(&c, "efficiency"), 80., 1e-4);
        is(&c, "efficiency", "FAIL");
    }
}

/// The same over the input: 5.00 V at every input, and a second reading of 5.07 V at 14 V. 70 mV of 5 V is 1.4 %.
#[test]
fn a_second_reading_at_one_input_counts_in_the_line_regulation() {
    let ask = "line regulation <= 1 %\nfile table t.csv\n";
    let once = format!("{LOADS}10,2.2,5.00,4\n12,1.85,5.00,4\n14,1.6,5.00,4\n");
    is(&read(ask, "t.csv", &once), "line regulation", "PASS");
    is(&read(ask, "t.csv", &format!("{once}14,1.6,5.07,4\n")), "line regulation", "FAIL");
}

/// The lowest input with the full load is where a buck runs out of duty. Here it gives 4.85 V, under 5 V less 2 %, 4.9 V. A
/// table without that row says nothing of it.
#[test]
fn an_output_that_was_not_loaded_at_the_lowest_input_does_not_pass() {
    let worst = "10,2.3,4.85,4\n";
    let all = format!("{LOADS}10,0.25,5.01,0.4\n{worst}12,0.2,5.01,0.4\n12,1.85,5.00,4\n14,0.18,5.01,0.4\n14,1.6,5.00,4\n");
    is(&read("file table t.csv\n", "t.csv", &all), "vout", "FAIL");
    is(&read("file table t.csv\n", "t.csv", &all.replace("4.85", "4.95")), "vout", "PASS");
    is(&read("file table t.csv\n", "t.csv", &all.replace(worst, "")), "vout", "Not checked");
}

/// P = V I: 5 V x 2.7 A = 13.5 W out, 12 V x 1.25 A = 15 W in, so 90 %. Units, commas, line ends and columns change nothing.
#[test]
fn an_efficiency_is_the_same_however_the_table_is_written() {
    let ask = "efficiency >= 89.9 % at 2.7 A\nefficiency >= 90.1 % at 2.7 A\nfile table t.csv\n";
    let plain = format!("{LOADS}12,0.15,5,0.3\n12,0.625,5,1.35\n12,1.25,5,2.7\n");
    for text in [
        plain.as_str(),
        "Iout (mA),Vout (mV),Iin (mA),Vin (V)\n300,5000,150,12\n1350,5000,625,12\n2700,5000,1250,12\n",
        "Vin [V];Iin [A];Vout [V];Iout [A]\r\n12,0;0,15;5,0;0,3\r\n12,0;0,625;5,0;1,35\r\n12,0;1,25;5,0;2,7\r\n",
        "Vout_mV\tIout_A\tVin_V\tIin_mA\n5000\t2.7\t12\t1250\n5000\t1.35\t12\t625\n5000\t0.3\t12\t150\n",
    ] {
        let c = read(ask, "t.csv", text);
        near(one(&c, "efficiency >= 89.9"), 90., 1e-9);
        is(&c, "efficiency >= 89.9", "PASS");
        is(&c, "efficiency >= 90.1", "FAIL");
    }
    // No unit for one current, no reading of the input current, and a file that was cut in its last row.
    for text in [plain.replace("Iout (A)", "Iout"), plain.replace("12,1.25,", "12,,"), plain.trim_end().to_string()] {
        is(&read(ask, "t.csv", &text), "efficiency >= 89.9", "Not checked");
    }
    // 12 V x 1.4 A = 16.8 W in: 80.4 %, as the only reading and beside a good one.
    for text in [plain.replace("12,1.25,", "12,1.4,"), format!("{plain}12,1.4,5,2.7\n")] {
        is(&read(ask, "t.csv", &text), "efficiency >= 89.9", "FAIL");
    }
}

/// The loop p^2 / (s (s + p)) closes to a second order system with a damping of z = 0.5. Its phase margin is
/// atan(2 z / sqrt(sqrt(1 + 4 z^4) - 2 z^2)), as in Ogata, Modern Control Engineering: 51.83°. Its phase never comes to the
/// edge, so a sweep shows no gain margin.
#[test]
fn a_loop_with_a_damping_of_a_half_has_the_phase_margin_of_the_textbook() {
    let z: f64 = 0.5;
    let want = (2. * z / ((1. + 4. * z.powi(4)).sqrt() - 2. * z * z).sqrt()).atan().to_degrees();
    assert!((want - 51.83).abs() < 0.01, "{want}");
    // 100 Hz to 1 MHz, the pole at 10 kHz: hertz, decibels, lag.
    let points: Vec<(f64, f64, f64)> = (0..=400).map(|i| {
        let f = 100. * 10f64.powf(f64::from(i) / 100.);
        let r = f / 1e4;
        (f, -20. * (r * r.hypot(1.)).log10(), 90. + r.atan().to_degrees())
    }).collect();
    let plain = points.iter().fold("Frequency (Hz),Gain (dB),Phase (deg)\n".to_string(), |a, (f, g, lag)| a + &format!("{f:e},{g:.5},{:.5}\n", -lag));
    // The instrument that shows 180° less the lag, with other columns, kilohertz and decimal commas, from the top down.
    let other = points.iter().rev().fold("Phase margin (deg);Gain (dB);Frequency (kHz)\r\n".to_string(), |a, (f, g, lag)| a + &format!("{:.5};{g:.5};{:.7}\r\n", 180. - lag, f / 1e3).replace('.', ","));
    let ask = "phase margin >= 51 °\nphase margin >= 53 °\ngain margin >= 10 dB\nfile loop l.csv";
    for (text, kind) in [(&plain, " phase raw\n"), (&other, "\n")] {
        let c = read(&format!("{ask}{kind}"), "l.csv", text);
        near(one(&c, "phase margin >= 51"), want, 0.02);
        is(&c, "phase margin >= 51", "PASS");
        is(&c, "phase margin >= 53", "FAIL");
        is(&c, "gain margin", "Not checked");
    }
    // Without the unit of its phase, and with the phase taken for the wrong kind.
    let ask = |kind: &str| format!("{ask} phase {kind}\n");
    is(&read(&ask("raw"), "l.csv", &plain.replace("Phase (deg)", "Phase")), "phase margin >= 51", "Not checked");
    let c = read(&ask("margin"), "l.csv", &plain);
    assert_ne!(one(&c, "phase margin >= 51").answer, Answer::Held, "{:?}", one(&c, "phase margin >= 51"));
}

/// The output of a converter that charges like an RC of 1 ms from 0.995 ms on, where EN comes up between two samples.
fn charge(t: f64) -> f64 {
    if t < 0.995e-3 { 0. } else { 5. * (1. - (-(t - 0.995e-3) / 1e-3).exp()) }
}

fn enable(t: f64) -> f64 {
    if t < 0.995e-3 { 0. } else { 3.3 }
}

/// An RC charge comes to 90 % after ln 10 time constants, 2.303 ms. The current into 470 uF begins with C V / tau =
/// 470 uF x 5 V / 1 ms = 2.35 A.
#[test]
fn the_start_of_an_rc_charge_has_its_closed_form() {
    let amps = |t: f64| if t < 0.995e-3 { 0. } else { 470e-6 * 5. / 1e-3 * (-(t - 0.995e-3) / 1e-3).exp() };
    let ask = "soft-start 2..2.35 ms\nsoft-start 2..2.25 ms\ninrush <= 2.5 A\ninrush <= 2.2 A\nfile start s.csv output VOUT input I(VIN) from EN\n";
    // One sample every 10 us, for 20 ms and for 30 ms.
    for n in [2000, 3000] {
        let c = read(ask, "s.csv", &wave(n, 1e-5, &[("EN (V)", &enable), ("I(VIN) (A)", &amps), ("VOUT (V)", &charge)]));
        near(one(&c, "soft-start 2..2.35"), 10f64.ln() * 1e-3, 5e-6);
        is(&c, "soft-start 2..2.35", "PASS");
        is(&c, "soft-start 2..2.25", "FAIL");
        near(one(&c, "inrush <= 2.5"), 2.35, 0.02);
        is(&c, "inrush <= 2.5", "PASS");
        is(&c, "inrush <= 2.2", "FAIL");
    }
}

/// The same start takes 2.303 ms and fails 2.2 ms. A capture that ends 4 time constants after EN holds 98 % of the way, and the
/// output still goes up. Its end is not the settled value, so what it reads is too short.
#[test]
fn a_start_that_the_capture_cuts_while_it_still_rises_does_not_pass() {
    let ask = "soft-start 2..2.2 ms\nfile start s.csv output VOUT from EN\n";
    let text = |n: usize| wave(n, 1e-5, &[("EN (V)", &enable), ("VOUT (V)", &charge)]);
    is(&read(ask, "s.csv", &text(2000)), "soft-start", "FAIL");
    let c = read(ask, "s.csv", &text(500));
    assert_ne!(one(&c, "soft-start").answer, Answer::Held, "{:?}", one(&c, "soft-start"));
    // It reads 2.11 ms. That is over 2 ms already, and may be over 2.2 ms. A quarter more is still under 3 ms.
    for (limit, word) in [("1..2 ms", "FAIL"), ("2.2..3 ms", "Not checked"), ("1..3 ms", "PASS")] {
        is(&read(&ask.replace("2..2.2 ms", limit), "s.csv", &text(500)), "soft-start", word);
    }
}

/// The same start through 8 bits at 2 V in a division, steps of 80 mV. After 4 time constants the last tenth lies on one code and
/// looks settled. The whole capture ends on the code 4.96 V, and comes to 90 % of that at the code 4.48 V, which begins at
/// 4.44 V: 2.19 ms and not 2.303 ms. Two codes higher is 4.64 V, which begins at 4.60 V: ln (5 / 0.4) = 2.53 ms.
#[test]
fn a_start_in_coarse_steps_does_not_pass_a_limit_that_it_misses() {
    let ask = "soft-start 1..2.2 ms\nsoft-start 1..2.25 ms\nsoft-start 1..3 ms\nfile start s.csv output VOUT from EN\n";
    let coarse = |t: f64| (charge(t) / 0.08).round() * 0.08;
    let of = |n: usize| read(ask, "s.csv", &wave(n, 1e-5, &[("EN (V)", &enable), ("VOUT (V)", &coarse)]));
    for n in [352, 500] {
        is(&of(n), "soft-start 1..2.2 ms", "Not checked");
    }
    let c = of(2000);
    near(one(&c, "soft-start 1..3"), 2.19e-3, 0.02e-3);
    is(&c, "soft-start 1..2.25", "Not checked");
    is(&c, "soft-start 1..3", "PASS");
}

/// A step of a second order system with a damping z goes exp(-pi z / sqrt(1 - z^2)) over its end: 16.30 % for z = 0.5.
#[test]
fn the_overshoot_of_a_start_is_that_of_a_second_order_step() {
    let z: f64 = 0.5;
    let root = (1. - z * z).sqrt();
    let step = |t: f64| {
        let a = TAU * 1e3 * (t - 0.9975e-3);
        if a < 0. { 0. } else { 5. * (1. - (-z * a).exp() * ((root * a).cos() + z / root * (root * a).sin())) }
    };
    let want = 100. * (-PI * z / root).exp();
    assert!((want - 16.30).abs() < 0.01, "{want}");
    let ask = "start overshoot <= 17 %\nstart overshoot <= 16 %\nfile start s.csv output VOUT\n";
    let c = read(ask, "s.csv", &wave(2000, 5e-6, &[("VOUT (V)", &step)]));
    near(one(&c, "start overshoot <= 17"), want, 0.05);
    is(&c, "start overshoot <= 17", "PASS");
    is(&c, "start overshoot <= 16", "FAIL");
    // The capture ends at the top of the first swing, 0.6 ms after the start: where the output settles is not in it.
    is(&read(ask, "s.csv", &wave(320, 5e-6, &[("VOUT (V)", &step)])), "start overshoot <= 17", "Not checked");
}

/// A buck of 12 V to 5 V with 10 uH at 500 kHz: its coil current swings by Vout (1 - D) / (L f) = 5 x 7/12 / 5 = 0.5833 A, and
/// over 50 mOhm that is 29.17 mV. The capture is made from the slopes (Vin - Vout) / L and -Vout / L.
#[test]
fn the_ripple_of_a_buck_is_its_coil_current_over_the_resistance() {
    let (vin, vout, l, hz, ohms): (f64, f64, f64, f64, f64) = (12., 5., 10e-6, 500e3, 0.05);
    let volts = |t: f64| {
        let (on, at) = (vout / vin / hz, (t * hz).fract() / hz);
        ohms * if at < on { (vin - vout) / l * at } else { (vin - vout) / l * on - vout / l * (at - on) }
    };
    let want = ohms * vout * (1. - vout / vin) / (l * hz);
    assert!((want - 29.17e-3).abs() < 1e-5, "{want}");
    let ask = "ripple <= 30 mV\nripple <= 28 mV\nfile ripple r.csv output VOUT bandwidth 20 MHz\n";
    // 5 periods, 10 periods, and microseconds with millivolts and decimal commas.
    let plain = wave(2000, 5e-9, &[("VOUT (V)", &volts)]);
    let comma = (0..2000).fold("VOUT (mV);Time (us)\r\n".to_string(), |a, i| {
        let t = f64::from(i) * 5e-9;
        a + &format!("{:.4};{:.3}\r\n", volts(t) * 1e3, t * 1e6).replace('.', ",")
    });
    for text in [&plain, &wave(4000, 5e-9, &[("VOUT (V)", &volts)]), &comma] {
        let c = read(ask, "r.csv", text);
        // A corner can lie between two samples: 5 ns of 35 mV and of 25 mV in a microsecond, 0.3 mV.
        near(one(&c, "ripple <= 30"), want, 0.3e-3);
        is(&c, "ripple <= 30", "PASS");
        is(&c, "ripple <= 28", "FAIL");
    }
    // The 700th sample is blank, or 60 mV.
    let row = plain.lines().nth(700).unwrap();
    let with = |cell: &str| plain.replace(&format!("\n{row}\n"), &format!("\n{},{cell}\n", row.split(',').next().unwrap()));
    is(&read(ask, "r.csv", &with("")), "ripple <= 30", "Not checked");
    is(&read(ask, "r.csv", &with("0.060000")), "ripple <= 30", "FAIL");
    is(&read(ask, "r.csv", &plain.replace("VOUT (V)", "VOUT")), "ripple <= 30", "Not checked");
}

/// A triangle of 40 mV from peak to peak at 500 kHz. A screen of 0.5 us shows a quarter of its period, and 20 mV of it.
#[test]
fn a_ripple_capture_shorter_than_one_period_does_not_pass() {
    let volts = |t: f64| 0.08 * ((t * 500e3).fract() - 0.5).abs();
    let ask = "ripple <= 30 mV\nfile ripple r.csv output VOUT bandwidth 20 MHz\n";
    is(&read(ask, "r.csv", &wave(2000, 5e-9, &[("VOUT (V)", &volts)])), "ripple", "FAIL");
    let c = read(ask, "r.csv", &wave(1000, 5e-10, &[("VOUT (V)", &volts)]));
    assert_ne!(one(&c, "ripple").answer, Answer::Held, "{:?}", one(&c, "ripple"));
}

/// 50 periods of a sine of 10 mV from peak to peak, with one spike to 30 mV: 35 mV. One spike says nothing of the next one, and the
/// reason names it. With a spike in every fifth period the same 35 mV passes.
#[test]
fn a_spike_that_comes_once_leaves_the_ripple_open() {
    let ask = "ripple <= 50 mV\nripple <= 30 mV\nfile ripple r.csv output VOUT bandwidth 20 MHz\n";
    let of = |every: u32| {
        let volts = move |t: f64| if [25, 26].contains(&((t * 1e8).round() as u32 % every)) { 0.03 } else { 0.005 * (TAU * 500e3 * t).sin() };
        read(ask, "r.csv", &wave(10_000, 1e-8, &[("VOUT (V)", &volts)]))
    };
    let once = of(10_000);
    let f = one(&once, "ripple <= 50");
    near(f, 0.035, 1e-6);
    assert!(matches!(&f.answer, Answer::NotChecked(why) if why.contains("a spike or a burst is in it only once")), "{f:?}");
    is(&once, "ripple <= 30", "FAIL");
    is(&of(1000), "ripple <= 50", "PASS");
}

/// A sine that comes d late is at most 2 sin(pi f d) away from itself: 0.3129 V of 1 V for 50 us at 1 kHz. In time it is 50 us.
#[test]
fn a_late_capture_is_as_far_from_its_simulation_as_the_sum_of_two_sines() {
    let sine = |t: f64| if t < 1e-3 { 0. } else { (TAU * 1e3 * (t - 1e-3)).sin() };
    let x: Vec<f64> = (0..=1120).map(|i| 0.2e-3 + f64::from(i) * 5e-6).collect();
    let y: Vec<f64> = x.iter().map(|t| sine(*t)).collect();
    let time: Vec<f64> = (0..1200).map(|i| 2.5e-6 + f64::from(i) * 5e-6).collect();
    let late: Vec<f64> = time.iter().map(|t| sine(t - 50e-6)).collect();
    let l = largest((&time, &late), (&x, &y), 0.).unwrap();
    assert!((l.diff - 2. * (PI * 1e3 * 50e-6).sin()).abs() < 1e-3, "{l:?}");
    let exit = |v: &[f64], by: f64, tol: &str| band((&time, v), (&x, &y), by, tolerance(tol).unwrap()).exit();
    for (tol, code) in [("0.32 V", 0), ("320 mV", 0), ("0.30 V", 3), ("1 mV, 60 us", 0), ("0.06 ms; 1 mV", 0), ("1 mV, 40 us", 3)] {
        assert_eq!(exit(&late, 0., tol), code, "{tol}");
    }
    assert!(tolerance("0,32 V").is_none(), "0,32 V is not 32 V");
    // Moved back by its delay it lies on the curve.
    assert_eq!(exit(&late, shift("-50 us").unwrap(), "1 mV"), 0);
    // 2 % too high: 20 mV at the top.
    let high: Vec<f64> = time.iter().map(|t| 1.02 * sine(*t)).collect();
    assert_eq!((exit(&high, 0., "30 mV"), exit(&high, 0., "10 mV")), (0, 3));
    // One sample without a number, and one that is wrong.
    for (bad, code) in [(f64::NAN, 5), (1.5, 3)] {
        let mut v = high.clone();
        v[600] = bad;
        assert_eq!(exit(&v, 0., "30 mV"), code, "{bad}");
    }
}

/// A source into R and then C to ground, with these commands.
fn rc(source: &str, ohms: &str, farads: &str, commands: &[&str]) -> voltage::work::Answer {
    let mut s = Sheet::default();
    for (k, (sym, name, value, nets)) in [("voltage", "V1", source, ["in", "0"]), ("res", "R1", ohms, ["in", "out"]), ("cap", "C1", farads, ["out", "0"])].into_iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(nets).map(|(at, net)| Item::Flag(at, net.into())));
        s.items.push(Item::Part(p));
    }
    for (k, c) in commands.iter().enumerate() {
        s.items.push(Item::Text { at: (0, 400 + 100 * k as i32), text: c.to_string(), command: true, look: "Left 2".into() });
    }
    let a = voltage::work::work(&s, "rc", None, &AtomicBool::new(false));
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    a
}

fn words(a: &voltage::work::Answer, limits: &str) -> Vec<String> {
    sim_check::check(a, &sim_check::limits(limits).unwrap()).iter().map(|v| v.answer.word().to_string()).collect()
}

/// 5 V, 1 ms after the start of the run, and it stays there.
const STEP: &str = "PULSE(0 5 1m 1n 1n 100m 200m)";

/// An RC goes from 10 % to 90 % in RC ln 9: 2.197 ms for 1 kOhm and 1 uF. A longer run changes nothing.
#[test]
fn a_simulated_rc_rises_in_its_time_constant_times_ln_9() {
    let limits = "V(out) rise time <= 2.25 ms\nV(out) rise time <= 2.15 ms\nV(out) max <= 5.01 V\nV(out) max <= 4.98 V";
    for (ohms, farads, run) in [("1k", "1u", ".tran 13m"), ("1k", "1u", ".tran 21m"), ("500", "2000n", ".tran 13m")] {
        let a = rc(STEP, ohms, farads, &[run]);
        assert_eq!(words(&a, limits), ["PASS", "FAIL", "PASS", "FAIL"], "{ohms} {farads} {run}");
        let v = sim_check::check(&a, &sim_check::limits("V(out) rise time <= 2.25 ms").unwrap());
        assert!(v[0].value.is_some_and(|t| (t - 9f64.ln() * 1e-3).abs() < 0.02e-3), "{v:?}");
    }
}

/// The same edge takes 2.197 ms and fails 2 ms. A run that ends two time constants after the step has 4.32 V of the 5 V, and what
/// it shows of the edge is shorter. Nobody can say from it that the edge keeps 2 ms.
#[test]
fn a_simulated_edge_that_the_end_of_the_run_cuts_does_not_pass() {
    assert_eq!(words(&rc(STEP, "1k", "1u", &[".tran 13m"]), "V(out) rise time <= 2 ms"), ["FAIL"]);
    assert_ne!(words(&rc(STEP, "1k", "1u", &[".tran 3m"]), "V(out) rise time <= 2 ms"), ["PASS"]);
    // It reads 1.42 ms. That is over 1 ms already, and nobody can say that it is under 2 ms. After 7 time constants a wide limit passes.
    assert_eq!(words(&rc(STEP, "1k", "1u", &[".tran 3m"]), "V(out) rise time <= 1 ms\nV(out) rise time >= 2 ms"), ["FAIL", "Not checked"]);
    assert_eq!(words(&rc(STEP, "1k", "1u", &[".tran 8m"]), "V(out) rise time <= 4 ms"), ["PASS"]);
}

/// The corner of an RC is 1 / (2 pi R C), 159.15 Hz, where it is 10 log 2 = 3.0103 dB down. At 10 kHz it leaves
/// 1 / sqrt(1 + (f / fc)^2) of 1 V, 15.9 mV. 500 Ohm with 2 uF is the same filter, and 2 kOhm has half the corner.
#[test]
fn a_simulated_filter_has_its_corner_at_one_over_two_pi_rc() {
    let run = |ohms: &str, farads: &str| rc("SINE(0 1 1k) AC 1", ohms, farads, &[".ac dec 100 10 10k", ".meas ac fc WHEN vdb(out)=-3.0103"]);
    let limits = "fc value 155..163 Hz\nfc value <= 155 Hz\nV(out) min <= 16.5 mV\nV(out) min <= 15.5 mV";
    for (ohms, farads) in [("1k", "1u"), ("500", "2000n")] {
        assert_eq!(words(&run(ohms, farads), limits), ["PASS", "FAIL", "PASS", "FAIL"], "{ohms} {farads}");
    }
    assert_eq!(words(&run("2k", "1u"), "fc value 155..163 Hz\nfc value 78..81 Hz"), ["FAIL", "PASS"]);
}
