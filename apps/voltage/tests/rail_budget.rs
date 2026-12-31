//! The rail budget of a KiCad schematic, on the made-up board of `tests/data/rail-budget`. Worked out by hand: +3V3 has
//! U3 120 mA, D1 5 mA and U4 unknown; +5V has U5 450 mA and what U2 takes, 125 mA; U1 drops 7 V at 575 mA, 4.025 W,
//! and 40 °C + 4.025 W x 50 °C/W = 241 °C is over 125 °C.

use std::path::Path;

use voltage::rail_budget::{add, file, put_sample, Budget, Check, Word};

fn board() -> Budget {
    file(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rail-budget/board.kicad_sch")).unwrap()
}

fn check<'a>(b: &'a Budget, of: &str, what: &str) -> &'a Check {
    b.checks.iter().find(|c| c.of.starts_with(of) && c.what == what).unwrap_or_else(|| panic!("no check {what} of {of}: {:#?}", b.checks))
}

#[test]
fn the_rails_have_their_loads_and_an_unknown_current_is_never_zero() {
    let b = board();
    let rail = |n: &str| b.rails.iter().find(|r| r.name == n).unwrap_or_else(|| panic!("no rail {n}: {:#?}", b.rails));
    assert_eq!(b.rails.len(), 3, "{:#?}", b.rails);
    assert_eq!((rail("+3V3").volts, rail("+3V3").whole), (Some(3.3), false));
    assert!((rail("+3V3").load.unwrap() - 0.125).abs() < 1e-9);
    assert!((rail("+5V").load.unwrap() - 0.575).abs() < 1e-9);
    assert!(rail("+5V").load_text().starts_with("at least "));
    assert_eq!(rail("+12V").not_counted, ["J1"]);
}

#[test]
fn what_is_over_fails_and_what_is_not_known_is_not_checked() {
    let b = board();
    assert_eq!(check(&b, "U1 ", "Heat").result, Word::Fail);
    assert_eq!(check(&b, "U1 ", "Dropout").result, Word::Pass);
    assert_eq!(check(&b, "U2 ", "Dropout").result, Word::Pass);
    assert_eq!(check(&b, "U2 ", "Heat").result, Word::NotChecked);
    let load = check(&b, "U2 ", "Regulator load");
    assert!(load.result == Word::NotChecked && load.reason.contains("U4"), "{load:?}");
    // C1 sees 12 V of 25 V, C2 12 V of 10 V, and C3 names no rating.
    let cap = |name: &str| b.checks.iter().find(|c| c.what == "Capacitor voltage" && c.of == name).map(|c| c.result);
    assert_eq!((cap("C1"), cap("C2"), cap("C3")), (Some(Word::Pass), Some(Word::Fail), Some(Word::NotChecked)), "{:#?}", b.checks);
    assert_eq!(b.exit_code(), 3);
    assert!(b.csv().starts_with("Kind,Item,Quantity,Value,Limit,Result,Reason\r\n"));
    assert!(b.csv().contains("'+5V"), "a rail name is not run as a formula: {}", b.csv());
}

#[test]
fn a_current_that_is_entered_makes_the_sum_whole_and_a_wrong_line_is_not_written() {
    let dir = std::env::temp_dir().join(format!("voltage-rail-budget-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let sheet = put_sample(&dir).unwrap();
    let plan = sheet.with_file_name("rail-budget.txt");
    let before = std::fs::read_to_string(&plan).unwrap();
    for wrong in ["U9 10 mA", "U4 10", "load +9V 1 A", "U3 1 mA"] {
        assert!(add(&sheet, wrong).is_err(), "{wrong}");
    }
    assert_eq!(std::fs::read_to_string(&plan).unwrap(), before);
    let b = add(&sheet, "U4 10 mA").unwrap();
    assert_eq!(check(&b, "U2 ", "Regulator load").result, Word::Pass);
    assert_eq!(check(&b, "U2 ", "Heat").result, Word::Pass);
    assert_eq!(file(&sheet).unwrap(), b);
    std::fs::remove_dir_all(&dir).ok();
}
