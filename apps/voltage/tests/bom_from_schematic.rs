//! Field job 66: a BOM made from the schematic, with every sheet, and a sheet that is used twice counted twice.
//!
//! The made-up design below was counted by hand (the counts stand beside it). The real one is the Glasgow Interface Explorer
//! revC3 (0BSD) in `tests/data/real-kicad/glasgow-revC3/`, which we did not make. Its counts are held against KiCad's own
//! netlist of that schematic (`kicad-cli-10.0.8.net`, written by KiCad 10.0.8 and read here line by line, with no code of
//! Voltage), and against a separate Python count of the schematic files.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use voltage::bom_out::{make, Made};

/// A placed symbol of the root sheet, with its own reference for the root.
fn sym(lib: &str, reference: &str, value: &str, footprint: &str, more: &str) -> String {
    format!("  (symbol (lib_id \"{lib}\") (at 10 10 0) (unit 1) (in_bom yes) (on_board yes) (dnp no) (uuid \"u-{reference}\") (property \"Reference\" \"{reference}\" (at 0 0 0)) (property \"Value\" \"{value}\" (at 0 0 0)) (property \"Footprint\" \"{footprint}\" (at 0 0 0)) {more}\n    (instances (project \"demo\" (path \"/r-0000\" (reference \"{reference}\") (unit 1)))))\n")
}

const LIBS: &str = "  (lib_symbols (symbol \"power:GND\" (power) (property \"Reference\" \"#PWR\")) (symbol \"power:PWR_FLAG\" (power) (property \"Reference\" \"#FLG\")) (symbol \"Device:R\" (property \"Reference\" \"R\")) (symbol \"Device:C\" (property \"Reference\" \"C\")) (symbol \"Amp:LM358\" (property \"Reference\" \"U\")) (symbol \"Conn:J\" (property \"Reference\" \"J\")) (symbol \"Graphic:Logo\" (property \"Reference\" \"#LOGO\")))\n";

fn sheet_box(name: &str, id: &str, file: &str) -> String {
    format!("  (sheet (at 100 100) (size 20 20) (uuid \"{id}\") (property \"Sheetname\" \"{name}\" (at 0 0 0)) (property \"Sheetfile\" \"{file}\" (at 0 0 0)))\n")
}

/// The root of the made-up design. Counted by hand:
/// - R1, R2: 10k R_0402 Yageo RC0402-10K. R3: 10k R_0603, no maker. C1: 100n C_0402, Voltage 50V. U1: LM358 SOIC-8, drawn as
///   unit 1 and unit 2, one part. J1: no footprint. R4 is DNP, R5 is excluded from the BOM. #PWR01 and #FLG01 are power
///   symbols, #LOGO1 a logo. 12 symbols.
/// - The sheet chan.kicad_sch is used twice, as Chan_A and Chan_B. It holds a 10k R_0402 Yageo RC0402-10K (R10 and R20), a
///   100n C_0402 with Voltage 16V (C10 and C20) and a power symbol (#PWR02 and #PWR03). 3 symbols, 6 placed.
/// So: 18 symbols on 3 sheets. In the BOM: C1 C10 C20 (3), J1 (1), R1 R2 R10 R20 (4), R3 (1), U1 (1): 10 parts on 5 lines.
/// Left out: 4 power symbols, 1 logo, R4 (DNP), R5 (excluded).
fn root(extra: &str) -> String {
    let mut s = format!("(kicad_sch (version 20231120) (generator \"eeschema\") (uuid \"r-0000\")\n{LIBS}");
    s += &sym("Device:R", "R1", "10k", "R_0402", "(property \"Manufacturer\" \"Yageo\" (at 0 0 0)) (property \"MPN\" \"RC0402-10K\" (at 0 0 0))");
    s += &sym("Device:R", "R2", "10k", "R_0402", "(property \"Manufacturer\" \"Yageo\" (at 0 0 0)) (property \"MPN\" \"RC0402-10K\" (at 0 0 0))");
    s += &sym("Device:R", "R3", "10k", "R_0603", "");
    s += &sym("Device:C", "C1", "100n", "C_0402", "(property \"Voltage\" \"50V\" (at 0 0 0))");
    s += &sym("Amp:LM358", "U1", "LM358", "SOIC-8", "");
    s += &sym("Amp:LM358", "U1", "LM358", "SOIC-8", "").replace("(unit 1)", "(unit 2)");
    s += &sym("Conn:J", "J1", "Conn_01x02", "", "");
    s += &sym("Device:R", "R4", "1k", "R_0402", "").replace("(dnp no)", "(dnp yes)");
    s += &sym("Device:R", "R5", "1k", "R_0402", "").replace("(in_bom yes)", "(in_bom no)");
    s += &sym("power:GND", "#PWR01", "GND", "", "");
    s += &sym("power:PWR_FLAG", "#FLG01", "PWR_FLAG", "", "");
    s += &sym("Graphic:Logo", "#LOGO1", "Logo", "", "").replace("(in_bom yes)", "(in_bom no)");
    s += &sheet_box("Chan_A", "b-a", "chan.kicad_sch");
    s += &sheet_box("Chan_B", "b-b", "chan.kicad_sch");
    s + extra + ")\n"
}

/// A symbol of the sheet that is used twice: one reference for each use.
fn twice(lib: &str, a: &str, b: &str, value: &str, footprint: &str, more: &str) -> String {
    format!("  (symbol (lib_id \"{lib}\") (at 10 10 0) (unit 1) (in_bom yes) (on_board yes) (dnp no) (uuid \"c-{a}\") (property \"Reference\" \"{a}\" (at 0 0 0)) (property \"Value\" \"{value}\" (at 0 0 0)) (property \"Footprint\" \"{footprint}\" (at 0 0 0)) {more}\n    (instances (project \"demo\" (path \"/r-0000/b-a\" (reference \"{a}\") (unit 1)) (path \"/r-0000/b-b\" (reference \"{b}\") (unit 1)))))\n")
}

fn chan(extra: &str) -> String {
    let mut s = format!("(kicad_sch (version 20231120) (generator \"eeschema\") (uuid \"c-0000\")\n{LIBS}");
    s += &twice("Device:R", "R10", "R20", "10k", "R_0402", "(property \"Manufacturer\" \"Yageo\" (at 0 0 0)) (property \"MPN\" \"RC0402-10K\" (at 0 0 0))");
    s += &twice("Device:C", "C10", "C20", "100n", "C_0402", "(property \"Voltage\" \"16V\" (at 0 0 0))");
    s += &twice("power:GND", "#PWR02", "#PWR03", "GND", "", "");
    s + extra + ")\n"
}

fn made_with(root: &str, sheets: &[(&str, String)]) -> Made {
    let all: BTreeMap<String, String> = sheets.iter().map(|(n, t)| (n.to_string(), t.clone())).collect();
    make("demo.kicad_sch", root, &move |n: &str| all.get(n).cloned()).expect("the BOM is made")
}

fn demo() -> Made {
    made_with(&root(""), &[("chan.kicad_sch", chan(""))])
}

fn line_of<'a>(m: &'a Made, reference: &str) -> &'a voltage::bom_out::Line {
    m.lines.iter().find(|l| l.references.iter().any(|r| r == reference)).unwrap_or_else(|| panic!("no line holds {reference}: {:#?}", m.lines))
}

/// The counts of the hand count above.
#[test]
fn the_made_up_design_gives_the_hand_counted_bom() {
    let m = demo();
    println!("{}", m.text());
    assert_eq!(m.sheets, ["/", "/Chan_A/", "/Chan_B/"]);
    assert_eq!(m.symbols, 18, "symbols over all uses of all sheets");
    assert_eq!(m.parts(), 10, "parts in the BOM");
    assert_eq!(m.lines.len(), 5, "lines");
    let lines: Vec<(usize, String, &str, &str, &str, &str)> = m.lines.iter().map(|l| (l.quantity(), l.references.join(" "), l.value.as_str(), l.footprint.as_str(), l.manufacturer.as_str(), l.part_number.as_str())).collect();
    assert_eq!(lines, [
        (3, "C1 C10 C20".to_string(), "100n", "C_0402", "", ""),
        (1, "J1".to_string(), "Conn_01x02", "", "", ""),
        (4, "R1 R2 R10 R20".to_string(), "10k", "R_0402", "Yageo", "RC0402-10K"),
        (1, "R3".to_string(), "10k", "R_0603", "", ""),
        (1, "U1".to_string(), "LM358", "SOIC-8", "", ""),
    ]);
    let power: BTreeSet<&str> = m.power.iter().map(String::as_str).collect();
    assert_eq!(power, BTreeSet::from(["#PWR01", "#FLG01", "#PWR02", "#PWR03"]));
    assert_eq!(m.aids, ["#LOGO1"]);
    assert_eq!(m.dnp, ["R4"]);
    assert_eq!(m.excluded, ["R5"]);
    assert!(m.wrong.is_empty(), "{:?}", m.wrong);
    // J1 has no footprint: it is in the BOM, and the BOM is not called whole.
    assert_eq!(m.not_checked.len(), 2, "{:?}", m.not_checked);
    assert!(m.not_checked.iter().any(|n| n.starts_with("No footprint: J1")), "{:?}", m.not_checked);
    assert_eq!(m.exit_code(), 5);
    // C1 says 50V and the sheet's capacitors 16V: one line by value and footprint, the file does not say it, so not checked.
    assert!(m.not_checked.iter().any(|n| n.contains("field Voltage") && n.contains("C1 50V") && n.contains("C10 16V")), "{:?}", m.not_checked);
    assert!(!m.incomplete);
}

#[test]
fn the_csv_and_the_text_are_as_written_by_hand() {
    let m = demo();
    assert_eq!(m.csv(), "Qty,References,Value,Footprint,Manufacturer,MPN\n3,\"C1,C10,C20\",100n,C_0402,,\n1,J1,Conn_01x02,,,\n4,\"R1,R2,R10,R20\",10k,R_0402,Yageo,RC0402-10K\n1,R3,10k,R_0603,,\n1,U1,LM358,SOIC-8,,\n");
    let t = m.text();
    assert!(t.starts_with("demo.kicad_sch: 10 parts on 5 lines, from 18 symbols on 3 sheets.\nQty\tReferences\tValue\tFootprint\tManufacturer\tMPN\n"), "{t}");
    assert!(t.contains("\n4\tR1, R2, R10, R20\t10k\tR_0402\tYageo\tRC0402-10K\n"), "{t}");
    assert!(t.contains("Left out: 4 power symbols, which are no parts (#FLG, #PWR).\n"), "{t}");
    assert!(t.contains("Left out: 1 part marked do not fit (DNP): R4.\n") && t.contains("Left out: 1 part marked to be left out of the BOM: R5.\n"), "{t}");
    assert!(t.contains("[not checked] No footprint: J1."), "{t}");
}

/// The BOM is in the form that Voltage's own BOM reader and BOM compare read: read back, it is itself, and a planted
/// change in another BOM is found.
#[test]
fn the_bom_is_read_and_compared_by_voltages_own_bom_reader() {
    let m = demo();
    let back = voltage::bom::read(&voltage::csv::read_text(&m.csv())).expect("Voltage reads its own BOM");
    assert_eq!(back.lines.len(), 5);
    assert_eq!(back.lines[2].designators, ["R1", "R2", "R10", "R20"]);
    assert_eq!(back.lines[2].quantity, 4.0);
    assert_eq!(back.lines[2].part_number, "RC0402-10K");
    let same = voltage::bom::compare(&back, &back, None).unwrap();
    assert!(!same.has_differences());
    // By hand: R2 is 4k7 there, R20 is missing there, and R99 is only there.
    let theirs = voltage::bom::read(&voltage::csv::read_text("Reference,Value,Footprint,MPN\n\"C1,C10,C20\",100n,C_0402,\nJ1,Conn_01x02,,\n\"R1,R10\",10k,R_0402,RC0402-10K\nR2,4k7,R_0402,RC0402-10K\nR3,10k,R_0603,\nU1,LM358,SOIC-8,\nR99,1k,R_0402,\n")).unwrap();
    let d = voltage::bom::compare(&back, &theirs, None).unwrap();
    assert_eq!(d.changes.iter().map(|c| (c.key.as_str(), c.kind.column(), c.a.as_str(), c.b.as_str())).collect::<Vec<_>>(), [("R2", "value", "10k", "4k7")]);
    assert_eq!(d.removed.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["R20"]);
    assert_eq!(d.added.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["R99"]);
}

#[test]
fn the_csv_file_is_written_and_read_back_and_not_replaced() {
    let dir = std::env::temp_dir().join(format!("voltage-bom-out-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("bom.csv");
    _ = std::fs::remove_file(&f);
    let m = demo();
    m.write(&f, false).expect("written");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), m.csv());
    let e = m.write(&f, false).unwrap_err();
    assert!(e.contains("there already"), "{e}");
    m.write(&f, true).expect("replaced with --force");
    std::fs::remove_dir_all(&dir).ok();
}

// ---------- harsh inputs

#[test]
fn a_cut_root_file_is_refused() {
    let r = root("");
    let e = make("demo.kicad_sch", &r[..r.len() / 2], &|_: &str| None).unwrap_err();
    assert!(e.contains("demo.kicad_sch was not read"), "{e}");
    let e = make("board.kicad_pcb", "(kicad_pcb (version 20240108))", &|_: &str| None).unwrap_err();
    assert!(e.contains("not a KiCad schematic"), "{e}");
    assert!(make("x.kicad_sch", "", &|_: &str| None).is_err());
    assert!(make("x.kicad_sch", "EESchema Schematic File Version 4", &|_: &str| None).is_err());
}

/// A sheet below that is cut, or missing: the BOM of the rest is made, it says which sheet was not read, it is never called
/// whole, and it is not written as a file.
#[test]
fn a_cut_or_missing_sheet_is_said_and_nothing_is_written() {
    let c = chan("");
    for (why, sheets) in [("ends before", vec![("chan.kicad_sch", c[..c.len() - 2].to_string())]), ("is not there", vec![])] {
        let m = made_with(&root(""), &sheets);
        println!("{}", m.text());
        assert_eq!(m.sheets, ["/"], "{why}");
        // Only the root's: C1, J1, R1, R2, R3, U1.
        assert_eq!(m.parts(), 6, "{why}");
        for name in ["/Chan_A/", "/Chan_B/"] {
            assert!(m.not_checked.iter().any(|n| n.contains(&format!("The sheet {name} (chan.kicad_sch) was not read")) && n.contains(why)), "{why}: {:?}", m.not_checked);
        }
        assert!(m.incomplete);
        assert_eq!(m.exit_code(), 5);
        let e = m.write(&std::env::temp_dir().join("voltage-bom-never.csv"), true).unwrap_err();
        assert!(e.contains("Nothing was written") && e.contains("a sheet was not read"), "{e}");
        assert!(!std::env::temp_dir().join("voltage-bom-never.csv").exists());
    }
}

/// A sheet that holds itself, and a root that holds itself: followed once, said, and the counts stay those of the design.
#[test]
fn a_sheet_that_includes_itself_is_followed_once_and_said() {
    let m = made_with(&root(""), &[("chan.kicad_sch", chan(&sheet_box("Again", "b-self", "chan.kicad_sch")))]);
    assert_eq!(m.sheets, ["/", "/Chan_A/", "/Chan_B/"]);
    assert_eq!(m.parts(), 10);
    assert_eq!(m.not_checked.iter().filter(|n| n.contains("uses chan.kicad_sch, which is already above it")).count(), 2, "{:?}", m.not_checked);
    assert!(m.not_checked.iter().any(|n| n.contains("/Chan_A/Again/") && n.contains("demo.kicad_sch > chan.kicad_sch")), "{:?}", m.not_checked);
    assert_eq!(m.exit_code(), 5);
    let m = made_with(&root(&sheet_box("Me", "b-me", "demo.kicad_sch")), &[("chan.kicad_sch", chan(""))]);
    assert_eq!(m.parts(), 10);
    assert!(m.not_checked.iter().any(|n| n.contains("The sheet /Me/ uses demo.kicad_sch")), "{:?}", m.not_checked);
}

#[test]
fn a_symbol_with_no_value_is_in_the_bom_and_not_checked() {
    let m = made_with(&root(&sym("Device:R", "R7", "", "R_0402", "")), &[("chan.kicad_sch", chan(""))]);
    assert_eq!(m.parts(), 11);
    assert_eq!(line_of(&m, "R7").value, "");
    assert!(m.not_checked.iter().any(|n| n.starts_with("No value: R7")), "{:?}", m.not_checked);
    assert!(m.text().contains("\n1\tR7\t\tR_0402\t\t\n"), "{}", m.text());
}

/// Ten thousand symbols on one sheet: R1 to R10000, ten values in turn. By hand: 10 lines of 1000.
#[test]
fn ten_thousand_symbols_are_counted() {
    let values = ["1k", "2k2", "4k7", "10k", "22k", "47k", "100k", "220k", "470k", "1M"];
    let mut s = format!("(kicad_sch (version 20231120) (uuid \"r-0000\")\n{LIBS}");
    for i in 1..=10_000 {
        s += &sym("Device:R", &format!("R{i}"), values[i % 10], "R_0402", "");
    }
    s += ")\n";
    let started = std::time::Instant::now();
    let m = make("big.kicad_sch", &s, &|_: &str| None).unwrap();
    let took = started.elapsed();
    println!("10000 symbols ({} kB) in {took:?}", s.len() / 1000);
    assert_eq!((m.symbols, m.parts(), m.lines.len()), (10_000, 10_000, 10));
    assert!(m.lines.iter().all(|l| l.quantity() == 1000));
    assert_eq!(line_of(&m, "R10000").value, "1k");
    assert!(m.not_checked.is_empty() && m.wrong.is_empty(), "{:?} {:?}", m.not_checked, m.wrong);
    assert!(took.as_secs() < 60, "{took:?}");
    let back = voltage::bom::read(&voltage::csv::read_text(&m.csv())).unwrap();
    assert_eq!(back.lines.iter().map(|l| l.designators.len()).sum::<usize>(), 10_000);
}

#[test]
fn an_empty_schematic_gives_no_pass() {
    let m = make("empty.kicad_sch", "(kicad_sch (version 20231120) (uuid \"e\"))", &|_: &str| None).unwrap();
    assert_eq!((m.parts(), m.lines.len()), (0, 0));
    assert!(m.not_checked.iter().any(|n| n.contains("no part")), "{:?}", m.not_checked);
    assert_eq!(m.exit_code(), 5);
}

/// Planted mistakes that must be caught: two parts with one reference, and a sheet used twice whose parts have no
/// reference for each use.
#[test]
fn two_parts_with_one_reference_are_wrong_and_not_written() {
    let m = made_with(&root(&sym("Device:R", "R1", "4k7", "R_0402", "")), &[("chan.kicad_sch", chan(""))]);
    assert!(m.wrong.iter().any(|w| w.starts_with("R1 is 2 parts") && w.contains("10k on /") && w.contains("4k7 on /")), "{:?}", m.wrong);
    assert_eq!(m.exit_code(), 3);
    assert_eq!(m.parts(), 11, "both are counted");
    assert!(m.write(&std::env::temp_dir().join("voltage-bom-never-2.csv"), true).unwrap_err().contains("two parts have one reference"));
    // The sheet used twice, without the references of each use: R10 twice, C10 twice.
    let bare = chan("").replace("(path \"/r-0000/b-a\" (reference \"R10\") (unit 1)) (path \"/r-0000/b-b\" (reference \"R20\") (unit 1))", "").replace("(path \"/r-0000/b-a\" (reference \"C10\") (unit 1)) (path \"/r-0000/b-b\" (reference \"C20\") (unit 1))", "");
    let m = made_with(&root(""), &[("chan.kicad_sch", bare)]);
    assert!(m.wrong.iter().any(|w| w.starts_with("R10 is 2 parts") && w.contains("/Chan_A/ and /Chan_B/")), "{:?}", m.wrong);
    assert!(m.wrong.iter().any(|w| w.starts_with("C10 is 2 parts")), "{:?}", m.wrong);
    assert_eq!(m.parts(), 10, "each use is still a part");
}

/// A reference with a comma would come back as two parts from a BOM file: refused. A value that a spreadsheet would run as
/// a formula is marked in the file and nowhere else.
#[test]
fn hostile_references_and_values_do_not_pass_into_the_file() {
    let m = make("h.kicad_sch", &format!("(kicad_sch (version 20231120) (uuid \"r-0000\")\n{LIBS}{})", sym("Device:R", "R1, R2", "10k", "R_0402", "")), &|_: &str| None).unwrap();
    let e = m.write(&std::env::temp_dir().join("voltage-bom-never-3.csv"), true).unwrap_err();
    assert!(e.contains("Nothing was written") && e.contains("R1, R2"), "{e}");
    let m = make("h.kicad_sch", &format!("(kicad_sch (version 20231120) (uuid \"r-0000\")\n{LIBS}{})", sym("Device:R", "R1", "=HYPERLINK(\\\"x\\\")", "R_0402", "")), &|_: &str| None).unwrap();
    assert_eq!(m.lines[0].value, "=HYPERLINK(\"x\")");
    assert!(m.csv().contains("\n1,R1,\"'=HYPERLINK(\"\"x\"\")\",R_0402,,\n"), "{}", m.csv());
    m.read_back(&voltage::csv::read_text(&m.csv()), true).expect("the marked file reads back");
}

#[test]
fn units_with_other_footprints_and_one_value_written_two_ways_are_said() {
    let extra = sym("Amp:LM358", "U2", "LM358", "SOIC-8", "") + &sym("Amp:LM358", "U2", "LM358", "TSSOP-8", "").replace("(unit 1)", "(unit 2)") + &sym("Device:C", "C2", "100nF", "C_0402", "") + &sym("Device:C", "C3", "0.1uF", "C_0402", "");
    let m = made_with(&root(&extra), &[("chan.kicad_sch", chan(""))]);
    // U2 is one part of two units, on the line of U1: both are LM358 SOIC-8, as the first unit of U2 says.
    assert_eq!(line_of(&m, "U2").references, ["U1", "U2"]);
    assert!(m.not_checked.iter().any(|n| n.contains("different footprints") && n.contains("U2 (SOIC-8 and TSSOP-8)")), "{:?}", m.not_checked);
    assert!(m.notes.iter().any(|n| n.contains("are the same value written two ways") && n.contains("C2") && n.contains("C3")), "{:?}", m.notes);
}

// ---------- the real project

fn glasgow() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/real-kicad/glasgow-revC3")
}

/// KiCad's own netlist of the schematic: each component with its value, footprint, Mfg, MPN and whether a field DNP marks
/// it. Read line by line, with no code of Voltage.
fn kicad_parts() -> BTreeMap<String, (String, String, String, String, bool)> {
    let text = std::fs::read_to_string(glasgow().join("kicad-cli-10.0.8.net")).unwrap();
    let quoted = |l: &str| l.split_once('"').and_then(|x| x.1.rsplit_once('"')).map(|x| x.0.replace("\\\"", "\"")).unwrap_or_default();
    let mut all = BTreeMap::new();
    let mut part: Option<(String, (String, String, String, String, bool))> = None;
    let from = text.find("(components").unwrap();
    let to = ["(libparts", "(libraries", "(nets"].iter().filter_map(|k| text[from..].find(k)).min().map_or(text.len(), |e| from + e);
    let comps = &text[from..to];
    for l in comps.lines().map(str::trim) {
        if l == "(comp" {
            if let Some((r, p)) = part.take() {
                all.insert(r, p);
            }
            part = Some(Default::default());
            continue;
        }
        let Some((r, p)) = part.as_mut() else { continue };
        if l.starts_with("(ref ") {
            *r = quoted(l);
        } else if l.starts_with("(value ") && p.0.is_empty() {
            // The first value is the part's. A property later has a value of its own.
            p.0 = quoted(l);
        } else if l.starts_with("(footprint ") {
            p.1 = quoted(l);
        } else if let Some(f) = l.strip_prefix("(name \"Mfg\") ") {
            p.2 = quoted(f);
        } else if let Some(f) = l.strip_prefix("(name \"MPN\") ") {
            p.3 = quoted(f);
        } else if l.starts_with("(name \"DNP\") \"") {
            p.4 = true;
        }
    }
    if let Some((r, p)) = part {
        all.insert(r, p);
    }
    all
}

/// The Glasgow revC3 schematic, which we did not make: io_buffer.kicad_sch is used twice, so its parts are twice in the BOM.
/// Counted apart from Voltage, two ways:
/// - KiCad's own netlist of it: 257 components; 12 have a field DNP; the other 245 fall into 66 groups of value, footprint,
///   Mfg and MPN, the largest 73 of u1 C_0402 Taiyo Yuden TMK105BJ104KV-F.
/// - A Python count of the three .kicad_sch files (our script, not KiCad): 4 sheet uses, 474 placed symbols, 213 with a #
///   reference of which 211 are power symbols in their library, 257 references, U30 drawn as 5 units on two sheets, 12 DNP by
///   field, 245 parts on 66 lines.
#[test]
fn the_real_glasgow_bom_has_the_counts_of_kicads_own_netlist() {
    let m = voltage::bom_out::file(&glasgow()).expect("the real project gives a BOM");
    println!("{}", m.text());
    assert_eq!(m.sheets, ["/", "/IO_Banks/", "/IO_Banks/IO_Buffer_A/", "/IO_Banks/IO_Buffer_B/"]);
    assert_eq!(m.symbols, 474, "placed symbols over all uses");
    assert_eq!(m.power.len(), 211, "power symbols");
    assert_eq!(m.aids.len(), 2, "{:?}", m.aids);
    assert!(m.wrong.is_empty(), "{:?}", m.wrong);
    assert!(m.not_checked.is_empty(), "{:?}", m.not_checked);
    assert_eq!(m.exit_code(), 0);
    let kicad = kicad_parts();
    assert_eq!(kicad.len(), 257, "components in KiCad's netlist");
    let dnp: Vec<&String> = kicad.iter().filter(|(_, p)| p.4).map(|(r, _)| r).collect();
    assert_eq!(dnp.len(), 12);
    let mut ours = m.dnp.clone();
    ours.sort();
    assert_eq!(ours.iter().collect::<Vec<_>>(), dnp, "DNP");
    assert!(m.excluded.is_empty());
    // KiCad's components, grouped as a BOM is: the same lines with the same references.
    let mut theirs: BTreeMap<(String, String, String, String), BTreeSet<String>> = BTreeMap::new();
    for (r, p) in kicad.iter().filter(|(_, p)| !p.4) {
        theirs.entry((p.0.clone(), p.1.clone(), p.2.clone(), p.3.clone())).or_default().insert(r.clone());
    }
    assert_eq!(theirs.len(), 66, "groups of KiCad's netlist");
    let ours: BTreeMap<(String, String, String, String), BTreeSet<String>> = m.lines.iter().map(|l| ((l.value.clone(), l.footprint.clone(), l.manufacturer.clone(), l.part_number.clone()), l.references.iter().cloned().collect())).collect();
    assert_eq!(ours, theirs);
    assert_eq!((m.parts(), m.lines.len()), (245, 66));
    let big = m.lines.iter().max_by_key(|l| l.quantity()).unwrap();
    assert_eq!((big.quantity(), big.value.as_str(), big.manufacturer.as_str(), big.part_number.as_str()), (73, "u1", "Taiyo Yuden", "TMK105BJ104KV-F"));
    assert_eq!(m.lines.iter().filter(|l| l.references.iter().any(|r| r == "U30")).map(Line::quantity).collect::<Vec<_>>(), [1], "U30 is one part of 5 units");
    // A part of the sheet used twice is there with each of its references, once.
    let all: Vec<&String> = m.lines.iter().flat_map(|l| &l.references).collect();
    assert_eq!(all.len(), all.iter().collect::<BTreeSet<_>>().len());
    // Its CSV reads back through Voltage's own reader as 245 parts.
    let back = voltage::bom::read(&voltage::csv::read_text(&m.csv())).unwrap();
    assert_eq!(back.lines.iter().map(|l| l.quantity).sum::<f64>(), 245.0);
}

use voltage::bom_out::Line;

// ---------- the command line

fn voltage(args: &[&str], at: &Path) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(at).output().unwrap();
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

#[test]
fn the_command_line_makes_writes_and_compares_the_real_bom() {
    let dir = std::env::temp_dir().join(format!("voltage-bom-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let real = glasgow();
    let (code, out) = voltage(&["bom", real.to_str().unwrap()], &dir);
    assert_eq!(code, 0, "{out}");
    assert!(out.starts_with("glasgow.kicad_sch: 245 parts on 66 lines, from 474 symbols on 4 sheets.\n"), "{out}");
    assert!(out.contains("Left out: 12 parts marked do not fit (DNP): "), "{out}");
    let (code, out) = voltage(&["bom", real.join("glasgow.kicad_sch").to_str().unwrap(), "--to", "glasgow-bom.csv"], &dir);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("Written: glasgow-bom.csv. Read back from the file: 66 lines with 245 parts"), "{out}");
    // The written file, compared by the BOM compare with itself, and with a copy where one value is changed by hand.
    // The same, the Manufacturer column too.
    let (code, out) = voltage(&["compare", "glasgow-bom.csv", "glasgow-bom.csv", "--bom", "--text"], &dir);
    assert!(out.starts_with("same\n") && !out.contains("not compared"), "{out}");
    assert_eq!(code, 0, "{out}");
    // And held against the schematic it came from.
    let (code, out) = voltage(&["bom", real.to_str().unwrap(), "--compare", "glasgow-bom.csv"], &dir);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("0 added, 0 removed, 0 changed."), "{out}");
    let text = std::fs::read_to_string(dir.join("glasgow-bom.csv")).unwrap();
    // A maker changed by hand is found.
    let maker = text.replacen("Taiyo Yuden", "Murata", 1);
    assert_ne!(maker, text);
    std::fs::write(dir.join("maker.csv"), maker).unwrap();
    let (code, out) = voltage(&["bom", real.to_str().unwrap(), "--compare", "maker.csv"], &dir);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("manufacturer: Taiyo Yuden in the schematic, Murata in maker.csv"), "{out}");
    let planted = text.replacen(",2k2,", ",2k0,", 1);
    assert_ne!(planted, text);
    std::fs::write(dir.join("planted.csv"), planted).unwrap();
    let (code, out) = voltage(&["bom", real.to_str().unwrap(), "--compare", "planted.csv"], &dir);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("value: 2k2 in the schematic, 2k0 in planted.csv"), "{out}");
    let (code, out) = voltage(&["bom", real.to_str().unwrap(), "--json"], &dir);
    let j: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
    assert_eq!((code, j["parts"].as_u64(), j["lines"].as_array().map(Vec::len)), (0, Some(245), Some(66)));
    // Refused: no such file, a cut file.
    let (code, out) = voltage(&["bom", "nothing.kicad_sch"], &dir);
    assert_eq!(code, 2, "{out}");
    std::fs::write(dir.join("cut.kicad_sch"), &root("")[..300]).unwrap();
    let (code, out) = voltage(&["bom", "cut.kicad_sch"], &dir);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("was not read"), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

// ---------- after the review

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("voltage-bom-{name}-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn prop(name: &str, value: &str) -> String {
    format!("(property \"{name}\" \"{value}\" (at 0 0 0)) ")
}

/// A root sheet of these symbols only.
fn flat(symbols: &str) -> String {
    format!("(kicad_sch (version 20231120) (uuid \"r-0000\")\n{LIBS}{symbols})\n")
}

fn lone(text: &str) -> Made {
    make("t.kicad_sch", text, &|_: &str| None).expect("the BOM is made")
}

/// A schematic held against its own BOM has no difference, also for values that the CSV file marks so that a spreadsheet
/// does not run them. A change in the other file is still found.
#[test]
fn a_bom_compared_with_the_schematic_it_came_from_has_no_difference() {
    let dir = scratch("own");
    let mut s = String::new();
    for (r, v) in [("TP1", "+3V3"), ("TP2", "=2V5"), ("TP3", "-5V"), ("TP4", "@home")] {
        s += &sym("Conn:J", r, v, "TestPoint", "");
    }
    s += &sym("Device:R", "R1", "10k", "R_0402", &(prop("Manufacturer", "Yageo") + &prop("MPN", "RC0402-10K")));
    std::fs::write(dir.join("t.kicad_sch"), flat(&s)).unwrap();
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--to", "a.csv"], &dir);
    assert_eq!(code, 0, "{out}");
    let text = std::fs::read_to_string(dir.join("a.csv")).unwrap();
    assert!(text.contains(",'+3V3,") && text.contains(",'=2V5,"), "{text}");
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--compare", "a.csv"], &dir);
    assert!(out.contains("0 added, 0 removed, 0 changed."), "{out}");
    assert_eq!(code, 0, "{out}");
    let (code, out) = voltage(&["compare", "a.csv", "a.csv", "--bom", "--text"], &dir);
    assert_eq!(code, 0, "{out}");
    std::fs::write(dir.join("planted.csv"), text.replace("'+3V3", "'+5V0")).unwrap();
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--compare", "planted.csv"], &dir);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("TP1 value: +3V3 in the schematic, +5V0 in planted.csv"), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Parts with another LCSC number, or another part number in any field that Voltage knows, are other parts: other lines,
/// with the number in the CSV. By hand: C1 and C2 have one MPN and another "Part Number" each; R2 and R3 name the same
/// LCSC number under the two field names, R1 another one.
#[test]
fn parts_with_other_supplier_or_part_numbers_are_on_other_lines_with_the_number_in_the_file() {
    let dir = scratch("lcsc");
    let s = sym("Device:R", "R1", "1k", "R_0402", &prop("LCSC", "C11702"))
        + &sym("Device:R", "R2", "1k", "R_0402", &prop("LCSC", "C25104"))
        + &sym("Device:R", "R3", "1k", "R_0402", &prop("LCSC Part", "C25104"))
        + &sym("Device:C", "C1", "100n", "C_0402", &(prop("MPN", "X") + &prop("Part Number", "A")))
        + &sym("Device:C", "C2", "100n", "C_0402", &(prop("MPN", "X") + &prop("Part Number", "B")));
    let m = lone(&flat(&s));
    assert_eq!(m.csv(), "Qty,References,Value,Footprint,Manufacturer,MPN,LCSC,Other part numbers\n1,C1,100n,C_0402,,X,,A\n1,C2,100n,C_0402,,X,,B\n1,R1,1k,R_0402,,,C11702,\n2,\"R2,R3\",1k,R_0402,,,C25104,\n");
    assert!(m.text().contains("\nQty\tReferences\tValue\tFootprint\tManufacturer\tMPN\tLCSC\tOther part numbers\n"), "{}", m.text());
    assert_eq!(m.exit_code(), 0, "{:?}", m.not_checked);
    std::fs::write(dir.join("t.kicad_sch"), flat(&s)).unwrap();
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--to", "a.csv"], &dir);
    assert_eq!(code, 0, "{out}");
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--compare", "a.csv"], &dir);
    assert_eq!(code, 0, "{out}");
    let text = std::fs::read_to_string(dir.join("a.csv")).unwrap();
    std::fs::write(dir.join("planted.csv"), text.replace("C11702", "C99999")).unwrap();
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--compare", "planted.csv"], &dir);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("R1 lcsc: C11702 in the schematic, C99999 in planted.csv"), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Parts of one line that differ in a field the file does not carry are never a silent pass.
#[test]
fn a_field_that_differs_inside_a_line_is_not_checked() {
    let s = sym("Device:R", "R1", "1k", "R_0402", &prop("Tolerance", "1%"))
        + &sym("Device:R", "R2", "1k", "R_0402", &prop("Tolerance", "5%"))
        + &sym("Device:C", "C1", "1u", "C_0402", &prop("Datasheet", "https://a.example/x.pdf"))
        + &sym("Device:C", "C2", "1u", "C_0402", &prop("Datasheet", "https://a.example/y.pdf"))
        + &sym("Device:C", "C3", "2u", "C_0402", &prop("Datasheet", "~"))
        + &sym("Device:C", "C4", "2u", "C_0402", &prop("Datasheet", "https://a.example/z.pdf"));
    let m = lone(&flat(&s));
    assert_eq!(m.lines.len(), 3);
    assert_eq!(m.exit_code(), 5, "{:?}", m.notes);
    assert!(m.not_checked.iter().any(|n| n.contains("field Tolerance") && n.contains("R1 1%") && n.contains("R2 5%")), "{:?}", m.not_checked);
    assert!(m.not_checked.iter().any(|n| n.contains("field Datasheet") && n.contains("C1 ") && n.contains("C2 ")), "{:?}", m.not_checked);
    assert!(!m.not_checked.iter().any(|n| n.contains("C3")), "a datasheet that one part does not name is no difference: {:?}", m.not_checked);
}

/// Something wrong stays exit code 3, whatever else could not be done.
#[test]
fn something_wrong_is_exit_code_3_also_beside_not_checked() {
    let dir = scratch("codes");
    let two = flat(&(sym("Device:R", "R1", "1k", "R_0402", "") + &sym("Device:R", "R1", "2k", "R_0402", "")));
    std::fs::write(dir.join("two.kicad_sch"), two).unwrap();
    let (code, out) = voltage(&["bom", "two.kicad_sch"], &dir);
    assert_eq!(code, 3, "{out}");
    let (code, out) = voltage(&["bom", "two.kicad_sch", "--to", "two.csv"], &dir);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("Nothing was written") && !dir.join("two.csv").exists(), "{out}");
    let bare = flat(&(sym("Device:R", "R1", "1k", "", "") + &sym("Device:R", "R2", "2k", "R_0402", "")));
    std::fs::write(dir.join("bare.kicad_sch"), bare).unwrap();
    let (code, out) = voltage(&["bom", "bare.kicad_sch", "--to", "bare.csv"], &dir);
    assert_eq!(code, 5, "{out}");
    let text = std::fs::read_to_string(dir.join("bare.csv")).unwrap();
    std::fs::write(dir.join("planted.csv"), text.replace(",2k,", ",3k,")).unwrap();
    let (code, out) = voltage(&["bom", "bare.kicad_sch", "--compare", "planted.csv"], &dir);
    assert!(out.contains("R2 value: 2k in the schematic, 3k in planted.csv"), "{out}");
    assert_eq!(code, 3, "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A sheet below, opened as if it were the first one, would give the parts of one use of it. It is refused. A first sheet
/// saved under a new number is still the first one, and its sheet used twice still counts twice.
#[test]
fn a_sheet_of_a_design_is_not_taken_for_its_first_sheet() {
    for text in [chan(""), chan(&sheet_box("Deeper", "b-x", "gone.kicad_sch"))] {
        let e = make("chan.kicad_sch", &text, &|_: &str| None).map(|m| m.text()).unwrap_err();
        assert!(e.contains("not the first sheet"), "{e}");
    }
    for below in ["io_buffer.kicad_sch", "io_banks.kicad_sch"] {
        let e = voltage::bom_out::file(&glasgow().join(below)).map(|m| m.text()).unwrap_err();
        assert!(e.contains(below) && e.contains("not the first sheet"), "{e}");
    }
    // KiCad 6 keeps the references in the first sheet only.
    let six = "(kicad_sch (version 20211123) (uuid \"c\") (symbol (lib_id \"Device:R\") (uuid \"a\") (property \"Reference\" \"R1\") (property \"Value\" \"1k\") (property \"Footprint\" \"R_0402\")))";
    let e = make("old.kicad_sch", six, &|_: &str| None).map(|m| m.text()).unwrap_err();
    assert!(e.contains("not the first sheet"), "{e}");
    let renamed = root("").replacen("(uuid \"r-0000\")", "(uuid \"n-1111\")", 1);
    let m = made_with(&renamed, &[("chan.kicad_sch", chan(""))]);
    assert_eq!((m.parts(), m.sheets.len()), (10, 3), "{:?} {:?}", m.wrong, m.not_checked);
    assert_eq!(line_of(&m, "R20").references, ["R1", "R2", "R10", "R20"]);
}

/// KiCad 9 marks a whole sheet as do not fit, or as left out of the BOM. All its parts are.
#[test]
fn a_sheet_marked_do_not_fit_or_not_in_the_bom_leaves_its_parts_out() {
    let r = root("").replace("(uuid \"b-a\")", "(uuid \"b-a\") (in_bom no)").replace("(uuid \"b-b\")", "(uuid \"b-b\") (dnp yes)");
    let m = made_with(&r, &[("chan.kicad_sch", chan(""))]);
    assert_eq!(m.parts(), 6, "{}", m.text());
    assert_eq!(m.dnp, ["C20", "R4", "R20"]);
    assert_eq!(m.excluded, ["C10", "R5", "R10"]);
}

/// A design that is not annotated is not written: a chip of several units would be counted as several, and no BOM compare
/// can tell R? from R?.
#[test]
fn a_design_that_is_not_annotated_is_said_and_not_written() {
    let dir = scratch("annotate");
    let s = sym("Device:R", "R?", "1k", "R_0402", "") + &sym("Device:R", "R?", "1k", "R_0402", "") + &sym("Amp:LM358", "U?", "LM358", "SOIC-8", "") + &sym("Amp:LM358", "U?", "LM358", "SOIC-8", "").replace("(unit 1)", "(unit 2)");
    let m = lone(&flat(&s));
    assert_eq!(m.exit_code(), 5);
    assert!(m.not_checked.iter().any(|n| n.contains("No reference yet") && n.contains("several units")), "{:?}", m.not_checked);
    let e = m.write(&dir.join("x.csv"), true).map(|()| "written").unwrap_err();
    assert!(e.contains("Nothing was written") && e.contains("no reference yet"), "{e}");
    assert!(!dir.join("x.csv").exists());
    std::fs::write(dir.join("t.kicad_sch"), flat(&s)).unwrap();
    std::fs::write(dir.join("other.csv"), "Reference,Value\nR1,1k\n").unwrap();
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--compare", "other.csv"], &dir);
    assert_eq!(code, 5, "{out}");
    assert!(out.contains("Not compared"), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

/// One closing bracket too many ends the file early. What stands after it must not be dropped without a word.
#[test]
fn text_after_the_last_bracket_is_not_dropped_without_a_word() {
    let cut = |s: String| {
        let t = s.replacen("  (symbol (lib_id \"Device:C\")", ")\n  (symbol (lib_id \"Device:C\")", 1);
        assert_ne!(t, s);
        t
    };
    let e = make("demo.kicad_sch", &cut(root("")), &|_: &str| None).map(|m| m.text()).unwrap_err();
    assert!(e.contains("demo.kicad_sch was not read") && e.contains("after the last bracket"), "{e}");
    let m = made_with(&root(""), &[("chan.kicad_sch", cut(chan("")))]);
    assert!(m.incomplete, "{}", m.text());
    assert!(m.not_checked.iter().any(|n| n.contains("/Chan_A/") && n.contains("after the last bracket")), "{:?}", m.not_checked);
}

/// A sheet that holds itself by another spelling of its file name is followed once.
#[test]
fn a_sheet_that_holds_itself_by_another_spelling_is_followed_once() {
    for other in ["./chan.kicad_sch", "sub/../chan.kicad_sch"] {
        let m = made_with(&root(""), &[("chan.kicad_sch", chan(&sheet_box("Again", "b-self", other)))]);
        assert_eq!(m.sheets, ["/", "/Chan_A/", "/Chan_B/"], "{other}");
        assert_eq!(m.not_checked.iter().filter(|n| n.contains("which is already above it")).count(), 2, "{other}: {:?}", m.not_checked);
    }
    let m = made_with(&root(&sheet_box("Me", "b-me", "./demo.kicad_sch")), &[("chan.kicad_sch", chan(""))]);
    assert!(m.not_checked.iter().any(|n| n.contains("The sheet /Me/ uses demo.kicad_sch, which is already above it")), "{:?}", m.not_checked);
}

/// What was written is said even when the other BOM cannot be read, and JSON says why nothing was written.
#[test]
fn a_compare_that_cannot_run_does_not_hide_what_was_written() {
    let dir = scratch("said");
    std::fs::write(dir.join("t.kicad_sch"), flat(&sym("Device:R", "R1", "1k", "R_0402", ""))).unwrap();
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--to", "new.csv", "--compare", "nothere.csv"], &dir);
    assert!(out.contains("Written: new.csv") && out.contains("nothere.csv"), "{out}");
    assert_eq!(code, 2, "{out}");
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--to", "new.csv", "--json"], &dir);
    assert_eq!(code, 5, "{out}");
    let j: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
    assert!(j["write_error"].as_str().is_some_and(|e| e.contains("there already")), "{out}");
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--compare", "nothere.csv", "--json"], &dir);
    assert_eq!(code, 2, "{out}");
    let j: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
    assert!(j["compare_error"].as_str().is_some_and(|e| e.contains("nothere.csv")), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn units_of_one_part_with_other_part_numbers_are_said() {
    let s = sym("Amp:LM358", "U1", "LM358", "SOIC-8", &prop("MPN", "LM358DR")) + &sym("Amp:LM358", "U1", "LM358", "SOIC-8", &prop("MPN", "LM358PWR")).replace("(unit 1)", "(unit 2)");
    let m = lone(&flat(&s));
    assert_eq!(m.parts(), 1);
    assert_eq!(m.exit_code(), 5, "{}", m.text());
    assert!(m.not_checked.iter().any(|n| n.contains("U1") && n.contains("MPN") && n.contains("LM358DR and LM358PWR")), "{:?}", m.not_checked);
}

/// KiCad 6 keeps the value and the footprint of each use of a sheet in the first file.
#[test]
fn kicad_6_values_of_each_use_of_a_sheet_are_taken() {
    let r = "(kicad_sch (version 20211123) (uuid \"r\")\n  (sheet (uuid \"a\") (property \"Sheet name\" \"A\") (property \"Sheet file\" \"c.kicad_sch\"))\n  (sheet (uuid \"b\") (property \"Sheet name\" \"B\") (property \"Sheet file\" \"c.kicad_sch\"))\n  (symbol_instances (path \"/a/s1\" (reference \"R1\") (unit 1) (value \"10k\") (footprint \"R_0402\")) (path \"/b/s1\" (reference \"R2\") (unit 1) (value \"4k7\") (footprint \"R_0603\"))))";
    let c = "(kicad_sch (version 20211123) (uuid \"c\") (symbol (lib_id \"Device:R\") (uuid \"s1\") (property \"Reference\" \"R1\") (property \"Value\" \"10k\") (property \"Footprint\" \"R_0402\")))";
    let m = made_with(r, &[("c.kicad_sch", c.to_string())]);
    assert_eq!((line_of(&m, "R1").value.as_str(), line_of(&m, "R1").footprint.as_str()), ("10k", "R_0402"));
    assert_eq!((line_of(&m, "R2").value.as_str(), line_of(&m, "R2").footprint.as_str()), ("4k7", "R_0603"));
}

// ---------- after the third review

/// Units of one chip that are not marked the same, on DNP or on "exclude from BOM", are never merged without a word. The
/// part is left out, as before, and Not checked. A chip whose units are all marked is quiet.
#[test]
fn units_of_one_part_that_are_not_marked_the_same_are_said() {
    let a = sym("Amp:LM358", "U1", "LM358", "SOIC-8", "");
    let b = a.replace("(unit 1)", "(unit 2)");
    let r = sym("Device:R", "R1", "1k", "R_0402", "");
    for (mark, marked, what) in [("(dnp no)", "(dnp yes)", "do not fit (DNP)"), ("(in_bom yes)", "(in_bom no)", "left out of the BOM")] {
        // The first unit or the second one: it does not matter which.
        for units in [a.replace(mark, marked) + &b, a.clone() + &b.replace(mark, marked)] {
            let m = lone(&flat(&(units + &r)));
            assert_eq!(m.parts(), 1, "{what}: {}", m.text());
            assert!(m.not_checked.iter().any(|n| n.contains("U1") && n.contains("not marked the same") && n.contains(what) && n.contains("unit 1") && n.contains("unit 2")), "{what}: {:?}", m.not_checked);
            assert_eq!(m.exit_code(), 5);
        }
        let m = lone(&flat(&(a.replace(mark, marked) + &b.replace(mark, marked) + &r)));
        assert!(m.not_checked.is_empty(), "{what}: {:?}", m.not_checked);
        assert_eq!((m.parts(), m.exit_code()), (1, 0));
    }
    // The second unit on a sheet whose box is marked do not fit.
    let below = flat(&b.replace("(path \"/r-0000\"", "(path \"/r-0000/b-s\""));
    let spare = sheet_box("Spare", "b-s", "spare.kicad_sch").replace("(uuid \"b-s\")", "(uuid \"b-s\") (dnp yes)");
    let m = made_with(&flat(&(a + &r + &spare)), &[("spare.kicad_sch", below)]);
    assert!(m.not_checked.iter().any(|n| n.contains("U1") && n.contains("not marked the same") && n.contains("/Spare/")), "{:?}", m.not_checked);
    assert_eq!(m.dnp, ["U1"]);
}

/// A field DNP that does not clearly say do not fit, such as "Fit", does not drop the part: it is in the BOM and Not checked.
/// One that clearly says so leaves the part out, and "N" is a no, both without a word more.
#[test]
fn a_dnp_field_that_does_not_clearly_say_do_not_fit_keeps_the_part_and_is_said() {
    let r = |name: &str, says: &str| sym("Device:R", name, "1k", "R_0402", &prop("DNP", says));
    let clear = ["DNP", "dnf", "DNI", "Yes", "y", "1", "true", "x", "Do not populate", "do not fit", "Not fitted"];
    let s: String = clear.iter().enumerate().map(|(i, v)| r(&format!("R{}", i + 1), v)).collect::<String>() + &r("R20", "N") + &r("R21", "no") + &r("R22", "~");
    let m = lone(&flat(&s));
    assert_eq!(m.dnp.len(), clear.len(), "{}", m.text());
    assert_eq!(line_of(&m, "R20").references, ["R20", "R21", "R22"]);
    assert!(m.not_checked.is_empty(), "{:?}", m.not_checked);
    assert_eq!(m.exit_code(), 0);
    // "Fit" on a part that KiCad's own mark leaves out is not said to be in the BOM, nor is that of a chip left out by
    // another unit.
    let u = sym("Amp:LM358", "U1", "LM358", "SOIC-8", &prop("DNP", "Fit"));
    let s = r("R1", "Fit") + &r("R2", "Fit") + &r("R3", "Yes-fit") + &r("R4", "Fit").replace("(dnp no)", "(dnp yes)") + &u + &u.replace("(unit 1)", "(unit 2)").replace("(dnp no)", "(dnp yes)");
    let m = lone(&flat(&s));
    assert_eq!(line_of(&m, "R1").references, ["R1", "R2", "R3"], "{}", m.text());
    assert_eq!(m.dnp, ["R4", "U1"]);
    assert!(m.not_checked.iter().any(|n| n.contains("says \"Fit\"") && n.ends_with("in the BOM: R1, R2")), "{:?}", m.not_checked);
    assert!(m.not_checked.iter().any(|n| n.contains("says \"Yes-fit\"") && n.ends_with("in the BOM: R3")), "{:?}", m.not_checked);
    assert_eq!(m.exit_code(), 5);
    // The same on a sheet box: its parts are kept, and said.
    let marked = sheet_box("Chan_A", "b-a", "chan.kicad_sch").replace("(uuid \"b-a\")", "(uuid \"b-a\") (property \"DNP\" \"Fit\")");
    let top = root("").replace(&sheet_box("Chan_A", "b-a", "chan.kicad_sch"), &marked);
    let m = made_with(&top, &[("chan.kicad_sch", chan(""))]);
    assert_eq!(m.parts(), 10, "{}", m.text());
    assert!(m.not_checked.iter().any(|n| n.contains("says \"Fit\"") && n.ends_with("in the BOM: C10, R10")), "{:?}", m.not_checked);
}

/// The ways to say do not stuff. Each one leaves the part out of the saved CSV, with no word more. Spaces, hyphens and
/// underscores do not count. A field that holds only a hyphen is still not clear.
#[test]
fn every_way_to_say_do_not_stuff_leaves_the_part_out_of_the_saved_csv() {
    let dir = scratch("dns");
    let file = dir.join("bom.csv");
    let fitted = sym("Device:R", "R2", "10k", "R_0402", "");
    let without = lone(&flat(&fitted)).csv();
    let words = ["DNS", "Do not stuff", "No stuff", "DNL", "Do not load", "NoPop", "DoNotPopulate", "DoNotPlace", "Do-not-stuff", "DO_NOT_STUFF", "dns", "No-pop", "not_fitted"];
    let mut bought = vec![];
    for says in words {
        let m = lone(&flat(&(sym("Device:R", "R1", "1k", "R_0402", &prop("DNP", says)) + &fitted)));
        m.write(&file, true).expect("written");
        let saved = std::fs::read_to_string(&file).unwrap();
        if saved != without || m.dnp != ["R1"] || !m.not_checked.is_empty() || m.exit_code() != 0 {
            bought.push(says);
        }
    }
    assert!(bought.is_empty(), "not taken as do not fit: {bought:?}");
    let m = lone(&flat(&(sym("Device:R", "R1", "1k", "R_0402", &prop("DNP", "-")) + &fitted)));
    assert_eq!((m.parts(), m.exit_code()), (2, 5), "{}", m.text());
    // The help names every cause of exit code 5 that is new here.
    let help = voltage::bom_out::USAGE;
    assert!(help.contains("marked two ways") && help.contains("DNP field that is not clear"), "{help}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Friction of 24 December: a schematic without part numbers gave one difference for each line of the BOM, and the rated
/// voltage was not compared. By hand: 4 parts of the BOM have a number, and the schematic has none. C1 is 50V in both, and
/// C2 is 16V in the schematic and 10V in the last file.
#[test]
fn a_schematic_without_part_numbers_is_said_once_and_the_rated_voltage_is_compared() {
    let dir = scratch("rated");
    let s = sym("Device:R", "R1", "10k", "R_0402", "")
        + &sym("Device:R", "R2", "10k", "R_0402", "")
        + &sym("Device:C", "C1", "100n", "C_0402", &prop("Voltage", "50V"))
        + &sym("Device:C", "C2", "1u", "C_0402", &prop("Voltage", "16V"));
    std::fs::write(dir.join("t.kicad_sch"), flat(&s)).unwrap();
    assert_eq!(lone(&flat(&s)).exit_code(), 0, "the schematic itself is fine");
    let bom = "Reference,Value,Footprint,MPN,Voltage Rating\n\"R1,R2\",10k,R_0402,RC-10K,\nC1,100n,C_0402,CAP-50,50 V\nC2,1u,C_0402,CAP-16,16V\n";
    std::fs::write(dir.join("bom.csv"), bom).unwrap();
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--compare", "bom.csv"], &dir);
    assert_eq!(code, 5, "never a pass: {out}");
    assert!(out.contains("4 the same, 0 added, 0 removed, 0 changed."), "{out}");
    assert_eq!(out.matches("part number").count(), 2, "one sentence: {out}");
    assert!(out.contains("[not checked] In the schematic no part has a part number, so the part numbers of 4 parts in bom.csv are not compared."), "{out}");
    // A capacitor of a lower voltage is a difference, and the only one.
    std::fs::write(dir.join("low.csv"), bom.replace("16V", "10V")).unwrap();
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--compare", "low.csv"], &dir);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("C2 rated_voltage: 16V in the schematic, 10V in low.csv") && out.contains("0 added, 0 removed, 1 changed."), "{out}");
    // A BOM without references can only be compared by part number, and there is none.
    std::fs::write(dir.join("bare.csv"), "MPN,Qty\nRC-10K,2\n").unwrap();
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--compare", "bare.csv"], &dir);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("the schematic names no part number") && !out.contains("only in"), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A quantity of 0 or NaN made a BOM with part numbers count as one without, and a different part was then no difference.
#[test]
fn a_quantity_of_nothing_does_not_take_the_part_numbers_away() {
    let of = |qty: &str, mpn: &str| voltage::bom::read(&voltage::csv::read_text(&format!("Reference,Value,Qty,MPN\nR1,10k,{qty},{mpn}\n"))).unwrap();
    for qty in ["0", "nan"] {
        let d = voltage::bom::compare(&of("1", "RC-10K"), &of(qty, "RC-22K"), None).unwrap();
        assert!(d.has_differences() && d.changes.iter().any(|c| c.kind == voltage::bom::ChangeKind::PartSwap), "{qty}: {d:?}");
        assert!(!d.not_checked.iter().any(|n| n.contains("no part has a part number")), "{qty}: {d:?}");
    }
}

/// Two capacitors of one value on one line, 50V and 16V: each is compared with its own rating. The line itself stays Not
/// checked, as the file cannot say both.
#[test]
fn parts_of_one_line_are_each_compared_at_their_own_rated_voltage() {
    let dir = scratch("two-ratings");
    let s = sym("Device:C", "C1", "100n", "C_0402", &prop("Voltage", "50V")) + &sym("Device:C", "C2", "100n", "C_0402", &prop("Voltage", "16V"));
    std::fs::write(dir.join("t.kicad_sch"), flat(&s)).unwrap();
    std::fs::write(dir.join("one.csv"), "Reference,Value,Footprint,Rated voltage\n\"C1,C2\",100n,C_0402,16V\n").unwrap();
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--compare", "one.csv"], &dir);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("C1 rated_voltage: 50V in the schematic, 16V in one.csv") && !out.contains("C2 rated_voltage"), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

/// One rating for a whole line is in the file, and its own file is the same again.
#[test]
fn the_rated_voltage_is_in_the_file_when_the_line_has_one() {
    let dir = scratch("rated-file");
    std::fs::write(dir.join("t.kicad_sch"), flat(&(sym("Device:C", "C1", "100n", "C_0402", &prop("Rated Voltage", "50V")) + &sym("Device:R", "R1", "1k", "R_0402", "")))).unwrap();
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--to", "a.csv"], &dir);
    assert_eq!(code, 0, "{out}");
    let text = std::fs::read_to_string(dir.join("a.csv")).unwrap();
    assert_eq!(text, "Qty,References,Value,Footprint,Manufacturer,MPN,Rated voltage\n1,C1,100n,C_0402,,,50V\n1,R1,1k,R_0402,,,\n");
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--compare", "a.csv"], &dir);
    assert_eq!(code, 0, "{out}");
    std::fs::write(dir.join("low.csv"), text.replace("50V", "25V")).unwrap();
    let (code, out) = voltage(&["bom", "t.kicad_sch", "--compare", "low.csv"], &dir);
    assert_eq!(code, 3, "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

/// 6V3 is 6.3 V. A rating that only one file has for a part is Not checked, and not the same.
#[test]
fn a_rating_that_one_file_leaves_out_is_not_checked() {
    let of = |rows: &str| voltage::bom::read(&voltage::csv::read_text(&format!("Reference,Value,Voltage\n{rows}"))).unwrap();
    let same = voltage::bom::compare(&of("C1,1u,6V3\nC2,1u,50V\n"), &of("C1,1u,6.3 V\nC2,1u,50\n"), None).unwrap();
    assert!(!same.has_differences() && same.not_checked.is_empty(), "{same:?}");
    let blank = voltage::bom::compare(&of("C1,1u,6V3\nC2,1u,50V\n"), &of("C1,1u,6V3\nC2,1u,\n"), None).unwrap();
    assert!(!blank.has_differences(), "{blank:?}");
    assert_eq!(blank.not_checked, ["Only one of the two files names the rated voltage of C2, so it is not compared"]);
    let low = voltage::bom::compare(&of("C1,1u,6V3\n"), &of("C1,1u,63V\n"), None).unwrap();
    assert!(low.has_differences(), "{low:?}");
}
