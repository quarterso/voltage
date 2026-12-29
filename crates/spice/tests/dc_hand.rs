//! Operating points against the hand analysis of a first circuits course. Every wanted number comes from a formula
//! written beside it, never from the simulator.

use quarter_spice::{Circuit, Plot, doubts, run};
use std::sync::atomic::AtomicBool;

fn plots(text: &str) -> Vec<Plot> {
    let c = Circuit::parse(text, &|_| None).unwrap_or_else(|f| panic!("{f:#?}"));
    run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:#?}"))
}

fn op(text: &str, name: &str) -> f64 {
    plots(text)[0].get(name).unwrap_or_else(|| panic!("no {name}")).values[0]
}

#[track_caller]
fn near(got: f64, want: f64, rel: f64) {
    assert!((got - want).abs() <= rel * want.abs().max(1e-12), "{got} is not {want}");
}

/// A MOSFET is the same part from both ends. With drain and source swapped in the netlist the channel runs
/// backwards, and the answer is the one of the part drawn the usual way.
/// Square law in saturation: Id = Kp/2 * W/L * (Vgs - Vto)^2 = 0.5 * 1 mA/V2 * (3 - 1)^2 = 2 mA, so 5 V - 2 V = 3 V.
#[test]
fn a_mosfet_drawn_backwards_is_the_same_mosfet() {
    let usual = "m\nVdd d 0 5\nVg g 0 3\nRd d o 1k\nM1 o g 0 0 N W=10u L=1u\n.model N NMOS(Vto=1 Kp=100u)\n";
    let swapped = "m\nVdd d 0 5\nVg g 0 3\nRd d o 1k\nM1 0 g o 0 N W=10u L=1u\n.model N NMOS(Vto=1 Kp=100u)\n";
    near(op(usual, "V(o)"), 3., 1e-6);
    near(op(swapped, "V(o)"), 3., 1e-6);
}

/// A self-biased JFET: Id = Beta * (Vgs - Vto)^2 and Vgs = -Id * Rs. With Beta = 1 mA/V2, Vto = -2 V and
/// Rs = 1k, x = Id in mA solves x = (2 - x)^2, so Id = 1 mA and the source sits at 1 V. Drawn backwards it is the same.
#[test]
fn a_jfet_drawn_backwards_is_the_same_jfet() {
    let rest = "Vdd d0 0 15\nRd d0 d 1k\nRg g 0 1Meg\nRs s 0 1k\n.model J NJF(Vto=-2 Beta=1m)\n";
    near(op(&format!("j\nJ1 d g s J\n{rest}"), "V(s)"), 1., 1e-4);
    near(op(&format!("j\nJ1 s g d J\n{rest}"), "V(s)"), 1., 1e-4);
}

/// A pulse with no rise time is still at its first value at the moment it begins, as the ngspice manual's table for
/// PULSE has it (time 0: V1): https://ngspice.sourceforge.io/docs/ngspice-html-manual/manual.xhtml
/// So the point of rest is the low level, and the run from there is the step response of the RC:
/// v(t) = 1 - exp(-t / RC), with RC = 1k * 1u = 1 ms.
#[test]
fn a_pulse_with_no_rise_time_starts_from_its_first_value() {
    near(op("p\nV1 in 0 PULSE(0 5 0 0 0 1m 2m)\nR1 in out 1k\nR2 out 0 1k\n.op\n", "V(in)"), 0., 1e-9);
    let p = &plots("p\nV1 in 0 PULSE(0 1 0 0 0 1 2)\nR1 in out 1k\nC1 out 0 1u\n.tran 5m\n")[0];
    let out = &p.get("V(out)").unwrap().values;
    let at = |t: f64| {
        let i = p.x.partition_point(|x| *x < t).clamp(1, p.x.len() - 1);
        out[i - 1] + (out[i] - out[i - 1]) * (t - p.x[i - 1]) / (p.x[i] - p.x[i - 1])
    };
    near(out[0], 0., 1e-9);
    near(at(1e-3), 1. - (-1f64).exp(), 1e-2);
    near(at(3e-3), 1. - (-3f64).exp(), 1e-2);
}

/// A P-channel power MOSFET as a high-side switch. LTspice marks it with the word `pchan` in the model.
/// On, in the triode region: Id = Kp * (Vov * Vsd - Vsd^2 / 2) with Vov = 10 - 2 = 8 V, and Id = (10 - Vsd) / 100.
/// So 2.5 Vsd^2 - 40.01 Vsd + 0.1 = 0, and the smaller root is the drop across the switch.
#[test]
fn a_p_channel_power_mosfet_is_p_channel() {
    let t = |vg: f64| format!("p\nVdd s 0 10\nVg g 0 {vg}\nM1 d g s P\nRl d 0 100\n.model P VDMOS(pchan Vto=-2 Kp=5)\n");
    let drop = (40.01 - (40.01f64 * 40.01 - 4. * 2.5 * 0.1).sqrt()) / 5.;
    near(op(&t(0.), "V(d)"), 10. - drop, 1e-6);
    // Gate at the source: off, and only leakage reaches the load.
    assert!(op(&t(10.), "V(d)").abs() < 1e-6);
}

/// `DC=5` is the same as `DC 5`: SPICE reads an equals sign as a space.
#[test]
fn a_source_value_written_with_an_equals_sign_counts() {
    near(op("v\nV1 a 0 dc=5\nR1 a 0 1k\n", "V(a)"), 5., 1e-9);
    // 1 mA into 1k is 1 V.
    near(op("i\nI1 0 a DC=1m\nR1 a 0 1k\n", "V(a)"), 1., 1e-9);
}

/// The model is the last word that names one, so a body that is on a node with the same name as the model still
/// counts. Body effect: Vth = Vto + Gamma * (sqrt(Phi + Vsb) - sqrt(Phi)) with Vsb = 2 V, and
/// Id = Kp/2 * W/L * (Vgs - Vth)^2 through 1k from 5 V.
#[test]
fn a_node_with_the_name_of_the_model_is_still_a_node() {
    let t = "m\nVdd d 0 5\nVg g 0 3\nRd d o 1k\nVb n 0 -2\nRb n 0 1k\nM1 o g 0 n N W=10u L=1u\n.model N NMOS(Vto=1 Kp=100u Gamma=0.5 Phi=0.6)\n";
    let vth = 1. + 0.5 * ((0.6f64 + 2.).sqrt() - 0.6f64.sqrt());
    near(op(t, "V(o)"), 5. - 1e3 * 0.5 * 1e-3 * (3. - vth) * (3. - vth), 1e-6);
}

/// What is read and not worked out has to be said, or the answer looks like the one of the circuit as written.
/// LTspice's Rser and the temperature of a resistor are worked out: 1k inside a source of 5 V halves it into 1k, and
/// 1 %/K doubles R1 at 127 C.
#[test]
fn values_that_are_left_out_are_said() {
    let said = |t: &str| doubts(&Circuit::parse(t, &|_| None).unwrap()).into_iter().map(|f| f.message).collect::<Vec<_>>().join("\n");
    assert!(said("v\nV1 a 0 5 Cpar=1u\nR1 a 0 1k\n").contains("V1 has cpar"), "{}", said("v\nV1 a 0 5 Cpar=1u\nR1 a 0 1k\n"));
    assert!(said("i\nI1 0 a 1m Rser=1k\nR1 a 0 1k\n").contains("I1 has rser"));
    assert!(said("r\n.temp 127\nV1 a 0 1\nR1 a 0 1k dtemp=20\n").contains("R1 has dtemp"));
    for fine in ["R1 a 0 1k", "R1 a 0 1k tc=0.01", "R1 a 0 1k\nC1 a 0 10u V=16 Irms=2.3 Rser=0.02 Lser=0 mfg=\"x\" type=\"X5R\"", "R1 a 0 1k tol=5 pwr=0.25"] {
        assert_eq!(said(&format!("r\nV1 a 0 1 Rser=1\n{fine}\n")), "", "{fine}");
    }
}
