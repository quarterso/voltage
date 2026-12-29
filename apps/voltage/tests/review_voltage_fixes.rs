//! Tests that came with the fixes for the Voltage review of 21 December 2026, beside `review_voltage.rs`: the two
//! suspected faults that turned out real (a sheet file used twice, "CURV" inside the header of an .isf), and the edges of
//! the fixes themselves.

use std::path::PathBuf;

use quarter_board::Doc;
use quarter_spice::Circuit;
use voltage::isf;

/// A WFID that has the word CURVE and a # in it is quoted text, not the start of the curve.
#[test]
fn isf_curve_inside_a_quoted_wfid_is_not_the_curve() {
    let raw: Vec<i32> = (0..10).collect();
    let good = isf::write("CURVE #1 probe", 1e-5, 0., 1e-3, 0., 0., 2, true, &raw);
    let c = isf::read(&good).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(c.channels[0].samples.len(), 10);
    assert!((c.channels[0].samples[9] - 9e-3).abs() < 1e-12, "{:?}", c.channels[0].samples);
}

/// A header without PT_FMT is read as Y, the Tektronix default, and says so in a note.
#[test]
fn isf_without_point_format_is_read_with_a_note() {
    let raw: Vec<i32> = (0..10).collect();
    let good = isf::write("CH1", 1e-5, 0., 1e-3, 0., 0., 1, true, &raw);
    let text = String::from_utf8_lossy(&good).replacen("PT_FMT Y;", "", 1);
    let c = isf::read(text.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
    assert!(c.notes.iter().any(|n| n.contains("PT_FMT")), "{:?}", c.notes);
}

/// Any point format other than Y or ENV is refused too.
#[test]
fn isf_unknown_point_format_is_refused() {
    let good = isf::write("CH1", 1e-5, 0., 1e-3, 0., 0., 1, true, &[1, 2, 3]);
    let text = String::from_utf8_lossy(&good).replacen("PT_FMT Y;", "PT_FMT XY;", 1);
    assert!(isf::read(text.as_bytes()).is_err());
}

/// A model value that cannot be worked out is a fault on the line of the model, not the default in its place.
#[test]
fn model_value_that_is_no_number_is_a_fault() {
    for is in ["{f(1)}", "{1n*(}", "abc"] {
        let t = format!("diode\nV1 in 0 1\nR1 in a 1k\nD1 a 0 DX\n.model DX D(Is={is})\n.op\n");
        let r = Circuit::parse(&t, &|_| None);
        let Err(f) = r else { panic!("Is={is} was read") };
        assert!(f.iter().any(|f| f.message.contains("the model on line") && f.message.contains("is as")), "{f:#?}");
    }
}

/// A maker's name in a model is no number and stays harmless.
#[test]
fn model_maker_name_is_left_alone() {
    let t = "diode\nV1 in 0 1\nR1 in a 1k\nD1 a 0 DX\n.model DX D(Is=2n mfg=Fairchild)\n.op\n";
    Circuit::parse(t, &|_| None).unwrap_or_else(|f| panic!("{f:#?}"));
}

fn drawn(lines: &[&str]) -> Doc {
    let mut d = Doc::new();
    for l in lines {
        d.say(l).unwrap_or_else(|e| panic!("{l}: {e}"));
    }
    d
}

/// One sheet file shown twice: its R? would get one number for both uses. That is refused and nothing is written.
#[test]
fn a_sheet_file_used_twice_is_not_numbered_once() {
    let dir: PathBuf = std::env::temp_dir().join(format!("voltage-annotate-twice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sub = drawn(&["place R at 25.4,25.4 reference R?"]);
    std::fs::write(dir.join("sub.kicad_sch"), sub.text()).unwrap();
    let root = drawn(&["place R at 25.4,76.2 reference R1"]);
    let sheet = |u: &str, name: &str| format!("\t(sheet (at 10 10) (size 20 20) (uuid \"{u}\") (property \"Sheetname\" \"{name}\" (at 10 9 0)) (property \"Sheetfile\" \"sub.kicad_sch\" (at 10 31 0)))\n");
    let shows = format!("{}{}\t(sheet_instances", sheet("11111111-1111-4111-8111-111111111111", "A"), sheet("22222222-2222-4222-8222-222222222222", "B"));
    let top = dir.join("top.kicad_sch");
    std::fs::write(&top, root.text().replacen("(sheet_instances", &shows, 1)).unwrap();
    let out = voltage::annotate::run(&top, false, false);
    let text = out.lines.join("\n");
    let sub_after = std::fs::read_to_string(dir.join("sub.kicad_sch")).unwrap();
    _ = std::fs::remove_dir_all(&dir);
    assert_ne!(out.code, 0, "{text}");
    assert!(text.contains("2 times"), "{text}");
    assert_eq!(sub_after, sub.text(), "the shared sheet was written");
}

/// Annotate with only a number near the top: R18446744073709551614 and R? gives R18446744073709551615, the last one.
#[test]
fn annotate_the_last_number_is_still_given() {
    let mut d = Doc::new();
    d.say("place R at 25.4,25.4 reference R18446744073709551614").unwrap();
    d.say("place R at 50.8,25.4 reference R?").unwrap();
    let p = quarter_board::annotate::plan(&[d], &["a.kicad_sch".to_string()], false);
    assert!(p.fails.is_empty(), "{:?}", p.fails);
    assert!(p.changes.iter().any(|c| c.to == "R18446744073709551615"), "{:?}", p.changes);
}
