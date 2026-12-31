//! A netlist with a model file, from the disk to its verdicts: what the window does when one is opened, without the window.
//! The corner of the filter is held against its own equation, for the values as drawn and at every end of the tolerances.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use quarter_report::limits::Answer as Held;
use quarter_schematic::Sheet;
use voltage::spread::{self, Check, Usual};
use voltage::work::{Answer, work};
use voltage::{meas_stats, sim_check};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/netlist")
}

fn go() -> AtomicBool {
    AtomicBool::new(false)
}

fn open(name: &str) -> Sheet {
    Sheet::open(name, &std::fs::read(examples().join(name)).unwrap()).unwrap()
}

fn verdicts(a: &Answer) -> Vec<quarter_report::Verdict> {
    let (all, bad) = sim_check::in_drawing(&a.netlist);
    assert!(bad.is_empty(), "{bad:?}");
    sim_check::check(a, &quarter_report::limits::Limits { title: String::new(), all })
}

/// Where 1 / (1 + s C2 (R1 + R2) + s^2 R1 R2 C1 C2) is at -3.01 dB: with u = w^2, P = R1 R2 C1 C2 and S = C2 (R1 + R2) it is
/// (1 - u P)^2 + u S^2 = 2.
fn corner(r1: f64, r2: f64, c1: f64, c2: f64) -> f64 {
    let (p, s) = (r1 * r2 * c1 * c2, c2 * (r1 + r2));
    let b = s * s - 2. * p;
    let u = (-b + (b * b + 4. * p * p).sqrt()) / (2. * p * p);
    u.sqrt() / std::f64::consts::TAU
}

/// The op amp has a gain of 100 000 and 1 MHz, so the filter is that of the equation to well under 1 %.
#[test]
fn a_netlist_with_a_model_file_is_stepped_measured_and_held() {
    let a = work(&open("low-pass.cir"), "low-pass", Some(&examples()), &go());
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    assert_eq!(a.unused, None, "nothing that could change the result is left out");
    assert_eq!(a.files.len(), 1, "the model file has its sum: {:?}", a.files);
    let fc: Vec<f64> = a.meas.iter().filter(|m| m.m.name == "fc").map(|m| m.m.value.unwrap()).collect();
    let want = corner(10e3, 10e3, 22e-9, 11e-9);
    assert!((want - 1023.1).abs() < 0.2, "{want}");
    eprintln!("MEASURED corner of the filter over three loads {fc:?} Hz, by its equation {want:.2} Hz");
    assert!(fc.len() == 3 && fc.iter().all(|f| (f / want - 1.).abs() < 0.01), "{fc:?}");
    let v = verdicts(&a);
    assert!(v.len() == 6 && v.iter().all(|v| v.answer == Held::Held), "{v:?}");
    // The curves of the sweep are in one plot, each with its step.
    let ac = a.plots.iter().find(|p| p.title == "AC").unwrap();
    assert!(["2k", "10k", "100k"].iter().all(|r| ac.get(&format!("V(out) [RLOAD={r}]")).is_some()));
}

#[test]
fn the_worst_case_of_a_netlist_is_that_of_its_equation() {
    let s = open("low-pass.cir");
    let (all, _) = sim_check::in_drawing(s.deck_text().unwrap());
    // One load is enough here.
    let text = s.deck_text().unwrap().replace(".step param RLOAD list 2k 10k 100k", "* one load");
    let s = s.with_deck_text(&text);
    let before = s.bytes();
    let mut c = Check::new(s.clone(), "low-pass".into(), Some(&examples()), vec![], 0, Usual::default()).unwrap();
    while c.next(&go()) {}
    let w = c.finish();
    assert_eq!(s.bytes(), before);
    assert_eq!(all.len(), w.limits);
    let v: Vec<(&str, f64, bool)> = w.parts.vary.iter().map(|v| (v.name.as_str(), v.tol, v.own)).collect();
    assert_eq!(v, [("R1", 0.01, true), ("R2", 0.01, true), ("C1", 0.05, true), ("C2", 0.05, true)]);
    assert!(w.parts.still_words().contains("RL (its value is not one plain number)") && w.parts.still_words().contains("X1 (a subcircuit)"), "{}", w.parts.still_words());
    let r = w.rows.iter().find(|r| r.place == "fc").unwrap();
    // Every end of the four, by the equation.
    let ends: Vec<f64> = (0..16).map(|k| {
        let e = |i: u32, tol: f64| 1. + if k >> i & 1 == 1 { tol } else { -tol };
        corner(10e3 * e(0, 0.01), 10e3 * e(1, 0.01), 22e-9 * e(2, 0.05), 11e-9 * e(3, 0.05))
    }).collect();
    let (low, high) = (ends.iter().copied().fold(f64::INFINITY, f64::min), ends.iter().copied().fold(0., f64::max));
    let (found_low, found_high) = (r.lowest.as_ref().unwrap().0, r.highest.as_ref().unwrap().0);
    assert!((found_low / low - 1.).abs() < 0.01 && (found_high / high - 1.).abs() < 0.01, "{found_low} {low}, {found_high} {high}");
    eprintln!("MEASURED worst case {found_low:.2} to {found_high:.2} Hz, by the equation {low:.2} to {high:.2} Hz; random runs that held {:?}", w.random);
    assert_eq!(r.answer, Held::Crossed);
    let (good, random) = w.random;
    assert!(random == spread::RANDOM && good <= random && w.yield_words().unwrap().contains("a yield of"), "{:?}", w.random);
}

/// `DEV` in the models and `.MC 100`: the first run has every value as it is written, the same seed gives the same runs, and
/// each run lies inside the worst case.
#[test]
fn a_monte_carlo_run_of_pspice_has_its_spread_and_its_yield() {
    let a = work(&open("low-pass-random.cir"), "random", Some(&examples()), &go());
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    let fc: Vec<f64> = a.meas.iter().filter(|m| m.m.name == "fc").map(|m| m.m.value.unwrap()).collect();
    let want = corner(10e3, 10e3, 22e-9, 11e-9);
    assert!(fc.len() == 100 && (fc[0] / want - 1.).abs() < 0.01, "{:?}", &fc[..3]);
    let (low, high) = (corner(10.1e3, 10.1e3, 22e-9 * 1.05, 11e-9 * 1.05), corner(9.9e3, 9.9e3, 22e-9 * 1.05, 11e-9 * 0.95));
    assert!(fc.iter().all(|f| *f > low * 0.95 && *f < high * 1.02), "{low} {high} {fc:?}");
    let s = meas_stats::over(&a.meas, &verdicts(&a));
    eprintln!("MEASURED .MC 100: {:.2} to {:.2} Hz, mean {:.2}, sd {:.2}, {} of 100 pass", s[0].min, s[0].max, s[0].mean, s[0].sd, s[0].passed);
    assert!(s.len() == 1 && s[0].passed + s[0].failed == 100 && s[0].failed > 0 && s[0].passed > 0, "{s:?}");
    let b = work(&open("low-pass-random.cir"), "random", Some(&examples()), &go());
    assert_eq!(a.meas, b.meas, "SEED=11");
    // Random runs of a circuit in which nothing is random are no yield of 100 %.
    let none = Sheet::deck("t\nV1 a 0 1\nR1 a 0 1k\n.op\n.mc 20 dc v(a) ymax\n.end\n");
    let f = work(&none, "t", None, &go()).faults;
    assert!(f.len() == 1 && f[0].text.contains("no value of this circuit has a tolerance"), "{f:?}");
    // More runs than are worked out.
    let many = Sheet::deck("t\nV1 a 0 1\nR1 a 0 {mc(1k,0.1)}\n.op\n.mc 400 dc v(a) ymax\n.step V1 1 5 1\n.end\n");
    let f = work(&many, "t", None, &go()).faults;
    assert!(f.len() == 1 && f[0].text.contains("2000 runs"), "{f:?}");
}

/// Voltage's own 1N4148 stands in where nobody gives one, and that is said. A maker's one, in a file as LTspice on Windows saves
/// it (UTF-16), is used without a word of ours.
#[test]
fn a_model_of_our_own_is_said_and_a_file_in_utf_16_is_read() {
    let dir = std::env::temp_dir().join(format!("voltage-netlist-utf16-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = "t\nV1 a 0 5\nR1 a b 1k\nD1 b 0 1N4148\n.op\n.end\n";
    let a = work(&Sheet::deck(text), "t", Some(&dir), &go());
    assert!(a.faults.is_empty() && a.doubts.iter().any(|d| d.text.starts_with("1N4148: Voltage's own model")), "{:?}", a.doubts);
    let lib = "* 1 µA\n.model 1N4148 D(IS=1u)\n";
    std::fs::write(dir.join("d.lib"), [0xff, 0xfe].into_iter().chain(lib.encode_utf16().flat_map(u16::to_le_bytes)).collect::<Vec<u8>>()).unwrap();
    let a = work(&Sheet::deck(&text.replace(".op", ".lib d.lib\n.op")), "t", Some(&dir), &go());
    assert!(a.faults.is_empty() && !a.doubts.iter().any(|d| d.text.contains("own model")), "{:?} {:?}", a.faults, a.doubts);
    // By hand: v = VT ln(i / IS + 1) with i = (5 - v) / 1k.
    let v = a.plots[0].get("V(b)").unwrap().values[0];
    let vt = 1.380_649e-23 * 300.15 / 1.602_176_634e-19;
    assert!((v - vt * ((5. - v) / 1e3 / 1e-6 + 1.).ln()).abs() < 1e-6, "{v}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A gain in dB, a plain ratio, a phase and an energy can have a limit, and a line that is wrong is named by its number.
#[test]
fn a_measurement_is_held_in_its_own_unit() {
    let text = "t\nV1 a 0 PULSE(0 2 0 1n 1n 1 2)\nR1 a 0 1k\nR2 a b 1k\nR3 b 0 1k\n.tran 1m\n.meas tran e INTEG V(a)*I(R1)\n.meas tran top MAX V(b)\n.meas tran in MAX V(a)\n.meas tran g PARAM top/in\n* limit e value 3.9..4.1 uJ\n* limit g value 0.49..0.51 x\n.end\n";
    let a = work(&Sheet::deck(text), "t", None, &go());
    let v = verdicts(&a);
    // 2 V on 1 kohm for 1 ms is 4 uJ.
    assert!(a.faults.is_empty() && v.len() == 2 && v.iter().all(|v| v.answer == Held::Held), "{:?} {v:?}", a.faults);
    let ac = "t\nV1 a 0 AC 1\nR1 a b 1k\nC1 b 0 1u\n.ac dec 100 1 100k\n.meas ac g FIND vdb(b) AT=159.155\n.meas ac p FIND ph(V(b)) AT=159.155\n* limit g value -3.1..-2.9 dB\n* limit p value -46..-44 deg\n.end\n";
    let a = work(&Sheet::deck(ac), "t", None, &go());
    let v = verdicts(&a);
    assert!(a.faults.is_empty() && v.len() == 2 && v.iter().all(|v| v.answer == Held::Held), "{:?} {v:?}", a.faults);
    let f = work(&Sheet::deck("t\nV1 a 0 1\n\nR1 a 0 {nothing}\n.op\n.end\n"), "t", None, &go()).faults;
    assert!(f[0].text.starts_with("Line 4: ") && f[0].text.contains("nothing"), "{f:?}");
}

/// The command line takes the same file: it passes as drawn, with the exit code of a pass.
#[test]
fn the_command_line_checks_a_netlist() {
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(examples()).output().unwrap();
    let o = run(&["check", "low-pass.cir"]);
    let said = String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{said}");
    assert!(said.contains("fc") && said.contains("PASS"), "{said}");
    let o = run(&["run", "low-pass.cir"]);
    assert!(o.status.success() && String::from_utf8_lossy(&o.stdout).contains("RLOAD=2k"), "{}", String::from_utf8_lossy(&o.stderr));
}
