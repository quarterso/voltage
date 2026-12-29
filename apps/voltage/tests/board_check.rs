//! The Board check on made-up projects (one mistake each) and on the real Glasgow project.

use std::path::{Path, PathBuf};

use voltage::board_check::{Outcome, check};

/// A part of a made-up board: reference, value, and its pads as (number, net).
type Part<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

fn pcb(parts: &[Part]) -> String {
    let mut s = String::from("(kicad_pcb (version 20221018) (net 0 \"\")\n");
    for (r, v, pads) in parts {
        s += &format!("(footprint \"R_0402\" (layer \"F.Cu\") (property \"Reference\" \"{r}\" (at 0 0)) (property \"Value\" \"{v}\" (at 0 0))");
        for (n, net) in *pads {
            s += &format!(" (pad \"{n}\" smd rect (net 1 \"{net}\"))");
        }
        s += ")\n";
    }
    s + ")"
}

/// A schematic part: reference, value, footprint.
fn sch(parts: &[(&str, &str, &str)]) -> String {
    let mut s = String::from("(kicad_sch (version 20230121) (generator \"eeschema\") (lib_symbols (symbol \"Device:R\"))\n");
    for (r, v, f) in parts {
        s += &format!("(symbol (lib_id \"Device:R\") (at 10 10 0) (unit 1) (property \"Reference\" \"{r}\" (at 0 0 0)) (property \"Value\" \"{v}\" (at 0 0 0)) (property \"Footprint\" \"{f}\" (at 0 0 0)))\n");
    }
    s + ")"
}

fn project(tag: &str, board: Option<&str>, schematic: Option<&str>, limits: Option<&str>) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("voltage-board-check-{}-{tag}", std::process::id())).join("p");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("p.kicad_pro"), "{}").unwrap();
    for (name, text) in [("p.kicad_pcb", board), ("p.kicad_sch", schematic), ("limits.txt", limits)] {
        if let Some(t) = text {
            std::fs::write(dir.join(name), t).unwrap();
        }
    }
    dir
}

fn outcomes(dir: &Path) -> Vec<(&'static str, Outcome)> {
    let r = check(dir).unwrap_or_else(|e| panic!("{e}"));
    r.checks.into_iter().map(|c| (c.name, c.outcome)).collect()
}

fn of(all: &[(&'static str, Outcome)], name: &str) -> Outcome {
    all.iter().find(|c| c.0 == name).unwrap_or_else(|| panic!("no check {name}")).1.clone()
}

const GOOD_PCB: &[Part] = &[("R1", "10k", &[("1", "A"), ("2", "B")]), ("R2", "1k", &[("1", "A"), ("2", "B")]), ("R10", "1k", &[("1", "B")]), ("R11", "1k", &[("1", "B")])];

fn good_sch() -> String {
    sch(&[("R1", "10k", "R_0402"), ("R2", "1k", "R_0402"), ("R10", "1k", "R_0402"), ("R11", "1k", "R_0402")])
}

#[test]
fn a_clean_project_passes_and_what_needs_a_limits_file_is_not_checked() {
    let d = project("clean", Some(&pcb(GOOD_PCB)), Some(&good_sch()), None);
    let r = check(&d).unwrap();
    let all: Vec<_> = r.checks.iter().map(|c| (c.name, c.outcome.clone())).collect();
    for n in ["Duplicate references", "Value and footprint", "Single-pad nets", "Schematic parts on the board"] {
        assert_eq!(of(&all, n), Outcome::Pass, "{n}");
    }
    assert_eq!(of(&all, "Power rails of limits.txt"), Outcome::NotChecked("there is no limits.txt beside the project".into()));
    assert_eq!((r.exit(), r.headline().as_str()), (5, "p: 4 passed, 0 failed, 1 not checked"));
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

#[test]
fn a_reference_used_twice_on_the_board_is_named() {
    let two: Vec<Part> = GOOD_PCB.iter().cloned().chain([("R2", "1k", &[("1", "A"), ("2", "B")][..])]).collect();
    let d = project("dup", Some(&pcb(&two)), Some(&good_sch()), None);
    assert_eq!(of(&outcomes(&d), "Duplicate references"), Outcome::Fail(vec!["R2".into()]));
    assert_eq!(check(&d).unwrap().exit(), 3);
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

/// QA of 23 December: a second R1 in the schematic, with no value and no footprint, passed both checks, since the board
/// has one R1.
#[test]
fn a_reference_used_twice_in_the_schematic_is_named() {
    let s = sch(&[("R1", "10k", "R_0402"), ("R2", "1k", "R_0402"), ("R10", "1k", "R_0402"), ("R11", "1k", "R_0402"), ("R1", "", "")]);
    let d = project("dup-sch", Some(&pcb(GOOD_PCB)), Some(&s), None);
    let all = outcomes(&d);
    assert_eq!(of(&all, "Duplicate references"), Outcome::Fail(vec!["R1".into()]));
    assert_eq!(of(&all, "Value and footprint"), Outcome::Fail(vec!["R1 (no value, no footprint)".into()]));
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
    // Across sheets: R2 on the first sheet and on the one that it shows.
    let d = project("dup-sheets", Some(&pcb(GOOD_PCB)), Some(&sheet_at("other.kicad_sch")), None);
    std::fs::write(d.join("other.kicad_sch"), sch(&[("R2", "1k", "R_0402")])).unwrap();
    assert_eq!(of(&outcomes(&d), "Duplicate references"), Outcome::Fail(vec!["R2".into()]));
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

#[test]
fn a_part_with_no_value_or_no_footprint_is_named_with_which() {
    let s = sch(&[("R1", "10k", "R_0402"), ("R2", "~", "R_0402"), ("R3", "1k", ""), ("R10", "", "")]);
    let d = project("value", Some(&pcb(GOOD_PCB)), Some(&s), None);
    assert_eq!(of(&outcomes(&d), "Value and footprint"), Outcome::Fail(vec!["R2 (no value)".into(), "R3 (no footprint)".into(), "R10 (no value, no footprint)".into()]));
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

#[test]
fn a_net_with_one_pad_is_named_with_its_pad() {
    let d = project("single", Some(&pcb(&[("R1", "10k", &[("1", "A"), ("2", "ONLY")]), ("R2", "1k", &[("1", "A")])])), Some(&sch(&[("R1", "10k", "R_0402"), ("R2", "1k", "R_0402")])), None);
    assert_eq!(of(&outcomes(&d), "Single-pad nets"), Outcome::Fail(vec!["ONLY (R1.2)".into()]));
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

#[test]
fn a_single_pad_is_not_alone_under_a_zone_or_marked_no_connect() {
    let board = pcb(&[("R1", "10k", &[("1", "A"), ("2", "SHIELD")]), ("R2", "1k", &[("1", "A"), ("2", "NC")])]);
    let board = board.replace("(pad \"2\" smd rect (net 1 \"NC\"))", "(pad \"2\" smd rect (net 1 \"NC\") (pintype \"passive+no_connect\"))");
    let board = board.trim_end_matches(')').to_string() + "(zone (net 5) (net_name \"/SHIELD\") (layer \"F.Cu\")))";
    let d = project("zone", Some(&board), Some(&sch(&[("R1", "10k", "R_0402"), ("R2", "1k", "R_0402")])), None);
    assert_eq!(of(&outcomes(&d), "Single-pad nets"), Outcome::Pass);
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

#[test]
fn a_part_of_the_schematic_that_is_not_on_the_board_is_named() {
    let s = sch(&[("R1", "10k", "R_0402"), ("R2", "1k", "R_0402"), ("R10", "1k", "R_0402"), ("R11", "1k", "R_0402"), ("R9", "1k", "R_0402")]);
    let d = project("gone", Some(&pcb(GOOD_PCB)), Some(&s), None);
    assert_eq!(of(&outcomes(&d), "Schematic parts on the board"), Outcome::Fail(vec!["R9".into()]));
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

#[test]
fn a_rail_that_the_limits_name_has_to_be_a_net() {
    let n = |tag: &str, limits: &str| {
        let d = project(tag, Some(&pcb(GOOD_PCB)), Some(&good_sch()), Some(limits));
        let o = of(&outcomes(&d), "Power rails of limits.txt");
        let _ = std::fs::remove_dir_all(d.parent().unwrap());
        o
    };
    assert_eq!(n("rail-ok", "rail A 3.3 V ±3 %\nsupply B 5 V\n"), Outcome::Pass);
    assert_eq!(n("rail-lost", "rail A 3.3 V\nrail 3V3 3.3 V\nrail 1V8 1.8 V\n"), Outcome::Fail(vec!["1V8".into(), "3V3".into()]));
    assert!(matches!(n("rail-none", "CH1 mean 3.2..3.4 V\n"), Outcome::NotChecked(w) if w.contains("names no rail")));
}

/// QA of 23 December: a bench's limits.txt beside the project hid the rails of its rails.txt.
#[test]
fn the_rails_of_rails_txt_are_checked_beside_a_bench_limits_txt() {
    let d = project("both", Some(&pcb(GOOD_PCB)), Some(&good_sch()), Some("CH1 mean 3.2..3.4 V\n"));
    std::fs::write(d.join("rails.txt"), "rail A 3.3 V\nrail 3V3 3.3 V\n").unwrap();
    let r = check(&d).unwrap();
    let c = r.checks.iter().find(|c| c.name == "Power rails of limits.txt").unwrap();
    assert_eq!((c.outcome.clone(), c.held.as_str()), (Outcome::Fail(vec!["3V3".into()]), "2 rails named in rails.txt"));
    assert!(r.sources.iter().any(|s| s.0 == "rails.txt"), "{:?}", r.sources);
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

#[test]
fn a_project_with_no_board_says_which_checks_it_could_not_run() {
    let d = project("nopcb", None, Some(&good_sch()), None);
    let all = outcomes(&d);
    for n in ["Duplicate references", "Single-pad nets", "Schematic parts on the board"] {
        assert!(matches!(of(&all, n), Outcome::NotChecked(_)), "{n}");
    }
    assert_eq!(of(&all, "Value and footprint"), Outcome::Pass);
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

/// Hunt of 24 December: an empty board and an empty schematic passed four checks, over nothing.
#[test]
fn a_project_without_parts_passes_nothing() {
    let rows = ["Duplicate references", "Value and footprint", "Single-pad nets", "Schematic parts on the board"];
    let d = project("no-parts", Some(&pcb(&[])), Some(&sch(&[])), None);
    let r = check(&d).unwrap();
    let all: Vec<_> = r.checks.iter().map(|c| (c.name, c.outcome.clone())).collect();
    for n in rows {
        assert!(matches!(of(&all, n), Outcome::NotChecked(w) if w.contains("has no pa")), "{n}: {:?}", of(&all, n));
    }
    assert_eq!((r.exit(), r.headline().as_str()), (5, "p: 0 passed, 0 failed, 5 not checked"));
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
    // A board alone, with nothing on it: no value was read.
    let d = project("no-parts-board", Some(&pcb(&[])), None, None);
    assert_eq!(of(&outcomes(&d), "Value and footprint"), Outcome::NotChecked("the board has no part".into()));
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
    // One part with a value and a footprint is enough to pass that row, and its two nets have one pad each.
    let d = project("one-part", Some(&pcb(&GOOD_PCB[..1])), Some(&sch(&[("R1", "10k", "R_0402")])), None);
    let all = outcomes(&d);
    for n in [rows[0], rows[1], rows[3]] {
        assert_eq!(of(&all, n), Outcome::Pass, "{n}");
    }
    assert_eq!(of(&all, rows[2]), Outcome::Fail(vec!["A (R1.1)".into(), "B (R1.2)".into()]));
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

/// A root sheet that shows one other sheet, by the path that its file is at.
fn sheet_at(file: &str) -> String {
    good_sch().trim_end_matches(')').to_string() + &format!("(sheet (at 0 0) (size 10 10) (property \"Sheetname\" \"other\" (at 0 0 0)) (property \"Sheetfile\" \"{file}\" (at 0 0 0))))")
}

/// Hunt of 23 December: the file of a sheet was read wherever it pointed, outside the project too, and with no limit.
#[test]
fn a_sheet_outside_the_project_is_refused() {
    let d = project("outside", Some(&pcb(GOOD_PCB)), Some(&sheet_at("../other.kicad_sch")), None);
    std::fs::write(d.parent().unwrap().join("other.kicad_sch"), sch(&[])).unwrap();
    let e = check(&d).unwrap_err();
    assert!(e.contains("outside the project"), "{e}");
    // The file of the hunt: a sheet file of /dev/zero was read until the memory was gone.
    if Path::new("/dev/zero").exists() {
        std::fs::write(d.join("p.kicad_sch"), sheet_at("/dev/zero")).unwrap();
        let e = check(&d).unwrap_err();
        assert!(e.contains("outside the project"), "{e}");
    }
    // A sheet in a folder of the project is read.
    std::fs::create_dir_all(d.join("sub")).unwrap();
    std::fs::write(d.join("sub/other.kicad_sch"), sch(&[])).unwrap();
    std::fs::write(d.join("p.kicad_sch"), sheet_at("sub/other.kicad_sch")).unwrap();
    assert_eq!(of(&outcomes(&d), "Value and footprint"), Outcome::Pass);
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

#[test]
fn a_folder_with_no_project_is_refused() {
    let dir = std::env::temp_dir().join(format!("voltage-board-check-{}-empty", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(check(&dir).unwrap_err().contains("no KiCad project"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The real project, opened as a person opens it. What it says is pinned in `glasgow_says` below.
fn glasgow() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/real-kicad/glasgow-revC3")
}

/// Exactly what Voltage says of the real board, check by check. A later change to a reader or a check that moves any
/// of this fails here. Glasgow has no limits.txt, so the rails are Not checked, and that is the honest answer.
///
/// "Single-pad nets" once said FAIL for SWSH (SW1.3). It was not a fault of the board: SW1's shield pad is marked
/// no_connect in the file, and three copper zones (F.Cu, In1.Cu, B.Cu) are on that net. The reader had not looked at
/// zones or at pin types, which was the bug, and is fixed.
#[test]
fn glasgow_says() {
    let r = check(&glasgow()).unwrap();
    let said: Vec<(&str, &str, &str, Vec<String>)> = r.checks.iter().map(|c| (c.name, c.word(), c.held.as_str(), match &c.outcome { Outcome::Fail(w) => w.clone(), _ => vec![] })).collect();
    assert_eq!(said, [
        ("Duplicate references", "PASS", "265 references on the board", vec![]),
        ("Value and footprint", "PASS", "190 parts in 3 sheet files", vec![]),
        ("Single-pad nets", "PASS", "192 named nets, 1024 pads, 12 nets with a zone", vec![]),
        ("Schematic parts on the board", "PASS", "257 parts of the schematic, 4 sheets", vec![]),
        ("Power rails of limits.txt", "Not checked", "", vec![]),
    ]);
    assert_eq!(r.checks[4].outcome, Outcome::NotChecked("there is no limits.txt beside the project".into()));
    assert_eq!((r.exit(), r.headline().as_str()), (5, "glasgow: 4 passed, 0 failed, 1 not checked"));
    assert_eq!(r.sources.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["glasgow.kicad_pcb", "glasgow.kicad_sch", "io_banks.kicad_sch", "io_buffer.kicad_sch"].map(String::from).iter().map(String::as_str).collect::<Vec<_>>());
}

/// `voltage check PROJECT`, the program itself: the words, the exit code 5 (something not checked) and the shared report.
#[test]
fn the_command_gives_the_verdict_and_the_report() {
    let page = std::env::temp_dir().join(format!("voltage-board-check-{}-page.html", std::process::id()));
    let _ = std::fs::remove_file(&page);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).arg("check").arg(glasgow()).arg("--to").arg(&page).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert_eq!(out.status.code(), Some(5), "{said}{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(said, "glasgow: 4 passed, 0 failed, 1 not checked\nNot checked  Power rails of limits.txt: there is no limits.txt beside the project\nPASS         Duplicate references  [265 references on the board]\nPASS         Value and footprint  [190 parts in 3 sheet files]\nPASS         Single-pad nets  [192 named nets, 1024 pads, 12 nets with a zone]\nPASS         Schematic parts on the board  [257 parts of the schematic, 4 sheets]\n");
    let html = std::fs::read_to_string(&page).unwrap();
    assert!(html.contains("Single-pad nets") && html.contains("there is no limits.txt beside the project"));
    let _ = std::fs::remove_file(&page);
}

#[test]
fn every_unannotated_part_is_checked_not_only_the_first() {
    let d = project("unannotated", None, Some(&sch(&[("R?", "10k", "R_0402"), ("R?", "~", "")])), None);
    assert_eq!(of(&outcomes(&d), "Value and footprint"), Outcome::Fail(vec!["R? (no value, no footprint)".into()]));
    assert_eq!(check(&d).unwrap().exit(), 3);
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
    // The second is kept off the board. That says nothing about the footprint of the first.
    let mut s = sch(&[("R?", "10k", ""), ("R?", "1k", "")]);
    let at = s.rfind("(unit 1)").unwrap();
    s.insert_str(at, "(on_board no) ");
    let d = project("unannotated-off", None, Some(&s), None);
    assert_eq!(of(&outcomes(&d), "Value and footprint"), Outcome::Fail(vec!["R? (no footprint)".into()]));
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

/// Two sheet files of the same name in two folders are two files, each with its own sum in the report.
#[test]
fn sheets_of_the_same_name_in_two_folders_are_both_in_the_sources() {
    let boxes = "(sheet (at 0 0) (property \"Sheetname\" \"one\" (at 0 0 0)) (property \"Sheetfile\" \"one/io.kicad_sch\" (at 0 0 0)))\n(sheet (at 0 50) (property \"Sheetname\" \"two\" (at 0 0 0)) (property \"Sheetfile\" \"two/io.kicad_sch\" (at 0 0 0)))\n(lib_symbols";
    let d = project("samename", Some(&pcb(GOOD_PCB)), Some(&good_sch().replacen("(lib_symbols", boxes, 1)), None);
    for (dir, part) in [("one", "R1"), ("two", "R2")] {
        std::fs::create_dir_all(d.join(dir)).unwrap();
        std::fs::write(d.join(dir).join("io.kicad_sch"), sch(&[(part, "10k", "R_0402")])).unwrap();
    }
    let r = check(&d).unwrap();
    let names: Vec<&str> = r.sources.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(names, ["p.kicad_pcb", "p.kicad_sch", "one/io.kicad_sch", "two/io.kicad_sch"]);
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

/// A colon in the name of a sheet file is a letter on macOS and Linux: the project gets the same answer as with a plain name.
#[cfg(unix)]
#[test]
fn a_sheet_file_with_a_colon_in_its_name_is_read() {
    let results = ["power.kicad_sch", "power 3:4.kicad_sch"].map(|file| {
        let boxed = format!("(sheet (at 0 0) (property \"Sheetname\" \"power\" (at 0 0 0)) (property \"Sheetfile\" \"{file}\" (at 0 0 0)))\n(lib_symbols");
        let d = project(if file.contains(':') { "colon" } else { "nocolon" }, Some(&pcb(GOOD_PCB)), Some(&sch(&[("R1", "10k", "R_0402"), ("R2", "1k", "R_0402")]).replacen("(lib_symbols", &boxed, 1)), None);
        std::fs::write(d.join(file), sch(&[("R10", "1k", "R_0402"), ("R11", "1k", "R_0402")])).unwrap();
        let r = check(&d).unwrap_or_else(|e| panic!("{file}: {e}"));
        let _ = std::fs::remove_dir_all(d.parent().unwrap());
        assert!(r.sources.iter().any(|s| s.0 == file), "{file}");
        r.checks.into_iter().map(|c| (c.name, c.outcome)).collect::<Vec<_>>()
    });
    assert_eq!(results[0], results[1]);
    assert_eq!(of(&results[1], "Schematic parts on the board"), Outcome::Pass);
}
