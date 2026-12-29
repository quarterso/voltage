//! Noise (.noise), Fourier (.four) and transfer function (.tf), each against a closed form written beside it. No wanted
//! number comes from a run of Voltage.
//!
//! Against ngspice: see `tests/ngspice_noise_four_tf/RESULT.md` (every circuit here, run by both) and
//! `tests/ngspice_fixtures.rs`. Those were added after these closed forms.

use std::f64::consts::{PI, TAU};
use std::sync::atomic::AtomicBool;

use quarter_spice::{Circuit, Plot, run};

const K: f64 = 1.380_649e-23;
const Q: f64 = 1.602_176_634e-19;
/// The temperature of a netlist without .temp: 27 C.
const T: f64 = 300.15;

fn plots(text: &str) -> Vec<Plot> {
    let c = Circuit::parse(text, &|_| None).unwrap_or_else(|f| panic!("{f:#?}"));
    run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:#?}"))
}

fn titled<'a>(p: &'a [Plot], title: &str) -> &'a Plot {
    p.iter().find(|p| p.title == title).unwrap_or_else(|| panic!("no {title}: {:?}", p.iter().map(|p| p.title).collect::<Vec<_>>()))
}

#[track_caller]
fn near(got: f64, want: f64, rel: f64) {
    assert!((got - want).abs() <= rel * want.abs().max(1e-300), "{got:e} is not {want:e} (within {rel})");
}

/// The value of a curve at the point of the grid nearest `f`.
fn at(p: &Plot, name: &str, f: f64) -> f64 {
    let i = (0..p.x.len()).min_by(|a, b| (p.x[*a].ln() - f.ln()).abs().total_cmp(&(p.x[*b].ln() - f.ln()).abs())).unwrap();
    assert!((p.x[i] / f - 1.).abs() < 1e-6, "{f} is not on the grid");
    p.get(name).unwrap_or_else(|| panic!("no {name} in {:?}", p.series.iter().map(|s| &s.name).collect::<Vec<_>>())).values[i]
}

fn total(p: &[Plot], name: &str) -> f64 {
    titled(p, "Noise totals").get(name).unwrap_or_else(|| panic!("no {name}")).values[0]
}

// ---------- .noise

/// A resistor alone: a current of 4kT/R in A2/Hz, so 4kTR in V2/Hz across itself. Input referred to a current source it is
/// the same current: sqrt(4kT/R) A/sqrt(Hz).
#[test]
fn noise_of_one_resistor_is_4ktr() {
    for r in [100., 1e3, 47e3, 1e6] {
        let p = plots(&format!("r\nI1 0 a 0\nR1 a 0 {r}\n.noise V(a) I1 dec 5 10 100k\n"));
        let n = titled(&p, "Noise");
        near(at(n, "onoise", 1e3), (4. * K * T * r).sqrt(), 1e-9);
        near(at(n, "inoise", 1e3), (4. * K * T / r).sqrt(), 1e-9);
        near(at(n, "onoise_R1", 1e3), (4. * K * T * r).sqrt(), 1e-9);
        // White: the same at every frequency.
        near(at(n, "onoise", 10.), at(n, "onoise", 1e5), 1e-9);
    }
}

/// A resistor at 1 kOhm and 300 K is the 4.07 nV/sqrt(Hz) everyone knows (4kTR with T = 300 K gives 4.07).
#[test]
fn a_kilohm_resistor_is_about_4_nv_per_root_hz() {
    let p = plots("r\nI1 0 a 0\nR1 a 0 1k\n.temp 26.85\n.noise V(a) I1 dec 5 10 100k\n");
    near(at(titled(&p, "Noise"), "onoise", 100.), 4.07e-9, 2e-3);
}

/// A divider: two resistors seen from the output are in parallel, 4kT (R1 || R2).
#[test]
fn noise_of_a_divider_is_that_of_the_two_in_parallel() {
    let p = plots("d\nV1 in 0 0\nR1 in out 10k\nR2 out 0 30k\n.noise V(out) V1 dec 5 10 100k\n");
    let n = titled(&p, "Noise");
    let par = 10e3 * 30e3 / 40e3;
    near(at(n, "onoise", 1e3), (4. * K * T * par).sqrt(), 1e-9);
    // Input referred: divided by the gain 3/4.
    near(at(n, "inoise", 1e3), (4. * K * T * par).sqrt() / 0.75, 1e-9);
    // Each adds its share: R1 through R2/(R1+R2)... in power, 4kT/R1 times par^2.
    near(at(n, "onoise_R1", 1e3), (4. * K * T / 10e3).sqrt() * par, 1e-9);
    near(at(n, "onoise_R2", 1e3), (4. * K * T / 30e3).sqrt() * par, 1e-9);
}

/// An RC low-pass: S(f) = 4kTR / (1 + (2 pi f R C)^2) in V2/Hz, and over all frequencies kT/C, whatever R is.
#[test]
fn noise_of_an_rc_follows_the_pole_and_adds_up_to_kt_over_c() {
    for (r, c) in [(1e3, 1e-6), (10e3, 100e-9), (100., 10e-9)] {
        let p = plots(&format!("rc\nV1 in 0 0\nR1 in out {r}\nC1 out 0 {c}\n.noise V(out) V1 dec 50 0.01 1e10\n"));
        let n = titled(&p, "Noise");
        for f in [0.1, 10., 1e3, 1e5] {
            near(at(n, "onoise", f), (4. * K * T * r / (1. + (TAU * f * r * c).powi(2))).sqrt(), 1e-9);
        }
        near(total(&p, "onoise_total"), (K * T / c).sqrt(), 3e-3);
        // Input referred to the source: divided by |H| = 1/sqrt(1+x^2), so 4kTR at every frequency.
        near(at(n, "inoise", 1e3), (4. * K * T * r).sqrt(), 1e-9);
    }
}

/// A parallel RLC driven by a current: S_v = 4kT |Z|^2 / R, and at resonance Z = R.
#[test]
fn noise_of_a_parallel_rlc_peaks_at_resonance() {
    let (r, l, c): (f64, f64, f64) = (10e3, 1e-3, 10e-9);
    let p = plots(&format!("rlc\nI1 0 a 0\nR1 a 0 {r}\nL1 a 0 {l}\nC1 a 0 {c}\n.noise V(a) I1 dec 100 100 1Meg\n"));
    let n = titled(&p, "Noise");
    let z = |f: f64| {
        let w = TAU * f;
        // Y = 1/R + jwC + 1/(jwL)
        let (re, im) = (1. / r, w * c - 1. / (w * l));
        1. / re.hypot(im)
    };
    // Every point of the grid, not a few picked ones.
    for (f, v) in n.x.iter().zip(&n.get("onoise").unwrap().values) {
        near(*v, (4. * K * T / r).sqrt() * z(*f), 1e-6);
    }
    assert_eq!(n.x.len(), 401);
    let f0 = 1. / (TAU * (l * c).sqrt());
    assert!((f0 - 50329.2).abs() < 1., "{f0}");
    // The grid has 100 points a decade: the point nearest f0 is within 1.2 % of it, so z there is within 0.3 % of R.
    let top = (0..n.x.len()).max_by(|a, b| n.get("onoise").unwrap().values[*a].total_cmp(&n.get("onoise").unwrap().values[*b])).unwrap();
    assert!((n.x[top] / f0 - 1.).abs() < 0.012, "{} {f0}", n.x[top]);
}

/// An inverting amplifier with an ideal op amp (gain 1e6): R1 and R2 are the only noise. From R1 the output has
/// (R2/R1)^2 * 4kT R1, from R2 4kT R2. Input referred: divided by the gain R2/R1.
#[test]
fn noise_of_an_inverting_amplifier_is_its_two_resistors() {
    let p = plots("inv\nV1 in 0 0\nR1 in m 1k\nR2 m out 10k\nE1 out 0 0 m 1Meg\n.noise V(out) V1 dec 5 10 100k\n");
    let n = titled(&p, "Noise");
    let a = 1e6;
    let gain = a / (1. + 1e3 * (1. + a) / 10e3);
    let want = (4. * K * T * 10e3 * (1. + 10.)).sqrt();
    near(at(n, "onoise", 1e3), want, 2e-5);
    near(at(n, "onoise_R1", 1e3), (4. * K * T * 10e3 * 10.).sqrt(), 2e-5);
    near(at(n, "onoise_R2", 1e3), (4. * K * T * 10e3).sqrt(), 2e-5);
    // Input referred: the ideal gain is R2/R1; the finite one is a little less.
    near(at(n, "inoise", 1e3), want / 10., 2e-5);
    assert!(gain < 10. && gain > 9.99);
}

/// A diode with a forced current I: its shot noise 2qI sits across its own slope g = (I + Is)/Vt, so S_v = 2qI / g^2.
#[test]
fn noise_of_a_diode_is_shot_noise_across_its_slope() {
    let (i, is) = (1e-3, 1e-14);
    let p = plots(&format!("d\nI1 0 a {i}\nD1 a 0 DX\n.model DX D(Is={is})\n.noise V(a) I1 dec 5 10 100k\n"));
    let vt = K * T / Q;
    let g = (i + is) / vt;
    near(at(titled(&p, "Noise"), "onoise", 1e3), (2. * Q * i).sqrt() / g, 1e-4);
}

/// A diode with series resistance adds 4kT Rs at the far end in series: the voltage across both.
#[test]
fn noise_of_a_diode_counts_its_series_resistance() {
    let (i, is, rs) = (1e-3, 1e-14, 50.);
    let p = plots(&format!("d\nI1 0 a {i}\nD1 a 0 DX\n.model DX D(Is={is} Rs={rs})\n.noise V(a) I1 dec 5 10 100k\n"));
    let vt = K * T / Q;
    let g = (i + is) / vt;
    // The shot current sees the slope only (rs is in series with the current source): V = 2qI/g^2 for the shot noise;
    // the series resistance's voltage noise 4kT Rs adds in series, as the source current is held.
    let want = (2. * Q * i / (g * g) + 4. * K * T * rs).sqrt();
    near(at(titled(&p, "Noise"), "onoise", 1e3), want, 1e-4);
}

/// A transistor held at its base by a voltage has only its collector current's shot noise at the output, 2qIc, and
/// the load's 4kT/Rc, both across Rc: S_v = (2qIc + 4kT/Rc) Rc^2.
#[test]
fn noise_of_a_transistor_is_its_collector_shot_noise_and_the_load() {
    let (vb, rc, is) = (0.65, 1e3, 1e-14);
    let p = plots(&format!("q\nVcc c 0 5\nVb b 0 {vb}\nRC c o {rc}\nQ1 o b 0 QN\n.model QN NPN(Is={is} Bf=100)\n.noise V(o) Vb dec 5 10 100k\n"));
    let vt = K * T / Q;
    let ic = is * ((vb / vt).exp() - 1.);
    let want = ((2. * Q * ic + 4. * K * T / rc) * rc * rc).sqrt();
    near(at(titled(&p, "Noise"), "onoise", 1e3), want, 2e-3);
}

/// A MOSFET in saturation: channel noise 4kT (2/3) gm at the drain and the load's 4kT/Rd, across Rd (lambda is 0):
/// gm = Kp W/L (Vgs - Vto).
#[test]
fn noise_of_a_mosfet_is_two_thirds_of_its_transconductance_and_the_load() {
    let p = plots("m\nVdd d 0 5\nVg g 0 3\nRd d o 1k\nM1 o g 0 0 N W=10u L=1u\n.model N NMOS(Vto=1 Kp=100u)\n.noise V(o) Vg dec 5 10 100k\n");
    let gm = 100e-6 * 10. * (3. - 1.);
    let want = ((4. * K * T * (2. / 3.) * gm + 4. * K * T / 1e3) * 1e6).sqrt();
    near(at(titled(&p, "Noise"), "onoise", 1e3), want, 1e-3);
}

/// Hot resistors are noisier by the square root of the temperature, and a line without a source, or with a node that is
/// not there, says what is wrong.
#[test]
fn noise_follows_the_temperature_and_refuses_what_it_cannot_do() {
    let p = plots("r\nI1 0 a 0\nR1 a 0 1k\n.temp 127\n.noise V(a) I1 dec 5 10 100k\n");
    near(at(titled(&p, "Noise"), "onoise", 1e3), (4. * K * 400.15 * 1e3).sqrt(), 1e-9);
    for bad in [".noise V(a) V9 dec 5 10 100k", ".noise V(zz) I1 dec 5 10 100k", ".noise V(a) I1 dec 5 100k 10", ".noise V(a)"] {
        let f = Circuit::parse(&format!("r\nI1 0 a 0\nR1 a 0 1k\n{bad}\n"), &|_| None).expect_err(bad);
        assert!(!f.is_empty(), "{bad}");
    }
}

// ---------- .tf

fn tf(text: &str, out: &str, src: &str) -> (f64, f64, f64) {
    let p = plots(&format!("{text}\n.tf {out} {src}\n"));
    let t = titled(&p, "Transfer function");
    let v = |i: usize| t.series[i].values[0];
    (v(0), v(1), v(2))
}

/// R1 = 10k over R2 = 30k: gain R2/(R1+R2), seen from the source R1+R2, seen from the output R1||R2.
#[test]
fn tf_of_a_divider() {
    let (g, rin, rout) = tf("d\nV1 in 0 1\nR1 in out 10k\nR2 out 0 30k", "V(out)", "V1");
    near(g, 0.75, 1e-9);
    near(rin, 40e3, 1e-9);
    near(rout, 7.5e3, 1e-9);
}

/// Capacitors are open at rest: the same network with a capacitor across the output has the same answer.
#[test]
fn tf_ignores_capacitors_and_follows_a_resistor_to_the_output() {
    let (g, rin, rout) = tf("d\nV1 in 0 1\nR1 in out 1k\nC1 out 0 1u\nR2 out 0 9k", "V(out)", "V1");
    near(g, 0.9, 1e-9);
    near(rin, 10e3, 1e-9);
    near(rout, 900., 1e-9);
}

/// An inverting amplifier with open-loop gain A and output resistance Ro:
/// gain = -A / (1 + R1 (1 + A) / R2), Rin = R1 + R2 / (1 + A), Rout = 1 / ((1 + A beta) / Ro + 1 / (R1 + R2)).
#[test]
fn tf_of_an_inverting_amplifier() {
    let (a, ro, r1, r2) = (1e5, 100., 1e3, 10e3);
    let (g, rin, rout) = tf(&format!("inv\nV1 in 0 0\nR1 in m {r1}\nR2 m o {r2}\nE1 e 0 0 m {a}\nRo e o {ro}"), "V(o)", "V1");
    let beta = r1 / (r1 + r2);
    // 1 V in, x at the minus input, v at the output. At x: (1 - x)/R1 = (x - v)/R2. At the output, with E = -A x behind Ro:
    // (v + A x)/Ro + (v - x)/R2 = 0, so v = -x (A/Ro - 1/R2) / (1/Ro + 1/R2). Put that in the first.
    let k = -(a / ro - 1. / r2) / (1. / ro + 1. / r2);
    let x = (1. / r1) / (1. / r1 + 1. / r2 - k / r2);
    near(g, k * x, 1e-9);
    near(rin, r1 / (1. - x), 1e-9);
    near(rout, 1. / ((1. + a * beta) / ro + 1. / (r1 + r2)), 1e-9);
    assert!(g < 0. && rout > 0. && rin > 0.);
}

/// A non-inverting amplifier: gain = A / (1 + A beta) with beta = R1/(R1+R2); nothing is drawn from the source.
#[test]
fn tf_of_a_non_inverting_amplifier() {
    let (a, ro, r1, r2) = (1e5, 50., 1e3, 9e3);
    let (g, rin, rout) = tf(&format!("ni\nV1 in 0 0\nE1 e 0 in m {a}\nRo e o {ro}\nR2 o m {r2}\nR1 m 0 {r1}"), "V(o)", "V1");
    let beta = r1 / (r1 + r2);
    // With Ro in the loop the gain is A / (1 + A beta + Ro/(R1+R2)).
    near(g, a / (1. + a * beta + ro / (r1 + r2)), 1e-9);
    assert!(rin.is_infinite(), "{rin}");
    near(rout, 1. / ((1. + a * beta) / ro + 1. / (r1 + r2)), 1e-9);
}

/// A current source in: gain in V/A is the voltage it makes at the output for 1 A. 2k at a, and 3k then 5k to ground:
/// a sees 2k || 8k = 1.6k, the output has 5/8 of it, 1 kV/A. The output sees 5k || (3k + 2k) = 2.5k.
#[test]
fn tf_from_a_current_source() {
    let (g, rin, rout) = tf("i\nI1 0 a 1m\nR1 a 0 2k\nR2 a o 3k\nR3 o 0 5k", "V(o)", "I1");
    near(g, 1000., 1e-9);
    near(rin, 1600., 1e-9);
    near(rout, 2500., 1e-9);
}

/// A transistor with its base driven by the source: gain -gm Rc, the source sees Bf/gm, the output sees Rc (no Early effect).
#[test]
fn tf_of_a_common_emitter() {
    let (vb, rc, is, bf) = (0.65, 1e3, 1e-14, 100.);
    let (g, rin, rout) = tf(&format!("q\nVcc c 0 5\nVb b 0 {vb}\nRC c o {rc}\nQ1 o b 0 QN\n.model QN NPN(Is={is} Bf={bf})"), "V(o)", "Vb");
    let vt = K * T / Q;
    let gm = is * (vb / vt).exp() / vt;
    near(g, -gm * rc, 2e-3);
    near(rin, bf / gm, 2e-3);
    near(rout, rc, 1e-6);
}

/// The output may be taken against another node: the difference of the two.
#[test]
fn tf_between_two_nodes() {
    let (g, _, rout) = tf("b\nV1 in 0 1\nR1 in a 1k\nR2 a 0 1k\nR3 in b 3k\nR4 b 0 1k", "V(a,b)", "V1");
    near(g, 0.5 - 0.25, 1e-9);
    // Looking in between a and b with the source off: (1k||1k) + (3k||1k) in series.
    near(rout, 500. + 750., 1e-9);
}

// ---------- .four

fn four(text: &str, line: &str) -> Vec<Plot> {
    plots(&format!("{text}\n{line}\n"))
}

fn mags(p: &[Plot], name: &str) -> Vec<f64> {
    titled(p, "Fourier").get(name).unwrap_or_else(|| panic!("no {name}")).values.clone()
}

fn thd(p: &[Plot], name: &str) -> f64 {
    titled(p, "Fourier totals").get(&format!("THD({name})")).unwrap().values[0]
}

/// A pure sine of 2 V on 0.5 V: DC 0.5, the fundamental 2 V, a phase of 0 degrees (counted from the sine, as ngspice does),
/// nothing else (THD below 1e-3 percent).
#[test]
fn four_of_a_pure_sine_has_no_harmonics() {
    let p = four("s\nV1 in 0 SIN(0.5 2 1k)\nR1 in out 1k\nR2 out 0 1G\n.tran 0 10m 0 1u", ".four 1k V(in)");
    let m = mags(&p, "V(in)");
    near(m[0], 2., 1e-6);
    assert!(m[1..].iter().all(|h| *h < 1e-4), "{m:?}");
    assert!(thd(&p, "V(in)") < 1e-3, "{}", thd(&p, "V(in)"));
    near(titled(&p, "Fourier totals").get("DC(V(in))").unwrap().values[0], 0.5, 1e-6);
    let ph = titled(&p, "Fourier").get("V(in) phase").unwrap().values[0];
    assert!(ph.abs() < 1e-3, "{ph}");
}

/// A sine through an RC low-pass is still a sine: its size is 1/sqrt(1+x^2), its phase -atan(x), x = 2 pi f R C.
#[test]
fn four_of_a_filtered_sine_is_a_sine_with_the_filters_size_and_phase() {
    let (r, c) = (1e3, 159.154943e-9);
    let p = four(&format!("f\nV1 in 0 SIN(0 1 1k)\nR1 in out {r}\nC1 out 0 {c}\n.tran 0 30m 0 1u"), ".four 1k V(out)");
    let x = TAU * 1e3 * r * c;
    near(mags(&p, "V(out)")[0], 1. / (1. + x * x).sqrt(), 1e-3);
    let ph = titled(&p, "Fourier").get("V(out) phase").unwrap().values[0];
    assert!((ph + x.atan().to_degrees()).abs() < 0.2, "{ph}");
    assert!(thd(&p, "V(out)") < 0.01, "{}", thd(&p, "V(out)"));
}

/// A sine of amplitude A cut flat at +-c (a = asin(c/A)): the odd sine coefficients are
/// b1 = 4/pi (A (a/2 - sin 2a / 4) + c cos a),
/// bn = 4/pi (A/2 (sin((n-1)a)/(n-1) - sin((n+1)a)/(n+1)) + c cos(na)/n) for odd n.
#[test]
fn four_of_a_clipped_sine_has_the_harmonics_of_its_cut() {
    let (amp, c) = (2.0f64, 1.0f64);
    let p = four(&format!("c\nV1 in 0 SIN(0 {amp} 1k)\nB1 out 0 V=max(-{c},min({c},V(in)))\nR1 out 0 1k\n.tran 0 10m 0 1u"), ".four 1k V(out)");
    let a = (c / amp).asin();
    let b = |n: f64| {
        if n == 1. {
            4. / PI * (amp * (a / 2. - (2. * a).sin() / 4.) + c * a.cos())
        } else if (n as i64) % 2 == 1 {
            4. / PI * (amp / 2. * (((n - 1.) * a).sin() / (n - 1.) - ((n + 1.) * a).sin() / (n + 1.)) + c * (n * a).cos() / n)
        } else {
            0.
        }
    };
    let m = mags(&p, "V(out)");
    for n in 1..=9 {
        assert!((m[n - 1] - b(n as f64).abs()).abs() < 2e-3 * b(1.), "harmonic {n}: {} against {}", m[n - 1], b(n as f64));
    }
    let want = (3..=9).step_by(2).map(|n| b(n as f64).powi(2)).sum::<f64>().sqrt() / b(1.) * 100.;
    near(thd(&p, "V(out)"), want, 1e-2);
    assert!(want > 10. && want < 30., "{want}");
}

/// A square wave of +-1 V with sharp edges: odd harmonics 4/(n pi), even none, THD over 9 harmonics
/// sqrt(1/9 + 1/25 + 1/49 + 1/81) = 43.5 %.
#[test]
fn four_of_a_square_wave_is_the_odd_harmonics_over_n() {
    let p = four("q\nV1 out 0 PULSE(-1 1 0 1n 1n 0.4999995m 1m)\nR1 out 0 1k\n.tran 0 10m 0 1u", ".four 1k V(out)");
    let m = mags(&p, "V(out)");
    for n in 1..=9usize {
        let want = if n % 2 == 1 { 4. / (n as f64 * PI) } else { 0. };
        assert!((m[n - 1] - want).abs() < 5e-4, "harmonic {n}: {} against {want}", m[n - 1]);
    }
    // The pulse is high for 0.4999995 ms from 1 ns, so its middle is 0.15 ns short of a quarter period: a phase of
    // 5e-5 degrees. A sampled sum put the edges up to half a sample off, 0.09 degrees.
    let ph = titled(&p, "Fourier").get("V(out) phase").unwrap().values[0];
    assert!(ph.abs() < 1e-3, "{ph}");
    near(thd(&p, "V(out)"), (1. / 9. + 1. / 25. + 1. / 49. + 1. / 81.0f64).sqrt() * 100., 1e-2);
}

/// A triangle of +-1 V: odd harmonics 8/(n pi)^2, THD sqrt(1/81 + 1/625 + 1/2401 + 1/6561) = 12.1 %.
#[test]
fn four_of_a_triangle_falls_as_one_over_n_squared() {
    let p = four("t\nV1 out 0 PULSE(-1 1 0 0.5m 0.5m 0 1m)\nR1 out 0 1k\n.tran 0 10m 0 1u", ".four 1k V(out)");
    let m = mags(&p, "V(out)");
    for n in 1..=9usize {
        let want = if n % 2 == 1 { 8. / (n as f64 * PI).powi(2) } else { 0. };
        assert!((m[n - 1] - want).abs() < 1e-5, "harmonic {n}: {} against {want}", m[n - 1]);
    }
    near(thd(&p, "V(out)"), (1. / 81. + 1. / 625. + 1. / 2401. + 1. / 6561.0f64).sqrt() * 100., 1e-2);
}

/// A half-wave rectified sine of amplitude A: DC A/pi, fundamental A/2, even harmonics 2A / (pi (n^2 - 1)), odd (n>1) none.
#[test]
fn four_of_a_half_wave_rectified_sine() {
    let a = 3.;
    let p = four(&format!("h\nV1 in 0 SIN(0 {a} 1k)\nB1 out 0 V=max(V(in),0)\nR1 out 0 1k\n.tran 0 10m 0 1u"), ".four 1k V(out)");
    near(titled(&p, "Fourier totals").get("DC(V(out))").unwrap().values[0], a / PI, 2e-3);
    let m = mags(&p, "V(out)");
    for n in 1..=9usize {
        let want = if n == 1 { a / 2. } else if n % 2 == 0 { 2. * a / (PI * ((n * n) as f64 - 1.)) } else { 0. };
        assert!((m[n - 1] - want).abs() < 3e-3, "harmonic {n}: {} against {want}", m[n - 1]);
    }
}

/// LTspice's form: the number of harmonics, then of periods, before the outputs; and two outputs at once.
#[test]
fn four_takes_ltspices_counts_and_several_outputs() {
    let p = four("l\nV1 in 0 SIN(0 1 1k)\nR1 in out 1k\nR2 out 0 1k\n.tran 0 20m 0 1u", ".four 1k 5 3 V(in) V(out)");
    assert_eq!(titled(&p, "Fourier").x.len(), 5);
    near(mags(&p, "V(in)")[0], 1., 1e-6);
    near(mags(&p, "V(out)")[0], 0.5, 1e-6);
}

/// Without a run in time, or with a run shorter than the periods, .four says so and does not guess.
#[test]
fn four_refuses_without_enough_run() {
    let c = Circuit::parse("n\nV1 in 0 SIN(0 1 1k)\nR1 in 0 1k\n.four 1k V(in)\n", &|_| None).unwrap();
    assert!(run(&c, &AtomicBool::new(false)).is_err());
    let c = Circuit::parse("n\nV1 in 0 SIN(0 1 1k)\nR1 in 0 1k\n.tran 0.5m\n.four 1k V(in)\n", &|_| None).unwrap();
    assert!(run(&c, &AtomicBool::new(false)).is_err());
}

/// The resistance inside a source (Rser) makes noise as any other: 4.07 nV/sqrt(Hz) for 1 kohm far below the corner of
/// its 1 nF, and kT/C over all frequencies.
#[test]
fn the_resistance_inside_a_voltage_source_makes_noise() {
    let p = plots("r\nV1 a 0 AC 1 Rser=1k\nC1 a 0 1n\n.noise V(a) V1 dec 10 10 100Meg\n");
    let n = titled(&p, "Noise");
    near(at(n, "onoise", 10.), (4. * K * T * 1e3).sqrt(), 1e-6);
    near(at(n, "onoise_V1", 10.), (4. * K * T * 1e3).sqrt(), 1e-6);
    near(total(&p, "onoise_total"), (K * T / 1e-9).sqrt(), 0.02);
}

/// A coil of 100 ohm inside, beside 10 kohm: at 1 Hz the two resistances are side by side.
#[test]
fn the_resistance_inside_a_coil_makes_noise() {
    let p = plots("c\nI1 0 a 0\nL1 a 0 1m Rser=100\nR1 a 0 10k\n.noise V(a) I1 dec 5 1 1k\n");
    near(at(titled(&p, "Noise"), "onoise", 1.), (4. * K * T * 100. * 10e3 / 10.1e3).sqrt(), 1e-6);
}

/// A switch that is on is a resistor of Ron, and makes its noise.
#[test]
fn a_switch_makes_the_noise_of_its_resistance() {
    let p = plots("s\nI1 0 a 0\nS1 a 0 c 0 SW1\nV1 c 0 1\n.model SW1 SW(Ron=1k Roff=1G Vt=0.5)\n.noise V(a) I1 dec 5 1 1k\n");
    near(at(titled(&p, "Noise"), "onoise", 10.), (4. * K * T * 1e3).sqrt(), 1e-6);
}
