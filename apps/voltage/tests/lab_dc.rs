//! A first-year lab: two sources feeding one node through two resistors, a third resistor to ground. The answers are
//! worked out on paper below, and the simulator and the written working must give them.
//!
//! V1 12 V through R1 1k and V2 5 V through R2 2.2k meet at node n, and R3 3.3k goes to ground. By Millman:
//! V(n) = (12/1k + 5/2.2k) / (1/1k + 1/2.2k + 1/3.3k) = 8.120690 V.
//! I(R1) = (12 − 8.120690)/1k = 3.879310 mA, I(R2) = (5 − 8.120690)/2.2k = −1.418495 mA, I(R3) = 8.120690/3.3k = 2.460815 mA.
//! The currents into the node add up to nothing: 3.879310 − 1.418495 − 2.460815 = 0.

use std::sync::atomic::AtomicBool;

use quarter_schematic::{Item, Placed, Sheet};
use voltage::steps;
use voltage::work::{work, Answer};

/// Parts joined by the names at their pins, with no wire drawn.
pub fn circuit(parts: &[(&str, &str, &str, &[&str])]) -> (Sheet, Answer) {
    let mut s = Sheet::default();
    for (k, (sym, name, value, nets)) in parts.iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(*nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    let a = work(&s, "lab", None, &AtomicBool::new(false));
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    (s, a)
}

#[test]
fn two_sources_and_three_resistors_give_what_the_paper_gives() {
    let (s, a) = circuit(&[
        ("voltage", "V1", "12", &["a", "0"]),
        ("voltage", "V2", "5", &["b", "0"]),
        ("res", "R1", "1k", &["a", "n"]),
        ("res", "R2", "2.2k", &["b", "n"]),
        ("res", "R3", "3.3k", &["n", "0"]),
    ]);
    let op = a.plots.iter().find(|p| p.title == "Operating point").unwrap();
    let at = |name: &str| op.get(name).unwrap_or_else(|| panic!("no {name} in {:?}", op.series.iter().map(|s| &s.name).collect::<Vec<_>>())).values[0];
    let near = |got: f64, want: f64| assert!((got - want).abs() <= 1e-6 * want.abs().max(1e-3), "{got} is not {want}");
    near(at("V(n)"), 8.120689655);
    near(at("I(R1)"), 3.879310345e-3);
    near(at("I(R2)"), -1.418495298e-3);
    near(at("I(R3)"), 2.460815047e-3);
    // They add up to nothing at the node.
    assert!((at("I(R1)") + at("I(R2)") - at("I(R3)")).abs() < 1e-12);
    let t = steps::text(&steps::steps(&s, &a));
    assert!(t.contains("Wire n: 8.12 V") && t.contains("Kirchhoff:"), "{t}");
}
