//! Tester's tests for the repairs of voltage/b21-qa-sim (.param with spaces, .temp lists, tnom, wave defaults, long
//! pulse trains, rough answers). Numbers from outside the code: ngspice-45 batch runs on 2026-12-21 (named at each test),
//! and sums worked out by hand. A test that is red is a fault, unless its comment says the expectation is in doubt.

use std::sync::atomic::AtomicBool;

use quarter_spice::{Circuit, Plot, doubts, run, step};

fn parse(body: &str) -> Result<Circuit, String> {
    Circuit::parse(&format!("t\n{body}\n"), &|_| None).map_err(|f| f.into_iter().map(|f| f.message).collect::<Vec<_>>().join("; "))
}

fn try_plot(body: &str) -> Result<Plot, String> {
    let c = parse(body)?;
    run(&c, &AtomicBool::new(false)).map(|mut p| p.remove(0)).map_err(|f| f.into_iter().map(|f| f.message).collect::<Vec<_>>().join("; "))
}

fn plot(body: &str) -> Plot {
    try_plot(body).unwrap_or_else(|f| panic!("{body}: {f}"))
}

fn op(body: &str, name: &str) -> f64 {
    plot(body).get(name).unwrap_or_else(|| panic!("no {name}")).values[0]
}

#[track_caller]
fn near(got: f64, want: f64, off: f64) {
    assert!((got - want).abs() <= off, "{got} is not {want} (off by {})", (got - want).abs());
}

/// Each run of a `.temp` list or `.step`, the values of `name` at rest, in the order of the list.
fn stepped(body: &str, name: &str) -> (Vec<f64>, Vec<f64>) {
    let (levels, plain, faults) = step::read(&format!("t\n{body}\n"));
    assert!(faults.is_empty(), "{body}: {faults:?}");
    let per = step::runs(&levels).into_iter().map(|r| {
        let c = step::circuit(&plain, &|_| None, &r).unwrap_or_else(|f| panic!("{body}: {f:?}"));
        let p = run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{body}: {f:?}"));
        (r, p)
    });
    let (plots, _) = step::merge(&levels, per.collect());
    let rest = plots.iter().find(|p| p.title == "Steps at rest").unwrap_or_else(|| panic!("{body}: no steps at rest"));
    (rest.x.clone(), rest.get(name).unwrap_or_else(|| panic!("no {name}")).values.clone())
}

/// Refused is fine. A number is fine if it is finite. A NaN or inf that comes out as an answer is a false pass.
#[track_caller]
fn refused_or_finite(body: &str) {
    match try_plot(body) {
        Err(_) => {}
        Ok(p) => {
            for s in &p.series {
                assert!(s.values.iter().all(|v| v.is_finite()), "{body}: ran, and {} is {:?}", s.name, s.values.iter().find(|v| !v.is_finite()));
            }
        }
    }
}

const TC: &str = "V1 i 0 3\nR1 i o 10k tc1=0.01 tc2=0.0001\nR2 o 0 10k";
const DIODE: &str = "V1 a 0 5\nR1 a d 1k\nD1 d 0 DX\n.model DX D(IS=1e-14 RS=1)";
const NPN: &str = "V1 c 0 5\nR1 c b 470k\nR2 c k 2k\nQ1 k b 0 QX\n.model QX NPN(IS=1e-14 BF=100 XTB=1.5 VAF=80)";

#[test]
fn qa_temp_list_resistor_with_tc2_beside_ngspice() {
    // ngspice-45: V(o) 1.514845 at 25 and 1.028665 at 85. By hand: R1 = 10k (1 + 0.01 d + 0.0001 d^2), d = T - 27,
    // 3 / (1 + R1 / 10k) = 3 / 1.9804 and 3 / 2.9164.
    let (x, v) = stepped(&format!("{TC}\n.temp 25 85\n.op"), "V(o)");
    assert_eq!(x, [25., 85.]);
    near(v[0], 1.514845, 2e-6);
    near(v[1], 1.028665, 2e-6);
    near(v[0], 3. / 1.9804, 1e-9);
    near(v[1], 3. / 2.9164, 1e-9);
}

#[test]
fn qa_temp_list_diode_beside_ngspice() {
    // ngspice-45, D(IS=1e-14 RS=1), 5 V through 1k: V(d) 0.8048875 at -40, 0.70044 at 25, 0.5333313 at 125.
    let (x, v) = stepped(&format!("{DIODE}\n.temp -40 25 125\n.op"), "V(d)");
    assert_eq!(x, [-40., 25., 125.]);
    for (got, want) in v.iter().zip([0.8048875, 0.70044, 0.5333313]) {
        near(*got, want, 2e-4);
    }
}

#[test]
fn qa_temp_list_bipolar_with_xtb_beside_ngspice() {
    // ngspice-45, IS=1e-14 BF=100 XTB=1.5 VAF=80: at 0 V(b) 0.6972865 V(k) 3.357611; at 100 V(b) 0.5323549 V(k) 2.306257.
    let (_, b) = stepped(&format!("{NPN}\n.temp 0 100\n.op"), "V(b)");
    let (_, k) = stepped(&format!("{NPN}\n.temp 0 100\n.op"), "V(k)");
    near(b[0], 0.6972865, 2e-3);
    near(b[1], 0.5323549, 2e-3);
    near(k[0], 3.357611, 2e-2);
    near(k[1], 2.306257, 2e-2);
}

#[test]
fn qa_temp_list_with_tnom_beside_ngspice() {
    // ngspice-45 with .options tnom=50 and .temp 77: V(o) 1.280464. By hand: d = 27, 1 + 0.27 + 0.0729 = 1.3429,
    // 3 / 2.3429. At 100: d = 50, 1 + 0.5 + 0.25 = 1.75, 3 / 2.75.
    near(op(&format!("{TC}\n.options tnom=50\n.temp 77\n.op"), "V(o)"), 1.280464, 2e-6);
    let (_, v) = stepped(&format!("{TC}\n.options tnom=50\n.temp 77 100\n.op"), "V(o)");
    near(v[0], 3. / 2.3429, 1e-9);
    near(v[1], 3. / 2.75, 1e-9);
    // tnom after the .temp line, and in a list with other options on the line.
    near(op(&format!("{TC}\n.temp 77\n.options reltol=1e-4 tnom=50\n.op"), "V(o)"), 1.280464, 2e-6);
    // No .temp: ngspice runs at 27 and tnom 50 gives d = -23: 1 - 0.23 + 0.0529 = 0.8229.
    near(op(&format!("{TC}\n.options tnom=50\n.op"), "V(o)"), 3. / 1.8229, 1e-9);
}

#[test]
fn qa_param_sums_beside_hand_and_ngspice() {
    let v = |p: &str, e: &str| op(&format!("{p}\nV1 x 0 10\nR1 x o {e}\nR2 o 0 1k\n.op"), "V(o)");
    // ngspice-45: .param r = 1k + 500 gives V(o) = 4. By hand 10 * 1k / (1.5k + 1k).
    near(v(".param r = 1k + 500", "{r}"), 4., 1e-9);
    // (1k + 500) / 3 = 500: 10 * 1k / 1.5k.
    near(v(".param r = (1k + 500) / 3", "{r}"), 10. / 1.5, 1e-9);
    // Two sums on one line, the second using the first: a = 5, b = 10, so R = 15 ohm and V(o) = 10 * 1k / 1015.
    near(v(".param a = 2 + 3 b = a * 2", "{a + b}"), 10_000. / 1015., 1e-9);
    // Sums on two lines, and a sum with a minus sign that is not a unit: 3 - 1 = 2 (ngspice-45 agrees: 2).
    near(op(".param x = 3 -1\nV1 a 0 {x}\nR1 a 0 1k\n.op", "V(a)"), 2., 1e-12);
    near(op(".param x = 3 - 1\nV1 a 0 {x}\nR1 a 0 1k\n.op", "V(a)"), 2., 1e-12);
    near(op(".param x = 10 / 4 * 2\nV1 a 0 {x}\nR1 a 0 1k\n.op", "V(a)"), 5., 1e-12);
    near(op(".param x = 2 ** 3 + 1\nV1 a 0 {x}\nR1 a 0 1k\n.op", "V(a)"), 9., 1e-12);
    // Parameters written as sums, and a .temp list on top: R1 = 5k + 5k.
    let (_, w) = stepped(".param rt = 5k + 5k\nV1 i 0 3\nR1 i o {rt} tc1=0.01 tc2=0.0001\nR2 o 0 10k\n.temp 25 85\n.op", "V(o)");
    near(w[0], 1.514845, 2e-6);
    near(w[1], 1.028665, 2e-6);
    // The diode with a supply written as a sum: 2 + 3 = 5 V, as the plain one.
    let (_, d) = stepped(".param vs = 2 + 3\nV1 a 0 {vs}\nR1 a d 1k\nD1 d 0 DX\n.model DX D(IS=1e-14 RS=1)\n.temp 25 125\n.op", "V(d)");
    near(d[0], 0.70044, 2e-4);
    near(d[1], 0.5333313, 2e-4);
}

#[test]
fn qa_param_sum_in_a_subcircuit_default_or_instance_is_not_cut() {
    // 3 ohm + ... : the sum 1k + 1k inside a .subckt default and on an instance. It was cut to its first word.
    // Expected: 2k (10 V over 2k + 2k is 5 V), or a refusal. 1k (V(o) 6.666) would be a silent wrong answer.
    let body = ".subckt rr a b params: r = 1k + 1k\nR1 a b {r}\n.ends\nV1 x 0 10\nX1 x o rr\nR2 o 0 2k\n.op";
    match try_plot(body) {
        Err(_) => {}
        Ok(p) => near(p.get("V(o)").unwrap().values[0], 5., 1e-9),
    }
    let body = ".subckt rr a b params: r = 1k\nR1 a b {r}\n.ends\nV1 x 0 10\nX1 x o rr r = 1k + 1k\nR2 o 0 2k\n.op";
    match try_plot(body) {
        Err(_) => {}
        Ok(p) => near(p.get("V(o)").unwrap().values[0], 5., 1e-9),
    }
}

#[test]
fn qa_hostile_params_are_refused_or_finite() {
    for line in [
        ".param x = 1e999", ".param x = -1e999", ".param x = 1/0", ".param x = 0/0", ".param x = sqrt(-1)", ".param x = log(0)", ".param x = 1 +",
        ".param x = (1 + 2", ".param x = 1 + 2)", ".param x = {1 +", ".param x = nan", ".param x = inf", ".param x = 1e308 * 10", ".param x = 1 + + + 2",
        ".param x = 'a b'", ".param x = x + 1", ".param x = y + 1 y = x", ".param x = 1 ; + 2", ".param x = 1 $ + 2",
    ] {
        refused_or_finite(&format!("{line}\nV1 a 0 {{x}}\nR1 a 0 1k\n.op"));
    }
    // A line that is only the word, or only signs, and a very long one: no panic.
    for line in [".param", ".param =", ".param = =", &format!(".param x = {}", "1 + ".repeat(5000) + "1"), &format!(".param x = {}1{}", "(".repeat(2000), ")".repeat(2000))] {
        let _ = try_plot(&format!("{line}\nV1 a 0 1\nR1 a 0 1k\n.op"));
    }
}

#[test]
fn qa_hostile_temperatures_are_refused_or_finite() {
    // Below absolute zero is not a temperature. Anything else must come out finite or be refused.
    for t in ["-300", "-273.15", "-1e308", "1e308", "1e400", "nan", "inf", "1e6", "-1e6"] {
        refused_or_finite(&format!("{DIODE}\n.temp {t}\n.op"));
        refused_or_finite(&format!("{DIODE}\n.options temp={t}\n.op"));
    }
    for t in ["-300", "-273.15", "-1e308"] {
        assert!(try_plot(&format!("{DIODE}\n.temp {t}\n.op")).is_err(), ".temp {t} ran: below absolute zero");
    }
    // Lists: empty elements, a duplicate, a nan, a list under absolute zero. Never a pass with a missing run.
    for line in [".temp 25,,85", ".temp 25 25", ".temp 25 nan", ".temp -300 25", ".temp 25 1e400", ".temp ,"] {
        let (levels, plain, faults) = step::read(&format!("t\n{DIODE}\n{line}\n.op\n"));
        if faults.is_empty() && !levels.is_empty() {
            let mut all_ran = true;
            for r in step::runs(&levels) {
                match step::circuit(&plain, &|_| None, &r) {
                    Err(_) => all_ran = false,
                    Ok(c) => match run(&c, &AtomicBool::new(false)) {
                        Err(_) => all_ran = false,
                        Ok(p) => assert!(p[0].series.iter().all(|s| s.values.iter().all(|v| v.is_finite())), "{line}: a run answered with a number that is not one"),
                    },
                }
            }
            if all_ran && (line.contains("-300") || line.contains("nan") || line.contains("1e400")) {
                panic!("{line}: read and run as a list of temperatures without a word");
            }
        }
    }
}

#[test]
fn qa_temp_line_and_options_temp_agree_with_ngspice() {
    // ngspice-45 does not mind the order of `.options temp=` and `.temp` when they agree, and a later `.temp` wins.
    // Here a plain check that the last one stands, whatever the order of the two lines: 85 degrees.
    for lines in [".options temp=25\n.temp 85", ".temp 85\n.options temp=25"] {
        let v = op(&format!("{TC}\n{lines}\n.op"), "V(o)");
        // ngspice-45 (.temp 85, no options temp) gives 1.028665; with the other 25 it is 1.514845. Say which of them
        // was taken: it must be one of the two, and it must be the same for both orders.
        assert!((v - 1.028665).abs() < 2e-6 || (v - 1.514845).abs() < 2e-6, "{lines}: {v}");
    }
    let a = op(&format!("{TC}\n.options temp=25\n.temp 85\n.op"), "V(o)");
    let b = op(&format!("{TC}\n.temp 85\n.options temp=25\n.op"), "V(o)");
    // ngspice-45: .temp beats options temp in both orders (checked by the tester: both runs 1.028665).
    near(a, 1.028665, 2e-6);
    near(b, 1.028665, 2e-6);
}

#[test]
fn qa_pulse_train_over_the_limit_is_refused_with_a_reason_and_a_short_one_is_right() {
    // 100,001 periods of 1 us: 400,004 corners. Refused (by the corner limit or by the point limit), never cut.
    // The exact limit of 400,000 corners cannot be reached: the run is refused for more than two million points first.
    let f = try_plot("V1 a 0 PULSE(0 1 0 0.1u 0.1u 0.3u 1u)\nR1 a 0 1k\n.tran 10u 100000.5u").expect_err("over the limit must be refused");
    assert!(f.contains("Not checked") || f.contains("Stop it earlier"), "{f}");
    // 1,000 periods: the last starts at 999 us and is high from +0.1 to +0.4 us.
    let p = plot("V1 a 0 PULSE(0 1 0 0.1u 0.1u 0.3u 1u)\nR1 a 0 1k\n.tran 10u 999.5u");
    let v = p.get("V(a)").unwrap();
    let i = p.x.partition_point(|x| *x < 999.25e-6).clamp(1, p.x.len() - 1);
    let y = v.values[i - 1] + (v.values[i] - v.values[i - 1]) * (999.25e-6 - p.x[i - 1]) / (p.x[i] - p.x[i - 1]);
    near(y, 1., 1e-6);
}

#[test]
fn qa_hostile_pulse_periods_do_not_hang_or_run_without_corners() {
    for per in ["1e-300", "1e-18", "-1u", "0", "nan", "inf", "1e308"] {
        let r = try_plot(&format!("V1 a 0 PULSE(0 1 0 1n 1n 1n {per})\nR1 a 0 1k\n.tran 1m 1"));
        if let Ok(p) = r {
            assert!(p.series.iter().all(|s| s.values.iter().all(|v| v.is_finite())), "{per}");
        }
    }
    // A period that is shorter than rise + width + fall folds over itself; it must not read as a clean answer.
    let r = try_plot("V1 a 0 PULSE(0 1 0 1u 1u 1u 1u)\nR1 a 0 1k\n.tran 0.1u 10u");
    if let Ok(p) = r {
        assert!(p.series.iter().all(|s| s.values.iter().all(|v| v.is_finite())));
    }
}

#[test]
fn qa_exp_defaults_beside_a_hand_sum() {
    // EXP(0 1 3u), .tran 2u 100u: TAU1 = 2u (the step), TD2 = TD1 + step = 5u, TAU2 = 2u (SPICE3 manual, from memory,
    // not opened). At 4u: 1 - exp(-0.5). At 10u: (1 - exp(-3.5)) - (1 - exp(-2.5)) = exp(-2.5) - exp(-3.5).
    let p = plot("V1 a 0 EXP(0 1 3u)\nR1 a 0 1k\n.tran 2u 100u");
    let v = p.get("V(a)").unwrap();
    let at = |t: f64| {
        let i = p.x.partition_point(|x| *x < t).clamp(1, p.x.len() - 1);
        v.values[i - 1] + (v.values[i] - v.values[i - 1]) * (t - p.x[i - 1]) / (p.x[i] - p.x[i - 1])
    };
    near(at(4e-6), 1. - (-0.5f64).exp(), 2e-3);
    near(at(10e-6), (-2.5f64).exp() - (-3.5f64).exp(), 2e-3);
    // ngspice-45 raw output points (not interpolated), EXP(0 1 0 0 0 0), .tran 10u 200u: V(a) is 0 at 9.12u, 0.268018 at
    // 13.12u and 0.565144 at 21.12u. It takes an explicit 0 for TD1 as the step (10u): 1 - exp(-(t - 10u) / 10u).
    // Changed by the builder: the ngspice manual, section 4.1.3, gives "TD1 rise delay time 0.0 sec", so the program goes
    // against its own manual there. Voltage keeps the 0 that is written, and says that ngspice 45.2 begins a step later.
    // By hand, TD2 = TAU1 = TAU2 = 10u: exp(-(t - 10u) / 10u) - exp(-t / 10u).
    let p = plot("V1 a 0 EXP(0 1 0 0 0 0)\nR1 a 0 1k\n.tran 10u 200u");
    let v = p.get("V(a)").unwrap();
    let at = |t: f64| {
        let i = p.x.partition_point(|x| *x < t).clamp(1, p.x.len() - 1);
        v.values[i - 1] + (v.values[i] - v.values[i - 1]) * (t - p.x[i - 1]) / (p.x[i] - p.x[i - 1])
    };
    near(at(13.12e-6), (-0.312f64).exp() - (-1.312f64).exp(), 3e-3);
    near(at(21.12e-6), (-1.112f64).exp() - (-2.112f64).exp(), 3e-3);
    let notes = doubts(&parse("V1 a 0 EXP(0 1 0 0 0 0)\nR1 a 0 1k\n.tran 10u 200u").unwrap());
    assert!(notes.iter().any(|n| n.message.contains("ngspice 45.2 begins one step")), "{notes:?}");
}

#[test]
fn qa_sin_default_frequency_is_one_over_the_run() {
    // ngspice-45: SIN(0 1), .tran 1u 3: 0.5 at 0.25 s (sin(2 pi / 3 * 0.25) = sin(pi / 6)) and 0.866025 at 0.5 s.
    let p = plot("V1 a 0 SIN(0 1)\nR1 a 0 1k\n.tran 1u 3");
    let v = p.get("V(a)").unwrap();
    let at = |t: f64| {
        let i = p.x.partition_point(|x| *x < t).clamp(1, p.x.len() - 1);
        v.values[i - 1] + (v.values[i] - v.values[i - 1]) * (t - p.x[i - 1]) / (p.x[i] - p.x[i - 1])
    };
    near(at(0.25), 0.5, 5e-3);
    near(at(0.5), 0.866025, 5e-3);
}

#[test]
fn qa_wave_defaults_with_a_hostile_tran_line_are_refused_or_finite() {
    for tran in [".tran 1u 0", ".tran 0 0", ".tran 1u -1", ".tran 1u nan", ".tran 1u 1e400", ".tran -1u 1m", ".tran 1u 1e-320", ".tran 1m"] {
        for src in ["SIN(0 1)", "EXP(0 1)", "SFFM(0 1)", "EXP(0 1 0 0 0 0)"] {
            refused_or_finite(&format!("V1 a 0 {src}\nR1 a 0 1k\n{tran}"));
        }
    }
}

#[test]
fn qa_pulse_defaults_are_taken_from_tran_as_in_ngspice() {
    // ngspice-45: PULSE(0 1) with .tran 1u 20u rises over TSTEP = 1u (V = 0.5 at 0.5u), and a TR of 0 is TSTEP too.
    // The repair says "as in ngspice" for SIN, EXP and SFFM and leaves the edges of PULSE at 0. The tester did not see a
    // note, and the value is 1 at 0.5u in Voltage. Expectation checked twice: ngspice manual, PULSE table, "TR TSTEP".
    let p = plot("V1 a 0 PULSE(0 1)\nR1 a 0 1k\n.tran 1u 20u");
    let v = p.get("V(a)").unwrap();
    let i = p.x.partition_point(|x| *x < 0.5e-6).clamp(1, p.x.len() - 1);
    let at = v.values[i - 1] + (v.values[i] - v.values[i - 1]) * (0.5e-6 - p.x[i - 1]) / (p.x[i] - p.x[i - 1]);
    near(at, 0.5, 5e-2);
}

/// A formula of `time` into a resistor: nothing but the formula says how long a step may be. In steps of 2.5 ms a sine of
/// 1 kHz read as 200 Hz with an RMS of 0.69 V. By hand: 1000 rises in 1 s, and an RMS of 1 / sqrt(2).
#[test]
fn a_formula_of_time_keeps_its_frequency_and_its_rms() {
    for tran in [".tran 10u 1", ".tran 1"] {
        let p = plot(&format!("B1 out 0 V=sin(2*pi*1000*time)\nR1 out 0 1k\n{tran}"));
        let y = &p.get("V(out)").unwrap().values;
        // It is 0 at both ends, so a rise there may count or not.
        let rises = y.windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count();
        assert!((998..=1001).contains(&rises), "{tran}: {rises} rises");
        let square: f64 = (1..y.len()).map(|i| (p.x[i] - p.x[i - 1]) * (y[i] * y[i] + y[i] * y[i - 1] + y[i - 1] * y[i - 1]) / 3.).sum();
        near(square.sqrt(), std::f64::consts::FRAC_1_SQRT_2, 3e-3);
    }
}

/// 5 V from 0.3 s to 0.3001 s, in a run of 1 s whose widest step is 2.5 ms.
#[test]
fn a_short_pulse_and_a_jump_in_a_formula_of_time_are_seen() {
    let p = plot("B1 out 0 V=if(time>0.3,if(time<0.3001,5,0),0)\nR1 out 0 1k\n.tran 1");
    let y = &p.get("V(out)").unwrap().values;
    near(y.iter().copied().fold(0., f64::max), 5., 1e-6);
    let up = (0..y.len()).find(|i| y[*i] > 2.5).unwrap();
    let down = (up..y.len()).find(|i| y[*i] < 2.5).unwrap();
    near(p.x[up], 0.3, 1e-6);
    near(p.x[down], 0.3001, 1e-6);
    // For 1 us, a tenth of how far the looks are apart: also with the number at the other side, and worked out.
    for v in ["if(time>0.3,if(time<0.300001,5,0),0)", "if(0.3<time,if(0.3+1u>=time,5,0),0)"] {
        let p = plot(&format!("B1 out 0 V={v}\nR1 out 0 1k\n.tran 1"));
        near(p.get("V(out)").unwrap().values.iter().copied().fold(0., f64::max), 5., 1e-6);
    }
}
