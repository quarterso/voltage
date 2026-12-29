//! The two boards that a new user opens first. What the README and TRY-IT say about them is worked out here by hand, from how
//! `tools/make/two_boards.py` draws the curves, and held against what the command answers.

use std::path::Path;
use std::process::Command;

fn voltage(args: &[&str]) -> (i32, String) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/two-boards");
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(dir).output().unwrap();
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

/// 3V3 rises as 3.3 V x (1 - e^(-t / 0.2 ms)), so it is at 90 % after 0.2 ms x ln 10 = 0.4605 ms. It begins 0.4 ms after EN on
/// board 01 and 1.9 ms after it on board 04: 0.8605 ms and 2.3605 ms. The dip is d x (1 - e^(-u / 20 us)) x e^(-u / 400 us),
/// deepest at u = 20 us x ln 21, where it is 0.818 d: 3.3 V - 0.818 x 0.06 V = 3.251 V and 3.3 V - 0.818 x 0.45 V = 2.932 V.
#[test]
fn board_04_is_late_and_dips_and_board_01_is_good() {
    let at = |from_en: f64| from_en + 0.2 * 10f64.ln();
    let u = 20e-6 * 21f64.ln();
    let low = |d: f64| 3.3 - d * (1. - (-u / 20e-6).exp()) * (-u / 0.4e-3).exp();
    assert_eq!((format!("{:.0}", at(0.4) * 1e3), format!("{:.2}", at(1.9))), ("861".into(), "2.36".into()));
    assert_eq!((format!("{:.2}", low(0.06)), format!("{:.2}", low(0.45))), ("3.25".into(), "2.93".into()));
    let (code, said) = voltage(&["bench", "."]);
    assert_eq!(code, 3, "{said}");
    let has = |answer: &str, parts: [&str; 3]| assert!(said.lines().any(|l| l.starts_with(answer) && parts.iter().all(|p| l.contains(p))), "{answer} {parts:?}\n{said}");
    has("[PASS]", ["board-01.csv", "rail delay", "861 µs"]);
    has("[FAIL]", ["board-04.csv", "rail delay", "2.36 ms"]);
    has("[PASS]", ["board-01.csv", "3V3 min", "3.25 V"]);
    has("[FAIL]", ["board-04.csv", "3V3 min", "2.93 V"]);
    assert!(said.starts_with("2 of 6 checks failed"), "{said}");
}

/// The good rail begins to rise at 1.4 ms and the other at 2.9 ms, so that is where they part.
#[test]
fn the_two_part_where_the_good_rail_begins_to_rise() {
    let (code, said) = voltage(&["beside", "board-01.csv", "board-04.csv"]);
    assert_eq!(code, 0, "{said}");
    let (en, rail) = said.split_once("\n3V3\n").unwrap_or_else(|| panic!("{said}"));
    assert!(en.contains("EN\n  No difference"), "{said}");
    let first = rail.lines().find_map(|l| l.trim().strip_prefix("First difference at ")).unwrap_or_else(|| panic!("{said}"));
    let ms: f64 = first.trim_end_matches('.').trim_end_matches(" ms").parse().unwrap_or_else(|_| panic!("{first}"));
    assert!((1.4..1.42).contains(&ms), "{first}");
}
