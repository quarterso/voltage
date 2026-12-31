//! What makers and other programs write in a netlist: PSpice's TABLE, LAPLACE, VSWITCH, AKO, DEV and LOT, and LTspice's
//! `startup`, `Laplace=` and tails of a B source. The numbers are those of a formula beside each test, never of a run. Every
//! model here was written for these tests.

use std::f64::consts::TAU;
use std::sync::atomic::AtomicBool;

use quarter_spice::expr::Draws;
use quarter_spice::{C64, Circuit, Plot, doubts, meas, run, step};

type Files<'a> = &'a [(&'a str, &'a str)];

fn parse_with(body: &str, list: Files) -> Result<Circuit, String> {
    let read = |n: &str| list.iter().find(|f| f.0 == n).map(|f| f.1.to_string());
    Circuit::parse(&format!("t\n{body}\n"), &read).map_err(|f| f.into_iter().map(|f| f.message).collect::<Vec<_>>().join("; "))
}

fn parse(body: &str) -> Result<Circuit, String> {
    parse_with(body, &[])
}

fn plots(c: &Circuit) -> Vec<Plot> {
    run(c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:?}"))
}

fn plot(body: &str) -> Plot {
    plots(&parse(body).unwrap_or_else(|f| panic!("{body}: {f}"))).remove(0)
}

fn first(p: &Plot, name: &str) -> f64 {
    p.get(name).unwrap_or_else(|| panic!("no {name}")).values[0]
}

fn op(body: &str, name: &str) -> f64 {
    first(&plot(&format!("{body}\n.op")), name)
}

fn at(p: &Plot, name: &str, x: f64) -> f64 {
    let s = p.get(name).unwrap_or_else(|| panic!("no {name}"));
    let i = p.x.partition_point(|v| *v < x).clamp(1, p.x.len() - 1);
    s.values[i - 1] + (s.values[i] - s.values[i - 1]) * (x - p.x[i - 1]) / (p.x[i] - p.x[i - 1])
}

fn refused(body: &str) -> String {
    match parse(body) {
        Err(f) => f,
        Ok(_) => panic!("{body}: was taken"),
    }
}

fn said(c: &Circuit) -> String {
    doubts(c).into_iter().map(|f| f.message).collect::<Vec<_>>().join("; ")
}

#[track_caller]
fn near(got: f64, want: f64, off: f64) {
    assert!((got - want).abs() <= off, "{got} is not {want}");
}

/// k T / q at 27 degrees, from the exact constants.
const VT: f64 = 1.380_649e-23 * 300.15 / 1.602_176_634e-19;

// ---------- controlled sources

#[test]
fn a_table_follows_its_points_and_stays_at_its_ends() {
    for form in [
        "E1 o 0 TABLE {V(a)} = (-1,-5) (1,5) (2,6)",
        "E1 o 0 TABLE {V(a)} (-1,-5) (1,5) (2,6)",
        "E1 o 0 TABLE{V(a)} = ((-1,-5),(1,5),(2,6))",
        "E1 o 0 TABLE {V(a)} = (-1,-5)(1,5)(2,6)",
        "E1 o 0 a 0 table=(-1 -5 1 5 2 6)",
        "E1 o 0 a 0 table=(-1,-5,1,5,2,{top})",
        "E1 o 0 TABLE {2*V(a)-V(a)} = (-1,{-top+1}) (1,5) (2,6)",
    ] {
        for (a, want) in [(-3., -5.), (-0.5, -2.5), (0., 0.), (1.5, 5.5), (9., 6.)] {
            near(op(&format!(".param top=6\nV1 a 0 {a}\n{form}\nR1 o 0 1k"), "V(o)"), want, 1e-6);
        }
    }
    // The same as a current: 1 mA for each volt, from o to ground through the source.
    near(op("V1 a 0 2\nG1 o 0 TABLE {V(a)} = (0,0) (5,5m)\nR1 o 0 1k", "V(o)"), -2., 1e-6);
    assert!(refused("V1 a 0 1\nE1 o 0 TABLE {V(a)} = (0,0) (1)\nR1 o 0 1k").contains("pairs"));
    assert!(refused("V1 a 0 1\nE1 o 0 TABLE {V(a)} = (1,0) (0,1)\nR1 o 0 1k").contains("must go up"));
    assert!(refused("V1 a 0 1\nE1 o 0 TABLE\nR1 o 0 1k").contains("TABLE"));
}

#[test]
fn a_source_may_have_its_nodes_in_brackets_and_its_formula_without_a_space() {
    near(op("V1 a 0 2\nE1 o 0 (a,0) 3\nR1 o 0 1k", "V(o)"), 6., 1e-9);
    near(op("V1 a 0 2\nE1 (o 0) (a 0) 3\nR1 o 0 1k", "V(o)"), 6., 1e-9);
    near(op("V1 a 0 2\nE1 o 0 VALUE{V(a)*V(a)}\nR1 o 0 1k", "V(o)"), 4., 1e-6);
}

/// H = 1/(1 + s T) with T = 1 ms: 1 - exp(-t/T) after a step, and 1/sqrt(1 + (2 pi f T)^2) over frequency.
#[test]
fn a_transfer_function_of_first_order_is_an_rc() {
    for form in ["E1 o 0 LAPLACE {V(a)} = {1/(1+s*1m)}", "E1 o 0 a 0 Laplace=1/(1+s*{tau})", "E1 o 0 LAPLACE {V(a)} {1000/(s+1000)}", "B1 o 0 V=V(a) Laplace=1/(1+s*1m)"] {
        let c = format!(".param tau=1m\nV1 a 0 PULSE(0 1 0 1n 1n 1 2) AC 1\n{form}\nR1 o 0 1k\n");
        let p = plot(&format!("{c}.tran 5m"));
        for t in [0.2e-3, 1e-3, 3e-3] {
            near(at(&p, "V(o)", t), 1. - (-t / 1e-3f64).exp(), 2e-3);
        }
        eprintln!("MEASURED LAPLACE at 1 ms {:.6} V, by 1 - 1/e {:.6} V", at(&p, "V(o)", 1e-3), 1. - (-1f64).exp());
        let p = plot(&format!("{c}.ac dec 20 1 100k"));
        let s = p.get("V(o)").unwrap();
        for (i, f) in p.x.iter().enumerate() {
            let h = C64::real(1.) / C64::new(1., TAU * f * 1e-3);
            assert!((C64::new(s.values[i], s.imag[i]) - h).abs() < 1e-6, "{form} at {f}");
        }
    }
}

/// A band-pass of second order, H = 2 z w0 s / (s^2 + 2 z w0 s + w0^2), and one with as many powers above the line as below,
/// a notch: (s^2 + w0^2) / (s^2 + 2 z w0 s + w0^2).
#[test]
fn a_transfer_function_of_second_order_holds_over_frequency() {
    let (w0, z) = (TAU * 1e3, 0.2);
    let c = |h: &str| format!(".param w0={w0:e} z={z}\nV1 a 0 AC 1\nE1 o 0 LAPLACE {{V(a)}} = {{{h}}}\nR1 o 0 1k\n.ac dec 30 10 100k");
    for (h, top) in [("2*z*w0*s/(s**2+2*z*w0*s+w0**2)", false), ("(s*s+w0*w0)/(s*s+2*z*w0*s+w0*w0)", true)] {
        let p = plot(&c(h));
        let v = p.get("V(o)").unwrap();
        for (i, f) in p.x.iter().enumerate() {
            let s = C64::new(0., TAU * f);
            let below = s * s + s * (2. * z * w0) + C64::real(w0 * w0);
            let above = if top { s * s + C64::real(w0 * w0) } else { s * (2. * z * w0) };
            assert!((C64::new(v.values[i], v.imag[i]) - above / below).abs() < 1e-6, "{h} at {f}");
        }
    }
    for (h, why) in [("exp(-s*1u)", "no delay"), ("s", "more powers"), ("1/s", "no end"), ("1/(1+s*nothing)", "nothing"), ("1/(1+s)**40", "power"), ("1/(", "Not checked")] {
        let f = refused(&c(h));
        assert!(f.contains(why) && f.contains("Not checked"), "{h}: {f}");
    }
}

#[test]
fn what_ltspice_writes_behind_a_formula_is_no_part_of_it() {
    near(op("V1 a 0 2\nB1 o 0 V=V(a)*3 tripdv=1 tripdt=1n\nR1 o 0 1k", "V(o)"), 6., 1e-6);
    // 1 mA into 1k beside 1k.
    near(op("V1 a 0 1\nB1 0 o I=V(a)/1k Rpar=1k\nR1 o 0 1k", "V(o)"), 0.5, 1e-6);
    // A comparison has two signs and is no such pair.
    near(op("V1 a 0 1\nB1 o 0 V=V(a) >= 1 ? 4 : 5\nR1 o 0 1k", "V(o)"), 4., 1e-6);
    assert!(refused("V1 a 0 1\nB1 0 o I=V(a)/1k m=2\nR1 o 0 1k\n.op").contains("m=2"));
}

// ---------- switches

/// The logarithm of the resistance goes from Roff at Voff to Ron at Von along a cubic, so in the middle it is the root of
/// their product: 1 kohm between 1 ohm and 1 Mohm. A quarter of the way it is 0.5 - 0.6875/2 of the way.
#[test]
fn a_pspice_switch_slides_between_its_two_voltages() {
    let ohms = |v: f64, model: &str| {
        let o = op(&format!("V1 i 0 1\nV2 c 0 {v}\nR1 i o 1k\nS1 o 0 c 0 MS\n.model MS {model}"), "V(o)");
        1e3 * o / (1. - o)
    };
    let m = "VSWITCH(RON=1 ROFF=1MEG VON=3 VOFF=1)";
    near(ohms(2., m), 1e3, 0.1);
    near(ohms(4., m), 1., 1e-3);
    assert!((ohms(0., m) / 1e6 - 1.).abs() < 1e-3);
    let way = 0.5 - 0.6875 / 2.;
    near(ohms(1.5, m) / 10f64.powf(6. * (1. - way)), 1., 1e-3);
    // Closed at the low voltage: an active low control.
    near(ohms(0., "VSWITCH(RON=1 ROFF=1MEG VON=0.8 VOFF=2)"), 1., 1e-3);
    // PSpice's own values: on at 1 V and off at 0 V, 1 ohm and 1 Mohm.
    near(ohms(1.2, "VSWITCH"), 1., 1e-3);
    assert!((ohms(-1., "VSWITCH(RON=1)") / 1e6 - 1.).abs() < 1e-3);
    assert!(refused("V1 i 0 1\nR1 i o 1k\nS1 o 0 i 0 MS\n.model MS VSWITCH(VON=1 VOFF=1)\n.op").contains("same 1"));
    // By a current: 10 mA in V2 closes it.
    near(op("V1 i 0 1\nR1 i o 1k\nI2 0 c 10m\nV2 c 0 0\nW1 o 0 V2 MW\n.model MW ISWITCH(RON=1 ROFF=1MEG ION=5M IOFF=1M)", "V(o)"), 1. / 1001., 1e-6);
}

// ---------- models

/// A diode as PSpice's model editor writes it, with its recombination and its temperature coefficients, against the equations.
/// Nothing in it is left out, so limits hold on it.
#[test]
fn a_diode_with_every_word_of_pspice_is_worked_out() {
    const M: &str = ".model DX D(IS=2.2N N=1.8 RS=.5 IKF=0 XTI=3 EG=1.11 CJO=4P M=.33 VJ=.5 FC=.5 ISR=1.5N NR=2 BV=100 IBV=100U IBVL=0 TT=11N TRS1=1M TBV1=0 TIKF=0)";
    let c = parse(&format!("V1 a 0 0.7\nD1 a 0 DX\n{M}\n.op")).unwrap();
    assert!(c.unused.is_none(), "{:?}", c.unused);
    let i = -first(&plots(&c)[0], "I(V1)");
    let v = 0.7 - i * 0.5;
    let y = 1. - v / 0.5f64;
    let want = 2.2e-9 * ((v / (1.8 * VT)).exp() - 1.) + 1.5e-9 * ((v / (2. * VT)).exp() - 1.) * (y * y + 0.005).powf(0.165);
    eprintln!("MEASURED diode {i:.9e} A, by its equation {want:.9e} A");
    assert!((i / want - 1.).abs() < 1e-5, "{i} is not {want}");
    // 100 degrees warmer the series resistance is a tenth larger: at 10 A nearly all of the drop is on it.
    let drop = |t: f64| op(&format!("I1 0 a 10\nD1 a 0 DY\n.model DY D(IS=1n RS=10 TRS1=1m)\n.temp {t}"), "V(a)");
    let junction = |t: f64| op(&format!("I1 0 a 10\nD1 a 0 DY\n.model DY D(IS=1n)\n.temp {t}"), "V(a)");
    near(drop(27.) - junction(27.), 100., 1e-3);
    near(drop(127.) - junction(127.), 110., 1e-3);
    // The second breakdown: at BV both currents flow.
    let back = |more: &str| op(&format!("V1 0 a 5\nD1 a 0 DZ\n.model DZ D(IS=1f BV=5 IBV=10m {more})"), "I(V1)").abs();
    near(back(""), 10e-3, 1e-6);
    near(back("IBVL=2m NBVL=15"), 12e-3, 1e-6);
}

/// The Gummel-Poon equations at a fixed Vbe and Vce, with no resistances: the Early effect in q1 and the knee in q2.
#[test]
fn a_transistor_in_pspices_words_is_at_its_operating_point() {
    let (is, bf, vaf, ikf, br) = (14.34e-15, 255.9, 74.03, 0.2847, 6.092);
    let model = "NPN(IS=14.34F XTI=3 EG=1.11 VA=74.03 BF=255.9 NE=1.307 ISE=0 IK=.2847 XTB=1.5 BR=6.092 NC=2 ISC=0 IKR=0 CJC=7.306P MC=.3416 PC=.75 TRB1=0 QUASIMOD=0)";
    let (be, ce) = (0.7, 5.);
    let c = parse(&format!("V1 b 0 {be}\nV2 c 0 {ce}\nQ1 c b 0 QX\n.model QX {model}\n.op")).unwrap();
    assert!(c.unused.is_none(), "{:?}", c.unused);
    let p = plots(&c).remove(0);
    let bc = be - ce;
    let (fwd, rev) = (is * ((be / VT).exp() - 1.), is * ((bc / VT).exp() - 1.));
    let qb = 1. / (1. - bc / vaf) * (1. + (1. + 4. * fwd / ikf).sqrt()) / 2.;
    let (ic, ib) = ((fwd - rev) / qb - rev / br, fwd / bf + rev / br);
    eprintln!("MEASURED transistor Ic {:.9e} Ib {:.9e} A, by its equations {ic:.9e} and {ib:.9e} A", first(&p, "Ic(Q1)"), first(&p, "Ib(Q1)"));
    assert!((first(&p, "Ic(Q1)") / ic - 1.).abs() < 1e-6, "{} is not {ic}", first(&p, "Ic(Q1)"));
    assert!((first(&p, "Ib(Q1)") / ib - 1.).abs() < 1e-6, "{} is not {ib}", first(&p, "Ib(Q1)"));
    // PTF is not worked out, and quasi-saturation is not either: both are said, and with 0 there is nothing to say.
    let unused = |more: &str| parse(&format!("V1 b 0 0.7\nV2 c 0 5\nQ1 c b 0 QX\n.model QX NPN(IS=1f BF=100 {more})\n.op")).unwrap().unused.map(|f| f.message).unwrap_or_default();
    assert!(unused("PTF=30").contains("ptf") && unused("RCO=10 GAMMA=1n").contains("rco"));
    assert_eq!(unused("PTF=0 GAMMA=1n VO=10"), "");
}

/// The gain of the second transistor is its own, and everything else is that of the first.
#[test]
fn a_model_that_is_like_another_has_its_values() {
    let ic = |name: &str, models: &str| op(&format!("I1 0 b 10u\nV2 c 0 5\nQ1 c b 0 {name}\n{models}"), "Ic(Q1)");
    let both = ".model QA NPN(IS=1f BF=100 NF=1)\n.model QB AKO:QA NPN(BF=200)\n.model QC AKO: QB NPN(NF=1)";
    // GMIN of 1e-12 S between collector and base takes a few pA.
    near(ic("QA", both), 1e-3, 5e-9);
    near(ic("QB", both), 2e-3, 5e-9);
    near(ic("QC", both), 2e-3, 5e-9);
    let f = parse("I1 0 b 10u\nV2 c 0 5\nQ1 c b 0 QB\n.model QB AKO:QNONE NPN(BF=200)\n.op").unwrap_err();
    assert!(f.contains("QNONE") && f.contains("AKO"), "{f}");
    // Two that are like each other are a circle, and that ends.
    assert!(parse("I1 0 b 10u\nV2 c 0 5\nQ1 c b 0 QA\n.model QA AKO:QB NPN(BF=1)\n.model QB AKO:QA NPN(BF=2)\n.op").is_err());
}

/// The substrate is on node s, not on a node of its own called [s].
#[test]
fn a_substrate_in_brackets_is_a_node_like_any_other() {
    let c = parse("I1 0 b 10u\nV2 c 0 5\nV3 s 0 -1\nQ1 c b 0 [s] QA\n.model QA NPN(IS=1f BF=100)\n.op").unwrap();
    assert!(!c.nodes.iter().any(|n| n.contains('[')), "{:?}", c.nodes);
}

/// Two models of one name with other values: the first is used, as in ngspice, and it is said.
#[test]
fn a_model_that_stands_twice_is_said() {
    let files: Files = &[("m.lib", ".model RX RES(R=2)\n.model RX RES(R=3)\n.subckt HALF a b\nR1 a b 1k\n.ends\n.subckt HALF a b\nR1 a b 9k\n.ends\n")];
    let c = parse_with("I1 0 a 1m\nR1 a b RX 1k\nX1 b 0 HALF\n.lib m.lib\n.op", files).unwrap();
    near(first(&plots(&c)[0], "V(a)"), 3., 1e-9);
    let s = said(&c);
    assert!(s.contains("the model RX stands twice: m.lib line 1 is used, and m.lib line 2 is not") && s.contains("the subcircuit HALF stands twice"), "{s}");
    // The same file named twice is one file.
    let once: Files = &[("m.lib", ".model RX RES(R=2)\n")];
    assert_eq!(said(&parse_with("I1 0 a 1m\nR1 a 0 RX 1k\n.lib m.lib\n.lib m.lib\n.op", once).unwrap()), "");
}

/// Each subcircuit means the function that stands in it. Both were the last one read.
#[test]
fn a_function_belongs_to_its_subcircuit() {
    let body = "V1 a 0 1\nX1 a o1 one\nX2 a o2 two\nR1 o1 0 1k\nR2 o2 0 1k\n.func f(x) {x*100}\nE3 o3 0 VALUE={f(V(a))}\nR3 o3 0 1k\n.subckt one i o\n.func f(x) {x*2}\nE1 o 0 VALUE={f(V(i))}\n.ends\n.subckt two i o\nE1 o 0 VALUE={f(V(i))}\n.func f(x) {x*3}\n.ends\n.op";
    let p = plot(body);
    for (n, want) in [("V(o1)", 2.), ("V(o2)", 3.), ("V(o3)", 100.)] {
        near(first(&p, n), want, 1e-6);
    }
}

// ---------- files

#[test]
fn files_of_another_computer_are_looked_for_beside_the_circuit() {
    let files: Files = &[("amp.lib", ".subckt AMP i o\nE1 o 0 i 0 2\n.ends\n")];
    for line in [r#".lib "C:\Users\me\My Models\amp.lib""#, ".include /home/me/models/amp.lib", r".lib D:\amp.lib"] {
        let c = parse_with(&format!("V1 a 0 1\nX1 a o AMP\nR1 o 0 1k\n{line}\n.op"), files).unwrap_or_else(|f| panic!("{line}: {f}"));
        near(first(&plots(&c)[0], "V(o)"), 2., 1e-9);
        assert!(said(&c).contains("amp.lib beside the circuit was read in its place"), "{}", said(&c));
    }
    // PSpice names its own list in every netlist. Without a model from it nothing is missing.
    for line in [r#".lib "nom.lib""#, ".LIB"] {
        let c = parse_with(&format!("V1 a 0 1\nR1 a 0 1k\n{line}\n.op"), &[]).unwrap_or_else(|f| panic!("{line}: {f}"));
        assert!(said(&c).contains("PSpice's own libraries"));
    }
    let shut: Files = &[("secret.lib", "* A part\n$CDNENCSTART\n0a1b2c\n$CDNENCFINISH\n")];
    let f = parse_with("V1 a 0 1\nR1 a 0 1k\n.lib secret.lib\n.op", shut).unwrap_err();
    assert!(f.contains("encrypted by its maker"), "{f}");
    // A file that a library names and that is missing is said. It was taken for the head of a section, and the rest was dropped.
    let half: Files = &[("all.lib", ".lib gone.lib\n.model RX RES(R=2)\n")];
    let f = parse_with("I1 0 a 1m\nR1 a 0 RX 1k\n.lib all.lib\n.op", half).unwrap_err();
    assert!(f.contains("gone.lib"), "{f}");
}

// ---------- runs

/// With `startup` every source is off at 0 and is turned on over 20 us. Behind R and C with T = 1 ms the output is that of a
/// ramp: (t - T (1 - exp(-t/T))) / 20 us while it rises, and then it goes on to 1. It was run as `uic`, with the source at its
/// full value from the first moment.
#[test]
fn startup_turns_the_sources_on_over_20_microseconds() {
    let p = plot("V1 a 0 5\nR1 a o 1k\nC1 o 0 1u\n.tran 5m startup");
    for (t, want) in [(0., 0.), (5e-6, 1.25), (10e-6, 2.5), (20e-6, 5.), (3e-3, 5.)] {
        near(at(&p, "V(a)", t), want, 1e-6);
    }
    let (tau, up) = (1e-3, 20e-6);
    let ramp = |t: f64| 5. * (t - tau * (1. - (-t / tau).exp())) / up;
    near(at(&p, "V(o)", 20e-6), ramp(20e-6), 1e-4);
    for t in [1e-3, 3e-3] {
        near(at(&p, "V(o)", t), 5. + (ramp(up) - 5.) * (-(t - up) / tau).exp(), 1e-2);
    }
}

/// A parameter of a model over the runs: Ic = BF x Ib.
#[test]
fn a_parameter_of_a_model_is_stepped() {
    let text = "t\nI1 0 b 10u\nV2 c 0 5\nQ1 c b 0 QX\n.model QX NPN(IS=1f BF=100)\n.step NPN QX(BF) 100 300 100\n.op\n";
    let (levels, plain, f) = step::read(text);
    assert!(f.is_empty(), "{f:?}");
    let runs = step::runs(&levels);
    assert_eq!(runs[1].label, "QX(BF)=200");
    for r in &runs {
        let c = step::circuit(&plain, &|_| None, r).unwrap();
        near(first(&plots(&c)[0], "Ic(Q1)"), 10e-6 * r.set[0].1, 1e-8);
    }
    let bad = step::Run { set: vec![(step::What::Param("QNONE(BF)".into()), 1.)], label: String::new() };
    assert!(step::circuit(&plain, &|_| None, &bad).unwrap_err()[0].message.contains("qnone"));
}

/// `DEV` is drawn for each part and `LOT` once for the model. At the corners a resistor of 1k with DEV=5% is 950 or 1050 ohm,
/// and two with one LOT keep their ratio.
#[test]
fn the_tolerances_of_pspice_are_drawn() {
    let run = |body: &str, d: Draws| {
        let r = step::Run { set: vec![], label: String::new() };
        let c = step::circuit_drawn(&format!("t\n{body}\n.op\n"), &|_| None, &r, Some(d)).unwrap();
        plots(&c).remove(0)
    };
    let one = "I1 0 a 1m\nR1 a 0 RX 1k\n.model RX RES(R=1 DEV=5%)";
    assert_eq!(step::draws_in(&format!("t\n{one}\n.op\n"), &|_| None), 1);
    near(first(&run(one, Draws::Corner(0)), "V(a)"), 0.95, 1e-9);
    near(first(&run(one, Draws::Corner(1)), "V(a)"), 1.05, 1e-9);
    near(op(one, "V(a)"), 1., 1e-9);
    // Without the equals sign, with LOT too, and with a number that is no percentage.
    near(first(&run("I1 0 a 1m\nR1 a 0 RX 1k\n.model RX RES(R=1 DEV 5% LOT 10%)", Draws::Corner(3)), "V(a)"), 1.15, 1e-9);
    near(first(&run("I1 0 a 1m\nR1 a 0 RX 1k\n.model RX RES(R=2 DEV=0.1)", Draws::Corner(1)), "V(a)"), 2.1, 1e-9);
    let two = |t: &str| format!("V1 i 0 2\nR1 i o RX 1k\nR2 o 0 RX 1k\n.model RX RES(R=1 {t}=20%)");
    let spread = |t: &str| (0..50).map(|k| (first(&run(&two(t), Draws::Random(k)), "V(o)") - 1.).abs()).fold(0., f64::max);
    assert!(spread("LOT") < 1e-9 && spread("DEV") > 0.05, "{} {}", spread("LOT"), spread("DEV"));
    // Of a transistor: the gain of 100 at its ends.
    near(first(&run("I1 0 b 10u\nV2 c 0 5\nQ1 c b 0 QX\n.model QX NPN(IS=1f BF=100 DEV=50%)", Draws::Corner(1)), "Ic(Q1)"), 1.5e-3, 5e-9);
    assert!(parse("I1 0 a 1m\nR1 a 0 RX 1k\n.model RX RES(R=1 DEV=lots)\n.op").unwrap_err().contains("tolerance"));
    // How many runs, and what cannot be one.
    assert_eq!(step::mc_runs("t\n.MC 100 TRAN V(out) YMAX\n"), Ok(Some(100)));
    assert_eq!(step::mc_runs("t\n.op\n"), Ok(None));
    assert!(step::mc_runs("t\n.mc many\n").is_err() && step::mc_runs("t\n.mc 1e9 tran\n").is_err() && step::mc_runs("t\n.mc\n").is_err());
    assert_eq!(step::random("t\n.mc 10 tran v(a) ymax seed=4\n").seed, Some(4));
}

// ---------- measurements

/// An RC of 1 ms from 0 to Vs = 4 V: it is at half after T ln 2, and between 1 ms and 2 ms its mean is by the integral.
#[test]
fn a_measurement_takes_the_parameters_of_the_run() {
    let text = "t\n.param vs=4 t1=1m\nV1 a 0 PULSE(0 {vs} 0 1n 1n 1 2)\nR1 a o 1k\nC1 o 0 1u\n.tran 0 5m 0 5u\n.meas tran th WHEN V(o)={vs/2}\n.meas tran v1 FIND V(o) AT={t1}\n.meas tran avg AVG V(o) FROM={t1} TO='2*t1'\n.meas tran d TRIG AT=0 TARG V(o) VAL={vs/2} RISE=1\n.meas tran r PARAM='v1/vs'\n.meas tran late WHEN V(o)={vs/2} TD={3*t1}\n.meas tran lost FIND V(o) AT={nothing}\n";
    let (all, plain, f) = meas::read(text);
    assert!(f.is_empty(), "{f:?}");
    let c = Circuit::parse(&plain, &|_| None).unwrap();
    let done = meas::work_with(&all, &plots(&c), &c.params);
    let v = |n: &str| done.iter().find(|m| m.name == n).unwrap().value;
    let e = |x: f64| (-x).exp();
    near(v("th").unwrap(), 1e-3 * 2f64.ln(), 2e-6);
    near(v("d").unwrap(), 1e-3 * 2f64.ln(), 2e-6);
    near(v("v1").unwrap(), 4. * (1. - e(1.)), 5e-3);
    near(v("avg").unwrap(), 4. * (1. - (e(1.) - e(2.))), 5e-3);
    near(v("r").unwrap(), 1. - e(1.), 2e-3);
    assert_eq!((v("late"), v("lost")), (None, None));
}

/// Size and phase of an RC at its corner: -3.01 dB and -45 degrees.
#[test]
fn a_measurement_over_frequency_reads_decibels_and_degrees() {
    let fc = 1. / (TAU * 1e-3);
    let text = format!("t\nV1 a 0 AC 1\nR1 a o 1k\nC1 o 0 1u\n.ac dec 200 1 100k\n.meas ac g FIND db(V(o)/V(a)) AT={fc:e}\n.meas ac p FIND ph(V(o)) AT={fc:e}\n.meas ac q FIND vp(o) AT={fc:e}\n.meas ac m FIND mag(V(o)) AT={fc:e}\n");
    let (all, plain, f) = meas::read(&text);
    assert!(f.is_empty(), "{f:?}");
    let c = Circuit::parse(&plain, &|_| None).unwrap();
    let done = meas::work(&all, &plots(&c));
    let v = |n: &str| done.iter().find(|m| m.name == n).and_then(|m| m.value).unwrap_or_else(|| panic!("{done:?}"));
    near(v("g"), -3.0103, 0.01);
    near(v("p"), -45., 0.1);
    near(v("q"), -45., 0.1);
    near(v("m"), std::f64::consts::FRAC_1_SQRT_2, 1e-3);
}

// ---------- finding a point of rest

/// Forty diodes in line behind 1 ohm at 60 V, a latch of two transistors, and a gain of ten million with clamps: each has a
/// point of rest that holds its own equation.
#[test]
fn circuits_that_are_hard_to_start_come_to_rest() {
    let chain: String = (0..40).map(|k| format!("D{k} n{k} n{} DX\n", k + 1)).collect();
    let p = plot(&format!("V1 a 0 60\nR1 a n0 1\n{chain}R2 n40 0 1m\n.model DX D(IS=1e-15)\n.op"));
    let i = first(&p, "I(R1)");
    let v = VT * (i / 1e-15 + 1.).ln();
    near(40. * v + i * 1.001, 60., 1e-3);
    let p = plot("V1 s 0 5\nR1 s c1 1k\nR2 s c2 1k\nR3 c1 b2 10k\nR4 c2 b1 10k\nQ1 c1 b1 0 QX\nQ2 c2 b2 0 QX\n.model QX NPN(IS=1e-15 BF=200 VAF=50)\n.op");
    for c in ["c1", "c2"] {
        let v = first(&p, &format!("V({c})"));
        assert!((0. ..=5.).contains(&v), "{c}: {v}");
    }
    // A follower: its output is its input.
    let amp = ".subckt A p m o\nG1 0 x p m 10\nR1 x 0 1MEG\nV1 h 0 11\nV2 l 0 -11\nD1 x h DX\nD2 l x DX\nE1 o 0 x 0 1\n.model DX D(IS=1e-15 RS=1)\n.ends";
    for v in [-10., -0.1, 0., 3., 10.] {
        near(op(&format!("V1 i 0 {v}\nX1 i o o A\nR1 o 0 1k\n{amp}"), "V(o)"), v, 1e-4);
    }
}

// ---------- what is wrong

/// None of these runs, each says why, and none of them stops the program or goes on for ever.
#[test]
fn broken_lines_are_refused_and_nothing_breaks() {
    let deep = format!("E1 o 0 TABLE {{V(a)}} = {}0,0{}", "(".repeat(5000), ")".repeat(5000));
    let long = format!("E1 o 0 LAPLACE {{V(a)}} = {{{}}}", ["1/(1+s)"; 40].join("*"));
    for line in [
        "E1", "E1 o", "E1 o 0 LAPLACE", "E1 o 0 LAPLACE {V(a)}", "E1 o 0 LAPLACE {V(a)} = {1/(1+s*{x})}", "E1 o 0 TABLE {V(a)} =", "E1 o 0 FREQ {V(a)} = (1,0,0)", "G1 o 0 TABLE = = =",
        "S1 o 0 a 0 NONE", "Q1 o a 0 QX\n.model QX", "Q1 o a 0 QX\n.model QX AKO:", "Q1 o a 0 QX\n.model QX AKO:QX NPN", "R2 o 0 RX 1k\n.model RX RES(R=1 DEV=)", "B1 o 0 V=V(a) laplace=", "B1 o 0 V=",
        "D1 o 0 DX\n.model DX D(IS={1/0})", ".subckt", ".subckt A", "X1 a o A\n.subckt A i o\nX1 i o A\n.ends", ".func", ".func f(", ".func f(x) {f(x)}\nE1 o 0 VALUE={f(1)}", ".lib gone.lib", ".step", "{", "\"", "'",
        &deep, &long,
    ] {
        let body = format!("V1 a 0 1\n{line}\nR1 o 0 1k\n.op");
        // `.step` is read before this and is said here. A table of one pair in five thousand brackets is a fixed value.
        if let Ok(c) = parse(&body) {
            let _ = run(&c, &AtomicBool::new(false));
            assert!(line == deep || c.unused.is_some() || !doubts(&c).is_empty(), "{:?} was taken without a word", line.chars().take(60).collect::<String>());
        }
    }
}
