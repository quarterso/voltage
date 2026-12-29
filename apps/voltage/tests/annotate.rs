//! Numbering the parts: `voltage annotate`. Small drawings made here with the same commands as the window, files in a
//! folder that goes away, and the real Glasgow files, which have their numbers and must be left as they are.

use std::path::{Path, PathBuf};

use quarter_board::Doc;
use voltage::annotate::run;

struct Room(PathBuf);

impl Room {
    fn new(name: &str) -> Room {
        let d = std::env::temp_dir().join(format!("voltage-annotate-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Room(d)
    }
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let f = self.0.join(name);
        std::fs::write(&f, text).unwrap();
        f
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

fn drawn(lines: &[&str]) -> Doc {
    let mut d = Doc::new();
    for l in lines {
        d.say(l).unwrap_or_else(|e| panic!("{l}: {e}"));
    }
    d
}

/// The references on a drawing, in the order of the page: top to bottom, left to right.
fn names(f: &Path) -> Vec<String> {
    let t = std::fs::read_to_string(f).unwrap();
    let d = Doc::read(t.as_bytes()).unwrap();
    quarter_board::annotate::parts(&[d]).into_iter().map(|p| format!("{}{}", p.name, if p.unit > 1 { format!("/{}", p.unit) } else { String::new() })).collect()
}

fn text_of(out: &voltage::annotate::Outcome) -> String {
    out.lines.join("\n")
}

#[test]
fn all_unnumbered_are_numbered_top_to_bottom_then_left_to_right() {
    let r = Room::new("order");
    // The lowest part is placed first, the top right one second, the top left one last.
    let f = r.file("a.kicad_sch", drawn(&["place R at 25.4,50.8 reference R?", "place R at 76.2,25.4 reference R?", "place R at 50.8,25.4 reference R?"]).text());
    let out = run(&f, false, false);
    assert_eq!(out.code, 0, "{}", text_of(&out));
    // Page order is top row left to right, then the lower row.
    assert_eq!(names(&f), ["R1", "R2", "R3"]);
}

#[test]
fn the_prefix_comes_from_the_symbol() {
    let r = Room::new("prefix");
    let f = r.file("a.kicad_sch", drawn(&["place R at 25.4,25.4 reference R?", "place C at 50.8,25.4 reference C?", "place C at 76.2,25.4 reference C?"]).text());
    assert_eq!(run(&f, false, false).code, 0);
    assert_eq!(names(&f), ["R1", "C1", "C2"]);
}

#[test]
fn a_gap_is_kept_and_no_number_is_reused() {
    let r = Room::new("gap");
    let f = r.file("a.kicad_sch", drawn(&["place R at 25.4,25.4 reference R1", "place R at 50.8,25.4 reference R4", "place R at 76.2,25.4 reference R?", "place R at 101.6,25.4 reference R?"]).text());
    let out = run(&f, false, false);
    assert_eq!(out.code, 0, "{}", text_of(&out));
    assert_eq!(names(&f), ["R1", "R4", "R5", "R6"], "R2 and R3 stay free, the new ones go after the highest");
}

#[test]
fn a_numbered_part_keeps_its_number_without_all() {
    let r = Room::new("keep");
    let f = r.file("a.kicad_sch", drawn(&["place R at 25.4,25.4 reference R9", "place R at 50.8,25.4 reference R7"]).text());
    let before = std::fs::read(&f).unwrap();
    let out = run(&f, false, false);
    assert_eq!(out.code, 0, "{}", text_of(&out));
    assert!(text_of(&out).contains("Nothing to change"));
    assert_eq!(std::fs::read(&f).unwrap(), before, "the file is not touched");
    assert!(!r.0.join("a.kicad_sch.before").exists());
    assert_eq!(names(&f), ["R9", "R7"]);
}

/// Our own symbols have one unit, so the second piece of a chip is made by writing "(unit 2)" into the symbol of one part.
fn two_pieces(text: &str, mark: &str) -> String {
    let at = text.find(mark).expect("the marked part is there");
    let from = text[..at].rfind("(symbol\n").or_else(|| text[..at].rfind("(symbol (")).expect("its symbol starts");
    let to = text[at..].find("\n\t(").map_or(text.len(), |e| at + e);
    let end = text[at..].find("\n\t(symbol").or_else(|| text[at..].find("\n\t(sheet_instances")).map_or(to, |e| at + e);
    format!("{}{}{}", &text[..from], text[from..end].replace("(unit 1)", "(unit 2)"), &text[end..])
}

#[test]
fn the_pieces_of_one_chip_keep_one_number() {
    let r = Room::new("units");
    let d = drawn(&["place R at 25.4,25.4 reference R? value ONE", "place R at 76.2,25.4 reference R? value TWO", "place R at 127,25.4 reference R? value THREE"]);
    let text = two_pieces(d.text(), "\"TWO\"");
    assert_eq!(text.matches("(unit 2)").count(), 2, "the piece is a second unit in its symbol and in its instance");
    let f = r.file("a.kicad_sch", &text);
    let out = run(&f, false, false);
    assert_eq!(out.code, 0, "{}", text_of(&out));
    assert_eq!(names(&f), ["R1", "R1/2", "R2"], "unit 1 and 2 share R1, the next unit 1 is a new part");
}

#[test]
fn a_duplicate_is_a_fail_with_both_names_and_nothing_changes() {
    let r = Room::new("dup");
    let d = drawn(&["place R at 25.4,25.4 reference R3", "place R at 50.8,25.4 reference R4", "place R at 76.2,25.4 reference R?"]);
    let f = r.file("a.kicad_sch", &d.text().replace("\"R4\"", "\"R3\""));
    let before = std::fs::read(&f).unwrap();
    let out = run(&f, false, false);
    assert_eq!(out.code, 3, "{}", text_of(&out));
    let said = text_of(&out);
    assert!(said.contains("FAIL R3 is used by more than one part"), "{said}");
    assert_eq!(said.matches("R3 Quarter:R").count(), 2, "both parts are named: {said}");
    assert_eq!(std::fs::read(&f).unwrap(), before);
}

#[test]
fn one_reference_on_two_symbols_is_a_clash() {
    let r = Room::new("clash");
    let d = drawn(&["place R at 25.4,25.4 reference R3", "place C at 50.8,25.4 reference C3"]);
    let f = r.file("a.kicad_sch", &d.text().replace("\"C3\"", "\"R3\""));
    let out = run(&f, true, true);
    assert_eq!(out.code, 0, "--all ends a clash by numbering again: {}", text_of(&out));
    let out = run(&f, false, true);
    assert_eq!(out.code, 3, "{}", text_of(&out));
    assert!(text_of(&out).contains("FAIL R3 is on different symbols"), "{}", text_of(&out));
}

#[test]
fn dry_run_says_the_changes_and_writes_nothing() {
    let r = Room::new("dry");
    let f = r.file("a.kicad_sch", drawn(&["place R at 25.4,25.4 reference R?", "place C at 50.8,25.4 reference C?"]).text());
    let before = std::fs::read(&f).unwrap();
    let out = run(&f, false, true);
    assert_eq!(out.code, 0);
    let said = text_of(&out);
    assert!(said.contains("R? -> R1") && said.contains("C? -> C1") && said.contains("Dry run"), "{said}");
    assert_eq!(std::fs::read(&f).unwrap(), before);
}

#[test]
fn a_write_keeps_the_file_as_it_was() {
    let r = Room::new("backup");
    let d = drawn(&["place R at 25.4,25.4 reference R?"]);
    let f = r.file("a.kicad_sch", d.text());
    assert_eq!(run(&f, false, false).code, 0);
    assert_eq!(std::fs::read_to_string(r.0.join("a.kicad_sch.before")).unwrap(), d.text());
    assert_eq!(names(&f), ["R1"]);
}

#[test]
fn two_sheets_are_numbered_the_first_sheet_first() {
    let r = Room::new("sheets");
    let sub = drawn(&["place R at 25.4,25.4 reference R?"]);
    r.file("sub.kicad_sch", sub.text());
    let root = drawn(&["place R at 25.4,76.2 reference R?"]);
    let shows = "\t(sheet (at 10 10) (size 20 20) (uuid \"11111111-1111-4111-8111-111111111111\") (property \"Sheetname\" \"Sub\" (at 10 9 0)) (property \"Sheetfile\" \"sub.kicad_sch\" (at 10 31 0)))\n\t(sheet_instances";
    let f = r.file("top.kicad_sch", &root.text().replacen("(sheet_instances", shows, 1));
    let out = run(&f, false, false);
    assert_eq!(out.code, 0, "{}", text_of(&out));
    assert_eq!(names(&f), ["R1"], "the part of the first sheet is R1, though it stands lower than the other");
    assert_eq!(names(&r.0.join("sub.kicad_sch")), ["R2"]);
    assert!(r.0.join("sub.kicad_sch.before").exists() && r.0.join("top.kicad_sch.before").exists());
}

#[test]
fn all_numbers_every_part_again_from_one() {
    let r = Room::new("all");
    let f = r.file("a.kicad_sch", drawn(&["place R at 25.4,25.4 reference R5", "place R at 50.8,25.4 reference R7", "place R at 76.2,25.4 reference R?", "place C at 101.6,25.4 reference C9"]).text());
    let out = run(&f, true, false);
    assert_eq!(out.code, 0, "{}", text_of(&out));
    assert_eq!(names(&f), ["R1", "R2", "R3", "C1"]);
}

/// The real Glasgow Interface Explorer: every part has its number, so there is nothing to fill and nothing to report.
#[test]
fn the_glasgow_files_have_no_duplicates_and_stay_as_they_are() {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/real-kicad/glasgow-revC3");
    let out = run(&from.join("glasgow.kicad_sch"), false, true);
    assert_eq!(out.code, 0, "{}", text_of(&out));
    assert!(!text_of(&out).contains("FAIL"), "{}", text_of(&out));
    assert!(text_of(&out).contains("Nothing to change"), "{}", text_of(&out));
    // Written for real into a copy, the files are the same bytes and no .before is made.
    let r = Room::new("glasgow");
    for f in ["glasgow.kicad_sch", "io_banks.kicad_sch", "io_buffer.kicad_sch"] {
        std::fs::copy(from.join(f), r.0.join(f)).unwrap();
    }
    let out = run(&r.0.join("glasgow.kicad_sch"), false, false);
    assert_eq!(out.code, 0, "{}", text_of(&out));
    for f in ["glasgow.kicad_sch", "io_banks.kicad_sch", "io_buffer.kicad_sch"] {
        assert_eq!(std::fs::read(from.join(f)).unwrap(), std::fs::read(r.0.join(f)).unwrap(), "{f}");
        assert!(!r.0.join(format!("{f}.before")).exists());
    }
}
