//! Vendor model files: `.include`, `.lib FILE SECTION`, `.func`, `.param` inside a subcircuit, model levels, and what is
//! refused. A refusal names the first thing that is not worked out, with its file and line, and gives no answer.

use std::sync::atomic::AtomicBool;

use quarter_spice::{Circuit, Fault, Plot, models_used, run};

type Files = &'static [(&'static str, &'static str)];

fn read(list: Files) -> impl Fn(&str) -> Option<String> {
    move |n| list.iter().find(|f| f.0 == n).map(|f| f.1.to_string())
}

fn parse(text: &str, list: Files) -> Result<Circuit, Vec<Fault>> {
    Circuit::parse(text, &read(list))
}

fn op(text: &str, list: Files) -> Plot {
    let c = parse(text, list).unwrap_or_else(|f| panic!("{f:?}"));
    run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:?}")).pop().unwrap()
}

fn at(p: &Plot, name: &str) -> f64 {
    p.get(name).unwrap_or_else(|| panic!("no {name} in {:?}", p.series.iter().map(|s| &s.name).collect::<Vec<_>>())).values[0]
}

fn said(r: Result<Circuit, Vec<Fault>>) -> String {
    match r {
        Err(f) => f.iter().map(|f| f.message.clone()).collect::<Vec<_>>().join(" | "),
        Ok(_) => "NO FAULT".into(),
    }
}

const HALVES: Files = &[("halves.lib", "* two sections\n.lib TOP\n.subckt half in out\nR1 in out 1k\nR2 out 0 1k\n.ends\n.endl TOP\n.lib LOW\n.subckt half in out\nR1 in out 1k\nR2 out 0 3k\n.ends\n.endl LOW\n")];

#[test]
fn a_lib_line_with_a_section_reads_that_section_only() {
    let p = op("t\nV1 in 0 4\nX1 in out half\n.lib halves.lib LOW\n.op\n", HALVES);
    assert!((at(&p, "V(out)") - 3.0).abs() < 1e-9, "the 3k section: {}", at(&p, "V(out)"));
    let p = op("t\nV1 in 0 4\nX1 in out half\n.lib halves.lib TOP\n.op\n", HALVES);
    assert!((at(&p, "V(out)") - 2.0).abs() < 1e-9);
}

#[test]
fn a_section_that_is_not_in_the_file_is_refused_by_name() {
    let m = said(parse("t\nV1 in 0 4\nX1 in out half\n.lib halves.lib MID\n.op\n", HALVES));
    assert!(m.contains("no section MID"), "{m}");
}

#[test]
fn a_file_that_is_not_there_is_refused_by_name() {
    let m = said(parse("t\nV1 a 0 1\nR1 a 0 1k\n.include nowhere.lib\n.op\n", &[]));
    assert!(m.contains("nowhere.lib") && m.contains("not found"), "{m}");
}

#[test]
fn func_is_written_out_also_inside_another_func_and_with_an_expression_as_value() {
    let p = op("t\n.func sq(x) {x*x}\n.func two(a,b) {sq(a)+sq(b)}\nB1 out 0 V={two(3,4)+sq(1+2)}\nR1 out 0 1k\n.op\n", &[]);
    assert!((at(&p, "V(out)") - 34.0).abs() < 1e-9, "{}", at(&p, "V(out)"));
}

#[test]
fn func_in_a_file_is_used_and_said_to_be_used() {
    let list: Files = &[("f.inc", ".func twice(x) {2*x}\n")];
    let c = parse("t\nB1 out 0 V={twice(2.5)}\nR1 out 0 1k\n.include f.inc\n.op\n", list).unwrap();
    let say = models_used(&c).join(" ");
    assert!(say.contains("f.inc") && say.contains("function twice(x)"), "{say}");
}

#[test]
fn func_with_the_wrong_number_of_values_or_calling_itself_is_refused() {
    let m = said(parse("t\n.func f(x) {x}\nB1 out 0 V={f(1,2)}\nR1 out 0 1k\n.op\n", &[]));
    assert!(m.contains("takes 1 values and is given 2"), "{m}");
    let m = said(parse("t\n.func f(x) {f(x)+1}\nB1 out 0 V={f(1)}\nR1 out 0 1k\n.op\n", &[]));
    assert!(m.contains("calls itself"), "{m}");
}

const AMP: &str = "t\nV1 in 0 0.2\nX1 in out amp\nR1 out 0 1k\n.subckt amp in out params: g=5\nE1 out 0 in 0 {g}\n.ends\n.op\n";

#[test]
fn a_param_of_a_subcircuit_is_its_default_and_is_set_by_the_call() {
    assert!((at(&op(AMP, &[]), "V(out)") - 1.0).abs() < 1e-9, "the default g=5");
    let set = AMP.replace("X1 in out amp", "X1 in out amp g=3");
    assert!((at(&op(&set, &[]), "V(out)") - 0.6).abs() < 1e-9, "g=3 from the call");
}

#[test]
fn a_model_value_that_is_a_formula_is_worked_out_with_the_param_of_its_subcircuit() {
    let text = "t\nV1 a 0 0.6\nX1 a m s\nR1 m 0 1\n.subckt s a b params: sat=10f\nD1 a b DX\n.model DX D(IS={sat})\n.ends\n.op\n";
    let a = at(&op(text, &[]), "I(V1)");
    let b = at(&op(&text.replace("sat=10f", "sat=1e-14"), &[]), "I(V1)");
    assert!(a != 0. && (a - b).abs() <= 1e-9 * b.abs(), "10f is 1e-14: {a} against {b}");
    // And a number that is not there is not the default.
    let m = said(parse(&text.replace("IS={sat}", "IS={sat2}"), &[]));
    assert!(m.contains("Not checked") && m.contains("sat2"), "{m}");
}

#[test]
fn femto_and_other_suffixes_of_a_model_value_are_the_numbers_they_say() {
    let one = |is: &str| at(&op(&format!("t\nV1 a 0 0.6\nD1 a 0 DX\n.model DX D(IS={is})\n.op\n"), &[]), "I(V1)");
    let base = one("1e-14");
    for same in ["10f", "10fA", "0.01p", "1e-14", "10E-15", "0.00001n"] {
        assert!((one(same) - base).abs() <= 1e-9 * base.abs(), "IS={same}: {} against {base}", one(same));
    }
}

#[test]
fn a_mosfet_of_level_3_is_refused_with_its_file_and_line_and_level_1_is_not() {
    let list: Files = &[("m.lib", "* a vendor MOSFET\n.model BIG NMOS(LEVEL=3 VTO=1 KP=50u THETA=0.1 ETA=0.1 KAPPA=0.2)\n.model SMALL NMOS(LEVEL=1 VTO=1 KP=50u)\n")];
    let base = "t\nVd d 0 5\nVg g 0 3\nM1 d g 0 0 NAME W=10u L=1u\n.include m.lib\n.op\n";
    let m = said(parse(&base.replace("NAME", "BIG"), list));
    assert!(m.contains("Not checked") && m.contains("level 3") && m.contains("m.lib line 2"), "{m}");
    assert!(parse(&base.replace("NAME", "SMALL"), list).is_ok());
    // A level that is not used is no fault: a library holds many models.
    assert!(parse("t\nV1 a 0 1\nR1 a 0 1k\n.include m.lib\n.op\n", list).is_ok());
}

#[test]
fn a_diode_or_a_bjt_of_another_level_is_refused_too() {
    let m = said(parse("t\nV1 a 0 1\nD1 a 0 DX\n.model DX D(LEVEL=3 IS=1e-14)\n.op\n", &[]));
    assert!(m.contains("Not checked") && m.contains("level 3"), "{m}");
    let m = said(parse("t\nV1 c 0 1\nQ1 c c 0 QX\n.model QX NPN(LEVEL=4 IS=1e-14)\n.op\n", &[]));
    assert!(m.contains("Not checked") && m.contains("level 4"), "{m}");
}

#[test]
fn a_card_that_is_not_known_is_refused_inside_a_subcircuit_and_at_the_top() {
    let m = said(parse("t\nV1 a 0 1\nX1 a 0 s\n.subckt s a b\n.noise v(a) V1 dec 10 1 10\nR1 a b 1k\n.ends\n.op\n", &[]));
    assert!(m.contains("Not checked") && m.contains(".noise") && m.contains("subcircuit"), "{m}");
    let m = said(parse("t\nV1 a 0 1\nR1 a 0 1k\n.frobnicate 1 2\n.op\n", &[]));
    assert!(m.contains("Not checked") && m.contains(".frobnicate"), "{m}");
}

#[test]
fn a_fault_in_a_file_names_the_file_and_its_line() {
    let list: Files = &[("v.lib", "* header\n.subckt bad a b\nR1 a b 1k\nQ9 a b\n.ends\n")];
    let m = said(parse("t\nV1 a 0 1\nX1 a 0 bad\n.include v.lib\n.op\n", list));
    assert!(m.contains("v.lib line 4"), "{m}");
}

#[test]
fn what_was_used_is_said_by_file_with_each_models_type_and_line() {
    let list: Files = &[("parts.lib", "* parts\n.model DX D(IS=1e-14)\n.subckt s a b\nR1 a b 1k\n.ends\n.model UNUSED D(IS=1e-12)\n")];
    let c = parse("t\nV1 a 0 1\nX1 a m s\nD1 m 0 DX\n.include parts.lib\n.op\n", list).unwrap();
    let say = models_used(&c);
    assert_eq!(say[0], "Files read: parts.lib.");
    assert!(say[1].starts_with("Used from the file parts.lib:") && say[1].contains("model DX (D, line 2)") && say[1].contains("subcircuit s (line 3)"), "{say:?}");
    assert!(!say.join(" ").contains("UNUSED"), "a model that nothing uses is not said to be used");
}
