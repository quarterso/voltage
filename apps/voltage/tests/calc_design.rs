//! The design calculators, each held against something outside of them: a table or a worked example that was opened and is
//! named at its test, the simulator (crates/spice), or a second way to the same number that is written here.
//!
//! What was opened on 21 December 2026: Texas Instruments SLOA049D (active low-pass filters), SLYT379 (clock jitter), the
//! data sheet of the TPS54331 (SLVS839H) and the transcript of "Op Amp Noise 3" of TI Precision Labs; Microchip's
//! acquisition time (Equation 32-1); the error budget at ecircuitcenter.com/EBA/amp1; AMD UG863; Hammond 5C007;
//! EE462L of UT Austin; Example 5.6.1 of Steer, Microwave and RF Design II; and KiCad's table of IPC-2221C.

use std::f64::consts::PI;
use std::sync::atomic::AtomicBool;

use quarter_spice::{Circuit, Plot, run};
use voltage::calc::board::{ipc_2221, microstrip_pair, stripline, stripline_pair};
use voltage::calc::cli::{cli, key};
use voltage::calc::filter::{Kind, Parts, chebyshev, three_db};
use voltage::calc::power::valley;
use voltage::calc::{ALL, Calc, Out, Verdict, nearest};

/// A calculator with some of its inputs set, by the beginning of their names. The others stay as they are at first.
fn work(id: &str, set: &[(&str, f64)]) -> Vec<Out> {
    let c = Calc::find(id).unwrap();
    let mut v = c.fields.iter().map(|f| f.at).collect::<Vec<_>>();
    for (name, x) in set {
        let i = c.fields.iter().position(|f| key(f.name) == *name).or_else(|| c.fields.iter().position(|f| key(f.name).starts_with(name))).unwrap_or_else(|| panic!("{id} has no {name}"));
        v[i] = *x;
    }
    c.run(&v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn row<'a>(o: &'a [Out], name: &str) -> &'a Out {
    o.iter().find(|o| o.name.starts_with(name)).unwrap_or_else(|| panic!("no {name} in {o:#?}"))
}

fn get(o: &[Out], name: &str) -> f64 {
    row(o, name).value
}

#[track_caller]
fn near(a: f64, b: f64, part: f64) {
    assert!((a / b - 1.).abs() <= part, "{a} is not {b} within {part}: it is off by {:.3e}", a / b - 1.);
}

fn plots(text: &str) -> Vec<Plot> {
    let c = Circuit::parse(text, &|_| None).unwrap_or_else(|f| panic!("{f:#?}\n{text}"));
    run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:#?}\n{text}"))
}

/// The size of V(out) at one frequency.
fn size(net: &str, hz: f64) -> f64 {
    let p = &plots(&format!("t\n{net}.ac lin 1 {hz:e} {hz:e}\n"))[0];
    let s = p.get("V(out)").unwrap();
    s.values[0].hypot(s.imag[0])
}

// ---------- active filters

#[test]
fn the_shapes_have_the_q_and_the_factor_of_the_tables() {
    // SLOA049D, tables 9-1 to 9-4, the second order: (factor, Q). The factor of Bessel is at the corner of 3 dB, those of
    // Chebyshev at the end of the ripple.
    near(three_db(0.7071), 1., 1e-4);
    near(1. / three_db(0.5773), 1.2736, 2e-3);
    for (ripple, factor, q) in [(1., 1.05, 0.9565), (3., 0.8414, 1.3049)] {
        let (f, k) = chebyshev(ripple);
        near(f, factor, 2e-4);
        near(k, q, 2e-4);
    }
}

#[test]
fn the_parts_of_the_application_note_give_its_filters() {
    // SLOA049D, tables 10-1 and 10-2: parts for 1 kHz. Its C1 and C2 of the Sallen-Key are the other way round here.
    let key = |r1: f64, r2: f64, back: f64| Parts { kind: Kind::KeyLow, r: [r1, r2, 0.], c: [back, 10e-9, 0.], gain_r: None };
    let mfb = |r: f64, r3: f64, c2: f64| Parts { kind: Kind::FeedbackLow, r: [r, r, r3], c: [10e-9, c2, 0.], gain_r: None };
    for (p, f, q) in [
        (key(4.22e3, 18.4e3, 33e-9), 1000., 0.7071),
        (key(7.23e3, 14.5e3, 15e-9), 1273.6, 0.5773),
        (key(7.32e3, 7.32e3, 68e-9), 841.4, 1.3049),
        (mfb(15.4e3, 3.48e3, 47e-9), 1000., 0.7071),
        (mfb(15.4e3, 3.01e3, 33e-9), 1273.6, 0.5773),
        (mfb(9.42e3, 2.52e3, 150e-9), 841.4, 1.3049),
    ] {
        let (gf, gq, gain) = p.gives();
        near(gf, f, 0.0125);
        near(gq, q, 0.005);
        near(gain, 1., 1e-12);
    }
}

/// The circuit of an answer, with an op amp of its own line.
fn circuit(o: &[Out], amp: &str) -> String {
    let v = |n: &str| get(o, n);
    let has = |n: &str| o.iter().any(|o| o.name.starts_with(n));
    let mut t = String::from("V1 in 0 AC 1\n");
    if has("R3") {
        t += &format!("R1 in x {:e}\nR2 x out {:e}\nR3 x m {:e}\nC1 m out {:e}\nC2 x 0 {:e}\n", v("R1"), v("R2"), v("R3"), v("C1"), v("C2"));
    } else if has("C3") {
        t += &format!("C1 in x {:e}\nC2 x out {:e}\nC3 x m {:e}\nR1 x 0 {:e}\nR2 m out {:e}\n", v("C1"), v("C2"), v("C3"), v("R1"), v("R2"));
    } else if o[0].name.starts_with("R1") {
        t += &format!("R1 in x {:e}\nR2 x p {:e}\nC1 x out {:e}\nC2 p 0 {:e}\n", v("R1"), v("R2"), v("C1"), v("C2"));
    } else {
        t += &format!("C1 in x {:e}\nC2 x p {:e}\nR1 x out {:e}\nR2 p 0 {:e}\n", v("C1"), v("C2"), v("R1"), v("R2"));
    }
    if has("R3") || has("C3") {
        t += "Rp p 0 1\n";
    } else if has("Rg") {
        t += &format!("Rg m 0 {:e}\nRf m out {:e}\n", v("Rg"), v("Rf"));
    } else {
        t += "Rm m out 1\n";
    }
    t + amp
}

#[test]
fn every_filter_does_in_the_simulator_what_it_says() {
    let mut tried = 0;
    for circuit_ in [1., 2.] {
        for passes in [1., 2.] {
            for shape in 1..=6 {
                for gain in [1., 2., 5.] {
                    for corner in [12., 1e3, 47e3] {
                        let o = work("filter", &[("circuit", circuit_), ("passes", passes), ("shape", f64::from(shape)), ("q", 2.5), ("corner", corner), ("gain", gain)]);
                        let net = circuit(&o, "E1 out 0 p m 1e8\n");
                        let (fc, f0, q, g) = (get(&o, "Corner with"), get(&o, "f0 with"), get(&o, "Q with"), get(&o, "Gain with"));
                        let what = format!("{circuit_} {passes} {shape} {gain} {corner}");
                        // What was asked for, within what real parts allow.
                        assert!((if shape == 6 { f0 } else { fc } / corner - 1.).abs() < 0.02, "{what}: {fc} {f0}");
                        // The gain of a high pass with feedback is a ratio of two capacitors of E12.
                        assert!((g / gain - 1.).abs() < if circuit_ == 2. && passes == 2. { 0.04 } else { 0.02 }, "{what}: gain {g}");
                        // More than 1 % beside it is said, and is not left to be read as fine.
                        assert_eq!(row(&o, "Gain with").verdict, ((g / gain - 1.).abs() > 0.01).then_some(Verdict::NotChecked), "{what}: gain {g}");
                        // At the corner 3 dB are lost, at f0 the gain is K Q, and far inside it is K.
                        near(size(&net, fc), g / 2f64.sqrt(), 1e-3);
                        near(size(&net, f0), g * q, 1e-3);
                        near(size(&net, if passes == 1. { fc / 1e3 } else { fc * 1e3 }), g, 1e-3);
                        // Ten times outside, 40 dB less.
                        near(size(&net, if passes == 1. { f0 * 100. } else { f0 / 100. }), g * 1e-4, 1e-2);
                        tried += 1;
                    }
                }
            }
        }
    }
    assert_eq!(tried, 216);
}

#[test]
fn a_filter_keeps_the_q_of_its_shape_and_the_ripple_of_its_name() {
    for circuit_ in [1., 2.] {
        for passes in [1., 2.] {
            for (shape, q) in [(1., 0.7071), (2., 0.5773), (4., 0.9565), (5., 1.3049)] {
                let o = work("filter", &[("circuit", circuit_), ("passes", passes), ("shape", shape)]);
                near(get(&o, "Q with"), q, 0.01);
            }
            // The rise of a Chebyshev is its ripple.
            for (shape, ripple) in [(3., 0.5), (4., 1.), (5., 3.)] {
                assert!((get(&work("filter", &[("circuit", circuit_), ("passes", passes), ("shape", shape)]), "Rises") - ripple).abs() < 0.1);
            }
            assert_eq!(get(&work("filter", &[("circuit", circuit_), ("passes", passes), ("shape", 2.)]), "Rises"), 0.);
        }
    }
}

#[test]
fn the_op_amp_it_asks_for_is_fast_enough() {
    // One pole at 1 Hz behind a gain of the gain-bandwidth.
    for circuit_ in [1., 2.] {
        for shape in [1., 5.] {
            let o = work("filter", &[("circuit", circuit_), ("shape", shape), ("gain", 2.)]);
            let gbw = get(&o, "Op amp needs");
            let net = circuit(&o, &format!("E1 a 0 p m {gbw:e}\nRo a b 1k\nCo b 0 {:e}\nE2 out 0 b 0 1\n", 1. / (2. * PI * 1e3)));
            near(size(&net, get(&o, "Corner with")), get(&o, "Gain with") / 2f64.sqrt(), 0.04);
        }
    }
}

// ---------- op amps

#[test]
fn a_resistor_is_the_nearest_that_is_made() {
    let o = work("resistor", &[("value", 4321.)]);
    assert_eq!((o[0].value, o[1].value, o[2].value), (4320., 4300., 4700.));
    // IEC 60063: 5.11 and 5.23 are neighbours in E96, and the last one before the next decade is 9.76.
    assert_eq!((nearest(5.16e3, 96), nearest(5.18e3, 96), nearest(9.8, 96)), (5110., 5230., 9.76));
}

#[test]
fn the_worst_divider_is_the_worst_of_its_corners() {
    let o = work("divider-worst", &[("input", 12.), ("upper", 26.7e3), ("lower", 10e3), ("tolerance", 1.), ("output", 1.4)]);
    let all = [(0.99, 0.99), (0.99, 1.01), (1.01, 0.99), (1.01, 1.01)].map(|(a, b)| {
        let p = plots(&format!("t\nV1 in 0 12\nR1 in out {}\nR2 out 0 {}\n", 26.7e3 * a, 10e3 * b));
        p[0].get("V(out)").unwrap().values[0]
    });
    near(get(&o, "At the least"), all.iter().copied().fold(9., f64::min), 1e-9);
    near(get(&o, "At the most"), all.iter().copied().fold(0., f64::max), 1e-9);
    // 3.2698 V, and 1.462 % at the most: just above the 1.4 % that is allowed.
    assert_eq!(row(&o, "Farthest").verdict, Some(Verdict::Fail));
    near(get(&o, "Farthest"), 1.462, 1e-3);
    assert_eq!(row(&work("divider-worst", &[("output", 1.5)]), "Farthest").verdict, Some(Verdict::Pass));
}

#[test]
fn a_stage_is_as_fast_as_the_simulator_says() {
    for (way, input) in [(1., "V1 p 0 AC 1\nRg m 0 1k\nRf m out 9k\n"), (2., "V1 in 0 AC 1\nRp p 0 1\nRg in m 1k\nRf m out 9k\n")] {
        let gain = if way == 1. { 10. } else { 9. };
        let o = work("op-amp-stage", &[("connected", way), ("gain", gain), ("gain-bandwidth", 1e6)]);
        let net = format!("{input}E1 a 0 p m 1e6\nRo a b 1k\nCo b 0 {:e}\nE2 out 0 b 0 1\n", 1. / (2. * PI * 1e3));
        near(size(&net, get(&o, "Works up to")), gain / 2f64.sqrt(), 1e-3);
    }
}

#[test]
fn a_stage_says_what_stops_it() {
    // The 741 of every book: 0.5 V/us and 10 V of peak give a full swing up to 7.96 kHz (0.5e6 / 2 pi 10).
    let slow = |hz: f64| work("op-amp-stage", &[("gain", 10.), ("largest", 1.), ("supply", 30.), ("output-rests", 15.), ("highest", hz)]);
    near(get(&slow(1e3), "Whole swing"), 7957.7, 1e-4);
    assert_eq!(row(&slow(7.9e3), "Slew").verdict, Some(Verdict::Pass));
    assert_eq!(row(&slow(8e3), "Slew").verdict, Some(Verdict::Fail));
    // 2.5 V, 1 V of swing, 20 mV of offset and 50 mV that the output cannot use: 1.43 V are left, on both sides.
    let o = work("op-amp-stage", &[]);
    near(get(&o, "Room left"), 1.43, 1e-9);
    near(get(&o, "Offset at"), 20e-3, 1e-9);
    let o = work("op-amp-stage", &[("output-rests", 1.)]);
    near(get(&o, "Room left"), -0.07, 1e-9);
    assert_eq!(row(&o, "Room left").verdict, Some(Verdict::Fail));
    assert_eq!(row(&work("op-amp-stage", &[("highest", 101e3), ("slew", 100.)]), "Works up to").verdict, Some(Verdict::Fail));
    // An inverting stage has the offset one time more.
    near(get(&work("op-amp-stage", &[("connected", 2.)]), "Offset at"), 22e-3, 1e-9);
}

#[test]
fn an_error_budget_agrees_with_a_worked_one() {
    // ecircuitcenter.com/EBA/amp1: a gain of 5, 1 V, 30 degrees, 500 ohm, 10k and 40k, 1 mV and 10 uV/K, 0.1 % and 100 ppm/K.
    // Its two bias currents of 10 nA flow each as it likes: here that is an offset current of 20 nA.
    let set = [("gain", 5.), ("full", 1.), ("offset-voltage", 1e-3), ("drift-of-the-offset", 10e-6), ("temperature", 30.), ("bias", 0.), ("offset-current", 20e-9), ("resistance", 500.), ("resistor-to", 10e3), ("tolerance", 0.1), ("drift-of-the-resistors", 100.), ("open", 300.)];
    let o = work("error-budget", &set);
    near(get(&o, "From the offset"), 1e-3, 1e-9);
    near(get(&o, "From its drift"), 0.3e-3, 1e-9);
    near(get(&o, "From the offset current"), 0.085e-3, 1e-9);
    near(get(&o, "From the tolerance"), 0.16e-2, 2e-3);
    near(get(&o, "From the drift of the resistors"), 0.48e-2, 6e-3);
    // Every error in the simulator at once, each in the direction that adds up.
    let net = "t\nV1 a 0 1\nRs a b 500\nIp 0 b 10n\nVos p b 1.3m\nIm m 0 10n\nRg m 0 9960\nRf m out 40160\nE1 out 0 p m 1e12\n";
    let out = plots(net)[0].get("V(out)").unwrap().values[0];
    near(get(&o, "Worst case at the output"), out - 5., 5e-3);
    // The bias current alone: 1 uA through 500 ohm less 8k.
    near(get(&work("error-budget", &[("bias", 1e-6)]), "From the bias"), 7.5e-3, 1e-9);
}

#[test]
fn a_low_open_loop_gain_costs_what_the_simulator_says() {
    let o = work("error-budget", &[("gain", 5.), ("open", 60.)]);
    let out = plots("t\nV1 p 0 1\nRg m 0 10k\nRf m out 40k\nE1 out 0 p m 1e3\n")[0].get("V(out)").unwrap().values[0];
    near(get(&o, "From the open-loop"), (5. - out) / 5., 1e-6);
    // The root of the squares, added up here from the rows: each of the two resistors counts by itself.
    let o = work("error-budget", &[("offset-voltage", 3e-3), ("drift-of-the-offset", 0.), ("bias", 0.), ("offset-current", 0.), ("tolerance", 0.5), ("drift-of-the-resistors", 0.), ("open", 300.)]);
    near(get(&o, "Root sum"), (0.3f64.powi(2) + 0.4f64.powi(2) + 0.4f64.powi(2)).sqrt(), 1e-9);
    assert_eq!(row(&o, "Worst case, of").verdict, Some(Verdict::Fail));
}

// ---------- noise and converters

#[test]
fn noise_agrees_with_ti_and_with_the_simulator() {
    // TI Precision Labs, "Op Amp Noise 3": an OPA627 with a gain of 101 out of 1k and 100k, 16 MHz / 101 of band, 1.6 fA.
    // 2010 nV from the resistors, 2497 nV from the op amp with its 1/f part (5 nV/rtHz without it), 3205 nV in all and
    // 324 uV at the output.
    let o = work("noise", &[("gain", 101.), ("resistance", 0.), ("resistor", 1e3), ("voltage", 5e-9), ("current", 1.6e-15), ("band", 16e6 / 101.)]);
    let band = (16e6 / 101. * PI / 2.).sqrt();
    near(get(&o, "Of it the resistors") * band, 2010e-9, 4e-3);
    near(get(&o, "Noise at the input"), 3205e-9, 4e-3);
    near(get(&o, "Noise at the output"), 324e-6, 5e-3);
    assert!(!o.iter().any(|o| o.name == "Noise figure"), "a source without resistance has no noise to compare with");
    // The heat of all resistors in the simulator, which works at 27 degrees.
    let p = plots("t\nV1 a 0 AC 1\nRs a p 2.2k\nRg m 0 1k\nRf m out 9k\nE1 out 0 p m 1e9\n.noise V(out) V1 dec 5 100 1k\n");
    let o = work("noise", &[("gain", 10.), ("resistance", 2.2e3), ("resistor", 1e3), ("temperature", 27.)]);
    near(get(&o, "Of it the resistors") * 10., p[0].get("onoise").unwrap().values[0], 1e-4);
    // One resistor: 4kTR with the constant of the SI, 4.058 nV/rtHz for 1k at 25 degrees.
    let o = work("resistor-noise", &[("resistor", 1e3), ("band", 1e4)]);
    near(get(&o, "Density"), 4.0578e-9, 1e-4);
    near(get(&o, "Noise"), 405.78e-9, 1e-4);
}

#[test]
fn signal_over_noise_and_noise_figure_by_hand() {
    // The op amp as noisy as the source, and next to nothing else: twice the power, 3.01 dB.
    let source = 4.0578e-9;
    let o = work("noise", &[("gain", 1.), ("resistance", 1e3), ("voltage", source), ("current", 0.), ("signal", 1e-3), ("band", 1e4)]);
    near(get(&o, "Noise figure"), 3.0103, 1e-4);
    // 1 mV over 5.7386 nV by the root of 15708 Hz = 719.2 nV: 62.86 dB.
    near(get(&o, "Signal over"), 62.862, 1e-4);
    // Current noise goes through both resistances: 1 pA, 1k and 500 ohm give 1.118 nV.
    near(get(&work("noise", &[("gain", 2.), ("resistance", 1e3), ("resistor", 1e3), ("current", 1e-12)]), "Of it the current"), 1.118e-9, 1e-3);
}

#[test]
fn a_converter_with_a_shaking_clock() {
    // SLYT379: 14 bits, a thermal noise of 73 dB and 400 fs of jitter at 100 MHz: 72 dB from the clock, 69.5 dB in all.
    let lsb = 2f64.powi(14) / 8f64.sqrt() / 10f64.powf(73. / 20.);
    let o = work("adc-system", &[("bits", 14.), ("frequency", 100e6), ("jitter", 400e-15), ("noise", lsb), ("signal", 0.), ("distortion", -300.)]);
    assert!((get(&o, "The jitter alone") - 72.).abs() < 0.05);
    assert!((get(&o, "Its own noise alone") - 73.).abs() < 1e-9);
    // TI leaves out the steps of the 14 bits, which are 0.1 dB.
    assert!((get(&o, "Signal over noise") - 69.5).abs() < 0.2);
    // Nothing but its steps: every bit is there. 12 bits are 74.0 dB.
    let o = work("adc-system", &[("bits", 12.), ("jitter", 0.), ("noise", 0.), ("signal", 0.), ("distortion", -300.)]);
    near(get(&o, "Effective bits"), 12., 1e-4);
    near(get(&o, "A perfect one"), 74.0, 1e-3);
    // Distortion as large as all of the noise takes half a bit, and a weaker signal takes no bits from a quiet converter.
    let o = work("adc-system", &[("bits", 12.), ("jitter", 0.), ("noise", 0.), ("signal", 0.), ("distortion", -74.008)]);
    near(get(&o, "Effective bits"), 11.5, 1e-3);
    let o = work("adc-system", &[("bits", 12.), ("jitter", 0.), ("noise", 0.), ("signal", 6.), ("distortion", -300.)]);
    near(get(&o, "Effective bits"), 12., 1e-4);
    near(get(&o, "Signal over noise"), 68.0, 1e-3);
}

#[test]
fn a_converter_settles_as_in_the_data_sheet() {
    // Microchip, Equation 32-1: 10 bits to half a step, 10k of source, 1k and 7k inside, 10 pF: 1.37 us.
    let set = [("bits", 10.), ("resistance-of-the-source", 10e3), ("resistance-of-the-switch", 8e3), ("capacitor", 10e-12), ("settles", 0.5)];
    let with = |t: f64| work("adc-drive", &[&set[..], &[("time", t)]].concat());
    near(get(&with(2e-6), "Needs"), 1.37e-6, 3e-3);
    assert_eq!(row(&with(1.4e-6), "Needs").verdict, Some(Verdict::Pass));
    assert_eq!(row(&with(1.3e-6), "Needs").verdict, Some(Verdict::Fail));
    // With just that time, 10k is the most.
    near(get(&with(get(&with(2e-6), "Needs")), "Largest source"), 10e3, 1e-9);
    near(get(&with(get(&with(2e-6), "Needs")), "Bits it settles"), 10., 1e-9);
    // The charge in the simulator, one time constant after the other: half a step of 1024 is left over.
    let need = get(&with(2e-6), "Needs");
    let p = plots(&format!("t\nV1 a 0 PULSE(0 1 0 1p 1p 1 2)\nR1 a out 18k\nC1 out 0 10p\n.tran 1n {:e}\n", need));
    near(1. - p[0].get("V(out)").unwrap().values.last().unwrap(), 0.5 / 1024., 0.02);
}

// ---------- supplies

#[test]
fn the_capacitors_of_a_rail_hold_it_in_the_simulator() {
    // AMD UG863: 0.80 V with 2 % of ripple and a step of 40 A. Intel: 1.8 V, 5 %, 1 A.
    near(get(&work("rail-impedance", &[("rail", 0.8), ("ripple", 2.), ("current", 40.)]), "The rail may"), 0.4e-3, 1e-9);
    near(get(&work("rail-impedance", &[]), "The rail may"), 90e-3, 1e-9);
    for (from, to, cap) in [(100e3, 20e6, 10e-6), (10e3, 1e6, 10e-6), (1e6, 100e6, 100e-9)] {
        let o = work("rail-impedance", &[("from", from), ("up-to", to), ("one", cap)]);
        let (want, n) = (get(&o, "The rail may"), get(&o, "Capacitors"));
        let worst = |n: f64| {
            let p = &plots(&format!("t\nI1 0 out AC 1\nRb out 0 1G\nR1 out a {:e}\nL1 a b {:e}\nC1 b 0 {:e}\n.ac dec 50 {from:e} {to:e}\n", 5e-3 / n, 1e-9 / n, cap * n))[0];
            let s = p.get("V(out)").unwrap();
            s.values.iter().zip(&s.imag).map(|(a, b)| a.hypot(*b)).fold(0., f64::max)
        };
        assert!(worst(n) <= want * 1.0001, "{n} capacitors: {} above {want}", worst(n));
        assert!(n == 1. || worst(n - 1.) > want, "one less would do: {n}");
        near(get(&o, "All of them at the low end").max(get(&o, "All of them at the high end")), worst(n), 1e-3);
    }
}

/// The same supply by small steps in time, with diodes that only drop a voltage.
fn by_steps(peak: f64, drop: f64, amps: f64, cap: f64, hz: f64, both: bool) -> f64 {
    let (dt, mut v, mut low) = (1e-3 / hz / 200., 0f64, f64::MAX);
    for i in 0..(3 * 200_000) {
        let t = f64::from(i) * dt;
        let s = peak * (2. * PI * hz * t).sin();
        v = (v - amps / cap * dt).max((if both { s.abs() } else { s }) - drop);
        if t > 1.3 / hz {
            low = low.min(v);
        }
    }
    low
}

#[test]
fn a_mains_supply_falls_as_far_as_step_by_step() {
    for (peak, drop, amps, cap, hz, both) in [(39.6, 0., 5.05, 18e-3, 60., true), (17., 1.8, 1., 4.7e-3, 50., true), (17., 0.9, 1., 4.7e-3, 50., false), (12., 1.4, 3., 6.8e-3, 60., true)] {
        near(valley(peak, drop, amps, cap, hz, both).unwrap(), by_steps(peak, drop, amps, cap, hz, both), 1e-3);
    }
    assert_eq!(valley(17., 1.8, 100., 1e-3, 50., true), None);
}

#[test]
fn a_mains_supply_agrees_with_the_lab_sheet() {
    // EE462L, UT Austin: 28 V, 60 Hz, 200 W (5.05 A at the peak of 39.6 V) and 18000 uF ripple by 2.33 V, by I / (2 f C).
    let o = work("mains-supply", &[("winding", 28.), ("load", 200. / (28. * 2f64.sqrt())), ("mains", 60.), ("one-diode", 1e-6), ("ripple", 2.339), ("mains-may", 0.), ("capacitor-may", 0.)]);
    near(get(&o, "Bulk"), 18e-3, 1e-9);
    // The real ripple is less, and not by much.
    assert!((1.9..2.339).contains(&get(&o, "Ripple with")), "{}", get(&o, "Ripple with"));
    near(get(&o, "Peak at"), 39.598, 1e-4);
    // Hammond 5C007: 0.62, 1.00 and 0.28 of the current of the winding.
    for (kind, part, back) in [(1., 0.62, 1.), (2., 1., 2.), (3., 0.28, 2.)] {
        let o = work("mains-supply", &[("rectifier", kind), ("voltage-without", 0.)]);
        near(get(&o, "Winding"), 1. / part, 1e-9);
        near(get(&o, "Each diode"), back * 12. * 2f64.sqrt() * 1.1, 1e-9);
    }
    assert_eq!(row(&work("mains-supply", &[]), "Lowest").verdict, Some(Verdict::Pass));
    assert_eq!(row(&work("mains-supply", &[("the-regulator", 13.)]), "Lowest").verdict, Some(Verdict::Fail));
}

#[test]
fn an_inductor_peaks_as_in_the_data_sheet() {
    // TPS54331, 8.2.2: 28 V to 3.3 V at 3 A, 570 kHz of which it counts 0.8, 6.8 uH: 3.47 A of peak and 3.01 A effective,
    // with an inductor that saturates at 3.84 A.
    let set = [("input", 28.), ("output", 3.3), ("output-current", 3.), ("frequency", 570e3 * 0.8), ("inductor", 6.8e-6), ("inductor-may", 0.), ("saturates", 3.84)];
    let o = work("inductor-peak", &[&set[..], &[("margin", 10.)]].concat());
    near(get(&o, "Highest"), 3.47, 2e-3);
    near(get(&o, "Effective"), 3.01, 1e-3);
    near(get(&o, "Room"), 10.7, 0.02);
    assert_eq!(row(&o, "Highest").verdict, Some(Verdict::Pass));
    assert_eq!(row(&work("inductor-peak", &[&set[..], &[("margin", 12.)]].concat()), "Highest").verdict, Some(Verdict::Fail));
    // A boost by hand: 5 V to 10 V at 1 A without loss is 2 A on average, and 5 V for 5 us on 10 uH swings by 2.5 A.
    let o = work("inductor-peak", &[("converter", 2.), ("input", 5.), ("output", 10.), ("output-current", 1.), ("frequency", 100e3), ("inductor", 10e-6), ("inductor-may", 0.), ("efficiency", 100.), ("saturates", 3.2)]);
    near(get(&o, "Highest"), 3.25, 1e-9);
    assert_eq!(row(&o, "Highest").verdict, Some(Verdict::Fail));
}

// ---------- the board

#[test]
fn spacing_is_the_table() {
    // KiCad says beside its table: 600 V on an inner layer are 0.25 mm and 100 times 0.0025 mm, 0.5 mm.
    near(ipc_2221(600., 0), 0.5e-3, 1e-9);
    for (volts, place, mm) in [(15., 1, 0.1), (15.1, 6, 0.25), (48., 3, 0.3), (50., 1, 0.64), (100., 2, 1.5), (151., 1, 1.25), (250., 2, 6.4), (400., 7, 3.0), (500., 0, 0.25)] {
        near(ipc_2221(volts, place), mm * 1e-3, 1e-9);
    }
    let at = |gap: f64| work("spacing", &[("voltage", 48.), ("where", 4.), ("gap", gap)]);
    assert_eq!((row(&at(0.3e-3), "Your gap").verdict, row(&at(0.29e-3), "Your gap").verdict), (Some(Verdict::Pass), Some(Verdict::Fail)));
    assert_eq!(get(&at(0.3e-3), "Your gap is enough"), 100.);
    assert!(row(&at(0.3e-3), "Your gap is enough").note.as_ref().unwrap().contains("Not checked"));
}

/// The charge on conductors by the method of moments: a second way to every impedance here, with nothing of the formulas in
/// it. Each piece is (x, y, half its width across, half its height, its voltage). `g` is the potential of a line of charge
/// without its -ln r part, times 2 pi e0, at (dx, y, y'), and `mirror` how much of the same is seen in a mirror at height one.
fn charges(pieces: &[(f64, f64, f64, f64, f64)], mirror: f64, g: impl Fn(f64, f64, f64) -> f64) -> Vec<f64> {
    let n = pieces.len();
    let mut m = vec![vec![0.; n + 1]; n];
    for (i, p) in pieces.iter().enumerate() {
        for (j, q) in pieces.iter().enumerate() {
            // The mean of -ln r over a straight piece, exactly.
            let half = q.2.hypot(q.3);
            let (ax, ay) = (q.2 / half, q.3 / half);
            let log = |y: f64| {
                let (dx, dy) = (p.0 - q.0, p.1 - y);
                let (along, off) = (dx * ax + dy * ay, (dx * ay - dy * ax).abs());
                let f = |s: f64| if s == 0. && off == 0. { 0. } else { s * (s.hypot(off)).ln() - s + if off > 0. { off * (s / off).atan() } else { 0. } };
                -(f(along + half) - f(along - half)) / (2. * half)
            };
            m[i][j] = log(q.1) + if mirror == 0. { 0. } else { mirror * log(2. - q.1) } + g(p.0 - q.0, p.1, q.1);
        }
        m[i][n] = p.4;
    }
    for k in 0..n {
        let best = (k..n).max_by(|a, b| m[*a][k].abs().total_cmp(&m[*b][k].abs())).unwrap();
        m.swap(k, best);
        for i in 0..n {
            if i != k {
                let part = m[i][k] / m[k][k];
                let from = m[k].clone();
                m[i].iter_mut().zip(&from).skip(k).for_each(|(a, b)| *a -= part * b);
            }
        }
    }
    (0..n).map(|i| m[i][n] / m[i][i]).collect()
}

/// A flat strip or a bar around (x, y), in pieces that get finer to its edges.
fn bar(x: f64, y: f64, w: f64, t: f64, volts: f64) -> Vec<(f64, f64, f64, f64, f64)> {
    let cut = |n: usize, long: f64| (0..n).map(move |i| { let at = |i: usize| -(PI * i as f64 / n as f64).cos() * long / 2.; ((at(i) + at(i + 1)) / 2., (at(i + 1) - at(i)) / 2.) }).collect::<Vec<_>>();
    if t == 0. {
        return cut(40, w).into_iter().map(|(c, h)| (x + c, y, h, 0., volts)).collect();
    }
    let flat = cut(28, w).into_iter().flat_map(|(c, h)| [(x + c, y - t / 2., h, 0., volts), (x + c, y + t / 2., h, 0., volts)]);
    let up = cut(12, t).into_iter().flat_map(|(c, h)| [(x - w / 2., y + c, 0., h, volts), (x + w / 2., y + c, 0., h, volts)]);
    flat.chain(up).collect()
}

const FREE: f64 = 376.730_313;

/// The charge of the first conductor, as C / (2 pi e0), between two planes one apart, in air.
fn between(pieces: &[(f64, f64, f64, f64, f64)], first: usize) -> f64 {
    let g = |dx: f64, y: f64, z: f64| {
        let c = (PI * dx).cosh();
        let r = dx.hypot(y - z);
        let near = if r < 1e-7 { PI * PI / 2. } else { (c - (PI * (y - z)).cos()) / (r * r) };
        ((c - (PI * (y + z)).cos()) / near).ln() / 2.
    };
    charges(pieces, 0., g)[..first].iter().sum()
}

/// The same over one plane, on a board of height one: the images in the plane and in the top of the board (Silvester, 1968),
/// for a charge on the board or in the air above it.
fn over(pieces: &[(f64, f64, f64, f64, f64)], first: usize, er: f64) -> f64 {
    let k = (er - 1.) / (er + 1.);
    let g = |dx: f64, y: f64, z: f64| {
        let (mut sum, mut part) = (0., 1. - k * k);
        for n in 1..200 {
            sum += part * dx.hypot(y + z - 2. + 2. * f64::from(n)).ln();
            part *= -k;
        }
        sum
    };
    charges(pieces, -k, g)[..first].iter().sum()
}

#[test]
fn a_stripline_is_what_the_charges_say() {
    // Pozar's example, from memory and not opened: 0.266 cm wide between planes 0.32 cm apart, 2.20: 50 ohm.
    near(stripline(0.266 / 0.32, 0.) / 2.2f64.sqrt(), 50., 5e-3);
    let mut worst = 0f64;
    for u in [0.1, 0.3, 0.7, 1.5, 3.] {
        for t in [0., 0.02, 0.05, 0.1, 0.2] {
            let p = bar(0., 0.5, u, t, 1.);
            let z = FREE / (2. * PI * between(&p, p.len()));
            worst = worst.max((stripline(u, t) / z - 1.).abs());
        }
    }
    assert!(worst < 0.012, "{worst}");
    println!("stripline, largest difference {worst:.4}");
}

/// The line that `voltage impedance` works out off the middle, held against the same solver: the planes are one apart, the
/// upper gap is `h`, and the dielectric is air on both sides.
#[test]
fn a_stripline_off_the_middle_is_what_the_charges_say() {
    let mut worst = 0f64;
    for u in [0.1, 0.3, 0.7, 1.5, 3.] {
        for t in [0.02, 0.05, 0.1] {
            for h in [0.1, 0.15, 0.25, 0.35, (1. - t) / 2.] {
                let low = 1. - h - t;
                let p = bar(0., low + t / 2., u, t, 1.);
                let z = FREE / (2. * PI * between(&p, p.len()));
                worst = worst.max((voltage::impedance::inner(u, t, (h, 1.), (low, 1.)) / z - 1.).abs());
            }
        }
    }
    println!("stripline off the middle, largest difference {worst:.4}");
    assert!(worst < 0.025, "{worst}");
}

#[test]
fn a_pair_between_planes_is_what_the_charges_say() {
    // The whole range that the calculator says it knows. Below a width of 0.35 it says so of the odd mode only.
    let (mut thin, mut thick) = (0f64, 0f64);
    for u in [0.2, 0.35, 0.5, 1., 2.] {
        for s in [0.05, 0.1, 0.2, 0.5, 1.] {
            for t in [0., 0.03, 0.07, 0.1] {
                let (even, odd) = stripline_pair(u, s, t);
                for (got, other) in [(even, 1.), (odd, -1.)] {
                    if u < 0.35 && t > 0. && other == 1. {
                        continue;
                    }
                    let a = bar(-(u + s) / 2., 0.5, u, t, 1.);
                    let n = a.len();
                    let z = FREE / (2. * PI * between(&[a, bar((u + s) / 2., 0.5, u, t, other)].concat(), n));
                    let off = (got / z - 1.).abs();
                    if t == 0. { thin = thin.max(off) } else { thick = thick.max(off) }
                }
            }
        }
    }
    println!("pair between planes, largest difference {thin:.4} flat, {thick:.4} thick");
    assert!(thin < 0.005 && thick < 0.02, "{thin} {thick}");
}

#[test]
fn a_pair_on_the_outside_is_what_the_charges_say() {
    let mut worst = 0f64;
    for er in [1.0001, 4.3, 10.] {
        for u in [0.3, 1., 2.5] {
            for s in [0.2, 0.5, 1., 3.] {
                let (even, odd) = microstrip_pair(u, s, 1., 0., er);
                for (got, other) in [(even, 1.), (odd, -1.)] {
                    let a = bar(-(u + s) / 2., 1., u, 0., 1.);
                    let n = a.len();
                    let all = [a, bar((u + s) / 2., 1., u, 0., other)].concat();
                    let z = FREE / (2. * PI * (over(&all, n, er) * over(&all, n, 1.)).sqrt());
                    worst = worst.max((got / z - 1.).abs());
                }
            }
        }
    }
    println!("pair on the outside, largest difference {worst:.4}");
    assert!(worst < 0.007, "{worst}");
    // Steer, Example 5.6.1: 10, as wide as the height, half of it apart: 59 and 37 ohm, read off his curves.
    let (even, odd) = microstrip_pair(1., 0.5, 1., 0., 10.);
    near(even, 59., 0.03);
    near(odd, 37., 0.03);
}

#[test]
fn copper_of_a_real_thickness_brings_a_pair_together() {
    let mut worst = 0f64;
    for er in [1.0001, 4.3, 10.] {
        for (u, s, t) in [(1., 0.75, 0.17), (1.5, 1., 0.17), (0.6, 0.6, 0.09), (2., 0.75, 0.09), (0.6, 0.3, 0.09), (1., 0.3, 0.17), (1., 2., 0.17)] {
            let a = bar(-(u + s) / 2., 1. + t / 2., u, t, 1.);
            let n = a.len();
            let all = [a, bar((u + s) / 2., 1. + t / 2., u, t, -1.)].concat();
            let z = FREE / (2. * PI * (over(&all, n, er) * over(&all, n, 1.)).sqrt());
            worst = worst.max((microstrip_pair(u, s, 1., t, er).1 / z - 1.).abs());
        }
    }
    println!("thick pair on the outside, largest difference {worst:.4}");
    assert!(worst < 0.025, "{worst}");
}

#[test]
fn a_width_has_the_impedance_that_was_asked_for() {
    for (id, gives, want) in [("stripline", "Impedance", 50.), ("pair", "Impedance between", 90.), ("pair-inside", "Impedance between", 90.)] {
        let o = work(id, &[]);
        near(get(&o, gives), want, 1e-6);
        assert!(get(&o, "With 10 % off") < want && get(&o, "to") > want, "{id}");
    }
    // Outside of what the formula was proven for, it is not said to be right.
    assert_eq!(row(&work("pair", &[("gap", 3e-3), ("impedance", 100.)]), "Width").verdict, Some(Verdict::NotChecked));
}

#[test]
fn a_line_rings_as_in_the_simulator() {
    let set = [("impedance", 50.), ("resistance-of-the-driver", 20.), ("driver-switches", 3.3), ("rise", 0.5e-9), ("length", 0.3354), ("dielectric", 3.2)];
    let o = work("termination", &set);
    // 0.3354 m at 3.2 is 2 ns. The first wave is 3.3 * 50 / 70, and doubles at the open end: 4.714 V.
    near(get(&o, "Delay"), 2.001e-9, 1e-3);
    near(get(&o, "First step"), 4.714, 1e-3);
    near(get(&o, "Comes back from the driver"), -42.857, 1e-4);
    assert_eq!(get(&o, "Resistor at the driver"), 30.);
    assert_eq!(get(&o, "Or at the receiver"), 51.);
    // A line out of 100 small coils and capacitors.
    let line = |extra: f64| {
        let mut t = format!("t\nV1 s 0 PULSE(0 3.3 0 0.5n 0.5n 1 2)\nR1 s n0 {}\n", 20. + extra);
        for i in 0..100 {
            t += &format!("L{i} n{i} n{} 1n\nC{i} n{} 0 0.4p\n", i + 1, i + 1);
        }
        let p = plots(&(t + "Rl n100 0 1meg\n.tran 40p 12n 0 40p\n"));
        p[0].get("V(n100)").unwrap().values.iter().copied().fold(0., f64::max)
    };
    near(line(0.), get(&o, "First step"), 0.03);
    // With the resistor that it names nothing goes over the end.
    near(line(30.), 3.3, 0.03);
    // Every echo added up comes to rest where it says.
    let (a, b) = (get(&o, "Comes back from the receiver") / 100., get(&o, "Comes back from the driver") / 100.);
    let sum: f64 = (0..200).map(|n| 3.3 * 50. / 70. * (1. + a) * (a * b).powi(n)).sum();
    near(sum, get(&o, "Where it comes to rest"), 1e-9);
}

#[test]
fn a_pair_between_planes_says_where_it_is_not_known() {
    let at = |set: &[(&str, f64)]| { let o = work("pair-inside", set); (row(&o, "Width").verdict, row(&o, "Both together").verdict) };
    let open = Some(Verdict::NotChecked);
    assert_eq!(at(&[("impedance", 80.)]), (None, None));
    assert_eq!(at(&[("impedance", 100.)]), (None, open));
    assert_eq!(at(&[("impedance", 120.)]), (open, open));
    // Two ounces between planes that are 0.5 mm apart are 0.14 of the distance.
    assert_eq!(at(&[("impedance", 70.), ("copper", 2.)]), (open, open));
}

// ---------- the command

#[test]
fn numbers_are_read_as_they_are_written() {
    let field = |unit: &str| ALL.iter().flat_map(|c| c.fields).find(|f| f.unit == unit && f.pick.is_empty()).unwrap_or_else(|| panic!("{unit}"));
    for (unit, text, want) in [("Ω", "4k7", Some(4700.)), ("Ω", "4R7", Some(4.7)), ("Ω", "10R", Some(10.)), ("Ω", "k47", Some(470.)), ("Ω", "2 Mohm", Some(2e6)), ("Ω", "1MEG", Some(1e6)), ("Ω", "10 kΩ", Some(1e4)), ("F", "100n", Some(1e-7)), ("F", "2u2F", Some(2.2e-6)), ("F", "5 fF", Some(5e-15)), ("F", "5F", Some(5.)), ("s", "400fs", Some(4e-13)), ("s", "1e-9", Some(1e-9)), ("s", "1e-3ms", Some(1e-6)), ("m", "0.2mm", Some(2e-4)), ("m", "5m", Some(5.)), ("m", "35 µm", Some(3.5e-5)), ("A/√Hz", "1.6fA/√Hz", Some(1.6e-15)), ("V/√Hz", "5nV/rtHz", Some(5e-9)), ("Ah", "100mAh", Some(0.1)), ("°C", "-40C", Some(-40.)), ("%", "5%", Some(5.)), ("V/µs", "0.5V/us", Some(0.5)),
        ("V", "5R", None), ("V", "5 5", None), ("V", "5 V 3", None), ("V", "1.5k3", None), ("V", "", None), ("V", "V", None), ("V", "k", None), ("V", "-", None), ("V", "5e", None), ("V", "5é", None), ("dB", "3dBm", None), ("%", "5k", None), ("H", "10uF", None), ("s", "3Hz", None), ("m", "3mil", None)] {
        let got = voltage::calc::read(field(unit), text);
        assert!(match (got, want) { (Some(a), Some(b)) => (a / b - 1.).abs() < 1e-12, (None, None) => true, _ => false }, "{text} for {unit}: {got:?}");
    }
    let (text, code) = say(&["divider", "input=5A"]);
    assert!(code == 2 && text.contains("in V"), "{text}");
}

fn say(line: &[&str]) -> (String, i32) {
    cli(&line.iter().map(|s| (*s).to_string()).collect::<Vec<_>>())
}

#[test]
fn the_command_lists_and_works_out() {
    let (list, code) = say(&[]);
    assert_eq!(code, 0);
    assert!(ALL.iter().all(|c| list.contains(c.id)), "{list}");
    let all: serde_json::Value = serde_json::from_str(&say(&["--json"]).0).unwrap();
    assert_eq!(all.as_array().unwrap().len(), ALL.len());
    let (text, code) = say(&["filter", "corner=2k", "shape=bessel", "passes=high", "circuit=multiple", "capacitors=e24"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("shape = bessel") && text.contains("C3, from the middle to the minus input") && text.contains("gain = 1  starting value"), "{text}");
    let (json, _) = say(&["divider", "input=5", "output=1.8", "--json"]);
    let j: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!((j["inputs"][0]["given"].as_bool(), j["inputs"][2]["given"].as_bool(), j["outputs"][0]["key"].as_str()), (Some(true), Some(false), Some("upper-resistor")));
}

#[test]
fn a_verdict_needs_every_number() {
    let all = ["inductor-peak", "converter=buck", "input=12", "output=3.3", "output-current=2", "frequency=450k", "inductor=6.8u", "inductor-may=20", "margin=20"];
    let with = |sat: &str| say(&[&all[..], &[sat]].concat());
    // 2 A, and 2.3925 V / (450 kHz * 5.44 uH) / 2 = 0.489 A: 2.489 A, and 2.986 A with the margin.
    let (text, code) = with("saturates=3.0");
    assert_eq!(code, 0, "{text}");
    assert!(text.starts_with("PASS: 1 of 1 held"), "{text}");
    let (text, code) = with("saturates=2.9");
    assert_eq!(code, 3, "{text}");
    assert!(text.starts_with("FAIL: 1 of 1"), "{text}");
    // The same without its saturation: the number is there, and no verdict.
    let (text, code) = say(&all);
    assert_eq!(code, 5, "{text}");
    assert!(text.starts_with("Not checked") && text.contains("give saturates-at too") && !text.contains("PASS"), "{text}");
    // A boost needs its efficiency too, and a buck does not know the word.
    assert!(say(&["inductor-peak", "converter=buck", "efficiency=80"]).0.contains("only with converter=boost"));
}

#[test]
fn what_cannot_be_read_is_refused() {
    for line in [
        &["nothing"][..],
        &["divider", "input"],
        &["divider", "=5"],
        &["divider", "wrong=5"],
        &["divider", "input="],
        &["divider", "input=nan"],
        &["divider", "input=inf"],
        &["divider", "input=1e999"],
        &["divider", "input=-5"],
        &["divider", "input=0"],
        &["divider", "input=10,000"],
        &["divider", "input=5", "input=6"],
        &["divider", "--loud"],
        &["filter", "shape=chebyshev"],
        &["filter", "shape=9"],
        &["filter", "gain=0.5"],
        &["op-amp-stage", "output=1"],
        &["op-amp-stage", "offset=-1m"],
    ] {
        let (text, code) = say(line);
        assert!(code == 2 && text.len() > 10 && text.ends_with(".\n"), "{line:?}: {code} {text}");
    }
}

#[test]
fn no_number_makes_one_of_them_fall_over() {
    for c in ALL {
        let at = c.fields.iter().map(|f| f.at).collect::<Vec<_>>();
        for i in 0..at.len() {
            for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1., 0., 1e-300, 1e-30, 1e-9, 0.5, 1., 2., 7., 1e9, 1e30, 1e300, f64::MAX] {
                let mut v = at.clone();
                v[i] = x;
                if let Ok(o) = c.run(&v) {
                    assert!(o.iter().all(|o| o.value.is_finite()), "{} {}={x}", c.id, c.fields[i].name);
                }
            }
        }
        let keys = c.fields.iter().map(|f| key(f.name)).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(keys.len(), c.fields.len(), "{}: two inputs have one name", c.id);
    }
}

#[test]
fn the_program_ends_with_the_code() {
    let end = |line: &[&str]| std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).arg("calc").args(line).output().unwrap();
    let o = end(&["spacing", "voltage=48", "where=B4", "gap=0.2mm"]);
    assert_eq!(o.status.code(), Some(3), "{}", String::from_utf8_lossy(&o.stdout));
    assert!(String::from_utf8_lossy(&o.stdout).starts_with("FAIL: 1 of 1"));
    assert_eq!(end(&["spacing", "voltage=48", "where=B4", "gap=0.3mm"]).status.code(), Some(0));
    let o = end(&["spacing", "voltage=many"]);
    assert_eq!((o.status.code(), o.stdout.is_empty()), (Some(2), true));
}
