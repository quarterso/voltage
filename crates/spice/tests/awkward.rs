//! Values as people write them, and circuits at the edge. Where ngspice 45.2 has an answer it stands beside the test;
//! it was read off with `tools/check/spice_against_ngspice.py ... course` or a netlist of the same parts.

use std::sync::atomic::AtomicBool;

use quarter_spice::{Circuit, Plot, doubts, parse_number, run};

fn plot(body: &str) -> Plot {
    let c = Circuit::parse(&format!("t\n{body}\n"), &|_| None).unwrap_or_else(|f| panic!("{body}: {f:?}"));
    run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{body}: {f:?}")).remove(0)
}

fn op(body: &str, name: &str) -> f64 {
    plot(body).get(name).unwrap_or_else(|| panic!("no {name}")).values[0]
}

/// What is said against it, as one text.
fn refused(body: &str) -> String {
    match Circuit::parse(&format!("t\n{body}\n"), &|_| None) {
        Err(f) => f.into_iter().map(|f| f.message).collect::<Vec<_>>().join("; "),
        Ok(c) => run(&c, &AtomicBool::new(false)).expect_err(body).into_iter().map(|f| f.message).collect::<Vec<_>>().join("; "),
    }
}

fn doubted(body: &str) -> String {
    doubts(&Circuit::parse(&format!("t\n{body}\n"), &|_| None).unwrap_or_else(|f| panic!("{body}: {f:?}"))).into_iter().map(|f| f.message).collect::<Vec<_>>().join("; ")
}

fn at(p: &Plot, name: &str, x: f64) -> f64 {
    let s = p.get(name).unwrap_or_else(|| panic!("no {name}"));
    let i = p.x.partition_point(|v| *v < x).clamp(1, p.x.len() - 1);
    s.values[i - 1] + (s.values[i] - s.values[i - 1]) * (x - p.x[i - 1]) / (p.x[i] - p.x[i - 1])
}

#[track_caller]
fn near(got: f64, want: f64, rel: f64) {
    assert!((got - want).abs() <= rel * want.abs().max(1e-300), "{got} is not {want}");
}

/// 3 V over this and 10k: the voltage between them tells what the resistor was taken for.
fn taken(r: &str) -> f64 {
    let v = op(&format!("V1 i 0 3\nR1 i o {r}\nR2 o 0 10k"), "V(o)");
    (3. - v) / v * 1e4
}

#[test]
fn a_space_before_the_unit_does_not_lose_it() {
    // "10 k" was read as 10 ohm, and "100 nF" as 100 farad.
    for (text, want) in [("10 k", 1e4), ("10 kΩ", 1e4), ("10 kohm", 1e4), ("4.7 Meg", 4.7e6), ("100 ohm", 100.), ("100 Ω", 100.), ("10k", 1e4), ("4k7", 4700.), ("4k7Ω", 4700.), ("1meg", 1e6), ("1e3", 1000.), ("2R2", 2.2), ("{2*5k}", 1e4)] {
        near(taken(text), want, 1e-6);
    }
    near(at(&plot("V1 i 0 PULSE(0 1 0 1n 1n 1 2)\nR1 i o 1k\nC1 o 0 100 nF\n.tran 300u"), "V(o)", 1e-4), 1. - (-1f64).exp(), 1e-3);
    near(op("V1 o 0 5 V\nR1 o 0 1k", "V(o)"), 5., 1e-12);
    near(op("V1 o 0 DC 10 mV\nR1 o 0 1k", "V(o)"), 0.01, 1e-12);
    near(op("I1 0 o 2 mA\nR1 o 0 1k", "V(o)"), 2., 1e-9);
}

#[test]
fn a_comma_is_not_a_point_and_is_not_dropped() {
    // "4,7k" was read as 4 ohm. ngspice takes it for 7k.
    let f = refused("V1 i 0 3\nR1 i o 4,7k\nR2 o 0 10k");
    assert!(f.contains("7k") && f.contains("with a point"), "{f}");
    assert!(refused("V1 i 0 3,3\nR1 i 0 1k").contains("not understood"));
}

#[test]
fn letters_that_mean_something_else_on_paper_are_told() {
    near(taken("1M"), 1e-3, 1e-3);
    assert!(doubted("V1 a 0 1\nR1 a 0 1M").contains("Write 1Meg"));
    assert!(doubted("V1 a 0 1\nR1 a 0 2.2MΩ").contains("Write 2.2Meg"));
    assert!(doubted("V1 a 0 1\nR1 a 0 1k\nC1 a 0 1F").contains("femto"));
    for fine in ["1Meg", "1MEG", "1m", "1k", "10"] {
        assert_eq!(doubted(&format!("V1 a 0 1\nR1 a 0 {fine}")), "", "{fine}");
    }
}

#[test]
fn small_greek_and_large_numbers_are_read() {
    for (text, want) in [("10u", 1e-5), ("10µ", 1e-5), ("10μF", 1e-5), ("1a", 1e-18), ("0", 0.), ("-0", 0.), ("-3k3", -3300.), ("+5", 5.), ("1k5Ω", 1500.), ("1n5F", 1.5e-9), ("1E-12", 1e-12), ("0.000001", 1e-6)] {
        near(parse_number(text).unwrap_or_else(|| panic!("{text}")), want, 1e-12);
    }
    for text in ["4k7k", "1k5x", "1 k", "4,7", "--5", "1..2"] {
        assert_eq!(parse_number(text), None, "{text}");
    }
    assert!(refused("V1 a 0 1\nR1 a 0 1e400").contains("not a number a circuit can have"));
    // A divider of two 1T resistors, and 1 fA through 1G. ngspice: 0.5 V and 1 uV.
    near(op("V1 i 0 1\nR1 i o 1T\nR2 o 0 1T", "V(o)"), 0.5, 1e-9);
    near(op("I1 0 x 1f\nR1 x 0 1G", "V(x)"), 1e-6, 1e-9);
    // Fifteen decades apart.
    near(op("V1 i 0 1\nR1 i o 1G\nR2 o 0 1u", "V(o)"), 1e-15, 1e-6);
}

#[test]
fn a_step_without_a_rise_time_begins_at_its_first_value() {
    // The capacitor was full from the start, and the curve flat at 5 V. ngspice: 3.1597 V after one time constant, with
    // a rise of one microsecond that it puts there itself. By hand: 5(1 - 1/e) = 3.1606 V.
    for wave in ["PULSE(0 5)", "PULSE(0 5 0 0 0 1 2)", "PULSE(0 5 0 0 0)", "PWL(0 0 0 5 1 5)"] {
        let c = format!("V1 i 0 {wave}\nR1 i o 1k\nC1 o 0 1u\n");
        let p = plot(&format!("{c}.tran 5m"));
        near(at(&p, "V(o)", 1e-3), 5. * (1. - (-1f64).exp()), 1e-4);
        assert_eq!(op(&c, "V(o)"), 0., "{wave}: at rest the step has not come yet");
        // A time constant that is a 500th of the run.
        let p = plot(&format!("V1 i 0 {wave}\nR1 i o 1k\nC1 o 0 10n\n.tran 5m"));
        near(at(&p, "V(o)", 1e-5), 5. * (1. - (-1f64).exp()), 2e-3);
    }
    // ngspice with a current: 0.2588 V after 0.3 ms with its own rise of 1 us. By hand: 1 - exp(-0.3) = 0.2592.
    let p = plot("I1 0 o PULSE(0 1m 0 0 0 1 2)\nR1 o 0 1k\nC1 o 0 1u\n.tran 2m");
    near(at(&p, "V(o)", 3e-4), 1. - (-0.3f64).exp(), 1e-4);
    // Later in the run, and a square wave.
    let p = plot("V1 i 0 PULSE(0 5 1m 0 0 1 2)\nR1 i o 1k\nC1 o 0 1u\n.tran 5m");
    assert_eq!(at(&p, "V(o)", 0.99e-3), 0.);
    near(at(&p, "V(o)", 2e-3), 5. * (1. - (-1f64).exp()), 1e-4);
    // Steady state of a square wave of 1 ms into RC = 1 ms, from 0 to 1 V: the top is 1/(1 + exp(-0.5)).
    let p = plot("V1 i 0 PULSE(0 1 0 0 0 0.5m 1m)\nR1 i o 1k\nC1 o 0 1u\n.tran 12m");
    near(at(&p, "V(o)", 10.5e-3), 1. / (1. + (-0.5f64).exp()), 1e-3);
}

#[test]
fn the_resistance_inside_a_source_and_a_coil_counts() {
    // LTspice writes these on the line of the part. They were dropped without a word.
    near(op("V1 o 0 5 Rser=1k\nR1 o 0 1k", "V(o)"), 2.5, 1e-9);
    near(op("V1 o 0 5 Rser=1k\nR1 o 0 1k", "I(V1)"), -2.5e-3, 1e-9);
    near(op("V1 i 0 5\nL1 i o 1m Rser=1k\nR1 o 0 1k", "V(o)"), 2.5, 1e-9);
    // Two sources side by side have an answer when one is not ideal. 5 V and 4 V with 1 ohm: 1 A.
    near(op("V1 o 0 5\nV2 o 0 4 Rser=1\nR1 o 0 1k", "I(V2)"), 1., 1e-9);
    // A coil of 1 mH and 10 ohm: R/L = 1e4, so 1 - 1/e of the last current after 0.1 ms.
    let p = plot("V1 i 0 PULSE(0 1 0 0 0 1 2)\nL1 i 0 1m Rser=10\n.tran 1m");
    near(at(&p, "I(L1)", 1e-4), 0.1 * (1. - (-1f64).exp()), 1e-3);
    // A capacitor with 10 ohm inside takes a step of 1 V behind 90 ohm: 0.1 V at once.
    let p = plot("V1 i 0 PULSE(0 1 0 0 0 1 2)\nR1 i o 90\nC1 o 0 1u Rser=10\n.tran 1m");
    near(at(&p, "V(o)", 1e-7), 1. - 0.9 * (-1e-3f64).exp(), 2e-3);
    near(at(&p, "V(o)", 1e-4), 1. - 0.9 * (-1f64).exp(), 1e-3);
    let p = plot("V1 i 0 PULSE(0 1 0 0 0 1 2)\nR1 i o 1k\nC1 o 0 1u Rpar=1k\n.tran 10m");
    near(at(&p, "V(o)", 9.9e-3), 0.5, 1e-3);
    assert!(doubted("V1 a 0 1\nR1 a 0 1k\nC1 a 0 1u Lser=1n").contains("lser"));
}

#[test]
fn several_in_one_and_the_temperature_count() {
    // ngspice: 1 V for m=2 and 1.2 V at 77 C. Both were 1.5 V here.
    near(op("V1 i 0 3\nR1 i o 1k\nR2 o 0 1k m=2", "V(o)"), 1., 1e-9);
    near(op("V1 i 0 3\nR1 i o 10k tc1=0.01 tc2=0\nR2 o 0 10k\n.options temp=77", "V(o)"), 1.2, 1e-9);
    // 1 + 50*0.01 + 2500*0.0002 = 2.
    near(op("V1 i 0 3\nR1 i o 10k tc=0.01,0.0002\nR2 o 0 10k\n.temp 77", "V(o)"), 1., 1e-9);
    near(op("V1 i 0 3\nR1 i o 10k tc1=0.01\nR2 o 0 10k", "V(o)"), 1.5, 1e-9);
    // A sweep of the temperature turns the resistor too: at 127 C it is 20k.
    let p = plot("V1 i 0 3\nR1 i o 10k tc1=0.01\nR2 o 0 10k\n.dc temp 27 127 50");
    for (got, want) in p.get("V(o)").unwrap().values.iter().zip([1.5, 1.2, 1.]) {
        near(*got, want, 1e-9);
    }
    let p = plot("V1 i 0 PULSE(0 1 0 0 0 1 2)\nR1 i o 1k\nC1 o 0 1u m=2\n.tran 5m");
    near(at(&p, "V(o)", 2e-3), 1. - (-1f64).exp(), 1e-3);
    assert!(refused("V1 a 0 1\nR1 a 0 1k m=0").contains("m=0"));
}

#[test]
fn the_old_polynomials_are_worked_out() {
    // ngspice: 14, -10 and 20 V.
    near(op("V1 a 0 2\nV2 b 0 3\nE1 o 0 POLY(2) a 0 b 0 1 2 3\nR1 o 0 1k", "V(o)"), 14., 1e-9);
    near(op("V1 1 0 2\nV2 2 0 3\nE1 o 0 POLY(1) 1 2 0 10\nR1 o 0 1k", "V(o)"), -10., 1e-9);
    near(op("V1 a 0 2\nR1 a b 1k\nV2 b 0 0\nF1 0 o POLY(1) V2 0 10\nR3 o 0 1k", "V(o)"), 20., 1e-9);
    // The order of the products: 1, a, b, aa, ab, bb, aaa. 1·(a·b) + 2·(a·a·a) with a = 2 and b = 3 is 22.
    near(op("V1 a 0 2\nV2 b 0 3\nE1 o 0 POLY(2) (a,0) (b,0) 0 0 0 0 1 0 2\nR1 o 0 1k", "V(o)"), 22., 1e-9);
    // One number alone is a gain.
    near(op("V1 a 0 2\nG1 0 o POLY(1) a 0 1m\nR1 o 0 1k", "V(o)"), 2., 1e-9);
    assert!(refused("V1 a 0 2\nE1 o 0 POLY(2) a 0 b\nR1 o 0 1k").contains("after POLY(1)"));
}

#[test]
fn zero_and_negative_values_work() {
    // ngspice: 6 V and -4 V.
    near(op("V1 i 0 3\nR1 i o 1k\nR2 o 0 -2k", "V(o)"), 6., 1e-9);
    near(op("V1 a 0 2\nE1 o 0 a 0 -2\nR1 o 0 1k", "V(o)"), -4., 1e-9);
    assert_eq!(op("V1 a 0 0\nR1 a o 1k\nR2 o 0 1k", "V(o)"), 0.);
    near(op("V1 a 0 -5\nR1 a o 1k\nR2 o 0 1k", "V(o)"), -2.5, 1e-9);
    near(op("V1 a 0 5\nR1 a o 0\nR2 o 0 1k", "V(o)"), 5., 1e-6);
    near(op("V1 a 0 5\nR1 a o 1k\nR2 o 0 1k\nC1 o 0 0", "V(o)"), 2.5, 1e-9);
    let p = plot("V1 a 0 0\nR1 a 0 1k\n.dc V1 2 -2 -1");
    assert_eq!(p.x, [2., 1., 0., -1., -2.]);
}

#[test]
fn what_has_no_one_answer_is_refused_in_words() {
    // ngspice says "singular matrix" for each of these.
    assert!(refused("V1 o 0 5\nV2 a o 3\nV3 a 0 8\nR1 o 0 1k").contains("closes a loop"));
    assert!(refused("V1 o 0 5\nV2 o 0 5\nR1 o 0 1k").contains("side by side"));
    assert!(refused("I1 0 o 1m\nC1 o 0 1u").contains("Nothing sets the voltage of o"));
    assert!(refused("V1 i 0 5\nC1 i o 1u\nC2 o 0 1u").contains("Nothing sets the voltage of o"));
}

#[test]
fn a_hint_for_the_first_guess_is_no_mistake() {
    let of = |off: &str| op(&format!("V1 i 0 3\nR1 i o 1k\nD1 o 0 DX {off}\n.model DX D(IS=1E-14)"), "V(o)");
    near(of("OFF"), of(""), 1e-6);
    // ngspice: 0.67695 V, with its usual tolerance of a thousandth.
    near(of("OFF"), 0.676948137, 1e-3);
}

#[test]
fn a_start_value_that_does_not_count_is_told() {
    let c = "V1 i 0 0\nR1 i o 1k\nC1 o 0 1u IC=5\n.tran 1u 2m";
    assert!(doubted(c).contains("the IC of C1 is not used"));
    assert_eq!(doubted(&format!("{c} 0 1u uic")), "");
    // ngspice with uic: 3.704091 V after 0.3 ms.
    near(at(&plot(&format!("{c} 0 1u uic")), "V(o)", 3e-4), 3.704091, 1e-5);
}

#[test]
fn a_transistor_that_conducts_backwards_has_an_answer() {
    const M: &str = "\n.model MN NMOS(LEVEL=1 VTO=0.7 KP=110U LAMBDA=0.04 GAMMA=0.4 PHI=0.65)\n.model MP PMOS(LEVEL=1 VTO=-1 KP=80U LAMBDA=0.03)\n.model JN NJF(VTO=-2 BETA=1.3M LAMBDA=2M)\n.model VD VDMOS(VTO=2 KP=5 IS=1E-12 RB=0.01)";
    // "could not be worked out" before, whenever the drain was half a volt or more below the source.
    // ngspice: -1.1418710 V.
    near(op(&format!("V1 a 0 -2\nR1 a o 10k\nM1 o 0 0 a MN W=20u L=1u{M}"), "V(o)"), -1.1418710, 1e-6);
    // A pass transistor charges from its source side: the same answer whichever way it is drawn.
    let pass = |d: &str, s: &str| op(&format!("V1 i 0 3\nV2 g 0 5\nR1 o 0 10k\nM1 {d} g {s} 0 MN W=20u L=1u{M}"), "V(o)");
    near(pass("i", "o"), pass("o", "i"), 1e-6);
    let pass = |d: &str, s: &str| op(&format!("V1 i 0 3\nV2 g 0 0\nR1 o 0 10k\nM1 {d} g {s} i MP W=20u L=1u{M}"), "V(o)");
    near(pass("i", "o"), pass("o", "i"), 1e-6);
    // A JFET is the same both ways.
    let pass = |d: &str, s: &str| op(&format!("V1 i 0 5\nR1 o 0 1k\nJ1 {d} 0 {s} JN{M}"), "V(o)");
    near(pass("i", "o"), pass("o", "i"), 1e-6);
    // A power transistor that is off carries a current backwards through its body: one diode below ground.
    let v = op(&format!("V1 a 0 -10\nR1 a o 1k\nM1 o 0 0 VD{M}"), "V(o)");
    near(v, -0.0258650 * ((10. + v) / 1e3 / 1e-12_f64).ln(), 1e-3);
}

/// What is said against a netlist, or nothing when reading it takes longer than a person waits.
fn said_in_time(body: String, seconds: u64) -> Option<Vec<String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let said = match Circuit::parse(&format!("t\n{body}\n"), &|_| None) {
            Err(f) => f.into_iter().map(|f| f.message).collect(),
            Ok(_) => vec![],
        };
        let _ = tx.send(said);
    });
    rx.recv_timeout(std::time::Duration::from_secs(seconds)).ok()
}

/// Audit of 16 December: each use went 30 deep on its own, so two uses made 2^31 messages and reading never ended.
#[test]
fn a_subcircuit_that_uses_itself_twice_is_refused_at_once() {
    let said = said_in_time(".subckt a 1 2\nX1 1 2 a\nX2 1 2 a\n.ends\nX0 n 0 a\nV1 n 0 1".into(), 5).expect("reading it does not end");
    assert!(said.iter().any(|m| m.contains("holds itself without end")), "{said:?}");
    assert!(said.len() <= 4, "said {} times", said.len());
    // Through another one, too.
    let said = said_in_time(".subckt a 1 2\nX1 1 2 b\nX2 1 2 b\n.ends\n.subckt b 1 2\nX1 1 2 a\nX2 1 2 a\n.ends\nX0 n 0 a\nV1 n 0 1".into(), 5).expect("reading it does not end");
    assert!(said.iter().any(|m| m.contains("holds itself without end")), "{said:?}");
    assert!(said.len() <= 8, "said {} times", said.len());
}

/// 30 subcircuits that each use the next one twice are 2^30 resistors. That is refused, with the reason.
#[test]
fn a_circuit_that_doubles_thirty_times_is_refused_with_the_reason() {
    let mut body = String::new();
    for i in 0..30 {
        body += &format!(".subckt s{i} 1 2\nX1 1 2 s{}\nX2 1 2 s{}\n.ends\n", i + 1, i + 1);
    }
    body += ".subckt s30 1 2\nR1 1 2 1k\n.ends\nX0 n 0 s0\nV1 n 0 1";
    let said = said_in_time(body, 60).expect("reading it does not end");
    assert!(said.iter().any(|m| m.contains("more than 20000 parts")), "{said:?}");
    // The same with nothing in the last one: no part is made, and it still ends.
    let mut body = String::new();
    for i in 0..30 {
        body += &format!(".subckt s{i} 1 2\nX1 1 2 s{}\nX2 1 2 s{}\n.ends\n", i + 1, i + 1);
    }
    body += ".subckt s30 1 2\n.ends\nX0 n 0 s0\nV1 n 0 1";
    assert!(said_in_time(body, 60).expect("reading it does not end").iter().any(|m| m.contains("more than 20000 parts")));
}

/// A subcircuit used many times, and one inside another, is still read: the limit is for what no bench holds.
#[test]
fn a_subcircuit_used_many_times_and_nested_still_works() {
    let v = op(".subckt half a b c\nR1 a b 1k\nR2 b c 1k\n.ends\n.subckt two a c\nX1 a m c half\nX2 a m c half\n.ends\nV1 in 0 10\nXa in 0 two\nXb in 0 two\n.op", "V(xa.m)");
    assert!((v - 5.).abs() < 1e-9, "{v}");
}
