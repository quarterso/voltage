//! How far each check is from its limit, and the three lines a person fills once for a folder of captures.

use std::path::PathBuf;

use quarter_report::{Answer, Cell, Verdict};
use voltage::bench::{bench, keep_setup, limits, read_setup, save_setup, Bench, Setup, SETUP};
use voltage::bench_out;

fn verdict(value: f64, least: Option<f64>, most: Option<f64>, answer: Answer) -> Verdict {
    Verdict { place: vec!["a.csv".into(), "CH1".into()], what: "Highest".into(), value: Some(value), found: String::new(), least, most, unit: "V".into(), answer }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn margin(v: &Verdict) -> (f64, f64) {
    let m = v.margin().expect("a margin");
    (m.amount, m.percent.expect("a percent"))
}

#[test]
fn an_upper_limit_has_a_positive_margin_when_it_holds_and_a_negative_one_when_it_does_not() {
    let held = margin(&verdict(3.3, None, Some(3.6), Answer::Held));
    assert!(near(held.0, 0.3) && near(held.1, 0.3 / 3.6 * 100.), "{held:?}");
    let crossed = margin(&verdict(3.9, None, Some(3.6), Answer::Crossed));
    assert!(near(crossed.0, -0.3) && near(crossed.1, -0.3 / 3.6 * 100.), "{crossed:?}");
}

#[test]
fn a_lower_limit_has_a_positive_margin_when_it_holds_and_a_negative_one_when_it_does_not() {
    let held = margin(&verdict(1.2, Some(1.0), None, Answer::Held));
    assert!(near(held.0, 0.2) && near(held.1, 20.), "{held:?}");
    let crossed = margin(&verdict(0.8, Some(1.0), None, Answer::Crossed));
    assert!(near(crossed.0, -0.2) && near(crossed.1, -20.), "{crossed:?}");
}

#[test]
fn a_range_takes_the_margin_to_the_nearer_end() {
    let low = margin(&verdict(3.25, Some(3.2), Some(3.4), Answer::Held));
    assert!(near(low.0, 0.05) && near(low.1, 0.05 / 3.2 * 100.), "{low:?}");
    let high = margin(&verdict(3.38, Some(3.2), Some(3.4), Answer::Held));
    assert!(near(high.0, 0.02) && near(high.1, 0.02 / 3.4 * 100.), "{high:?}");
    let over = margin(&verdict(3.5, Some(3.2), Some(3.4), Answer::Crossed));
    assert!(near(over.0, -0.1) && near(over.1, -0.1 / 3.4 * 100.), "{over:?}");
    let under = margin(&verdict(3.0, Some(3.2), Some(3.4), Answer::Crossed));
    assert!(near(under.0, -0.2) && near(under.1, -0.2 / 3.2 * 100.), "{under:?}");
}

#[test]
fn what_was_not_checked_has_no_margin_and_a_limit_of_zero_has_no_percent() {
    assert_eq!(verdict(3.3, None, Some(3.6), Answer::NotChecked("too close".into())).margin(), None);
    let mut none = verdict(3.3, None, Some(3.6), Answer::Held);
    none.value = None;
    assert_eq!(none.margin(), None);
    let zero = verdict(-0.1, Some(0.), None, Answer::Crossed).margin().unwrap();
    assert!(near(zero.amount, -0.1) && zero.percent.is_none());
    assert_eq!(verdict(3.3, None, Some(3.6), Answer::NotChecked(String::new())).margin_text(), "");
}

#[test]
fn the_margin_is_written_with_its_sign_unit_and_percent() {
    assert_eq!(verdict(3.3, None, Some(3.6), Answer::Held).margin_text(), "+300 mV (+8.3 %)");
    assert_eq!(verdict(3.9, None, Some(3.6), Answer::Crossed).margin_text(), "-300 mV (-8.3 %)");
    assert_eq!(verdict(-0.1, Some(0.), None, Answer::Crossed).margin_text(), "-100 mV");
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Folder {
        let dir = std::env::temp_dir().join(format!("voltage-margin-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        files.iter().for_each(|(n, t)| std::fs::write(dir.join(n), t).unwrap());
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// 1 kHz between 0 and 3.3 V, 5 ms long.
fn square() -> String {
    (0..500).map(|i| format!("{:e},{}\n", f64::from(i) * 1e-5, if i % 100 < 50 { 0. } else { 3.3 })).fold("Time (s),CH 1 (V)\n".to_string(), |a, l| a + &l)
}

fn folder_bench(name: &str, extra: &[(&str, &str)], text: &str) -> (Folder, Bench) {
    let s = square();
    let mut files = vec![("a.csv", s.as_str())];
    files.extend_from_slice(extra);
    let f = Folder::new(name, &files);
    let b = bench(&f.0, limits(text).unwrap()).unwrap();
    (f, b)
}

#[test]
fn a_folder_has_a_margin_in_the_table_the_page_the_workbook_and_the_json() {
    let (_f, b) = folder_bench("all", &[], "CH1 highest <= 4 V\nCH1 highest <= 3 V\nCH1 lowest >= -0.1 V\nCH1 frequency 0.5..0.52 kHz");
    let r = bench_out::report(&b, "");
    let table = quarter_report::book::verdicts(&r);
    let at = |name: &str| table.head.iter().position(|h| h == name).unwrap_or_else(|| panic!("no column {name}: {:?}", table.head));
    let (amount, percent, result) = (at("Margin"), at("Margin (%)"), at("Result"));
    assert!(table.rows.iter().all(|row| row.len() == table.head.len()));
    let number = |c: &Cell| if let Cell::Value(v, _) = c { *v } else { panic!("not a number: {c:?}") };
    // 4 V against 3.3 V: 0.7 V, 17.5 %. 3 V against 3.3 V: beyond by 0.3 V, 10 %.
    assert!(near(number(&table.rows[0][amount]), 0.7) && near(number(&table.rows[0][percent]), 17.5));
    assert!(near(number(&table.rows[1][amount]), -0.3) && near(number(&table.rows[1][percent]), -10.));
    assert_eq!(table.rows[1][result], Cell::from("FAIL"));
    // The frequency is 1 kHz, over the range: it fails, 480 Hz beyond 0.52 kHz.
    assert!(number(&table.rows[3][percent]) < 0.);
    let page = quarter_report::page::page(&r);
    assert!(page.contains("<th class=\"n\">Margin</th>") && page.contains("+700 mV (+17.5 %)") && page.contains("-300 mV (-10.0 %)"), "{page}");
    let j = bench_out::json(&b);
    let m = &j["limits"][0]["margin"];
    assert!(near(m["amount"].as_f64().unwrap(), 0.7) && near(m["percent"].as_f64().unwrap(), 17.5), "{m}");
    let w = &j["worst_margin"];
    assert!(w["percent"].as_f64().unwrap() < -10., "{w}");
}

#[test]
fn the_worst_margin_stands_in_the_grey_line_under_the_headline() {
    let (_f, b) = folder_bench("grey", &[], "CH1 highest <= 4 V\nCH1 lowest >= -0.1 V");
    let (_, second) = bench_out::line(&b, false);
    assert!(second.contains("Worst margin: a.csv CH 1 Max, +700 mV (+17.5 %)."), "{second}");
    assert!(near(bench_out::json(&b)["worst_margin"]["percent"].as_f64().unwrap(), 17.5));
    // Nothing checked has no margin to name.
    let (_f, b) = folder_bench("grey-none", &[], "CH9 highest <= 3 V");
    assert!(!bench_out::line(&b, false).1.contains("Worst margin"), "{}", bench_out::line(&b, false).1);
}

#[test]
fn the_three_lines_are_read_and_kept_beside_the_captures() {
    let s = Setup::parse("# who and what\nEquipment: Rigol DS1054Z, probe PP510\nOperator:  A. Sample \nUnit: SN-0003\nthis line is a note\n");
    assert_eq!((s.equipment.as_str(), s.operator.as_str(), s.unit.as_str()), ("Rigol DS1054Z, probe PP510", "A. Sample", "SN-0003"));
    assert_eq!(Setup::parse(&s.text()), s);
    assert_eq!(s.text(), "Equipment: Rigol DS1054Z, probe PP510\nOperator: A. Sample\nUnit: SN-0003\n");
    let f = Folder::new("setup", &[]);
    assert_eq!(read_setup(&f.0).unwrap(), Setup::default());
    assert!(!save_setup(&f.0, &Setup::default()).unwrap(), "nothing to keep, no file");
    assert!(!f.0.join(SETUP).exists());
    assert!(save_setup(&f.0, &s).unwrap());
    assert_eq!(std::fs::read_to_string(f.0.join(SETUP)).unwrap(), s.text());
    assert_eq!(read_setup(&f.0).unwrap(), s);
    assert!(!save_setup(&f.0, &s).unwrap(), "the same lines are not written again");
    std::fs::write(f.0.join(SETUP), [0xff, 0xfe, 0x00]).unwrap();
    assert!(read_setup(&f.0).unwrap_err().contains("not a UTF-8 file"));
}

#[test]
fn the_three_lines_go_on_the_report_and_the_file_is_no_capture() {
    let setup = "Equipment: Rigol DS1054Z, probe PP510\nOperator: A. Sample\nUnit: SN-0003\n";
    let (_f, b) = folder_bench("report", &[(SETUP, setup)], "CH1 highest <= 4 V");
    assert!(b.others.is_empty() && b.files.len() == 1, "{:?} {:?}", b.others, b.files.len());
    let r = bench_out::report(&b, "");
    for (key, value) in [("Equipment", "Rigol DS1054Z, probe PP510"), ("Operator", "A. Sample"), ("Unit", "SN-0003")] {
        assert!(r.settings.contains(&(key.to_string(), value.to_string())), "{key}: {:?}", r.settings);
    }
    let page = quarter_report::page::page(&r);
    assert!(page.contains("Rigol DS1054Z, probe PP510") && page.contains("SN-0003"));
    let j = bench_out::json(&b);
    assert_eq!((j["setup"]["equipment"].as_str(), j["setup"]["operator"].as_str(), j["setup"]["unit"].as_str()), (Some("Rigol DS1054Z, probe PP510"), Some("A. Sample"), Some("SN-0003")));
    // What a person types now is on the report before it is in the file.
    let typed = Setup { operator: "A. Other".into(), ..Setup::default() };
    let r = bench_out::report_with(&b, "", &typed);
    assert_eq!(r.settings, vec![("Operator".to_string(), "A. Other".to_string())]);
    // A folder without the file has no such lines.
    let (_g, b) = folder_bench("report-none", &[], "CH1 highest <= 4 V");
    assert!(bench_out::report(&b, "").settings.is_empty());
}

/// The window put the serial that it had read when the folder was opened back over the one that was corrected in an editor since.
#[test]
fn a_setup_file_that_was_corrected_since_is_not_written_over() {
    let f = Folder::new("setup-since", &[]);
    let file = f.0.join(SETUP);
    let three = |equipment: &str, operator: &str, unit: &str| Setup { equipment: equipment.into(), operator: operator.into(), unit: unit.into() };
    let was = three("DS1054Z", "A", "SN-1");
    let corrected = "Equipment: DS1054Z\nOperator: A\nUnit: SN-2\n";
    std::fs::write(&file, corrected).unwrap();
    // Also for boxes that are blank because the file was locked when the folder was opened.
    for (boxes, read) in [(was.clone(), was.clone()), (Setup::default(), Setup::default())] {
        assert_eq!(keep_setup(&f.0, &boxes, &read).unwrap(), Some(three("DS1054Z", "A", "SN-2")));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), corrected);
    }
    // The boxes say what the file says by now, or it has only another note: there is nothing to ask.
    let now = three("DS1054Z", "A", "SN-2");
    assert_eq!(keep_setup(&f.0, &now, &was).unwrap(), None);
    std::fs::write(&file, format!("# cert 4471\n{corrected}")).unwrap();
    assert_eq!(keep_setup(&f.0, &three("DS1054Z", "B", "SN-2"), &now).unwrap(), None);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "# cert 4471\nEquipment: DS1054Z\nOperator: B\nUnit: SN-2\n");
    // A box that a person emptied empties its line.
    assert_eq!(keep_setup(&f.0, &three("DS1054Z", "", "SN-2"), &three("DS1054Z", "B", "SN-2")).unwrap(), None);
    assert_eq!(read_setup(&f.0).unwrap(), three("DS1054Z", "", "SN-2"));
    // The boxes hold the only copy of a file that is gone.
    std::fs::remove_file(&file).unwrap();
    assert_eq!(keep_setup(&f.0, &was, &was).unwrap(), None);
    assert_eq!(read_setup(&f.0).unwrap(), was);
}

#[test]
fn a_changed_line_goes_into_its_box_unless_a_person_typed_there() {
    let three = |equipment: &str, operator: &str, unit: &str| Setup { equipment: equipment.into(), operator: operator.into(), unit: unit.into() };
    let (was, now) = (three("DS1054Z", "A", "SN-1"), three("MSO5074", "B", "SN-2"));
    assert_eq!(was.follow(&was, &was, &now), now);
    // The operator was typed and the equipment was emptied by a person.
    assert_eq!(three("", "C", "SN-1").follow(&was, &was, &now), three("", "C", "SN-2"));
    // Nothing could be read at first: an empty box is no answer of a person.
    let none = Setup::default();
    assert_eq!(none.follow(&none, &none, &now), now);
    assert_eq!(three("", "", "SN-9").follow(&none, &none, &now), three("MSO5074", "B", "SN-9"));
    // The serial came from the last handover and not from the file. It stays until the file has one.
    let handed = three("DS1054Z", "A", "SN-1");
    let file = three("DS1054Z", "A", "");
    assert_eq!(handed.follow(&handed, &file, &three("MSO5074", "A", "")), three("MSO5074", "A", "SN-1"));
    assert_eq!(handed.follow(&handed, &file, &three("DS1054Z", "A", "SN-2")).unit, "SN-2");
}

#[test]
fn saving_the_three_lines_keeps_every_other_line_of_the_file() {
    let f = Folder::new("setup-keep", &[]);
    let was = "# scope calibrated 2026-11-02, cert 4471\r\nEquipment: DS1054Z\r\nTemperature: 23 C\r\n";
    std::fs::write(f.0.join(SETUP), was).unwrap();
    let s = Setup { equipment: "DS1054Z".into(), operator: "X".into(), unit: String::new() };
    assert!(save_setup(&f.0, &s).unwrap());
    assert_eq!(std::fs::read_to_string(f.0.join(SETUP)).unwrap(), format!("{was}Operator: X\r\n"));
    assert_eq!(read_setup(&f.0).unwrap(), s);
    // The last line of a key counts, so that is the one that is changed. Serial stays Serial.
    std::fs::write(f.0.join(SETUP), "Operator: A\nSerial: SN-1\n# two probes\nOperator: B").unwrap();
    let s = Setup { equipment: String::new(), operator: "C".into(), unit: "SN-2".into() };
    assert!(save_setup(&f.0, &s).unwrap());
    assert_eq!(std::fs::read_to_string(f.0.join(SETUP)).unwrap(), "Operator: A\nSerial: SN-2\n# two probes\nOperator: C");
    assert_eq!(read_setup(&f.0).unwrap(), s);
}
