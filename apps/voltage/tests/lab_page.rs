//! A circuit lab as a page to hand in. The circuit is the one of lab_dc.rs: V(n) = 8.1207 V, I(R1) = 3.879 mA.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use quarter_report::{sha256, Answer};
use quarter_schematic::{Item, Placed, Sheet};
use voltage::lab::Table;
use voltage::lab_out;
use voltage::work::work;

fn three_resistors() -> Sheet {
    let parts: [(&str, &str, &str, [&str; 2]); 5] = [
        ("voltage", "V1", "12", ["a", "0"]),
        ("voltage", "V2", "5", ["b", "0"]),
        ("res", "R1", "1k", ["a", "n"]),
        ("res", "R2", "2.2k", ["b", "n"]),
        ("res", "R3", "3.3k", ["n", "0"]),
    ];
    let mut s = Sheet::default();
    for (k, (sym, name, value, nets)) in parts.iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    s
}

const GOOD: &str = "Quantity,By hand,Measured,Simulated,Meter ±\nV(n),8.12 V,8.15 V,,0.5 % + 2 d\nI(R1),3.88 mA,3.9 mA,,0.5 % + 2 d\n";

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str, lab: Option<&str>) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-lab-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("three.asc"), three_resistors().write()).unwrap();
        if let Some(l) = lab {
            std::fs::write(d.join("three.lab.csv"), l).unwrap();
        }
        Dir(d)
    }

    fn run(&self, extra: &[&str]) -> (i32, String, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("lab").arg(self.0.join("three.asc")).args(extra).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn the_page_holds_the_numbers_the_working_and_both_sums() {
    let s = three_resistors();
    let a = work(&s, "three", None, &AtomicBool::new(false));
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    let (drawing, lab) = (s.write().into_bytes(), GOOD.as_bytes());
    let r = lab_out::report(&s, &a, &Table::parse(GOOD), "three.asc", &drawing, lab);
    let page = quarter_report::page::page(&r);
    assert!(page.contains("8.12 V") && page.contains("3.88 mA"), "the numbers");
    assert!(page.contains("Kirchhoff"), "the working");
    assert!(page.contains(&sha256(&drawing)) && page.contains(&sha256(lab)), "the sums of both files");
    assert!(r.verdicts.iter().all(|v| v.answer == Answer::Held), "{:?}", r.verdicts);
    assert_eq!(r.exit_code(), 0);
    // The workbook is made too, with numbers as numbers.
    assert!(quarter_report::book::book(&r).unwrap().starts_with(b"PK"));
}

#[test]
fn a_hand_value_without_a_meter_reading_is_not_checked_and_the_command_says_five() {
    let d = Dir::new("nometer", Some("Quantity,By hand\nV(n),8.12 V\n"));
    let (code, out, err) = d.run(&[]);
    assert_eq!(code, 5, "{out}{err}");
    assert!(out.contains("not checked") && out.contains("No meter reading"), "{out}");
}

#[test]
fn a_meter_without_its_error_is_never_held() {
    let d = Dir::new("noerr", Some("Quantity,By hand,Measured\nV(n),8.12 V,8.12 V\n"));
    let (code, out, _) = d.run(&[]);
    assert_eq!(code, 5, "{out}");
    assert!(out.contains("No error of the meter"), "{out}");
}

#[test]
fn the_exit_codes_are_those_of_every_command() {
    let d = Dir::new("codes", Some(GOOD));
    let page = d.0.join("page.html");
    let sheet = d.0.join("book.xlsx");
    let (code, out, err) = d.run(&["--to", page.to_str().unwrap(), "--to", sheet.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    let html = std::fs::read_to_string(&page).unwrap();
    assert!(html.contains("8.12 V") && html.contains(&sha256(&std::fs::read(d.0.join("three.asc")).unwrap())));
    // A page that is there already may have been handed in: it is never written over.
    let (code, _, err) = d.run(&["--to", page.to_str().unwrap()]);
    assert_eq!(code, 2, "{err}");
    assert_eq!(std::fs::read_to_string(&page).unwrap(), html);
    // A meter that is far off crosses.
    std::fs::write(d.0.join("three.lab.csv"), "Quantity,By hand,Measured,Simulated,Meter ±\nV(n),8.12 V,7.50 V,,0.5 % + 2 d\n").unwrap();
    let (code, out, _) = d.run(&[]);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("DISAGREE"), "{out}");
    // No lab table, or none of its rows, could not be run.
    std::fs::remove_file(d.0.join("three.lab.csv")).unwrap();
    assert_eq!(d.run(&[]).0, 2);
    std::fs::write(d.0.join("three.lab.csv"), "Quantity,By hand,Measured\n").unwrap();
    assert_eq!(d.run(&[]).0, 2);
}

#[test]
fn a_data_sheet_error_with_no_d_is_counts_and_a_wrong_meter_still_disagrees() {
    // "0.5 % + 2" is how Fluke and UNI-T write it. It must not turn into two volts and make every row green.
    let d = Dir::new("bare", Some("Quantity,By hand,Measured,Simulated,Meter ±\nV(n),8.12 V,3.30 V,,0.5 % + 2\n"));
    let (code, out, err) = d.run(&[]);
    assert_eq!(code, 3, "{out}{err}");
    assert!(out.contains("DISAGREE"), "{out}");
    // The bracketed form says the same.
    std::fs::write(d.0.join("three.lab.csv"), "Quantity,By hand,Measured,Simulated,Meter ±\nV(n),8.12 V,3.30 V,,±(0.5% + 2)\n").unwrap();
    assert_eq!(d.run(&[]).0, 3);
    // And a bare number alone is not a meter error at all: it is not checked.
    std::fs::write(d.0.join("three.lab.csv"), "Quantity,By hand,Measured,Simulated,Meter ±\nV(n),8.12 V,3.30 V,,2\n").unwrap();
    let (code, out, _) = d.run(&[]);
    assert_eq!(code, 5, "{out}");
}

#[test]
fn real_parts_can_be_given_a_tolerance_and_the_page_says_what_the_meter_alone_would_say() {
    // 8.30 V is 2.2 % from the nominal 8.1207 V: more than the meter allows, less than three 5 % resistors can move it.
    let lab = "Quantity,By hand,Measured,Simulated,Meter ±\nV(n),8.12 V,8.30 V,,0.5 % + 2 d\n";
    let d = Dir::new("parts", Some(lab));
    let (code, out, err) = d.run(&[]);
    assert_eq!(code, 3, "{out}{err}");
    let page = d.0.join("p.html");
    let (code, out, err) = d.run(&["--parts-tol", "5", "--to", page.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    let html = std::fs::read_to_string(&page).unwrap();
    assert!(html.contains("Parts ±") && html.contains("Within the meter alone"), "the columns");
    // A reading that no resistor can explain still disagrees.
    std::fs::write(d.0.join("three.lab.csv"), "Quantity,By hand,Measured,Simulated,Meter ±\nV(n),8.12 V,7.50 V,,0.5 % + 2 d\n").unwrap();
    assert_eq!(d.run(&["--parts-tol", "5"]).0, 3);
    assert_eq!(d.run(&["--parts-tol", "soon"]).0, 2);
}

#[test]
fn a_verdict_is_written_when_the_file_is_there_already_and_force_replaces_it() {
    let d = Dir::new("again", Some(GOOD));
    let page = d.0.join("p.html");
    assert_eq!(d.run(&["--to", page.to_str().unwrap()]).0, 0);
    // The student fixes a typo and runs again with the same name: the verdict is still on the screen.
    let (code, out, err) = d.run(&["--to", page.to_str().unwrap()]);
    assert_eq!(code, 2, "{err}");
    assert!(out.contains("[agree]") && err.contains("--force"), "{out} / {err}");
    std::fs::write(d.0.join("three.lab.csv"), GOOD.replace("8.15 V", "8.14 V")).unwrap();
    assert_eq!(d.run(&["--to", page.to_str().unwrap(), "--force"]).0, 0);
    assert!(std::fs::read_to_string(&page).unwrap().contains("8.14"));
}

/// 8.15 A is no 8.15 V: a cell in the wrong row, or a meter on the wrong range.
#[test]
fn a_number_in_another_unit_does_not_agree() {
    let (code, out, _) = Dir::new("unit-meter", Some(&GOOD.replace("8.15 V", "8.15 A"))).run(&[]);
    assert!(code == 5 && out.contains("8.15 A is in A, and it is held against a number in V."), "{code} {out}");
    let (code, out, _) = Dir::new("unit-hand", Some(&GOOD.replace("8.12 V", "8.12 A"))).run(&[]);
    assert!(code == 5 && out.contains("8.12 A is in A, and it is held against a number in V."), "{code} {out}");
}

#[test]
fn a_quantity_at_a_time_of_the_transient_is_held_against_the_simulator() {
    let mut s = Sheet::default();
    let parts: [(&str, &str, &str, [&str; 2]); 3] = [("voltage", "V1", "PULSE(0 5 0 1n 1n 20m 40m)", ["a", "0"]), ("res", "R1", "10k", ["a", "b"]), ("cap", "C1", "100n", ["b", "0"])];
    for (k, (sym, name, value, nets)) in parts.iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    s.items.push(Item::Text { at: (0, 400), text: ".tran 6m".into(), command: true, look: "Left 2".into() });
    let a = work(&s, "rc", None, &AtomicBool::new(false));
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    // At one tau the output is 5 V (1 - 1/e) = 3.1606 V. Nothing was worked out by hand here: the simulator is all there is.
    let held = |measured: &str| lab_out::verdicts(&a, &Table::parse(&format!("Quantity,By hand,Measured,Simulated,Meter ±\nV(b)@1ms,,{measured},,0.5 % + 2 d\n")))[0].answer.clone();
    assert_eq!(held("3.17 V"), Answer::Held);
    assert_eq!(held("4.20 V"), Answer::Crossed);
    // A run that doubts its own digits (0.1 %, so 3 mV) does not decide a meter that is that close to what is allowed:
    // 3.1606 / 0.995 + 0.0002 = 3.1767 V is just at 0.5 % + 2 digits.
    let mut b = a.clone();
    b.rough = Some("V(b) still moved".into());
    let rough = |measured: &str| lab_out::verdicts(&b, &Table::parse(&format!("Quantity,By hand,Measured,Simulated,Meter ±\nV(b)@1ms,,{measured},,0.5 % + 2 d\n")))[0].answer.clone();
    assert!(!matches!(held("3.1767 V"), Answer::NotChecked(_)));
    assert!(matches!(rough("3.1767 V"), Answer::NotChecked(w) if w.contains("V(b) still moved")));
    assert_eq!((rough("3.1620 V"), rough("4.20 V")), (Answer::Held, Answer::Crossed));
}

/// A divider whose lower resistor is "1M": the simulator reads M as milli, so for it R2 is a thousandth of an ohm.
fn divider_with_a_milli_resistor() -> Sheet {
    let parts: [(&str, &str, &str, [&str; 2]); 3] = [("voltage", "V1", "10", ["a", "0"]), ("res", "R1", "1k", ["a", "n"]), ("res", "R2", "1M", ["n", "0"])];
    let mut s = Sheet::default();
    for (k, (sym, name, value, nets)) in parts.iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    s
}

#[test]
fn the_part_spread_reads_m_as_the_simulator_does() {
    let s = divider_with_a_milli_resistor();
    let a = work(&s, "milli", None, &AtomicBool::new(false));
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    let t = Table::parse("Quantity,By hand,Measured,Simulated,Meter ±\nV(n),,,,0.5 %\n");
    let sp = lab_out::spread(&s, &a, &t, None, 0.05);
    // V(n) is about 10 µV. Five percent of either resistor moves it by half a microvolt. Read as a mega ohm it would be 10 V.
    let moved = sp.each[0].expect("the simulator has V(n)");
    assert!(moved < 1e-4, "5 % of the parts moved V(n) by {moved} V");
}

#[test]
fn a_header_with_no_measured_column_does_not_make_the_simulator_agree_with_itself() {
    // The drawing says 8.1207 V. No reading was typed: the column that would be the third is the simulator's own.
    let d = Dir::new("nomeasured", Some("Quantity,By hand,Simulated,Meter ±\nV(n),8.12 V,8.1207 V,0.5 % + 2 d\n"));
    let (code, out, err) = d.run(&[]);
    assert_eq!(code, 5, "{out}{err}");
    assert!(out.contains("No meter reading"), "{out}");
}

