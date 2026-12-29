//! Values that were cut, guessed or left out without a word. Each is worked out now, or refused, or said.
//! The numbers of ngspice come from `tests/ngspice_silent/compare.py`.

use std::sync::atomic::AtomicBool;

use quarter_spice::{Circuit, Plot, doubts, run, run_noted, step};

fn parse(body: &str) -> Result<Circuit, String> {
    Circuit::parse(&format!("t\n{body}\n"), &|_| None).map_err(|f| f.into_iter().map(|f| f.message).collect::<Vec<_>>().join("; "))
}

fn plot(body: &str) -> Plot {
    run(&parse(body).unwrap_or_else(|f| panic!("{body}: {f}")), &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{body}: {f:?}")).remove(0)
}

fn op(body: &str, name: &str) -> f64 {
    plot(body).get(name).unwrap_or_else(|| panic!("no {name}")).values[0]
}

fn said(body: &str) -> String {
    doubts(&parse(body).unwrap_or_else(|f| panic!("{body}: {f}"))).into_iter().map(|f| f.message).collect::<Vec<_>>().join("; ")
}

fn at(p: &Plot, name: &str, x: f64) -> f64 {
    let s = p.get(name).unwrap_or_else(|| panic!("no {name}"));
    let i = p.x.partition_point(|v| *v < x).clamp(1, p.x.len() - 1);
    s.values[i - 1] + (s.values[i] - s.values[i - 1]) * (x - p.x[i - 1]) / (p.x[i] - p.x[i - 1])
}

#[track_caller]
fn near(got: f64, want: f64, off: f64) {
    assert!((got - want).abs() <= off, "{got} is not {want}");
}

/// V(a) of a source of `{x}` volts, where the line before sets x.
fn param(line: &str) -> f64 {
    op(&format!("{line}\nV1 a 0 {{x}}\nR1 a 0 1k\n.op"), "V(a)")
}

#[test]
fn a_param_with_spaces_is_read_to_its_end() {
    // It was 1. By hand: 1 + 2 = 3, and so on.
    for (line, want) in [
        (".param x = 1 + 2", 3.),
        (".param x=1 + 2", 3.),
        (".param x = 1 -2", -1.),
        (".param y = 2 x = 3 * y", 6.),
        (".param x = 1 + 2 y = 3", 3.),
        (".param x = 2 * (3 + 1)", 8.),
        (".param x = max(1, 4) + 1", 5.),
        (".param x = {1 + 2}", 3.),
        (".param x = '1 + 2'", 3.),
        (".param x = 5 V", 5.),
        (".param y=1, x=2", 2.),
        (".param y = 4 k x = y / 1000", 4.),
    ] {
        near(param(line), want, 1e-9);
    }
}

#[test]
fn a_param_that_cannot_be_read_is_refused() {
    for line in [".param x = 1 2", ".param x 5", ".param x", ".param x =", ".param x = 1 = 2", ".param y = 1 x = y >= 1", ".param x = 1 + 2 volts", ".param x = = 1", ".param = 1"] {
        let f = parse(&format!("{line}\nV1 a 0 1\nR1 a 0 1k\n.op")).expect_err(line);
        assert!(f.contains("param"), "{line}: {f}");
    }
}

/// A divider whose upper resistor is 10k (1 + 0.01 (T - 27)): V(o) = 3 / (2 + 0.01 (T - 27)).
const WARM: &str = "V1 i 0 3\nR1 i o 10k tc1=0.01\nR2 o 0 10k";

fn divider(temp: f64) -> f64 {
    3. / (2. + 0.01 * (temp - 27.))
}

#[test]
fn a_list_of_temperatures_is_run_at_each_of_them() {
    for line in [".temp 25 85 125", ".TEMP 25, 85, 125 ; cold, warm, hot"] {
        let (levels, plain, faults) = step::read(&format!("t\n{WARM}\n{line}\n.op\n"));
        assert!(faults.is_empty(), "{faults:?}");
        let per = step::runs(&levels).into_iter().map(|r| {
            let p = run(&step::circuit(&plain, &|_| None, &r).unwrap(), &AtomicBool::new(false)).unwrap();
            (r, p)
        });
        let (plots, _) = step::merge(&levels, per.collect());
        let rest = plots.iter().find(|p| p.title == "Steps at rest").unwrap();
        assert_eq!((rest.axis.as_str(), &rest.x[..]), ("temp", &[25., 85., 125.][..]));
        for (v, t) in rest.get("V(o)").unwrap().values.iter().zip([25., 85., 125.]) {
            near(*v, divider(t), 1e-9);
        }
    }
    // One temperature is no step, and stands where it stood.
    let (levels, plain, faults) = step::read("t\n.temp 85\n.op\n");
    assert!(levels.is_empty() && faults.is_empty() && plain.contains("\n.temp 85\n"));
}

#[test]
fn a_temperature_that_is_not_worked_out_is_refused() {
    // Over two lines, or from a file, the list does not reach the steps.
    let f = parse(&format!("{WARM}\n.temp 25\n+ 85\n.op")).unwrap_err();
    assert!(f.contains("Not checked") && f.contains("85"), "{f}");
    assert!(parse(&format!("{WARM}\n.temp hot\n.op")).is_err(), "it ran at 27");
    assert!(parse(&format!("{WARM}\n.temp\n.op")).is_err());
    near(op(&format!(".param hot=85\n{WARM}\n.temp {{hot}}\n.op"), "V(o)"), divider(85.), 1e-9);
    let twice = step::read("t\n.temp 25 85\n.step temp 0 50 25\n").2;
    assert!(twice.len() == 1 && twice[0].line == 3 && twice[0].message.contains("twice"), "{twice:?}");
    assert!(!step::read("t\n.temp 25 warm\n").2.is_empty());
}

#[test]
fn a_pulse_train_too_long_to_work_out_is_refused_and_not_cut() {
    // 300,000 periods. The solver kept the corners of the first 100,000 and stepped over the rest.
    let c = parse("V1 a 0 PULSE(0 1 0 0 0 5u 10u)\nR1 a b 1k\nC1 b 0 1u\n.tran 0 3 2.9").unwrap();
    let f = run(&c, &AtomicBool::new(false)).unwrap_err();
    assert!(f[0].message.contains("Not checked") && f[0].about == "V1", "{f:?}");
}

#[test]
fn the_emitter_carries_what_goes_into_the_substrate() {
    // Kirchhoff: the 0 V sources in line with emitter and substrate see what the transistor says of itself.
    let p = plot("V1 c 0 5\nVb i 0 PULSE(0 5 10n 5n 5n 100n 1u)\nR1 i b 10k\nR2 c k 1k\nVe e 0 0\nVs s 0 0\nQ1 k b e s QS\n.model QS NPN(IS=1e-15 BF=100 CJE=8p CJC=4p CJS=50p VJS=0.7 MJS=0.4)\n.tran 0.1n 60n");
    let of = |n: &str| &p.get(n).unwrap().values;
    let most = of("I(Vs)").iter().fold(0f64, |a, v| a.max(v.abs()));
    assert!(most > 1e-4, "the substrate moves in this circuit: {most}");
    for (i, (inside, outside)) in of("Ie(Q1)").iter().zip(of("I(Ve)")).enumerate() {
        near(*inside, -outside, 1e-6 * most.max(outside.abs()) + 1e-9);
        assert!(inside.is_finite(), "{i}");
    }
}

#[test]
fn the_ends_of_a_mosfet_carry_what_goes_through_its_gate() {
    // The same with 0 V sources in line with every end, over a fast edge of the gate.
    let p = plot("V1 c 0 3.3\nVg i 0 PULSE(0 3.3 1n 0.2n 0.2n 5n 20n)\nVh i g 0\nR1 c k 10k\nVd k d 0\nVe e 0 0\nVb b 0 0\nM1 d g e b NC W=20u L=1u AD=20p AS=20p PD=40u PS=40u\n.model NC NMOS(LEVEL=1 VTO=0.7 KP=110U GAMMA=0.4 LAMBDA=0.04 PHI=0.7 TOX=10N CGSO=0.3N CGDO=0.3N CJ=0.5M CJSW=0.3N)\n.tran 5p 4n");
    let of = |n: &str| &p.get(n).unwrap().values;
    for (inside, outside, sign) in [("Id(M1)", "I(Vd)", 1.), ("Ig(M1)", "I(Vh)", 1.), ("Is(M1)", "I(Ve)", -1.)] {
        let most = of(outside).iter().fold(0f64, |a, v| a.max(v.abs()));
        for (a, b) in of(inside).iter().zip(of(outside)) {
            near(*a, sign * b, 1e-5 * most + 1e-9);
        }
    }
    let through = p.x.iter().zip(of("Ig(M1)")).filter(|(t, _)| **t > 1e-9 && **t < 1.2e-9).fold(0f64, |a, (_, v)| a.max(v.abs()));
    assert!(through > 1e-4, "the gate is driven hard in this circuit: {through}");
}

#[test]
fn what_a_wave_leaves_out_comes_from_the_run() {
    // Up from TD1 with TAU1, and from TD2 back with TAU2.
    let exp = |t: f64, td1: f64, tau1: f64, td2: f64, tau2: f64| {
        let part = |td: f64, tau: f64| if t > td { 1. - (-(t - td) / tau).exp() } else { 0. };
        part(td1, tau1) - part(td2, tau2)
    };
    // The step of .tran is 10 us: TAU1 and TAU2 are 10 us, and TD2 is TD1 + 10 us.
    for (wave, full) in [("EXP(0 1 5u)", [5., 10., 15., 10.]), ("EXP(0 1 5u 20u)", [5., 20., 15., 10.]), ("EXP(0 1 5u 20u 40u)", [5., 20., 40., 10.]), ("EXP(0 1 5u 20u 40u 30u)", [5., 20., 40., 30.])] {
        let body = format!("V1 a 0 {wave}\nR1 a 0 1k\n.tran 10u 200u 0 0.1u");
        let p = plot(&body);
        for t in [3., 10., 20., 30., 50., 80.] {
            near(at(&p, "V(a)", t * 1e-6), exp(t, full[0], full[1], full[2], full[3]), 1e-4);
        }
        assert_eq!(said(&body).contains("does not give"), wave != "EXP(0 1 5u 20u 40u 30u)", "{wave}");
    }
    // One period in the whole run of 4 ms: 250 Hz. It was 1 kHz, and a frequency of 0 stood still.
    for wave in ["SIN(0 1)", "SIN(0 1 0)"] {
        let body = format!("V1 a 0 {wave}\nR1 a 0 1k\n.tran 10u 4m");
        let p = plot(&body);
        for t in [0.3e-3, 1e-3, 3e-3] {
            near(at(&p, "V(a)", t), (std::f64::consts::TAU * 250. * t).sin(), 1e-3);
        }
        assert!(said(&body).contains("250 Hz"), "{}", said(&body));
    }
    // A rise that is written as 0 stays 0, and that ngspice does otherwise is said.
    let body = "V1 a 0 PULSE(0 1 5u 0 0 5u 20u)\nR1 a 0 1k\n.tran 1u 20u";
    near(at(&plot(body), "V(a)", 5.01e-6), 1., 1e-3);
    assert!(said(body).contains("rise time of V1 is 0") && said(body).contains("fall time of V1 is 0"), "{}", said(body));
    // Nothing to take it from: not guessed.
    let f = parse("V1 a 0 EXP(0 1 5u)\nR1 a 0 1k\n.tran 200u").unwrap_err();
    assert!(f.contains("TAU1") && f.contains("gives none"), "{f}");
    let f = parse("V1 a 0 SFFM(0 1 20k)\nR1 a 0 1k\n.tran 1u 1m").unwrap_err();
    assert!(f.contains("Not checked") && f.contains("SFFM"), "{f}");
    // At rest only the first value counts, and nothing is said.
    let rest = "V1 a 0 EXP(2 5)\nR1 a 0 1k\n.op";
    near(op(rest, "V(a)"), 2., 1e-12);
    assert_eq!(said(rest), "");
}

#[test]
fn a_formula_of_the_temperature_is_not_worked_out_at_another_one() {
    // It was 1.5 V at every temperature. ngspice 45.2 gives 1 V at 127.
    let body = "V1 a 0 3\nR1 a o {1k*(1+0.01*(temper-27))}\nR2 o 0 1k\n.op";
    near(op(body, "V(o)"), 1.5, 1e-9);
    for more in [".temp 127", ".options temp=127", ".dc temp 27 127 50"] {
        let f = parse(&format!("{body}\n{more}")).unwrap_err();
        assert!(f.contains("Not checked") && f.contains("formula of temp"), "{more}: {f}");
    }
    let (levels, plain, _) = step::read(&format!("t\n{body}\n.temp 27 127\n"));
    let runs = step::runs(&levels);
    assert!(step::circuit(&plain, &|_| None, &runs[0]).is_ok());
    assert!(step::circuit(&plain, &|_| None, &runs[1]).unwrap_err()[0].message.contains("Not checked"));
    // A parameter of that name is a number like any other.
    near(op(".param temp=2\nV1 a 0 {temp}\nR1 a 0 1k\n.temp 127\n.op", "V(a)"), 2., 1e-12);
}

#[test]
fn tnom_holds_for_models_and_resistors() {
    // Every number is of ngspice 45.2. All of them were those of 27 degrees.
    let warm = |body: &str, name: &str| op(&format!("{body}\n.options tnom=50\n.op"), name);
    let diode = "V1 a 0 5\nR1 a d 1k\nD1 d 0 DX\n.model DX D(IS=1e-14 RS=1";
    near(warm(&format!("{diode})"), "V(d)"), 0.7813065, 1e-5);
    near(warm(&format!("{diode} TNOM=27)"), "V(d)"), 0.6971681, 1e-5);
    near(warm("V1 i 0 3\nR1 i o 10k tc1=0.01\nR2 o 0 10k\n.temp 77", "V(o)"), 1.321586, 1e-6);
    let npn = "V1 c 0 5\nR1 c b 470k\nR2 c k 2k\nQ1 k b 0 QX\n.model QX NPN(IS=1e-14 BF=100 XTB=1.5 VAF=80)";
    near(warm(npn, "V(b)"), 0.734478, 1e-5);
    near(warm(npn, "V(k)"), 3.322613, 1e-5);
    let nmos = "V1 d 0 5\nV2 g 0 2\nR1 d k 5k\nM1 k g 0 0 NC W=5u L=1u\n.model NC NMOS(LEVEL=1 VTO=0.7 KP=110U GAMMA=0.4 LAMBDA=0.04 PHI=0.7)";
    assert!((warm(nmos, "V(k)") - op(&format!("{nmos}\n.op"), "V(k)")).abs() > 0.1);
}

#[test]
fn an_answer_that_did_not_come_to_rest_says_so() {
    let noted = |body: &str| run_noted(&parse(body).unwrap(), &AtomicBool::new(false)).unwrap().1.into_iter().map(|f| f.message).collect::<Vec<_>>().join("; ");
    // Lamps of a real board whose chip was left out: a junction, a resistor, and then nothing.
    let n = noted("R101 V5 0 2.2k\nD606 V5 n006 L\nR605 n002 n004 2.2k\nD605 V5 n002 L\nR705 M2 FB 10k\nD702 M2 n011 L\nR706 FB 0 2.2k\nV1 V5 0 5\n.model L D(Is=1e-22 N=1.9 Rs=4 Eg=2.2)\n.op");
    assert!(n.contains("had come to rest") && n.contains("not checked"), "{n}");
    assert_eq!(noted(&format!("{WARM}\n.op")), "");
}
