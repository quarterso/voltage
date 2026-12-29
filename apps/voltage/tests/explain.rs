//! What changed between two versions of its files, as Voltage tells Kernel and Hub through `--explain`.

use std::path::Path;

use quarter_explain::{Sort, Told};

fn told(name: &str, a: &str, b: &str) -> Told {
    quarter_explain::told_by(voltage::explain::parts, Path::new(name), a.as_bytes(), b.as_bytes()).expect("the app knows this file")
}

#[allow(dead_code)]
fn has(t: &Told, sort: Sort, what: &str, before: &str, after: &str) -> bool {
    t.lines.iter().any(|l| l.sort == sort && l.what == what && l.before == before && l.after == after)
}

#[test]
fn voltage_tells_a_circuit_parts_list() {
    let t = told("bom.csv", "Reference,Value,Footprint\nR1,10k,0402\nC1,100nF,0402\nC2,1uF,0603\n", "Reference,Value,Footprint\nR1,4.7k,0402\nC1,0.1uF,0402\nD1,LED,0603\n");
    assert_eq!((t.by.as_str(), t.file.as_str()), ("Voltage", "circuit parts list"));
    assert_eq!(t.headline, "1 change to a part, 1 part added, 1 part removed");
    assert!(has(&t, Sort::Changed, "R1", "10k", "4.7k"), "{:?}", t.lines);
    assert!(t.lines.iter().all(|l| l.what != "C1"), "100nF and 0.1uF are one value");
    assert!(t.not_checked[0].contains("written another way"), "and that is said: {:?}", t.not_checked);
}

#[test]
fn voltage_tells_a_scope_capture() {
    let t = told("cap.csv", "Time,CH1\n0,0\n1,1\n2,0\n", "Time,CH1\n0,0\n1,3\n2,0\n");
    assert_eq!((t.by.as_str(), t.headline.as_str()), ("Voltage", "1 channel differs"));
    assert!(has(&t, Sort::Changed, "CH1", "1", "3"), "{:?}", t.lines);
}

#[test]
fn voltage_tells_a_kicad_schematic() {
    let sheet = |imu: &str, net: &str, r: &str| format!(r#"(kicad_sch (label "{net}" (at 0 0)) (symbol (property "Reference" "U3" (at 0 0)) (property "Value" "{imu}" (at 0 0)) (property "Footprint" "LGA" (at 0 0))) (symbol (property "Reference" "R1" (at 0 0)) (property "Value" "{r}" (at 0 0)) (property "Footprint" "R_0402" (at 0 0))))"#);
    let t = told("fc.kicad_sch", &sheet("ICM-20602", "IMU_CS", "10k"), &sheet("ICM-42688-P", "IMU1_CS", "10K"));
    assert_eq!((t.by.as_str(), t.file.as_str(), t.refused.as_deref()), ("Voltage", "schematic", None));
    assert!(has(&t, Sort::Changed, "U3", "ICM-20602", "ICM-42688-P"), "{:?}", t.lines);
    assert!(has(&t, Sort::Added, "IMU1_CS", "", "") && has(&t, Sort::Removed, "IMU_CS", "", ""), "{:?}", t.lines);
    assert!(t.not_checked.iter().any(|n| n.contains("wires")), "{:?}", t.not_checked);
    let same = told("fc.kicad_sch", &sheet("A", "B", "1k"), &format!("{} ", sheet("A", "B", "1k")));
    assert!(same.headline.starts_with("The same parts and net names"), "{}", same.headline);
    assert!(told("fc.kicad_sch", "(kicad_sch", "(kicad_sch (").refused.is_some());
}


#[test]
fn voltage_tells_a_change_to_a_part_without_a_number() {
    let sheet = |r: &str| format!(r#"(kicad_sch (symbol (property "Reference" "R?" (at 0 0)) (property "Value" "10k" (at 0 0))) (symbol (property "Reference" "R?" (at 0 0)) (property "Value" "{r}" (at 0 0))))"#);
    let t = told("fc.kicad_sch", &sheet("1k"), &sheet("2k2"));
    assert_eq!(t.refused, None);
    assert!(has(&t, Sort::Changed, "R?(2)", "1k", "2k2"), "{:?}", t.lines);
}

/// A parts list of semicolons with unquoted lists of parts, as a spreadsheet writes it where the comma is the decimal mark.
#[test]
fn voltage_tells_a_parts_list_of_semicolons_with_lists_of_parts() {
    let list = |r: &str| format!("Reference;Value;Footprint;Qty\nR1, R2, R3, R4, R5, R6;{r};0603;6\nC1, C2, C3, C4, C5, C6, C7;100nF;0402;7\n");
    let t = told("bom.csv", &list("10k"), &list("4k7"));
    assert_eq!(t.refused, None);
    assert!(has(&t, Sort::Changed, "R6", "10k", "4k7"), "{:?}", t.lines);
}
