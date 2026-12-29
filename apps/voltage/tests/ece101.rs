//! The circuits of a first course in electronics, each against its answer by hand and against ngspice 45.2.
//!
//! Where the second number is from: `tools/check/spice_against_ngspice.py PATH_TO_SIM course` gives the same parts to
//! both programs and prints both answers. ngspice ran with reltol=1e-6, abstol=1e-15, vntol=1e-9 and gmin=1e-15. The
//! numbers below were copied from that run on 2026-12-14.
//!
//! How close is close enough: 1e-6 of the value where nothing moves and 1e-5 over frequency and where a junction
//! conducts, since both programs stop their steps there; 1e-4 in time, since each chooses its own steps. A meter in a
//! course shows three or four digits. By hand the tolerance is written beside the formula, and is wide only where the
//! formula itself leaves something out.

use std::sync::atomic::AtomicBool;

use quarter_spice::{C64, Circuit, Plot, run};

/// An operational amplifier that is nearly ideal: a gain of 100 000 and 10 megohm between its inputs.
const OPAMP: &str = ".subckt oa m p o\nRi p m 10Meg\nE1 o 0 p m 100k\n.ends\n";
const MODELS: &str = ".model DS D(IS=1E-14)
.model DZ D(IS=1E-14 BV=5.1 IBV=5M)
.model NM NMOS(LEVEL=1 VTO=1 KP=200U)
.model NL NMOS(LEVEL=1 VTO=1 KP=200U LAMBDA=0.02)
.model NB NMOS(LEVEL=1 VTO=1 KP=200U LAMBDA=0.02 GAMMA=0.5 PHI=0.6)
.model QI NPN(IS=1E-15 BF=100)
.model QE NPN(IS=1E-15 BF=100 VAF=100)
";
/// k·T/q at 27 °C.
const VT: f64 = 1.380649e-23 * 300.15 / 1.602176634e-19;

fn plot(body: &str) -> Plot {
    let c = Circuit::parse(&format!("t\n{body}\n{OPAMP}{MODELS}"), &|_| None).unwrap_or_else(|f| panic!("{body}: {f:?}"));
    run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{body}: {f:?}")).remove(0)
}

fn rest(p: &Plot, name: &str) -> f64 {
    p.get(name).unwrap_or_else(|| panic!("no {name}")).values[0]
}

fn at(p: &Plot, name: &str, x: f64) -> f64 {
    let s = p.get(name).unwrap_or_else(|| panic!("no {name}"));
    let i = p.x.partition_point(|v| *v < x).clamp(1, p.x.len() - 1);
    s.values[i - 1] + (s.values[i] - s.values[i - 1]) * (x - p.x[i - 1]) / (p.x[i] - p.x[i - 1])
}

/// Over frequency: the value at the point of the grid that is nearest.
fn wave(p: &Plot, name: &str, f: f64) -> C64 {
    let s = p.get(name).unwrap_or_else(|| panic!("no {name}"));
    let i = (0..p.x.len()).min_by(|a, b| (p.x[*a] - f).abs().total_cmp(&(p.x[*b] - f).abs())).unwrap();
    assert!((p.x[i] - f).abs() < 1e-6 * f, "{f} Hz is not on the grid");
    C64 { re: s.values[i], im: s.imag[i] }
}

#[track_caller]
fn near(got: f64, want: f64, rel: f64) {
    assert!((got - want).abs() <= rel * want.abs(), "{got} is not {want}");
}

#[test]
fn a_loaded_divider() {
    let p = plot("V1 in 0 10\nR1 in out 1k\nR2 out 0 2k\nRL out 0 2k");
    // 2k beside 2k is 1k, so half of 10 V. ngspice: 5 V and -5 mA.
    near(rest(&p, "V(out)"), 5., 1e-9);
    near(rest(&p, "I(V1)"), -5e-3, 1e-9);
}

#[test]
fn thevenin_with_a_dependent_source() {
    // A current of 0.25 mS times the voltage over R1 leaves the output.
    // Open: (12 - v)/2k = v/4k + (12 - v)·0.25m gives v = 6 V. Shorted: 12/2k - 12·0.25m = 3 mA. So Rth = 2k.
    let two = "V1 a 0 12\nR1 a b 2k\nR2 b 0 4k\nG1 b 0 a b 0.25m\n";
    let open = rest(&plot(two), "V(b)");
    let short = rest(&plot(&format!("{two}Vs b 0 0")), "I(Vs)");
    // ngspice: 6 V and 3 mA.
    near(open, 6., 1e-9);
    near(short, 3e-3, 1e-9);
    // A load of 2k then takes half of it.
    near(rest(&plot(&format!("{two}RL b 0 {}", open / short)), "V(b)"), 3., 1e-9);
}

#[test]
fn two_sources_add_up_one_by_one() {
    let v = |a: f64, b: f64| rest(&plot(&format!("V1 a 0 {a}\nR1 a x 2k\nR2 x 0 4k\nR3 x b 4k\nV2 b 0 {b}")), "V(x)");
    // Alone, the first sees 2k and 2k: 5 V. The second sees 4k and 4/3 k: -1.5 V. ngspice: 5, -1.5 and 3.5 V.
    near(v(10., 0.), 5., 1e-9);
    near(v(0., -6.), -1.5, 1e-9);
    near(v(10., -6.), 3.5, 1e-9);
}

#[test]
fn three_amplifiers() {
    // With a gain A of 100 000 the answer is short of the ideal one by (1 + Rf/R1)/A, about a ten-thousandth.
    let p = plot("V1 i 0 0.5\nR1 i m 1k\nR2 m o 10k\nX1 m 0 o oa");
    near(rest(&p, "V(o)"), -5., 2e-4);
    near(rest(&p, "V(o)"), -4.99945, 1e-6);
    near(rest(&p, "V(m)"), 4.99945e-5, 1e-6);
    let p = plot("V1 i 0 0.5\nR1 m 0 1k\nR2 m o 10k\nX1 m i o oa");
    near(rest(&p, "V(o)"), 0.5 * 11., 2e-4);
    near(rest(&p, "V(o)"), 5.499395, 1e-6);
    let p = plot("V1 a 0 0.2\nV2 b 0 -0.5\nR1 a m 1k\nR2 b m 2k\nRf m o 10k\nX1 m 0 o oa");
    // -(10·0.2 - 5·0.5) = 0.5 V.
    near(rest(&p, "V(o)"), 0.5, 2e-4);
    near(rest(&p, "V(o)"), 0.49992, 1e-6);
}

#[test]
fn an_integrator_runs_down_a_volt_in_each_millisecond() {
    let p = plot("V1 i 0 PULSE(0 1 0 1n 1n 1 2)\nR1 i m 10k\nC1 m o 100n\nX1 m 0 o oa\n.tran 1u 5m");
    near(at(&p, "V(o)", 1e-3), -1., 1e-4);
    near(at(&p, "V(o)", 1e-3), -0.9999845, 1e-5);
    near(at(&p, "V(o)", 4e-3), -3.999879, 1e-5);
}

#[test]
fn a_diode_and_a_resistor() {
    let p = plot("V1 a 0 5\nR1 a k 1k\nD1 k 0 DS");
    let (v, i) = (rest(&p, "V(k)"), rest(&p, "I(D1)"));
    // Both laws hold at once, the resistor's and the diode's.
    near(i, (5. - v) / 1e3, 1e-6);
    near(i, 1e-14 * ((v / VT).exp() - 1.), 1e-4);
    near(v, 0.6928876, 1e-5);
    near(i, 4.307112e-3, 1e-5);
}

#[test]
fn a_half_wave_rectifier_with_a_capacitor() {
    let p = plot("V1 a 0 SIN(0 10 50)\nD1 a o DS\nC1 o 0 100u\nRL o 0 1k\n.tran 10u 100m 0 10u");
    for (t, want) in [(45e-3, 9.268504), (60e-3, 8.005787), (85e-3, 9.268504)] {
        near(at(&p, "V(o)", t), want, 1e-4);
    }
    // Between the tops only the resistor takes from the capacitor, so it falls with RC = 100 ms.
    near(at(&p, "V(o)", 60e-3) / at(&p, "V(o)", 50e-3), (-0.1f64).exp(), 1e-4);
}

#[test]
fn a_zener_regulator() {
    let p = plot("V1 a 0 12\nR1 a o 470\nD1 0 o DZ\nRL o 0 1k");
    let v = rest(&p, "V(o)");
    // 5 mA at 5.1 V, and VT·ln(i/5 mA) more at another current.
    let i = (12. - v) / 470. - v / 1e3;
    near(v, 5.1 + VT * (i / 5e-3).ln(), 1e-5);
    near(v, 5.116679, 1e-6);
    near(rest(&p, "I(D1)"), -9.528683e-3, 1e-5);
}

const GATE: &str = "Vdd d 0 10\nR1 d g 600k\nR2 g 0 400k\nRd d o 5k\n";

#[test]
fn an_nmos_at_its_bias() {
    // ½·200u·(4 - 1)² = 0.9 mA, so 10 V - 4.5 V.
    let p = plot(&format!("{GATE}M1 o g 0 0 NM W=10u L=10u"));
    near(rest(&p, "V(g)"), 4., 1e-9);
    near(rest(&p, "Id(M1)"), 0.9e-3, 1e-6);
    near(rest(&p, "V(o)"), 5.5, 1e-6);
    // With 2k at the source: 1 mA·(3 - 2k·I)² = I has the answer 1 mA.
    let p = plot(&format!("{GATE}M1 o g s 0 NM W=100u L=10u\nRs s 0 2k"));
    near(rest(&p, "Id(M1)"), 1e-3, 1e-6);
    near(rest(&p, "V(s)"), 2., 1e-6);
    near(rest(&p, "V(o)"), 5., 1e-6);
    // The body at ground raises the threshold, and the channel gives a little with the voltage.
    let p = plot(&format!("{GATE}M1 o g s 0 NB W=100u L=10u\nRs s 0 2k"));
    let (s, o, i) = (rest(&p, "V(s)"), rest(&p, "V(o)"), rest(&p, "Id(M1)"));
    let vt = 1. + 0.5 * ((0.6 + s).sqrt() - 0.6f64.sqrt());
    near(i, 1e-3 * (4. - s - vt).powi(2) * (1. + 0.02 * (o - s)), 1e-5);
    near(s, 1.729091, 1e-6);
    near(o, 5.677272, 1e-6);
    near(i, 8.645456e-4, 1e-6);
}

#[test]
fn the_gain_of_a_common_source() {
    let c = "Vdd d 0 10\nV1 g 0 DC 2 AC 1\nRd d o 5k\nM1 o g 0 0 NL W=100u L=20u\n";
    let v = wave(&plot(&format!("{c}.ac lin 1 1k 1k")), "V(o)", 1e3);
    // At rest: ½·200u·5·1²·(1 + 0.02·Vds), then -gm·(Rd beside ro).
    let o = rest(&plot(c), "V(o)");
    let i = 0.5e-3 * (1. + 0.02 * o);
    near(10. - o, 5e3 * i, 1e-6);
    let (gm, go) = (2. * i, 0.5e-3 * 0.02);
    near(v.re, -gm / (1. / 5e3 + go), 1e-6);
    near(v.abs(), 5.442177, 1e-6);
    near(v.degrees().abs(), 180., 1e-9);
}

const FOUR: &str = "Vcc c 0 12\nR1 c b 40k\nR2 b 0 10k\nRc c k 4k\nRe e 0 1k\n";

#[test]
fn a_transistor_with_four_resistors() {
    let p = plot(&format!("{FOUR}Q1 k b e QI"));
    let (b, e, k, i) = (rest(&p, "V(b)"), rest(&p, "V(e)"), rest(&p, "V(k)"), rest(&p, "Ic(Q1)"));
    // 2.4 V behind 8k, and the base takes a hundredth of the collector current.
    near(b, 2.4 - 8e3 * i / 100., 1e-6);
    near(e, 1.01 * i * 1e3, 1e-6);
    near(k, 12. - 4e3 * i, 1e-6);
    near(i, 1e-15 * ((b - e) / VT).exp(), 1e-4);
    for (got, want) in [(b, 2.277121), (e, 1.551346), (k, 5.856054), (i, 1.535987e-3)] {
        near(got, want, 1e-5);
    }
}

#[test]
fn the_gain_of_a_common_emitter() {
    let v = wave(&plot(&format!("{FOUR}Q1 k b e QE\nCe e 0 1\nCi i b 1\nV1 i 0 AC 1\n.ac lin 1 1k 1k")), "V(k)", 1e3);
    near(v.abs(), 224.8847, 1e-5);
    near(v.degrees(), -179.9995, 1e-5);
    // By hand -gm·Rc with gm = 1.54 mA / 25.9 mV, and ro left out: a few percent too much.
    near(v.abs(), 1.536e-3 / VT * 4e3, 0.08);
}

#[test]
fn steps_into_rc_and_rl() {
    let gone = |x: f64| (-x).exp();
    let p = plot("V1 i 0 PULSE(0 5 0 1n 1n 1 2)\nR1 i o 1k\nC1 o 0 1u\n.tran 1u 5m");
    near(at(&p, "V(o)", 1e-3), 5. * (1. - gone(1.)), 1e-4);
    near(at(&p, "V(o)", 1e-3), 3.160602, 1e-4);
    near(at(&p, "V(o)", 3e-3), 4.751065, 1e-4);
    // The same without a rise time, as most people write it. As in ngspice it is then the step of .tran, 1 us: 3.1597 V
    // there. By hand, a ramp of 1 us into 1 ms: 5 (1 - 1000 (exp(0.001) - 1) exp(-1)) = 3.15968 V.
    let p = plot("V1 i 0 PULSE(0 5)\nR1 i o 1k\nC1 o 0 1u\n.tran 1u 5m");
    near(at(&p, "V(o)", 1e-3), 5. * (1. - 1000. * 0.001f64.exp_m1() * gone(1.)), 1e-4);
    near(at(&p, "V(o)", 1e-3), 3.1597, 1e-4);
    let p = plot("V1 i 0 PULSE(0 5 0 1n 1n 1 2)\nR1 i o 100\nL1 o 0 10m\n.tran 0.1u 500u");
    near(at(&p, "I(L1)", 1e-4), 0.05 * (1. - gone(1.)), 1e-4);
    near(at(&p, "I(L1)", 1e-4), 0.03160594, 1e-4);
    near(at(&p, "V(o)", 1e-4), 1.839406, 1e-4);
}

#[test]
fn a_series_rlc_under_and_over_damped() {
    let step = |r: &str| plot(&format!("V1 i 0 PULSE(0 1 0 1n 1n 1 2)\nR1 i a {r}\nL1 a o 10m\nC1 o 0 10n\n.tran 0.2u 400u 0 0.2u"));
    // w0 = 1e5 and a = R/2L = 5e3: it swings.
    let p = step("100");
    let (a, w0) = (5e3f64, 1e5f64);
    let w = (w0 * w0 - a * a).sqrt();
    for (t, ngspice) in [(2e-5, 1.333149), (3.2e-5, 1.853203), (1e-4, 1.52934)] {
        near(at(&p, "V(o)", t), 1. - (-a * t).exp() * ((w * t).cos() + a / w * (w * t).sin()), 1e-4);
        near(at(&p, "V(o)", t), ngspice, 1e-4);
    }
    // a = 2.5e5: two plain exponentials, and it never goes over 1.
    let p = step("5k");
    let a = 2.5e5f64;
    let d = (a * a - w0 * w0).sqrt();
    let (s, f) = (a - d, a + d);
    for (t, ngspice) in [(2e-5, 0.3112524), (1e-4, 0.8703057)] {
        near(at(&p, "V(o)", t), 1. - (f * (-s * t).exp() - s * (-f * t).exp()) / (f - s), 1e-4);
        near(at(&p, "V(o)", t), ngspice, 1e-4);
    }
    assert!(p.get("V(o)").unwrap().values.iter().all(|v| *v < 1.));
}

#[test]
fn a_low_pass_and_its_corner() {
    let p = plot("V1 i 0 AC 1\nR1 i o 1k\nC1 o 0 159.154943n\n.ac dec 1 100 10k");
    for (f, size, turn) in [(100., 0.9950372, -5.710593), (1e3, 0.7071068, -45.), (1e4, 0.09950372, -84.28941)] {
        let v = wave(&p, "V(o)", f);
        near(v.abs(), 1. / (1. + (f / 1e3) * (f / 1e3)).sqrt(), 1e-7);
        near(v.degrees(), -(f / 1e3).atan().to_degrees(), 1e-7);
        near(v.abs(), size, 1e-6);
        near(v.degrees(), turn, 1e-6);
    }
    // 10·log10(2) is 3.0103 dB.
    near(wave(&p, "V(o)", 1e3).db(), -3.0103, 1e-5);
}

#[test]
fn a_band_pass_and_both_of_its_corners() {
    // 10 mH, 10 nF and 100 ohm: w0 = 1e5 and R/L = 1e4 wide, so it is 3 dB down at w = ±5e3 + sqrt(5e3² + 1e10).
    let c = "V1 i 0 AC 1\nL1 i a 10m\nC1 a o 10n\nR1 o 0 100\n";
    let one = |f: f64| wave(&plot(&format!("{c}.ac lin 1 {f} {f}")), "V(o)", f);
    let middle = 1e5 / std::f64::consts::TAU;
    near(one(middle).abs(), 1., 1e-9);
    assert!(one(middle).degrees().abs() < 1e-6);
    let root = (25e6f64 + 1e10).sqrt();
    for (w, turn) in [(root - 5e3, 45.), (root + 5e3, -45.)] {
        let v = one(w / std::f64::consts::TAU);
        near(v.db(), -3.0103, 1e-5);
        near(v.degrees(), turn, 1e-7);
    }
    // ngspice beside the corner: 0.7071023 and -45.00036 degrees.
    near(one(16731.1615).abs(), 0.7071023, 1e-6);
    near(one(16731.1615).degrees(), -45.00036, 1e-6);
}

#[test]
fn at_75_degrees() {
    // ngspice: 0.6133796 V over the diode, 5.586298 V at the collector.
    near(rest(&plot("V1 a 0 5\nR1 a k 1k\nD1 k 0 DS\n.options temp=75"), "V(k)"), 0.6133796, 1e-5);
    near(rest(&plot(&format!("{FOUR}Q1 k b e QI\n.options temp=75")), "V(k)"), 5.586298, 1e-5);
}
