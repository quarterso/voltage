//! A capture laid over its simulation. The RC of lab_rc.rs is simulated; the same curve is written as a capture whose
//! trigger lies 1 ms before the step, with 10 mV of seeded noise. Shifted back by −1 ms the largest difference is the noise
//! and nothing else, under 4 sigma (40 mV); not shifted it is a volt.

use std::sync::atomic::AtomicBool;

use quarter_schematic::{Item, Placed, Sheet};
use voltage::against::{largest, shift, words};
use voltage::measure::value_at;
use voltage::work::work;

fn rc() -> voltage::work::Answer {
    let parts: [(&str, &str, &str, [&str; 2]); 3] = [("voltage", "V1", "PULSE(0 5 0 1n 1n 20m 40m)", ["a", "0"]), ("res", "R1", "10k", ["a", "b"]), ("cap", "C1", "100n", ["b", "0"])];
    let mut s = Sheet::default();
    for (k, (sym, name, value, nets)) in parts.iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    s.items.push(Item::Text { at: (0, 400), text: ".tran 6m".into(), command: true, look: "Left 2".into() });
    let a = work(&s, "rc", None, &AtomicBool::new(false));
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    a
}

/// A fixed generator, as in fit_lab.rs.
fn noise(seed: u64) -> impl FnMut() -> f64 {
    let mut s = seed;
    let mut next = move || {
        s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    };
    move || (-2. * next().max(1e-300).ln()).sqrt() * (std::f64::consts::TAU * next()).cos()
}

#[test]
fn a_capture_shifted_onto_its_simulation_differs_by_the_noise_alone() {
    let a = rc();
    let p = a.plots.iter().find(|p| p.title == "Transient").unwrap();
    let sim = &p.get("V(b)").unwrap().values;
    let mut g = noise(5);
    // The scope triggered 1 ms before the step: its time is the simulation's plus 1 ms.
    let csv = (0..2000).fold(String::from("Time (s),V (V)\n"), |s, i| {
        let t = f64::from(i) * 4e-6;
        let v = value_at(&p.x, sim, t - 1e-3).unwrap_or(0.) + 0.010 * g();
        s + &format!("{t:e},{v}\n")
    });
    let c = voltage::scope::read(&voltage::csv::read_text(&csv), None).unwrap();
    let capture = (c.time.as_slice(), c.channels[0].samples.as_slice());
    let by = shift("−1 ms").unwrap();
    assert!((by + 1e-3).abs() < 1e-15, "{by}");
    let l = largest(capture, (&p.x, sim), by).unwrap();
    assert!(l.diff < 0.040, "{l:?}");
    assert!(l.points > 1500, "{l:?}");
    assert!(words(&l, "V").starts_with("largest difference "), "{}", words(&l, "V"));
    // Not shifted, the capture is a millisecond late and a volt away.
    let l = largest(capture, (&p.x, sim), 0.).unwrap();
    assert!(l.diff > 0.5, "{l:?}");
    assert_eq!(shift("2 parsecs"), None);
    assert!((shift("1.5 ms").unwrap() - 1.5e-3).abs() < 1e-15 && (shift("20 us").unwrap() - 2e-5).abs() < 1e-15);
}
