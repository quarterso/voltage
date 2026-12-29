use super::*;

fn plots(text: &str) -> Vec<Plot> {
    let c = Circuit::parse(text, &|_| None).unwrap_or_else(|f| panic!("{f:#?}"));
    run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:#?}"))
}

fn faults(text: &str) -> Vec<Fault> {
    match Circuit::parse(text, &|_| None) {
        Err(f) => f,
        Ok(c) => run(&c, &AtomicBool::new(false)).expect_err("this circuit has a fault"),
    }
}

fn at(p: &Plot, name: &str, x: f64) -> f64 {
    let s = p.get(name).unwrap_or_else(|| panic!("{name} is not in {:?}", p.series.iter().map(|s| &s.name).collect::<Vec<_>>()));
    let i = p.x.partition_point(|v| *v < x).clamp(1, p.x.len() - 1);
    let (a, b) = (p.x[i - 1], p.x[i]);
    s.values[i - 1] + (s.values[i] - s.values[i - 1]) * (x - a) / (b - a)
}

#[track_caller]
fn near(got: f64, want: f64, rel: f64) {
    assert!((got - want).abs() <= rel * want.abs().max(1e-12), "{got} is not {want}");
}

fn op(text: &str, name: &str) -> f64 {
    plots(text)[0].get(name).unwrap_or_else(|| panic!("no {name}")).values[0]
}

#[test]
fn a_divider_matches_the_hand_answer() {
    let t = "divider\nV1 in 0 5\nR1 in out 1k\nR2 out 0 2k\n.op\n";
    near(op(t, "V(out)"), 10. / 3., 1e-9);
    near(op(t, "I(R1)"), 5. / 3000., 1e-9);
    // SPICE counts a current into the plus side, so a source that gives has a negative one.
    near(op(t, "I(V1)"), -5. / 3000., 1e-9);
}

#[test]
fn every_kind_of_source_is_worked_out() {
    let t = "sources\nI1 0 a 1m\nR1 a 0 1k\nE1 b 0 a 0 3\nR2 b 0 1k\nG1 0 c a 0 2m\nR3 c 0 1k\nV0 a d 0\nR4 d 0 1k\nF1 0 e V0 4\nR5 e 0 1k\nH1 f 0 V0 500\nR6 f 0 1k\nB1 g 0 V=V(a)*V(a)+I(V0)*1k\nR7 g 0 1k\nB2 0 h I=V(b)/1k\nR8 h 0 2k\n";
    near(op(t, "V(a)"), 0.5, 1e-9);
    near(op(t, "V(b)"), 1.5, 1e-9);
    near(op(t, "V(c)"), 1., 1e-9);
    near(op(t, "V(e)"), 2., 1e-9);
    near(op(t, "V(f)"), 0.25, 1e-9);
    near(op(t, "V(g)"), 0.75, 1e-6);
    near(op(t, "V(h)"), 3., 1e-6);
}

#[test]
fn thevenin_by_a_sweep_of_the_load() {
    // 10 V behind 2k and 3k: Vth = 6 V and Rth = 1.2k. Most power goes into a load of the same resistance.
    let power = |r: f64| {
        let v = op(&format!("t\nV1 a 0 10\nR1 a b 2k\nR2 b 0 3k\nRL b 0 {r}\n"), "V(b)");
        v * v / r
    };
    near(power(1200.), 36. / 4. / 1200., 1e-9);
    assert!(power(1200.) > power(1100.) && power(1200.) > power(1300.));
}

#[test]
fn an_rc_reaches_63_percent_at_one_time_constant() {
    let p = &plots("rc\nV1 in 0 PULSE(0 1 0 1n 1n 1 2)\nR1 in out 1k\nC1 out 0 1u\n.tran 5m\n")[0];
    near(at(p, "V(out)", 1e-3), 1. - (-1f64).exp(), 1e-3);
    near(at(p, "V(out)", 3e-3), 1. - (-3f64).exp(), 1e-3);
    near(at(p, "I(C1)", 1e-3), (-1f64).exp() * 1e-3, 3e-3);
    assert!(p.x.len() < 3000, "{} points", p.x.len());
}

#[test]
fn an_rlc_rings_at_the_right_frequency_and_dies_at_the_right_rate() {
    // w0 = 1e5, a = R/2L = 5e3.
    let p = &plots("rlc\nV1 in 0 PULSE(0 1 0 1n 1n 1 2)\nR1 in a 100\nL1 a out 10m\nC1 out 0 10n\n.tran 0 400u 0 0.2u\n")[0];
    let (a, w0) = (5e3f64, 1e5f64);
    let w = (w0 * w0 - a * a).sqrt();
    for t in [20e-6, 50e-6, 100e-6, 250e-6] {
        let want = 1. - (-a * t).exp() * ((w * t).cos() + a / w * (w * t).sin());
        assert!((at(p, "V(out)", t) - want).abs() < 4e-3, "{t}: {} {want}", at(p, "V(out)", t));
    }
}

#[test]
fn a_low_pass_is_three_db_down_at_its_corner() {
    let p = &plots("bode\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 159.154943n\n.ac dec 20 10 100k\n")[0];
    let i = p.x.iter().position(|f| (f - 1000.).abs() < 1e-6).expect("1 kHz is a point of the grid");
    let out = p.get("V(out)").unwrap();
    let v = C64 { re: out.values[i], im: out.imag[i] };
    near(v.db(), -3.0103, 1e-4);
    near(v.degrees(), -45., 1e-5);
    assert_eq!((p.x.len(), p.log), (81, true));
}

#[test]
fn an_inverting_amplifier_has_the_gain_of_its_resistors() {
    let t = "amp\nV1 in 0 0.1\nR1 in m 1k\nR2 m out 10k\nE1 out 0 0 m 1Meg\n";
    near(op(t, "V(out)"), -1., 2e-5);
}

#[test]
fn a_diode_drops_about_what_ngspice_says() {
    // ngspice 45: V(a) = 0.692 at about 4.3 mA for Is=1e-14.
    let t = "d\nV1 in 0 5\nR1 in a 1k\nD1 a 0 DX\n.model DX D(Is=1e-14)\n";
    let v = op(t, "V(a)");
    let i = 1e-14 * ((v / thermal_voltage(300.15)).exp() - 1.);
    near((5. - v) / 1e3, i, 1e-5);
    near(op(t, "I(D1)"), i, 1e-5);
}

#[test]
fn a_half_wave_rectifier_charges_its_capacitor() {
    let p = &plots("rect\nV1 in 0 SIN(0 10 50)\nD1 in out DX\nC1 out 0 100u\nR1 out 0 1k\n.model DX D(Is=1e-14 Rs=0.5)\n.tran 100m\n")[0];
    let top = p.get("V(out)").unwrap().values.iter().copied().fold(0., f64::max);
    assert!((8.8..9.5).contains(&top), "{top}");
    assert!(at(p, "V(out)", 0.095) > 7.5);
}

#[test]
fn a_transistor_amplifies_and_a_mosfet_switches() {
    let t = "ce\nVcc c 0 10\nVb b 0 0.65\nRc c out 1k\nQ1 out b 0 N\n.model N NPN(Is=1e-14 Bf=200)\n";
    let ic = 1e-14 * ((0.65 / thermal_voltage(300.15)).exp() - 1.);
    near(op(t, "Ic(Q1)"), ic, 1e-4);
    near(op(t, "Ib(Q1)"), ic / 200., 1e-4);
    near(op(t, "V(out)"), 10. - ic * 1e3, 1e-4);
    let m = |vg: f64| op(&format!("m\nVdd d 0 5\nVg g 0 {vg}\nRd d out 1k\nM1 out g 0 0 N W=100u L=10u\n.model N NMOS(Vto=1 Kp=200u)\n"), "V(out)");
    near(m(0.5), 5., 1e-4);
    // Saturation: 0.5 * 2e-3 * (2-1)^2 = 1 mA.
    near(m(2.), 4., 1e-4);
    assert!(m(5.) < 0.7);
    let p = op("p\nVdd d 0 5\nVg g 0 3\nRd out 0 1k\nM1 out g d d P W=100u L=10u\n.model P PMOS(Vto=-1 Kp=200u)\n", "V(out)");
    near(p, 1., 1e-4);
}

#[test]
fn subcircuits_parameters_and_two_sweeps() {
    let t = "sub\n.param r=2k\n.subckt half in out params: r=1k\nR1 in out {r}\nR2 out 0 {r}\n.ends\nV1 a 0 8\nX1 a b half\nX2 b c half params: r={r*100}\n";
    near(op(t, "V(b)"), 8. * 998. / 1998., 2e-3);
    assert!(plots(t)[0].get("V(X1.out)").is_none(), "a pin has the name of the wire outside");
    let p = &plots("iv\nV1 a 0 0\nV2 b 0 0\nR1 a b 1k\n.dc V1 0 2 1 V2 0 1 1\n")[0];
    assert_eq!((p.x.clone(), p.curve), (vec![0., 1., 2., 0., 1., 2.], 3));
    assert!(p.get("I(R1)").unwrap().values.iter().zip([0., 1e-3, 2e-3, -1e-3, 0., 1e-3]).all(|(a, b)| (a - b).abs() < 1e-12));
}

#[test]
fn coupled_coils_are_a_transformer() {
    // 1:2 turns, so four times the inductance and twice the voltage.
    let p = &plots("xfmr\nV1 a 0 AC 1\nR0 a p 1m\nL1 p 0 1\nL2 s 0 4\nK1 L1 L2 1\nRL s 0 1k\n.ac lin 1 1k 1k\n")[0];
    let s = p.get("V(s)").unwrap();
    near(C64 { re: s.values[0], im: s.imag[0] }.abs(), 2., 1e-3);
}

#[test]
fn what_is_wrong_is_said_so_a_person_can_mend_it() {
    let say = |t: &str| faults(t)[0].message.clone();
    assert!(say("t\nV1 a b 5\nR1 a b 1k\n").contains("no ground"));
    let f = &faults("t\nV1 a 0 5\nC1 a b 1u\nC2 b 0 1u\n")[0];
    assert!(f.message.contains("Nothing sets the voltage of b") && f.about == "b" && f.line == 3, "{f:?}");
    assert!(say("t\nV1 a 0 5\nV2 a 0 3\nR1 a 0 1\n").contains("V2 and V1 are side by side"));
    assert!(say("t\nV1 a a 5\nR1 a 0 1\n").contains("shorted"));
    assert!(say("t\nD1 a 0 1N4148\nV1 a 0 1\n").contains("uses the model 1N4148"));
    assert!(say("t\nR1 a 0 banana\nV1 a 0 1\n").contains("banana"));
    assert!(say("t\nR1 a 0 1k\nR1 a 0 1k\nV1 a 0 1\n").contains("two parts are called R1"));
    assert!(say("t\nV1 a 0 1\nR1 a 0 1k\n.ac dec 10 1 1k\n").contains("AC value of 1"));
    assert!(say("t\n.include secret.lib\nR1 a 0 1\nV1 a 0 1\n").contains("was not found"));
    let c = Circuit::parse("t\nV1 a 0 5\nR1 a out 1k\n.step param x 1 2 1\n", &|_| None).unwrap();
    let d: Vec<String> = doubts(&c).into_iter().map(|f| f.message).collect();
    assert!(d.iter().any(|m| m.contains("out touches only R1")) && d.iter().any(|m| m.contains(".step is not worked out yet")), "{d:?}");
}

#[test]
fn a_switch_with_hysteresis_and_a_capacitor_make_an_oscillator() {
    // A relaxation oscillator: charges through 10k, dumped through the switch between 2 V and 4 V.
    let p = &plots("osc\nV1 v 0 10\nR1 v c 10k\nC1 c 0 1u\nS1 c 0 c 0 SW\n.model SW SW(Ron=100 Roff=1G Vt=3 Vh=1)\n.tran 0 30m 0 20u uic\n")[0];
    let c = &p.get("V(c)").unwrap().values;
    let drops = c.windows(2).filter(|w| w[0] > 3. && w[1] <= 3.).count();
    // Charging from 2 V to 4 V takes RC ln(8/6) = 2.9 ms, the dump about 0.07 ms.
    assert!((7..=10).contains(&drops), "{drops}");
    assert!(c.iter().copied().fold(0., f64::max) < 4.1);
}

#[test]
fn stopping_and_a_big_ladder() {
    let mut t = "ladder\nV1 n0 0 1\n".to_string();
    for i in 0..300 {
        t += &format!("R{i} n{i} n{} 1\nS{i}x n{} 0 n0 0 M\n", i + 1, i + 1).replace(&format!("S{i}x"), &format!("Rg{i}")).replace(" n0 0 M", " 2");
    }
    let c = Circuit::parse(&t, &|_| None).unwrap();
    let p = &run(&c, &AtomicBool::new(false)).unwrap()[0];
    // Far down an endless ladder of 1 and 2 ohm each step halves the voltage.
    near(p.get("V(n1)").unwrap().values[0], 0.5, 1e-9);
    let c = Circuit::parse("t\nV1 a 0 SIN(0 1 1k)\nR1 a 0 1\n.tran 1\n", &|_| None).unwrap();
    assert_eq!(run(&c, &AtomicBool::new(true)).unwrap_err()[0].message, "stopped");
}

/// A file that names itself thirty times is read nine levels deep: 30^9, about 2 * 10^13 readings from one small
/// file beside a stranger's drawing, the same shape as https://en.wikipedia.org/wiki/Billion_laughs_attack. It has to
/// be refused at once, in one sentence, and not counted out.
#[test]
fn a_file_that_includes_itself_many_times_is_refused_at_once() {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let own = ".include a.lib\n".repeat(30);
        let said = Circuit::parse("t\n.include a.lib\nR1 a 0 1\nV1 a 0 1\n", &|n| (n == "a.lib").then(|| own.clone())).err().unwrap_or_default();
        let _ = tell.send(said);
    });
    match told.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(said) => {
            assert!(said.iter().any(|f| f.message.contains("without end")), "{said:?}");
            assert!(said.len() < 1000, "{} faults for one mistake", said.len());
        }
        Err(_) => panic!("the reader is still following includes after 5 seconds"),
    }
}

/// Makers write their op amps with resistors that have a model, to tell a simulator of noise which of them are silent.
#[test]
fn a_resistor_and_a_capacitor_may_have_a_model() {
    let text = "* t\nV1 a 0 6\n.model SILENT RES (TCE=0 T_ABS=-273.15)\n.model HALF r(r=0.5)\nR1 a b SILENT 1k\nR2 b c HALF 2k\nR3 c 0 1k SILENT\nC1 b 0 CM 1u\n.model CM cap(c=2)\n.op\n.end\n";
    let c = Circuit::parse(text, &|_| None).unwrap();
    let p = run(&c, &AtomicBool::new(false)).unwrap();
    let v = |n: &str| p[0].get(n).unwrap().values[0];
    assert!((v("V(b)") - 4.).abs() < 1e-9 && (v("V(c)") - 2.).abs() < 1e-9, "{} {}", v("V(b)"), v("V(c)"));
    assert!(c.parts.iter().any(|p| p.name == "C1" && matches!(p.kind, Kind::C { c, .. } if (c - 2e-6).abs() < 1e-18)));
    // A model of another kind is none for a resistor.
    assert!(Circuit::parse("* t\nV1 a 0 1\n.model D1N D(Is=1n)\nR1 a 0 D1N 1k\n.end\n", &|_| None).is_err());
}

/// Lamps of a real board whose chip was left out: a junction, a resistor, and then nothing.
#[test]
fn a_diode_that_leads_nowhere_rests_at_its_supply() {
    let t = "t\nR101 V5 0 2.2k\nD606 V5 n006 L\nR605 n002 n004 2.2k\nD605 V5 n002 L\nR705 M2 FB 10k\nD702 M2 n011 L\nR706 FB 0 2.2k\nV1 V5 0 5\n.model L D(Is=1e-22 N=1.9 Rs=4 Eg=2.2)\n.op\n";
    for node in ["n006", "n002", "n004"] {
        near(op(t, &format!("V({node})")), 5., 1e-2);
    }
    near(op(t, "V(n011)"), 0., 1e-2);
    // And where current does flow nothing is less exact than before.
    let t = "t\nV1 a 0 5\nD1 a b L\nR1 b 0 1k\nD2 a c L\n.model L D(Is=1e-22 N=1.9 Rs=4 Eg=2.2)\n.op\n";
    let (b, i) = (op(t, "V(b)"), op(t, "I(D1)"));
    near(i, b / 1000., 1e-9);
    near(1.9 * 0.025852 * (i / 1e-22).ln() + 4. * i, 5. - b, 1e-3);
}

/// An op amp between two supplies, at voltages all over its range: following, ten and a thousand times, turned round,
/// and as a switch. With a gain of a million its answer jumps from one supply to the other, and a solver that jumps
/// after it never rests.
#[test]
fn an_op_amp_with_supplies_rests_wherever_it_is_used() {
    let amp = ".subckt amp plus minus vp vn out\nRin plus minus 500Meg\nRs vp vn 100k\nG1 0 x plus minus 1\nR1 x 0 1Meg\nB1 y 0 V=V(vp,vn)/2*tanh((V(x)-(V(vp)+V(vn))/2)/(V(vp,vn)/2+1u))*(1-0.1/(abs(V(vp,vn))+0.2))+(V(vp)+V(vn))/2\nR2 y out 10\n.ends\n";
    let out = |up: f64, down: f64, rest: &str| op(&format!("t\nVp p 0 {up}\nVn n 0 {down}\n{rest}\n{amp}.op\n"), "V(o)");
    for (up, down) in [(5., 0.), (3.3, 0.), (1.8, 0.), (12., 0.), (30., 0.), (2.5, -2.5), (10., -10.), (15., -15.)] {
        let (low, high) = (down + 0.12, up - 0.12);
        for k in 0..=20 {
            let i = low + (high - low) * f64::from(k) / 20.;
            near(out(up, down, &format!("Vi i 0 {i}\nX1 i o p n o amp")), i, 1e-3);
        }
        for gain in [2., 11., 1001.] {
            let i = high / gain / 2.;
            near(out(up, down, &format!("Vi i 0 {i}\nX1 i m p n o amp\nRf o m {}\nRg m 0 1k", (gain - 1.) * 1000.)), high / 2., 0.01);
        }
        if down < 0. {
            near(out(up, down, &format!("Vi i 0 {}\nX1 0 m p n o amp\nRf o m 10k\nRi i m 1k", up / 20.)), -up / 2., 1e-3);
        }
        assert!(out(up, down, &format!("Vi i 0 {high}\nVr r 0 {}\nX1 i r p n o amp\nRl o 0 10k", (up + down) / 2.)) > up - 0.2);
    }
}

/// A setting of a call that the subcircuit reads anywhere inside is used. One that nothing reads is said.
#[test]
fn a_setting_of_a_subcircuit_call_that_nothing_reads_is_said() {
    let t = "x\nV1 in 0 1\nX1 in out amp g=2 load=1k deep=1k far=1f slew=1Meg vos=0\nR1 out 0 1k\n.subckt amp a b params: g=1\nR9 b 0 {load}\nB1 m 0 V=V(a)*{g}\nE1 b 0 m 0 1\nX2 b 0 inner\nX3 b 0 other\n.ends\n.subckt inner p q\nR1 p q {deep}\n.ends\n.subckt other p q\nD1 p q DM\n.model DM D(Is={far})\n.ends\n.op\n";
    let c = Circuit::parse(t, &|_| None).unwrap_or_else(|f| panic!("{f:#?}"));
    let said: Vec<&str> = c.notes.iter().map(|n| n.message.as_str()).collect();
    assert_eq!(said, ["X1 has slew, which is not worked out yet, so the answer is the one without it"]);
}

/// m=4 is four of them side by side. One power MOSFET with Vto=3, Kp=20 and Rd=0.1 at 10 V on its gate and 10 A in its
/// drain: 10 = 20 (7 v - v^2 / 2), so v = 7 - sqrt(48), and 1 V more over Rd. Four have Kp=80 and Rd=0.025.
#[test]
fn four_power_mosfets_side_by_side_drop_a_quarter_of_the_voltage() {
    let v = |m: &str| op(&format!("v\nV1 g 0 10\nI1 0 d 10\nM1 d g 0 PWR{m}\n.model PWR VDMOS(Vto=3 Kp=20 Rd=0.1)\n.op\n"), "V(d)");
    near(v(""), 1. + 7. - 48f64.sqrt(), 1e-6);
    near(v(" m=4"), 0.25 + 7. - 48.75f64.sqrt(), 1e-6);
}

/// The same of a level 1 MOSFET: its series resistances are side by side too.
#[test]
fn m_of_a_mosfet_is_that_many_of_them_side_by_side() {
    let model = ".model N NMOS(Vto=1 Kp=1 Rd=1 Rs=0.5)\n.op\n";
    let one = op(&format!("one\nV1 g 0 5\nI1 0 d 1\nM1 d g 0 N m=4\n{model}"), "V(d)");
    let four = op(&format!("four\nV1 g 0 5\nI1 0 d 1\nM1 d g 0 N\nM2 d g 0 N\nM3 d g 0 N\nM4 d g 0 N\n{model}"), "V(d)");
    near(one, four, 1e-6);
}
