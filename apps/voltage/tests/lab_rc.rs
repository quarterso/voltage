//! The step response of an RC and of an RL circuit, in the way a first-year lab reads it: the time constant by hand
//! (what Voltage's working says), and the time constant read off the curve at 63 %.
//!
//! RC: R 10k and C 100 nF, tau = R C = 1.000 ms. The output rises to 5 V · (1 − 1/e) = 3.1606 V at one tau.
//! RL: L 10 mH behind R 100 Ω, tau = L / R = 100 µs. The voltage across the coil falls to 5 V / e = 1.8394 V at one tau.

use std::sync::atomic::AtomicBool;

use quarter_schematic::{Item, Placed, Sheet};
use voltage::measure::crossings;
use voltage::steps;
use voltage::work::{work, Answer};

fn circuit(parts: &[(&str, &str, &str, &[&str])], command: &str) -> (Sheet, Answer) {
    let mut s = Sheet::default();
    for (k, (sym, name, value, nets)) in parts.iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(*nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    s.items.push(Item::Text { at: (0, 400), text: command.into(), command: true, look: "Left 2".into() });
    let a = work(&s, "lab", None, &AtomicBool::new(false));
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    (s, a)
}

/// The time constant that the working says, in seconds.
fn by_hand(s: &Sheet, a: &Answer, store: &str) -> f64 {
    let i = s.parts().find(|(_, p)| p.name() == store).unwrap().0;
    let t = steps::text(&[steps::thevenin(s, a, i, None, &AtomicBool::new(false)).unwrap()]);
    let line = t.lines().find(|l| l.contains("Time constant")).unwrap_or_else(|| panic!("no time constant in {t}"));
    let last = line.rsplit(" = ").next().unwrap().replace('µ', "u").replace(' ', "");
    quarter_spice::parse_number(last.trim_end_matches('s')).unwrap_or_else(|| panic!("{line}"))
}

fn series<'a>(a: &'a Answer, name: &str) -> (&'a [f64], &'a [f64]) {
    let p = a.plots.iter().find(|p| p.title == "Transient").expect("a transient plot");
    (&p.x, &p.get(name).unwrap_or_else(|| panic!("no {name}")).values)
}

#[test]
fn an_rc_charge_has_its_time_constant_by_hand_and_at_63_percent() {
    let (s, a) = circuit(&[("voltage", "V1", "PULSE(0 5 0 1n 1n 20m 40m)", &["a", "0"]), ("res", "R1", "10k", &["a", "b"]), ("cap", "C1", "100n", &["b", "0"])], ".tran 6m");
    let hand = by_hand(&s, &a, "C1");
    assert!((hand - 1e-3).abs() < 1e-5, "{hand}");
    let (x, y) = series(&a, "V(b)");
    let (up, _) = crossings(x, y, 5. * (1. - (-1f64).exp()));
    let read = up[0];
    assert!((read - hand).abs() <= 0.01 * hand, "read {read} against {hand}");
    // 10 to 90 %: 2.197 tau.
    let (a10, _) = crossings(x, y, 0.5);
    let (a90, _) = crossings(x, y, 4.5);
    assert!(((a90[0] - a10[0]) - 2.197e-3).abs() < 2.5e-5, "{}", a90[0] - a10[0]);
}

#[test]
fn an_rl_step_has_its_time_constant_by_hand_and_at_63_percent() {
    let (s, a) = circuit(&[("voltage", "V1", "PULSE(0 5 0 1n 1n 5m 10m)", &["a", "0"]), ("res", "R1", "100", &["a", "b"]), ("ind", "L1", "10m", &["b", "0"])], ".tran 600u");
    let hand = by_hand(&s, &a, "L1");
    assert!((hand - 100e-6).abs() < 1e-6, "{hand}");
    let (x, y) = series(&a, "V(b)");
    // The voltage across the coil jumps to the source's and falls with tau.
    let (_, down) = crossings(x, y, 5. / std::f64::consts::E);
    let read = down[0];
    assert!((read - hand).abs() <= 0.01 * hand, "read {read} against {hand}");
}
