//! Adversarial review of the netlist reader: values that are read silently wrong.

use quarter_spice::{Circuit, run};
use std::sync::atomic::AtomicBool;

fn op(text: &str, name: &str) -> f64 {
    let c = Circuit::parse(text, &|_| None).unwrap_or_else(|f| panic!("{f:#?}"));
    let p = run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:#?}"));
    p[0].get(name).unwrap_or_else(|| panic!("no {name}")).values[0]
}

/// `.model` takes its parentheses away so `D(IS=1n)` reads as words. Those inside braces group an expression and must
/// stay: `{(1+1)*1e-14}` is 2e-14, not 1 + 2e-14 (a diode of about 1 A saturation current).
#[test]
fn review_model_parens_inside_braces_keep_their_grouping() {
    let rest = "I1 0 a 1m\n.op\n";
    let plain = op(&format!("d\n.model DX D(IS=2e-14)\nD1 a 0 DX\n{rest}"), "V(a)");
    let braced = op(&format!("d\n.model DX D(IS={{(1+1)*1e-14}})\nD1 a 0 DX\n{rest}"), "V(a)");
    assert!((plain - braced).abs() < 1e-9, "IS=2e-14 gives {plain} V, IS={{(1+1)*1e-14}} gives {braced} V");
}

/// `.param x = 1 + 2`: the words after the first one were dropped without a word, so x was 1.
#[test]
fn review_param_with_spaces_is_not_cut_short() {
    let text = "p\n.param x = 1 + 2\nV1 a 0 {x}\nR1 a 0 1k\n.op\n";
    match Circuit::parse(text, &|_| None) {
        Err(_) => {}
        Ok(c) => {
            let v = run(&c, &AtomicBool::new(false)).unwrap()[0].get("V(a)").unwrap().values[0];
            assert!((v - 3.).abs() < 1e-9 || !c.notes.is_empty(), "x read as {v} with no fault and no note");
        }
    }
}

/// `.temp 25 85` must not run at 25 C only with the 85 gone without a word. On this base a list is a run at each
/// temperature, through the steps (as `.step temp list 25 85`); a list that reaches the circuit by itself is refused,
/// naming the 85. Either way the 85 is never dropped.
#[test]
fn review_a_list_of_temperatures_is_not_silently_cut_to_its_first() {
    let text = "t\nV1 a 0 1\nR1 a 0 1k\n.temp 25 85\n.op\n";
    match Circuit::parse(text, &|_| None) {
        Err(f) => assert!(f.iter().any(|f| f.message.contains("85")), "refused without the 85: {f:?}"),
        Ok(c) => {
            assert_eq!(c.temp_c, 25.);
            assert!(c.notes.iter().any(|n| n.message.contains("85")), "no note: {:?}", c.notes);
        }
    }
    let (levels, _, faults) = quarter_spice::step::read(text);
    assert!(faults.is_empty(), "{faults:?}");
    let temps: Vec<f64> = quarter_spice::step::runs(&levels).iter().flat_map(|r| r.set.iter().map(|s| s.1)).collect();
    assert_eq!(temps, [25., 85.]);
}
