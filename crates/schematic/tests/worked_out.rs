//! Drawings, worked out: the pins, the library and the simulator together.

use std::sync::atomic::AtomicBool;

use quarter_schematic::{Item, Placed, Sheet, Turn, netlist, symbol};
use quarter_spice::{Circuit, Plot, run};

/// Places parts and names the wire at each pin, so no wires need to be drawn.
fn solve(parts: &[(&str, &str, &str, &[&str])], command: &str) -> Vec<Plot> {
    let mut s = Sheet::default();
    for (i, (sym, name, value, nets)) in parts.iter().enumerate() {
        let p = Placed::new(sym, (i as i32 * 400, 0), Turn { mirror: i % 2 == 1, quarters: (i % 4) as u8 }, name, value);
        for (pin, net) in p.pins().into_iter().zip(*nets) {
            s.items.push(Item::Flag(pin, (*net).into()));
        }
        s.items.push(Item::Part(p));
    }
    s.items.push(Item::Text { at: (0, 0), text: command.into(), command: true, look: "Left 2".into() });
    let s = Sheet::parse(&s.write()).unwrap();
    let (text, left) = netlist(&s, "test");
    assert_eq!(left, vec![], "{text}");
    let c = Circuit::parse(&text, &|_| None).unwrap_or_else(|f| panic!("{f:?}\n{text}"));
    run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:?}\n{text}"))
}

#[test]
fn the_op_amps_amplify_and_clip() {
    let p = solve(&[("voltage", "V1", "0.1", &["in", "0"]), ("res", "R1", "1k", &["in", "m"]), ("res", "R2", "10k", &["m", "out"]), ("OpAmps\\opamp", "U1", "opamp", &["m", "0", "out"])], ".op");
    let v = p[0].get("V(out)").unwrap().values[0];
    assert!((v + 1.).abs() < 1e-3, "{v}");
    let parts: &[(&str, &str, &str, &[&str])] = &[
        ("voltage", "V1", "0", &["in", "0"]), ("voltage", "V2", "9", &["p", "0"]), ("voltage", "V3", "-9", &["n", "0"]), ("res", "R1", "1k", &["in", "m"]), ("res", "R2", "10k", &["m", "out"]),
        ("OpAmps\\opamp2", "U1", "", &["0", "m", "p", "n", "out"]), ("res", "R3", "10k", &["out", "0"]),
    ];
    let p = &solve(parts, ".dc V1 -2 2 0.1")[0];
    let out = &p.get("V(out)").unwrap().values;
    let at = |x: f64| out[p.x.iter().position(|v| (v - x).abs() < 1e-9).unwrap()];
    assert!((at(0.5) + 5.).abs() < 0.01, "{}", at(0.5));
    assert!((-9. ..-8.5).contains(&at(2.)) && (8.5..9.).contains(&at(-2.)), "{} {}", at(2.), at(-2.));
}

#[test]
fn every_library_part_can_be_worked_out() {
    for l in quarter_schematic::parts::LIBRARY.lines().filter(|l| l.starts_with(".model")) {
        let mut w = l.split(['(', ' ']).skip(1);
        let (name, kind) = (w.next().unwrap(), w.next().unwrap());
        let (sym, nets): (&str, &[&str]) = match kind {
            "D" => ("diode", &["a", "0"]),
            "NPN" => ("npn", &["a", "b", "0"]),
            "PNP" => ("pnp", &["0", "b", "a"]),
            "NMOS" => ("nmos", &["a", "b", "0"]),
            "PMOS" => ("pmos", &["0", "b", "a"]),
            "NJF" => ("njf", &["a", "0", "0"]),
            "PJF" => ("pjf", &["0", "a", "a"]),
            _ => ("sw", &["a", "0", "b", "0"]),
        };
        let p = solve(&[("voltage", "V1", "5", &["v", "0"]), ("res", "R1", "1k", &["v", "a"]), ("voltage", "V2", "2.5", &["c", "0"]), ("res", "R2", "100k", &["c", "b"]), (sym, &format!("{}1", symbol(sym).unwrap().prefix), name, nets)], ".op");
        let v = p[0].get("V(a)").unwrap().values[0];
        assert!((0. ..4.99).contains(&v), "{name}: {v}");
    }
}

/// When a curve first gets to `v`, going up or going down.
fn first(p: &Plot, name: &str, v: f64, up: bool) -> f64 {
    let y = &p.get(name).unwrap().values;
    let i = (1..y.len()).find(|i| if up { y[*i] >= v } else { y[*i] <= v }).unwrap_or_else(|| panic!("{name} never gets to {v}"));
    p.x[i - 1] + (p.x[i] - p.x[i - 1]) * (v - y[i - 1]) / (y[i] - y[i - 1])
}

fn value_at(p: &Plot, name: &str, t: f64) -> f64 {
    let y = &p.get(name).unwrap().values;
    let i = p.x.partition_point(|x| *x < t).clamp(1, p.x.len() - 1);
    y[i - 1] + (y[i] - y[i - 1]) * (t - p.x[i - 1]) / (p.x[i] - p.x[i - 1])
}

/// The data sheets: the 2N7000 has 20 pF at its gate and 4 pF to its drain, the BS250 15 pF and 3 pF. Through 1 kohm
/// that is a time constant of 20 ns and 15 ns, so both switch well within a tenth of a microsecond at 100 kHz.
#[test]
fn a_2n7000_and_a_bs250_switch_through_1k_in_tens_of_nanoseconds() {
    let n = solve(&[("voltage", "V1", "PULSE(0 5 0 10n 10n 5u 10u)", &["in", "0"]), ("res", "R1", "1k", &["in", "g"]), ("voltage", "V2", "5", &["vdd", "0"]), ("res", "R2", "1k", &["vdd", "d"]), ("nmos", "M1", "2N7000", &["d", "g", "0"])], ".tran 0 10u 0 5n");
    let rise = first(&n[0], "V(g)", 4.5, true) - first(&n[0], "V(g)", 0.5, true);
    assert!((30e-9..100e-9).contains(&rise), "2N7000 gate rise {rise:e}");
    assert!(value_at(&n[0], "V(d)", 1e-6) < 0.1 && value_at(&n[0], "V(d)", 6e-6) > 4.9, "2N7000 drain");
    assert!(value_at(&n[0], "V(g)", 6e-6) < 0.1, "2N7000 gate off");
    let p = solve(&[("voltage", "V1", "PULSE(5 0 0 10n 10n 5u 10u)", &["in", "0"]), ("res", "R1", "1k", &["in", "g"]), ("voltage", "V2", "5", &["vdd", "0"]), ("res", "R2", "1k", &["d", "0"]), ("pmos", "M1", "BS250", &["d", "g", "vdd"])], ".tran 0 10u 0 5n");
    let fall = first(&p[0], "V(g)", 0.5, false) - first(&p[0], "V(g)", 4.5, false);
    assert!((20e-9..100e-9).contains(&fall), "BS250 gate fall {fall:e}");
    assert!(value_at(&p[0], "V(d)", 1e-6) > 4.9 && value_at(&p[0], "V(d)", 6e-6) < 0.1, "BS250 drain");
    assert!(value_at(&p[0], "V(g)", 6e-6) > 4.9, "BS250 gate off");
}

/// A source with no Value line is not the palette's 5 V. LTspice reads this one as 0 V with a small signal of 1.
#[test]
fn a_source_with_no_value_is_not_given_one() {
    let s = Sheet::parse("Version 4\nSHEET 1 880 680\nSYMBOL voltage 0 0 R0\nSYMATTR InstName V1\nSYMATTR Value2 AC 1\nFLAG 0 16 in\nFLAG 0 96 0\nSYMBOL res 96 0 R0\nSYMATTR InstName R1\nSYMATTR Value 1k\nFLAG 112 16 in\nFLAG 112 96 0\n").unwrap();
    let (text, left) = netlist(&s, "t");
    assert_eq!(left, vec![], "{text}");
    assert!(text.contains("\nV1 in 0 AC 1\n"), "{text}");
    let c = Circuit::parse(&text, &|_| None).unwrap();
    assert_eq!(run(&c, &AtomicBool::new(false)).unwrap()[0].get("V(in)").unwrap().values[0], 0.);
    // Nothing at all: a source gives nothing, and a controlled one has no gain to guess.
    let mut s = Sheet::default();
    s.items.push(Item::Part(Placed::new("voltage", (0, 0), Turn::default(), "V1", "")));
    s.items.push(Item::Part(Placed::new("current", (400, 0), Turn::default(), "I1", "")));
    for (i, (sym, name)) in [("e", "E1"), ("g", "G1"), ("f", "F1"), ("h", "H1")].into_iter().enumerate() {
        s.items.push(Item::Part(Placed::new(sym, (800 + 400 * i as i32, 0), Turn::default(), name, "")));
    }
    let (text, left) = netlist(&s, "t");
    let line = |name: &str| text.lines().find(|l| l.starts_with(name)).map(|l| l.split_whitespace().skip(3).collect::<Vec<_>>().join(" "));
    assert_eq!((line("V1 "), line("I1 ")), (Some("0".into()), Some("0".into())), "{text}");
    assert_eq!(left.iter().map(|l| l.1.as_str()).collect::<Vec<_>>(), ["E1 has no value yet", "G1 has no value yet", "F1 has no value yet", "H1 has no value yet"], "{text}");
}

/// LTspice's universal op amp takes a slew rate from the part. Voltage does not work it out, and must say so.
#[test]
fn a_setting_of_a_part_that_is_not_worked_out_is_said() {
    let mut s = Sheet::default();
    let mut u = Placed::new("Opamps\\UniversalOpamp2", (0, 0), Turn::default(), "U1", "");
    u.set("Value2", "Avol=1Meg GBW=10Meg Slew=0.5Meg");
    for (pin, net) in u.pins().into_iter().zip(["in", "out", "vp", "vn", "out"]) {
        s.items.push(Item::Flag(pin, net.into()));
    }
    s.items.push(Item::Part(u));
    for (i, (name, value, net)) in [("V1", "PULSE(0 5 0 1n 1n 1 2)", "in"), ("V2", "12", "vp"), ("V3", "-12", "vn")].into_iter().enumerate() {
        let p = Placed::new("voltage", (400 + 400 * i as i32, 0), Turn::default(), name, value);
        s.items.push(Item::Flag(p.pins()[0], net.into()));
        s.items.push(Item::Flag(p.pins()[1], "0".into()));
        s.items.push(Item::Part(p));
    }
    let (text, left) = netlist(&s, "t");
    assert_eq!(left, vec![], "{text}");
    let c = Circuit::parse(&text, &|_| None).unwrap_or_else(|f| panic!("{f:?}\n{text}"));
    let said: Vec<&str> = c.notes.iter().map(|n| n.message.as_str()).collect();
    assert_eq!(said.len(), 1, "{said:?}\n{text}");
    assert!(said[0].contains("U1 has slew, which is not worked out yet"), "{said:?}");
}
