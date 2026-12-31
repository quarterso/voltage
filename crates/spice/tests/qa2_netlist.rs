//! Second hostile QA of the netlist reader, 24 December 2026: lines that were read as something else, or left out without a
//! word, and gave a wrong answer that looked right. The numbers are worked out by hand.

use std::sync::atomic::AtomicBool;

use quarter_spice::{Circuit, Plot, doubts, meas, run, step};

type Files<'a> = &'a [(&'a str, &'a str)];

fn parse_with(body: &str, list: Files) -> Result<Circuit, String> {
    let read = |n: &str| list.iter().find(|f| f.0 == n).map(|f| f.1.to_string());
    Circuit::parse(&format!("t\n{body}\n"), &read).map_err(|f| f.into_iter().map(|f| f.message).collect::<Vec<_>>().join("; "))
}

fn parse(body: &str) -> Result<Circuit, String> {
    parse_with(body, &[])
}

fn work(c: &Circuit) -> Plot {
    run(c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:?}")).remove(0)
}

fn plot(body: &str) -> Plot {
    work(&parse(body).unwrap_or_else(|f| panic!("{body}: {f}")))
}

fn first(p: &Plot, name: &str) -> f64 {
    p.get(name).unwrap_or_else(|| panic!("no {name}")).values[0]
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

fn said(body: &str) -> String {
    doubts(&parse(body).unwrap_or_else(|f| panic!("{body}: {f}"))).into_iter().map(|f| f.message).collect::<Vec<_>>().join("; ")
}

/// The supply of the subcircuit is the global node vdd: 5 V over 1k and 1k. It was a node of its own, x1.vdd, that no source
/// feeds, and the output read 0 V.
#[test]
fn a_global_node_is_one_node_inside_a_subcircuit_too() {
    let p = plot(".global VDD\n.subckt load out\nR1 vdd out 1k\n.ends\nV1 vdd 0 5\nX1 o load\nR2 o 0 1k\n.op");
    assert!((first(&p, "V(o)") - 2.5).abs() < 1e-9, "{}", first(&p, "V(o)"));
    // A pin of the subcircuit with that name is the pin.
    let p = plot(".global vdd\n.subckt load out vdd\nR1 vdd out 1k\n.ends\nV1 vdd 0 5\nV2 b 0 3\nX1 o b load\nR2 o 0 1k\n.op");
    assert!((first(&p, "V(o)") - 1.5).abs() < 1e-9, "{}", first(&p, "V(o)"));
}

/// The file of models closes with `.end`, as many do. The load below the `.include` was left out, and the output read 5 V.
#[test]
fn an_end_in_an_included_file_does_not_end_the_circuit() {
    let c = parse_with("V1 i 0 5\nR1 i o 1k\n.include m.lib\nR2 o 0 1k\n.op", &[("m.lib", ".model DX D(Is=1n)\n.end\n")]).unwrap();
    assert!((first(&work(&c), "V(o)") - 2.5).abs() < 1e-9);
}

/// `{stopp}` is not defined. It was left out, and the 1u before it became the end of the run.
#[test]
fn a_tran_line_with_a_word_that_is_not_known_is_refused() {
    let c = "V1 a 0 PULSE(0 5 1m 1u 1u 1 2)\nR1 a 0 1k\n.param stop=5m\n";
    assert!(refused(&format!("{c}.tran 1u {{stopp}}")).contains("stopp"));
    assert!(refused(&format!("{c}.tran 1u {{stopp}} 3m")).contains("stopp"));
    for good in [".tran 1u {stop}", ".tran 1u 5 ms", ".tran 0 5m 0 1u uic", ".tran 5m startup"] {
        let p = plot(&format!("{c}{good}"));
        assert!((p.x.last().unwrap() - 5e-3).abs() < 1e-9, "{good}: {:?}", p.x.last());
    }
}

/// 0 V, up to 5 V in 1 ms, and down in 1 ms more. Both times were read as 1 ms from the start, so it fell at once.
#[test]
fn a_time_of_pwl_with_a_plus_sign_is_counted_from_the_point_before() {
    let body = "V1 a 0 PWL(0 0 +1m 5 +1m 0)\nR1 a 0 1k\n.tran 3m";
    let p = plot(body);
    for (t, v) in [(0.5e-3, 2.5), (1.5e-3, 2.5), (2.5e-3, 0.)] {
        assert!((at(&p, "V(a)", t) - v).abs() < 1e-6, "{t}: {}", at(&p, "V(a)", t));
    }
    assert!(said(body).contains("counted from the point before"));
    assert_eq!(said("V1 a 0 PWL(0 0 1m 5 2m 0)\nR1 a 0 1k\n.tran 3m"), "");
}

/// Three LEDs in line drop three times the voltage, and `N=3` was read and not used. So was `m=4` of a controlled source, and a
/// source by a transfer function gave its plain gain.
#[test]
fn a_value_of_a_part_that_changes_the_answer_is_not_left_out() {
    let d = |more: &str| format!("V1 i 0 12\nR1 i a 1k\nD1 a 0 DX {more}\n.model DX D(Is=1e-14)\n.op");
    assert!(refused(&d("N=3")).contains("n=3"));
    assert!(refused(&d("temp=125")).contains("temp=125"));
    assert_eq!(said(&d("N=1 m=2")), "");
    assert!(said(&d("pj=4u")).contains("pj"));
    let g = |more: &str| format!("V1 a 0 1\nR2 a 0 1k\nG1 0 o a 0 1m {more}\nR1 o 0 1k\n.op");
    assert!(refused(&g("m=4")).contains("m=4"));
    assert!(refused(&g("Laplace=1/(1+s*1m)")).contains("laplace="));
    assert_eq!(said(&g("m=1")), "");
    assert!(said(&g("foo=2")).contains("foo"));
}

/// On at 3 V, off at 2 V, and 1 V at its control: open. It was closed, since Von and Voff were not used and Vt was 0. Both ways
/// of writing in one model are refused.
#[test]
fn a_switch_model_that_is_not_worked_out_is_refused() {
    let c = |model: &str| format!("V1 i 0 5\nR1 i o 1k\nV2 c 0 1\nS1 o 0 c 0 MS\n.model MS {model}\n.op");
    let f = refused(&c("VSWITCH(Ron=1 Roff=1Meg Von=3 Voff=2 Vt=2.5)"));
    assert!(f.contains("Not checked") && f.contains("von"), "{f}");
    let p = plot(&c("VSWITCH(Ron=1 Roff=1Meg Von=3 Voff=2)"));
    assert!((first(&p, "V(o)") - 5. * 1e6 / (1e6 + 1e3)).abs() < 1e-3, "{}", first(&p, "V(o)"));
    // One by a current has no Vt.
    assert!(refused(&c("CSW(It=1m)")).contains("type csw"));
    assert!(refused(&c("D(Is=1n)")).contains("type d"));
    let open = 5. * 1e6 / (1e6 + 1e3);
    let p = plot(&c("SW(Ron=1 Roff=1Meg Vt=2.5)"));
    assert!((first(&p, "V(o)") - open).abs() < 1e-3, "{}", first(&p, "V(o)"));
    assert!(said(&c("SW(Ron=1 Roff=1Meg Vt=2.5 Ilimit=2)")).contains("ilimit"));
}

/// `{vo}` is not defined, and the capacitor began at rest without a word.
#[test]
fn a_start_value_that_cannot_be_read_is_refused() {
    let c = "V1 i 0 0\nR1 i o 1k\nC1 o 0 1u\n.tran 1m\n";
    assert!(refused(&format!("{c}.ic V(o)={{vo}}")).contains("vo"));
    assert!(refused(&format!("{c}.ic V(o) 5")).contains(".ic V(out)=1"));
    let p = plot(&format!("{c}.param vo=5\n.ic V(o)={{vo}}"));
    assert!((first(&p, "V(o)") - 5.).abs() < 0.01, "{}", first(&p, "V(o)"));
}

/// W=10 L=1 under `scale=1u` was a transistor ten metres wide.
#[test]
fn an_option_that_sets_the_size_of_the_transistors_is_refused() {
    let c = "V1 d 0 5\nV2 g 0 2\nM1 d g 0 0 NC W=10 L=1\n.model NC NMOS(LEVEL=1 VTO=0.7 KP=110U)\n.op\n";
    assert!(refused(&format!("{c}.options scale=1u")).contains("scale=1u"));
    assert!(refused(&format!("{c}.options reltol=1e-4 defl=1u")).contains("defl=1u"));
    assert!(parse(&format!("{c}.options scale=1")).is_ok());
}

/// 1 mHz stands still in a run of 10 us. SPICE reads it so, and a person has to know.
#[test]
fn a_sine_of_a_million_hertz_that_is_a_thousandth_is_told() {
    let c = |f: &str| format!("V1 a 0 SINE(0 1 {f})\nR1 a 0 1k\n.tran 10u");
    for f in ["1M", "1MHz"] {
        assert!(said(&c(f)).contains("Write Meg"), "{f}");
    }
    for f in ["1Meg", "1MEGHz", "1m", "100k"] {
        assert_eq!(said(&c(f)), "", "{f}");
    }
}

/// The third value of the list stood on a `+` line. It was not run, and went to the resistor above.
#[test]
fn a_step_or_a_meas_over_two_lines_is_read_to_its_end() {
    let text = "t\nV1 i 0 5\nR1 i o {r}\nR2 o 0 1k\n.step param r list 1k 2k ; two\n* and one more\n+ 4k\n.op\n";
    let (levels, plain, faults) = step::read(text);
    assert!(faults.is_empty(), "{faults:?}");
    assert_eq!(levels[0].values, [1e3, 2e3, 4e3]);
    assert_eq!((plain.lines().count(), plain.lines().nth(2)), (text.lines().count(), Some("R1 i o {r}")));
    assert!(!plain.lines().any(|l| l.starts_with('+')), "{plain}");
    // 5 V up to 1 ms and 0 V after it: the mean from 0 to 1 ms is 5 V, and over the run of 2 ms it is 2.5 V.
    let (m, plain, faults) = meas::read("t\nV1 a 0 PWL(0 5 1m 5 1.000001m 0)\nR1 a 0 1k\n.meas tran x AVG V(a)\n+ FROM=0 TO=1m\n.tran 2m\n");
    assert!(faults.is_empty(), "{faults:?}");
    let plots = run(&Circuit::parse(&plain, &|_| None).unwrap(), &AtomicBool::new(false)).unwrap();
    let x = meas::work(&m, &plots)[0].value.unwrap();
    assert!((x - 5.).abs() < 1e-6, "{x}");
    // The other `+` lines stay with their own part.
    let (_, plain, _) = step::read("t\nV1 a 0 PWL(0 0\n+ 1m 5)\n.op\n");
    assert_eq!(plain, "t\nV1 a 0 PWL(0 0\n+ 1m 5)\n.op\n");
}
