//! Circuits whose answer is known in closed form, against what the simulator gives at every point it stores.
//! Each expected value comes from the formula beside it, never from a run.

use std::f64::consts::TAU;
use std::sync::atomic::AtomicBool;

use quarter_spice::{C64, Circuit, Plot, run};

fn plots(text: &str) -> Vec<Plot> {
    let c = Circuit::parse(text, &|_| None).unwrap_or_else(|f| panic!("{f:#?}"));
    run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:#?}"))
}

/// Every stored point of a curve is within `tol` of the closed form. No reading between points.
#[track_caller]
fn within(p: &Plot, name: &str, tol: f64, want: impl Fn(f64) -> f64) {
    let s = p.get(name).unwrap_or_else(|| panic!("no {name}"));
    assert_eq!(s.values.len(), p.x.len());
    assert!(p.x.len() > 3, "only {} points", p.x.len());
    let (mut miss, mut at) = (0., 0.);
    for (t, v) in p.x.iter().zip(&s.values) {
        let off = (v - want(*t)).abs();
        // Written this way so that a value that is no number counts as a miss.
        if !(off <= miss) {
            (miss, at) = (off, *t);
        }
    }
    assert!(miss <= tol, "{name} is off by {miss:e} at t={at:e} ({} points)", p.x.len());
}

// ---------- sources with sharp edges

/// A step of 1 V into R and C at t = 0: v = 1 - exp(-t/RC), RC = 1 ms.
/// A pulse written without a rise time is the most common way to ask for it.
#[test]
fn a_pulse_with_no_rise_time_still_steps() {
    let p = &plots("rc\nV1 in 0 PULSE(0 1 0 0 0 1 2)\nR1 in out 1k\nC1 out 0 1u\n.tran 5m\n")[0];
    assert_eq!((p.x[0], p.get("V(in)").unwrap().values[0]), (0., 0.), "before the edge the source is at its first value");
    within(p, "V(out)", 2e-3, |t| 1. - (-t / 1e-3).exp());
    let p = &plots("rc\nV1 in 0 PULSE(0 1 1m 0 0 1 2)\nR1 in out 1k\nC1 out 0 1u\n.tran 5m\n")[0];
    within(p, "V(out)", 2e-3, |t| if t <= 1e-3 { 0. } else { 1. - (-(t - 1e-3) / 1e-3).exp() });
    let p = &plots("i\nI1 0 a PULSE(0 1m 1m 0 0 1 2)\nR1 a 0 1k\nC1 a 0 1u\n.tran 5m\n")[0];
    within(p, "V(a)", 2e-3, |t| if t <= 1e-3 { 0. } else { 1. - (-(t - 1e-3) / 1e-3).exp() });
}

/// A square wave of 1 kHz with sharp edges into RC = 0.2 ms, from rest. Within each half period the output is
/// an exponential toward 1 or toward 0 from where the half before left it.
#[test]
fn a_square_wave_with_sharp_edges_charges_and_discharges() {
    let p = &plots("sq\nV1 in 0 PULSE(0 1 0 0 0 0.5m 1m)\nR1 in out 1k\nC1 out 0 200n\n.tran 10m\n")[0];
    let tau = 2e-4;
    let exact = |t: f64| {
        let (mut v, mut at, mut high) = (0f64, 0f64, true);
        loop {
            let goal = if high { 1. } else { 0. };
            if t <= at + 0.5e-3 {
                return goal + (v - goal) * (-(t - at) / tau).exp();
            }
            v = goal + (v - goal) * (-0.5e-3 / tau).exp();
            at += 0.5e-3;
            high = !high;
        }
    };
    within(p, "V(out)", 4e-3, exact);
}

/// A sawtooth of 1 kHz: it climbs for the whole period and falls in no time. At the end of a period it still stands at
/// the top, and the fall comes after it. Read as the first value of the next period, the fall began one step early.
#[test]
fn a_sawtooth_falls_after_its_period_and_not_before() {
    let saw = "saw\nV1 in 0 PULSE(0 1 0 1m 0 0 1m)\nR1 in out 1k\nC1 out 0 200n\n";
    // Where in its period a moment lies: 1 at the end of one, and not 0 of the next.
    let part = |t: f64| if t <= 0. { (0., 0.) } else { let n = (t / 1e-3 - 1e-9).ceil() - 1.; (n, t / 1e-3 - n) };
    let p = &plots(&format!("{saw}.tran 5m\n"))[0];
    assert!((1..=5).all(|n| p.x.iter().any(|t| (t - f64::from(n) * 1e-3).abs() < 1e-12)), "a point at the end of each period");
    within(p, "V(in)", 1e-6, |t| part(t).1);
    // Behind R and C with tau = RC = 0.2 ms, within a period that begins at v0, with s from its begin and T its length:
    // v = (s - tau (1 - exp(-s/tau))) / T + v0 exp(-s/tau).
    let tau = 2e-4;
    let climb = |v0: f64, s: f64| (s - tau * (1. - (-s / tau).exp())) / 1e-3 + v0 * (-s / tau).exp();
    within(p, "V(out)", 4e-3, |t| { let (n, s) = part(t); climb((0..n as usize).fold(0., |v, _| climb(v, 1e-3)), s * 1e-3) });
    // Also after hundreds of periods, where the moment of an edge is off by its last digits.
    within(&plots(&format!("{saw}.tran 0 300m 295m\n"))[0], "V(in)", 1e-6, |t| part(t).1);
}

/// A pulse as long as its period never ends, so after the first edge the source stands still.
#[test]
fn a_pulse_that_fills_its_period_never_falls() {
    let p = &plots("full\nV1 in 0 PULSE(0 1 0 0 0 1m 1m)\nR1 in out 1k\nC1 out 0 1u\n.tran 5m\n")[0];
    within(p, "V(in)", 1e-9, |t| if t <= 0. { 0. } else { 1. });
    within(p, "V(out)", 2e-3, |t| 1. - (-t / 1e-3).exp());
}

/// Two periods, and then the first value: the second sawtooth has its whole climb.
#[test]
fn a_counted_sawtooth_ends_after_its_last_climb() {
    let p = &plots("two\nV1 in 0 PULSE(0 1 0 1m 0 0 1m 2)\nR1 in 0 1k\n.tran 4m\n")[0];
    within(p, "V(in)", 1e-6, |t| if t <= 0. || t > 2e-3 * (1. + 1e-9) { 0. } else { let n = (t / 1e-3 - 1e-9).ceil() - 1.; t / 1e-3 - n });
}

// ---------- start values

/// Two equal coils of 1 mH, coupled by k = 0.5, each closed by 1 ohm; the first starts with 1 A.
/// With M = kL the sum of the currents dies with (L+M)/R = 1.5 ms and their difference with (L-M)/R = 0.5 ms:
/// i1 = (exp(-t/1.5m) + exp(-t/0.5m)) / 2, i2 = (exp(-t/1.5m) - exp(-t/0.5m)) / 2.
#[test]
fn coupled_coils_keep_their_start_current() {
    let p = &plots("k\nL1 a 0 1m ic=1\nR1 a 0 1\nL2 b 0 1m\nR2 b 0 1\nK1 L1 L2 0.5\n.tran 0 3m 0 uic\n")[0];
    within(p, "I(L1)", 5e-3, |t| 0.5 * (-t / 1.5e-3).exp() + 0.5 * (-t / 0.5e-3).exp());
    within(p, "I(L2)", 5e-3, |t| 0.5 * (-t / 1.5e-3).exp() - 0.5 * (-t / 0.5e-3).exp());
    // The same with the coil that has the current written second.
    let p = &plots("k\nL2 b 0 1m\nR2 b 0 1\nL1 a 0 1m ic=1\nR1 a 0 1\nK1 L1 L2 0.5\n.tran 0 3m 0 uic\n")[0];
    within(p, "I(L1)", 5e-3, |t| 0.5 * (-t / 1.5e-3).exp() + 0.5 * (-t / 0.5e-3).exp());
    within(p, "I(L2)", 5e-3, |t| 0.5 * (-t / 1.5e-3).exp() - 0.5 * (-t / 0.5e-3).exp());
}

// ---------- step sizes

/// R and C behind a ramp from 0 to 1 V that takes `tr`: while it rises v = (t - tau (1 - exp(-t/tau))) / tr,
/// and after it v = 1 - (tau/tr) (1 - exp(-tr/tau)) exp(-(t - tr)/tau).
fn ramp_rc(t: f64, tr: f64, tau: f64) -> f64 {
    if t <= tr { (t - tau * (1. - (-t / tau).exp())) / tr } else { 1. - tau / tr * (1. - (-tr / tau).exp()) * (-(t - tr) / tau).exp() }
}

/// The natural answer of R, L and C in one loop, from 1 V on the capacitor and no current:
/// with a = R/2L and w0 = 1/sqrt(LC), the three cases of the textbook.
fn rlc(t: f64, a: f64, w0: f64) -> f64 {
    if (a - w0).abs() < 1e-6 * w0 {
        (-a * t).exp() * (1. + a * t)
    } else if a < w0 {
        let w = (w0 * w0 - a * a).sqrt();
        (-a * t).exp() * ((w * t).cos() + a / w * (w * t).sin())
    } else {
        let d = (a * a - w0 * w0).sqrt();
        let (s1, s2) = (-a + d, -a - d);
        (s1 * (s2 * t).exp() - s2 * (s1 * t).exp()) / (s1 - s2)
    }
}

/// A time constant far shorter than the run: 10 ns and 100 ns of a wire's capacitance, looked at over 10 ms.
/// The first points after the edge must be right too, since a person zooms in on them.
#[test]
fn a_fast_edge_in_a_long_run_is_right_from_its_first_point() {
    for (c, tau) in [("10p", 1e-8), ("100p", 1e-7), ("1n", 1e-6)] {
        let p = &plots(&format!("rc\nV1 in 0 PULSE(0 1 0 1n 1n 1 2)\nR1 in out 1k\nC1 out 0 {c}\n.tran 10m\n"))[0];
        within(p, "V(out)", 5e-3, |t| ramp_rc(t, 1e-9, tau));
    }
}

/// A capacitor of 10 nF with 1 V on it empties into 1 k: v = exp(-t / 10 us), in a run of 10 ms.
#[test]
fn a_start_value_decays_right_from_its_first_point() {
    let p = &plots("rc\nR1 a 0 1k\nC1 a 0 10n ic=1\n.tran 0 10m 0 uic\n")[0];
    within(p, "V(a)", 5e-3, |t| (-t / 1e-5).exp());
}

/// 1 uF, 1 mH and 10 k in a loop: the poles are at about -100 /s and -1e7 /s. The current of the coil rises
/// with the fast one and then follows the slow one: i = -C dv/dt = -C s1 s2 (exp(s2 t) - exp(s1 t)) / (s1 - s2).
#[test]
fn a_stiff_loop_has_the_right_current_from_its_first_point() {
    let w0 = 1. / (1e-3f64 * 1e-6).sqrt();
    let a = 1e4 / 2e-3;
    let p = &plots("rlc\nC1 a 0 1u ic=1\nL1 a b 1m\nR1 b 0 10k\n.tran 0 50m 0 uic\n")[0];
    within(p, "V(a)", 3e-3, |t| rlc(t, a, w0));
    let d = (a * a - w0 * w0).sqrt();
    let (s1, s2) = (-a + d, -a - d);
    // The largest current is close to 1 V / 10 k = 100 uA; 0.3 % of that.
    within(p, "I(L1)", 3e-7, |t| -1e-6 * s1 * s2 * ((s2 * t).exp() - (s1 * t).exp()) / (s1 - s2));
}

// ---------- what was right already, kept right

/// Series R = 10 and L = 1 mH behind a step: i = (1/R) (1 - exp(-t R/L)), here with the 1 ns ramp of the source.
#[test]
fn a_coil_charges_through_a_resistor() {
    let p = &plots("rl\nV1 in 0 PULSE(0 1 0 1n 1n 1 2)\nR1 in a 10\nL1 a 0 1m\n.tran 1m\n")[0];
    within(p, "I(L1)", 2e-4, |t| 0.1 * ramp_rc(t, 1e-9, 1e-4));
    // And one that starts with 1 A empties into 10 ohm: i = exp(-t R/L), v = -R i.
    let p = &plots("rl\nL1 a 0 1m ic=1\nR1 a 0 10\n.tran 0 1m 0 uic\n")[0];
    within(p, "I(L1)", 2e-3, |t| (-t / 1e-4).exp());
    within(p, "V(a)", 2e-2, |t| -10. * (-t / 1e-4).exp());
}

/// Start values in each way they can be written. RC = 1 ms throughout.
#[test]
fn start_values_are_kept_in_every_way_they_are_written() {
    // On a node, with the point of rest worked out around it: v = exp(-t/RC), and the first point is t = 0.
    let p = &plots("rc\nR1 out 0 1k\nC1 out 0 1u\n.ic V(out)=1\n.tran 5m\n")[0];
    assert_eq!(p.x[0], 0.);
    within(p, "V(out)", 2e-3, |t| (-t / 1e-3).exp());
    // The same against a source of 5 V: v = 5 - 4 exp(-t/RC).
    let p = &plots("rc\nV1 in 0 5\nR1 in out 1k\nC1 out 0 1u\n.ic V(out)=1\n.tran 5m\n")[0];
    within(p, "V(out)", 5e-3, |t| 5. - 4. * (-t / 1e-3).exp());
    // On a node, with no point of rest: v = 2 exp(-t/RC).
    let p = &plots("rc\nR1 a 0 1k\nC1 a 0 1u\n.ic V(a)=2\n.tran 0 5m 0 uic\n")[0];
    within(p, "V(a)", 4e-3, |t| 2. * (-t / 1e-3).exp());
    // No point of rest and nothing written: the capacitor is empty, v = 5 (1 - exp(-t/RC)).
    let p = &plots("rc\nV1 in 0 5\nR1 in out 1k\nC1 out 0 1u\n.tran 0 5m 0 uic\n")[0];
    within(p, "V(out)", 1e-2, |t| 5. * (1. - (-t / 1e-3).exp()));
    // At rest it stays at rest: 5 V over 1 k and 1 k.
    let p = &plots("rc\nV1 in 0 5\nR1 in out 1k\nC1 out 0 1u\nL1 out b 1m\nR2 b 0 1k\n.tran 5m\n")[0];
    within(p, "V(out)", 1e-9, |_| 2.5);
    within(p, "I(L1)", 1e-12, |_| 2.5e-3);
}

/// 1 uF and 1 mH with 10 ohm, 2 sqrt(L/C) and 200 ohm: it rings, just does not ring, and creeps.
#[test]
fn an_rlc_loop_follows_all_three_textbook_cases() {
    let w0 = 1. / (1e-3f64 * 1e-6).sqrt();
    for res in [10., 2. * (1e-3f64 / 1e-6).sqrt(), 200.] {
        let p = &plots(&format!("rlc\nC1 a 0 1u ic=1\nL1 a b 1m\nR1 b 0 {res}\n.tran 0 2m 0 uic\n"))[0];
        within(p, "V(a)", 3e-3, |t| rlc(t, res / 2e-3, w0));
    }
}

/// A sine of 1 kHz into a low pass with its corner at 1 kHz, from rest. With A = 1/sqrt(1 + (w tau)^2) and
/// phi = atan(w tau): v = A (sin(wt - phi) + sin(phi) exp(-t/tau)). Begun at its top (a phase of 90 degrees) the
/// capacitor rests at 1 V first, and v = A cos(wt - phi) + (1 - A cos(phi)) exp(-t/tau).
#[test]
fn a_sine_into_a_low_pass_has_the_right_size_delay_and_run_in() {
    let tau = 1e3 * 159.154943e-9;
    let w = TAU * 1e3;
    let (amp, phi) = (1. / (1. + (w * tau).powi(2)).sqrt(), (w * tau).atan());
    let p = &plots("s\nV1 in 0 SIN(0 1 1k)\nR1 in out 1k\nC1 out 0 159.154943n\n.tran 5m\n")[0];
    within(p, "V(out)", 3e-3, |t| amp * ((w * t - phi).sin() + phi.sin() * (-t / tau).exp()));
    let p = &plots("s\nV1 in 0 SIN(0 1 1k 0 0 90)\nR1 in out 1k\nC1 out 0 159.154943n\n.tran 5m\n")[0];
    within(p, "V(out)", 3e-3, |t| amp * (w * t - phi).cos() + (1. - amp * phi.cos()) * (-t / tau).exp());
}

/// The sources as their definitions say, and the limits of the steps.
#[test]
fn sources_and_step_limits_are_as_written() {
    // A ramp drawn with points, into RC = 0.2 ms.
    let p = &plots("r\nV1 in 0 PWL(0 0 1m 1 2m 1)\nR1 in out 1k\nC1 out 0 200n\n.tran 2m\n")[0];
    within(p, "V(out)", 2e-3, |t| ramp_rc(t, 1e-3, 2e-4));
    // EXP(v1 v2 td1 tau1 td2 tau2): up from td1 with tau1, and from td2 back with tau2.
    let p = &plots("e\nV1 in 0 EXP(0 1 1m 1m 3m 0.5m)\nR1 in 0 1k\n.tran 6m\n")[0];
    within(p, "V(in)", 1e-9, |t| {
        let up = if t > 1e-3 { 1. - (-(t - 1e-3) / 1e-3).exp() } else { 0. };
        let down = if t > 3e-3 { 1. - (-(t - 3e-3) / 0.5e-3).exp() } else { 0. };
        up - down
    });
    // SIN(offset size frequency delay damping): still until the delay, then a sine that dies.
    let p = &plots("e\nV1 in 0 SIN(0.5 2 1k 1m 500 0)\nR1 in 0 1k\n.tran 4m\n")[0];
    within(p, "V(in)", 1e-9, |t| if t < 1e-3 { 0.5 } else { 0.5 + 2. * (-(t - 1e-3) * 500.).exp() * (TAU * 1e3 * (t - 1e-3)).sin() });
    assert!(p.x.windows(2).all(|w| w[1] - w[0] <= 1e-3 / 40. * 1.0001), "a sine has 40 points to the period at least");
    // The fourth number of .tran is the longest step, the third is where the curves begin.
    let p = &plots("rc\nV1 in 0 PULSE(0 1 0 1n 1n 1 2)\nR1 in out 1k\nC1 out 0 1u\n.tran 0 5m 0 10u\n")[0];
    assert!(p.x.windows(2).all(|w| w[1] - w[0] <= 10e-6 * 1.0001));
    within(p, "V(out)", 1e-3, |t| ramp_rc(t, 1e-9, 1e-3));
    let p = &plots("rc\nV1 in 0 PULSE(0 1 0 1n 1n 1 2)\nR1 in out 1k\nC1 out 0 1u\n.tran 0 5m 2m\n")[0];
    assert!(p.x[0] >= 2e-3 * (1. - 1e-9) && p.x[0] < 2.1e-3, "{}", p.x[0]);
    within(p, "V(out)", 2e-3, |t| ramp_rc(t, 1e-9, 1e-3));
}

// ---------- small signals

const J: C64 = C64::new(0., 1.);

fn r(v: f64) -> C64 {
    C64::real(v)
}

fn phasor(p: &Plot, name: &str, i: usize) -> C64 {
    let s = p.get(name).unwrap_or_else(|| panic!("no {name}"));
    C64::new(s.values[i], s.imag[i])
}

#[track_caller]
fn same(got: C64, want: C64) {
    assert!((got - want).abs() <= 1e-9 * want.abs(), "{got:?} is not {want:?}");
}

/// L, C and R in a row: I = V / (R + jwL + 1/(jwC)), the same in every part, and into the source the other way.
#[test]
fn a_series_rlc_has_one_current_at_every_frequency() {
    let p = &plots("bp\nV1 in 0 AC 1\nL1 in a 10m\nC1 a out 100n\nR1 out 0 50\n.ac dec 25 100 1Meg\n")[0];
    assert_eq!(p.x.len(), 101);
    for (i, f) in p.x.iter().enumerate() {
        let w = TAU * f;
        let cur = r(1.) / (r(50.) + J * w * 10e-3 + r(1.) / (J * w * 100e-9));
        same(phasor(p, "V(out)", i), cur * 50.);
        for name in ["I(R1)", "I(L1)", "I(C1)"] {
            same(phasor(p, name, i), cur);
        }
        same(phasor(p, "I(V1)", i), -cur);
    }
}

/// R, L and C side by side, fed by a current of 2 A at 30 degrees: V = I / (1/R + 1/(jwL) + jwC).
#[test]
fn a_parallel_rlc_follows_a_current_with_a_phase() {
    let p = &plots("par\nI1 0 a AC 2 30\nR1 a 0 1k\nL1 a 0 10m\nC1 a 0 1u\n.ac dec 10 100 100k\n")[0];
    for (i, f) in p.x.iter().enumerate() {
        let w = TAU * f;
        same(phasor(p, "V(a)", i), C64::polar(2., 30.) / (r(1e-3) + r(1.) / (J * w * 10e-3) + J * w * 1e-6));
    }
}

/// Two coils coupled by k = 0.5, M = k sqrt(L1 L2). The load brings w^2 M^2 / (R2 + jwL2) back into the first
/// loop, and the voltage over the load is jwM I1 R2 / (R2 + jwL2).
#[test]
fn a_loose_transformer_reflects_its_load() {
    let p = &plots("x\nV1 in 0 AC 1\nR1 in p 10\nL1 p 0 1m\nL2 s 0 4m\nK1 L1 L2 0.5\nR2 s 0 100\n.ac dec 10 100 100k\n")[0];
    let m = 0.5 * (1e-3f64 * 4e-3).sqrt();
    for (i, f) in p.x.iter().enumerate() {
        let w = TAU * f;
        let z2 = r(100.) + J * w * 4e-3;
        let i1 = r(1.) / (r(10.) + J * w * 1e-3 + r(w * w * m * m) / z2);
        same(phasor(p, "V(s)", i), J * w * m * i1 * 100. / z2);
    }
}

/// The frequencies of each kind of sweep, and a small signal asked for beside a run over time.
#[test]
fn the_sweeps_stand_where_they_are_asked() {
    let x = |cmd: &str| plots(&format!("g\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 1u\n{cmd}\n")).remove(0).x;
    let near = |a: &[f64], b: &[f64]| assert!(a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-9 * y), "{a:?} is not {b:?}");
    near(&x(".ac lin 5 100 500"), &[100., 200., 300., 400., 500.]);
    near(&x(".ac oct 2 100 400"), &[100., 100. * 2f64.sqrt(), 200., 200. * 2f64.sqrt(), 400.]);
    near(&x(".ac dec 2 10 1k"), &[10., 10. * 10f64.sqrt(), 100., 100. * 10f64.sqrt(), 1000.]);
    let all = plots("rc\nV1 in 0 PULSE(0 1 0 1n 1n 1 2) AC 1\nR1 in out 1k\nC1 out 0 1u\n.tran 5m\n.ac dec 10 1 10k\n");
    assert_eq!(all.len(), 2);
    for (i, f) in all[1].x.iter().enumerate() {
        same(phasor(&all[1], "V(out)", i), r(1.) / (r(1.) + J * (TAU * f * 1e-3)));
    }
}
