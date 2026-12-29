//! Jobs 136 "Schematic review against a checklist", 145 "Engineering change: edit, re-test, record revision" and 138 "Inspect a
//! product for conformance to its specification", each from the files through the command to what a person reads: the words, the
//! exit code and the saved file read back. The board and the captures are made up here, and every number is worked by hand.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("voltage-review-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn put(&self, name: &str, text: impl AsRef<[u8]>) -> &Dir {
        std::fs::create_dir_all(self.0.join(name).parent().unwrap()).unwrap();
        std::fs::write(self.0.join(name), text).unwrap();
        self
    }

    fn get(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
    }

    /// The exit code and all that was said. No KiCad of this computer takes part.
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).env("KICAD_FOOTPRINTS", "lib").env("HOME", &self.0).output().unwrap();
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// 5 V, 10k over 22k with FB in the middle, and a second divider of 1k and 2k with REF in its middle. All have footprints that
/// are in the library "lib".
fn board(d: &Dir, name: &str) {
    d.put("lib/Res.pretty/R_0603.kicad_mod", "(footprint \"R_0603\" (pad \"1\" smd rect) (pad \"2\" smd rect))\n");
    d.put("lib/Conn.pretty/Pin_2.kicad_mod", "(footprint \"Pin_2\" (pad \"1\" thru_hole rect) (pad \"2\" thru_hole oval))\n");
    let (code, said) = d.say(&["draw", name,
        "place Conn_2 at 50.8,50.8 mirror y value in footprint Conn:Pin_2", "place R at 76.2,54.61 value 10k footprint Res:R_0603", "place R at 76.2,67.31 value 22k footprint Res:R_0603",
        "wire J1.1 R1.1", "wire R1.2 R2.1", "label FB at 76.2,60.96", "wire R2.2 55.88,71.12 J1.2", "power +5V at R1.1", "power GND at R2.2",
        "place R at 101.6,54.61 value 1k footprint Res:R_0603", "place R at 101.6,67.31 value 2k footprint Res:R_0603",
        "wire R3.2 R4.1", "label REF at 101.6,60.96", "power +5V at R3.1", "power GND at R4.2", "power PWR_FLAG at R1.1", "power PWR_FLAG at R2.2"]);
    assert!(code < 2, "{said}");
}

/// Fills in the answer and the name of one row of a sheet.
fn answer(d: &Dir, file: &str, item: &str, with: &str) {
    let text: String = d.get(file).lines().map(|l| if l.starts_with(&format!("{item},")) { format!("{},{with}\n", l.trim_end_matches(',')) } else { format!("{l}\n") }).collect();
    d.put(file, text);
}

#[test]
fn row_136_a_review_with_open_items_never_passes() {
    let d = Dir::new("136");
    board(&d, "a.kicad_sch");
    d.put("points.txt", "# Our own list\nDecoupling as the data sheet asks\nReset has a pull-up\n");
    let go = || d.say(&["review", "a.kicad_sch", "--list", "points.txt", "--sheet", "review.csv"]);
    // The sheet is made, with 2 points, both open.
    let (code, said) = go();
    assert!(code == 5 && said.contains("Written: review.csv") && said.contains("2 points for a person: 0 closed, 2 open."), "{code} {said}");
    assert!(said.contains("[not checked] Person Decoupling as the data sheet asks. No answer yet."), "{said}");
    for held in ["Every component has a reference of its own", "Every component has a value", "Every component has a footprint", "Every pin is joined", "Pads of every footprint fit", "ERC of a.kicad_sch"] {
        assert!(said.lines().any(|l| l.starts_with("[PASS]") && l.contains(held)), "{held}: {said}");
    }
    let fresh = d.get("review.csv");
    // An answer without a name, a word that is no answer, and n/a without a reason close nothing.
    answer(&d, "review.csv", "1", "ok,,");
    answer(&d, "review.csv", "2", "looks fine,Ada,");
    let (code, said) = go();
    assert!(code == 5 && said.contains("0 closed, 2 open") && said.contains("no name under By") && said.contains("The answer \"looks fine\" is none of ok, not ok, n/a."), "{code} {said}");
    d.put("review.csv", &fresh);
    answer(&d, "review.csv", "1", "ok,Ada,");
    answer(&d, "review.csv", "2", "n/a,Ada,");
    assert!(go().1.contains("\"n/a\" needs a reason under Note."));
    // One open keeps it open; with both closed it rests on a person's word, which is still no PASS of Voltage.
    d.put("review.csv", &fresh);
    answer(&d, "review.csv", "1", "ok,Ada,");
    let (code, said) = go();
    assert!(code == 5 && said.contains("1 closed, 1 open") && said.contains("[by word]     Decoupling as the data sheet asks: \"ok\" by Ada"), "{code} {said}");
    answer(&d, "review.csv", "2", "n/a,Ada,no reset pin");
    let (code, said) = go();
    assert!(code == 5 && said.contains("2 closed, 0 open") && said.contains("No point is open in review.csv.") && !said.starts_with("All "), "{code} {said}");
    let done = d.get("review.csv");
    // A row that was taken out, a row that is there twice, changed words, a sheet that was cut.
    let lines: Vec<&str> = done.lines().collect();
    d.put("review.csv", lines.iter().filter(|l| !l.starts_with("2,")).map(|l| format!("{l}\n")).collect::<String>());
    let (code, said) = go();
    assert!(code == 5 && said.contains("made with 2 points, and 1 of them are in it once") && said.contains("0 closed"), "{code} {said}");
    d.put("review.csv", done.replace("Reset has a pull-up", "Reset is drawn"));
    assert!(go().1.contains("The words of a point were changed after the sheet was made."));
    d.put("review.csv", done.trim_end().trim_end_matches("End of sheet"));
    let (code, said) = go();
    assert!(code == 2 && said.contains("cut off"), "{code} {said}");
    // "not ok" fails it, also without a name.
    d.put("review.csv", &fresh);
    answer(&d, "review.csv", "2", "not ok,,no pull-up on U1");
    let (code, said) = go();
    assert!(code == 3 && said.contains("[FAIL]") && said.contains("no pull-up on U1"), "{code} {said}");
    // The schematic changes: the answers were for another version, and all points are open again.
    d.put("review.csv", &done).put("a.kicad_sch", d.get("a.kicad_sch").replace("\"22k\"", "\"33k\""));
    let (code, said) = go();
    assert!(code == 5 && said.contains("0 closed") && said.contains("another version of the schematic"), "{code} {said}");
    assert_eq!(d.get("review.csv"), done, "the sheet of a person is never written over");
}

#[test]
fn row_136_what_voltage_checks_itself_fails_the_review() {
    let d = Dir::new("136b");
    board(&d, "a.kicad_sch");
    let text = d.get("a.kicad_sch");
    // Without KiCad's library the footprints are open, and the standard list has 10 points.
    std::fs::remove_dir_all(d.0.join("lib")).unwrap();
    let (code, said) = d.say(&["review", "a.kicad_sch"]);
    assert!(code == 5 && said.contains("5 of 5 are not checked") && said.contains("10 points for a person: 0 closed, 10 open."), "{code} {said}");
    d.put("b.kicad_sch", text.replace("\"R4\"", "\"R3\""));
    let (code, said) = d.say(&["review", "b.kicad_sch"]);
    assert!(code == 3 && said.lines().any(|l| l.starts_with("[FAIL]") && l.contains("reference of its own") && l.contains("R3 (1k and 2k)")), "{code} {said}");
    // An empty sheet has no component: that is no PASS either.
    d.put("c.kicad_sch", "(kicad_sch (version 20231120) (uuid \"r\") (paper \"A4\") (lib_symbols))\n");
    let (code, said) = d.say(&["review", "c.kicad_sch"]);
    assert!(code == 5 || code == 2, "{code} {said}");
    assert!(!said.contains("[PASS]        Voltage Every component"), "{said}");
}

const TESTS: &str = "Test,On,Requirement\nFB voltage,FB,PWR-002\nReference voltage,REF,PWR-003\nBoot,U9,SYS-001\n";

#[test]
fn row_145_a_change_is_listed_with_what_it_touches_what_to_test_again_and_its_record() {
    // R2 goes from 22k to 33k. By hand: R2 lies on FB and GND. FB has R1 and R2, so those two are touched; through ground nothing
    // is followed, so REF with R3 and R4 is not. "FB voltage" is to be done again, "Reference voltage" is not, and "Boot" names
    // U9, which is not on the board, so nobody can tell and it counts as one to do again.
    let d = Dir::new("145");
    board(&d, "a.kicad_sch");
    d.put("b.kicad_sch", d.get("a.kicad_sch").replace("\"22k\"", "\"33k\"")).put("t.csv", TESTS);
    let more = ["change", "a.kicad_sch", "b.kicad_sch", "--tests", "t.csv", "--sheet", "retest.csv"];
    let (code, said) = d.say(&more);
    assert!(code == 5 && said.starts_with("1 changes, 2 nets and 2 components touched, 2 tests to do again, 1 not touched."), "{code} {said}");
    assert!(said.contains("Changed: R2: value from \"22k\" to \"33k\".") && said.contains("Touched nets: /FB, GND.\nTouched components: R1, R2."), "{said}");
    assert!(said.contains("FB voltage [PWR-002] (touched: FB). It was not done again yet.") && said.contains("Boot [SYS-001] (the new schematic has no net and no component called U9)"), "{said}");
    assert!(said.contains("Not touched, as far as the wires show: Reference voltage [PWR-003]."), "{said}");
    // The record says that it is open.
    let record = |rev: &str| d.say(&[&more[..], &["--record", "rev.csv", "--rev", rev, "--by", "Ada", "--why", "FB too low"]].concat());
    let (code, said) = record("B");
    assert!(code == 5 && said.contains("Recorded in rev.csv: revision B, Open: 2 not checked, 0 passed on a person's word."), "{code} {said}");
    // The tests are done: one passes, one fails, and then both pass. That is a person's word.
    answer(&d, "retest.csv", "1", "ok,Ada,3.84 V");
    answer(&d, "retest.csv", "2", "not ok,Ada,");
    let (code, said) = record("B");
    assert!(code == 3 && said.contains("FAIL: 1 failed, 0 not checked, 1 passed on a person's word"), "{code} {said}");
    d.put("retest.csv", d.get("retest.csv").replace("not ok,Ada", "ok,Ada"));
    let (code, said) = record("B");
    assert!(code == 5 && said.contains("All 2 tests passed on a person's word") && said.contains("[by word]     FB voltage [PWR-002]"), "{code} {said}");
    // The record read back: three lines of the same change, with who, why, both versions and the state each time.
    let rows = voltage::csv::read_text(&d.get("rev.csv"));
    assert_eq!(rows.iter().map(|r| r[0].as_str()).collect::<Vec<_>>(), ["Revision", "B", "B", "B"]);
    assert_eq!((rows[1][2].as_str(), rows[1][3].as_str(), rows[1][6].as_str()), ("Ada", "FB too low", "R2: value from \"22k\" to \"33k\""));
    assert!(rows[1][8].starts_with("Open") && rows[2][8].starts_with("FAIL") && rows[3][8].starts_with("All 2") && rows[1][4] != rows[1][5] && rows[1][4].len() == 64);
    // The same name for another change is refused, and a change after an unrecorded one is said.
    d.put("c.kicad_sch", d.get("b.kicad_sch").replace("\"2k\"", "\"3k\"")).put("e.kicad_sch", d.get("b.kicad_sch").replace("\"2k\"", "\"4k\""));
    let next = |from: &str, to: &str, rev: &str| d.say(&["change", from, to, "--tests", "t.csv", "--record", "rev.csv", "--rev", rev, "--by", "Ada", "--why", "x"]);
    let before = d.get("rev.csv");
    let (code, said) = next("b.kicad_sch", "c.kicad_sch", "B");
    assert!(code == 2 && said.contains("Give this one another name") && d.get("rev.csv") == before, "{code} {said}");
    let (code, said) = next("c.kicad_sch", "e.kicad_sch", "C");
    assert!(code == 5 && said.contains("a change between them that nobody recorded"), "{code} {said}");
    // A record that was cut is not written to.
    d.put("rev.csv", &before[..before.len() - 9]);
    let (code, said) = next("b.kicad_sch", "c.kicad_sch", "C");
    assert!(code == 2 && said.contains("not a whole revision record") && d.get("rev.csv") == before[..before.len() - 9], "{code} {said}");
}

#[test]
fn row_145_nothing_is_passed_over_in_silence() {
    let d = Dir::new("145b");
    board(&d, "a.kicad_sch");
    let text = d.get("a.kicad_sch");
    // The same, and only a word on the sheet: nothing to test, and it says so.
    d.put("same.kicad_sch", &text).put("moved.kicad_sch", format!("{}(text \"note\" (at 10 10 0) (uuid \"t\")))\n", &text[..text.rfind(')').unwrap()]));
    assert_eq!(d.say(&["change", "a.kicad_sch", "same.kicad_sch"]), (0, "The two files are the same.\n".into()));
    let (code, said) = d.say(&["change", "a.kicad_sch", "moved.kicad_sch"]);
    assert!(code == 0 && said.starts_with("No component, value, footprint, field or connection changed."), "{code} {said}");
    // The label REF becomes AREF: the same pins, another name. The test that names REF finds it in the old version.
    d.put("name.kicad_sch", text.replace("\"REF\"", "\"AREF\"")).put("t.csv", TESTS);
    let (code, said) = d.say(&["change", "a.kicad_sch", "name.kicad_sch", "--tests", "t.csv"]);
    assert!(code == 5 && said.contains("Net /REF is called /AREF now, with the same pins.") && said.contains("Reference voltage [PWR-003] (touched: REF)"), "{code} {said}");
    // The wire from R1 to R2 is cut: by hand, R1 pin 2 leaves FB, where the label and R2 stay or the other way round.
    d.put("cut.kicad_sch", text.replace("\"FB\"", "\"FBX\""));
    let (code, said) = d.say(&["change", "a.kicad_sch", "cut.kicad_sch"]);
    assert!(code == 5 && said.contains("/FBX") && said.contains("there is no list of tests"), "{code} {said}");
    // A net that no test names is said.
    d.put("ref.kicad_sch", text.replace("\"2k\"", "\"3k\"")).put("few.csv", "Test,On\nFB voltage,FB\n");
    let (code, said) = d.say(&["change", "a.kicad_sch", "ref.kicad_sch", "--tests", "few.csv"]);
    assert!(code == 5 && said.contains("[not checked] Net /REF. It is touched, and no test names it or a component on it."), "{code} {said}");
    // Lists that cannot be read: no columns, a name twice, cut off, empty.
    for (list, why) in [("a,b\n1,2\n", "columns Test and On"), ("Test,On\nX,FB\nX,REF\n", "two tests called"), ("Test,On\nX,FB", "cut off"), ("Test,On\n", "no test"), ("", "")] {
        d.put("bad.csv", list);
        let (code, said) = d.say(&["change", "a.kicad_sch", "ref.kicad_sch", "--tests", "bad.csv"]);
        assert!(code == 2 && said.contains(why), "{list:?}: {code} {said}");
    }
}

/// A capture of two channels, 100 points: `v` is all of CH1, and CH2 is 1.8 V.
fn capture(v: f64) -> String {
    (0..100).fold("Time (s),CH1 (V),CH2 (V)\n".to_string(), |o, i| o + &format!("{:.6},{v:.4},1.8000\n", i as f64 * 1e-6))
}

const LIST: &str = "ID,Requirement\nPWR-001,The 3.3 V rail is 3.2 V to 3.4 V\nPWR-002,The 1.8 V rail is 1.7 V to 1.9 V\n";
const HOLD: &str = "accuracy 0.1 %\nCH1 mean 3.2..3.4 V [PWR-001]\nCH2 mean 1.7..1.9 V [PWR-002]\n";

#[test]
fn row_138_every_requirement_has_its_result_or_is_not_checked() {
    let d = Dir::new("138");
    d.put("req.csv", LIST).put("unit/rail.csv", capture(3.3)).put("unit/limits.txt", HOLD);
    let go = || d.say(&["conform", "req.csv", "unit"]);
    // CH1 is 3.3 V and CH2 1.8 V all the way, so both means are inside.
    let (code, said) = go();
    assert!(code == 0 && said.starts_with("All 2 checks passed\n2 requirements, 2 with a result."), "{code} {said}");
    assert!(said.lines().any(|l| l.starts_with("[PASS]") && l.contains("PWR-001 The 3.3 V rail is 3.2 V to 3.4 V: 1 result passed") && l.contains("3.3 V")), "{said}");
    // The table goes out with each limit beside its requirement, and is read back.
    assert_eq!(d.say(&["conform", "req.csv", "unit", "--to", "c.html"]).0, 0);
    let page = d.get("c.html");
    assert!(page.contains("Each requirement with its results") && page.contains("CH1 mean 3.2..3.4 V") && page.contains("rail.csv"), "{page}");
    // A requirement that no limit names: it is not checked, and so is the whole.
    d.put("req.csv", format!("{LIST}EMC-001,Radiated emissions are inside class B\n"));
    let (code, said) = go();
    assert!(code == 5 && said.contains("[not checked] EMC-001 Radiated emissions are inside class B. No result: no limit in limits.txt names EMC-001.") && said.starts_with("Not everything was checked: 2 of 3"), "{code} {said}");
    // A limit whose channel is in no file has no result either.
    d.put("req.csv", LIST).put("unit/limits.txt", HOLD.replace("CH2 mean", "CH7 mean"));
    let (code, said) = go();
    assert!(code == 5 && said.lines().any(|l| l.starts_with("[not checked] PWR-002")), "{code} {said}");
    // One of two results fails: 3.5 V in a second capture is over 3.4 V. The good first one does not answer for it.
    d.put("unit/limits.txt", HOLD).put("unit/warm.csv", capture(3.5));
    let (code, said) = go();
    assert!(code == 3 && said.lines().any(|l| l.starts_with("[FAIL]") && l.contains("PWR-001") && l.contains("1 of 2 results failed") && l.contains("warm")), "{code} {said}");
    assert!(said.lines().any(|l| l.starts_with("[PASS]") && l.contains("PWR-002")), "{said}");
}

#[test]
fn row_138_two_products_an_unknown_id_and_a_bad_list_never_pass() {
    let d = Dir::new("138b");
    d.put("req.csv", LIST).put("unit/board-01_rail.csv", capture(3.3)).put("unit/board-02_rail.csv", capture(3.3)).put("unit/limits.txt", HOLD);
    let go = || d.say(&["conform", "req.csv", "unit"]);
    let (code, said) = go();
    assert!(code == 5 && said.contains("The captures name 2 boards") && !said.contains("[PASS]"), "{code} {said}");
    std::fs::remove_file(d.0.join("unit/board-02_rail.csv")).unwrap();
    assert_eq!(go().0, 0);
    // A limit that names an ID which the list does not have, as after a typing error.
    d.put("unit/limits.txt", format!("{HOLD}CH1 max <= 3.6 V [PWR-01]\n"));
    let (code, said) = go();
    assert!(code == 5 && said.contains("PWR-01: a limit in limits.txt names it, and the list of requirements does not have it."), "{code} {said}");
    // A limit without a requirement that fails is not kept quiet.
    d.put("unit/limits.txt", format!("{HOLD}CH1 max <= 3.0 V\n"));
    let (code, said) = go();
    assert!(code == 5 && said.contains("this limit failed") && said.contains("names no requirement"), "{code} {said}");
    d.put("unit/limits.txt", HOLD);
    // Requirements without words, and lists that cannot be read.
    d.put("req.csv", "ID,Requirement,Owner\nPWR-001,,Ada\n");
    let (code, said) = go();
    assert!(code == 5 && said.contains("The list has no words for it") && said.contains("Columns of the list that were not read: Owner."), "{code} {said}");
    for (list, why) in [("", ""), ("ID,Requirement\n", "no requirement"), ("Name,Text\nA,b\n", "columns ID and Requirement"), ("ID,Requirement\nA-1,x\na-1,y\n", "stands in it twice"), ("ID,Requirement\n,x\n", "has the ID \"\""), ("ID,Requirement\nA-1,x", "cut off")] {
        d.put("req.csv", list);
        let (code, said) = go();
        assert!(code == 2 && said.contains(why), "{list:?}: {code} {said}");
    }
}

#[test]
fn row_137_a_review_is_signed_off_before_a_respin() {
    let d = Dir::new("137");
    board(&d, "a.kicad_sch");
    d.put("points.txt", "Decoupling as the data sheet asks\n").put("act.csv", "Action,Owner,State,Closed by\nWiden the 5 V track,Ben,closed,Ben\nAdd a test point on REF,Ada,open,\n");
    let go = |file: &str| d.say(&["review", file, "--list", "points.txt", "--sheet", "review.csv", "--actions", "act.csv", "--sign", "sign.txt", "--to", "r.html", "--force"]);
    // Names without a version, and nobody who approved it.
    d.put("sign.txt", "Prepared by: Ada Ray | 2026-12-20\nChecked by: Ben Lee | 2026-12-21\n");
    let (code, said) = go("a.kicad_sch");
    assert!(code == 5 && said.contains("[not checked] Person Action: Add a test point on REF. It is open, with Ada.") && said.contains("Action: Widen the 5 V track: closed by Ben"), "{code} {said}");
    assert!(said.contains("[not checked] Sign-off Approved by. No name, or no date.") && said.contains("[not checked] Sign-off the version that is signed."), "{said}");
    let version = said.lines().find_map(|l| l.strip_prefix("Version of the schematic: ")).unwrap().to_string();
    assert_eq!(version.len(), 12);
    // All is closed and signed for this version. It rests on people's words, so it is still no PASS of Voltage.
    answer(&d, "review.csv", "1", "ok,Ada,");
    d.put("act.csv", d.get("act.csv").replace("Ada,open,", "Ada,closed,Ada"));
    d.put("sign.txt", format!("{}Approved by: Cy Orr | 2026-12-22\nStatement: Version {version} is released for revision C.\n", d.get("sign.txt")));
    let (code, said) = go("a.kicad_sch");
    assert!(code == 5 && !said.contains("[not checked]") && !said.contains("[FAIL]") && said.contains("Approved by: Cy Orr 2026-12-22") && said.contains("1 closed, 0 open"), "{code} {said}");
    let page = d.get("r.html");
    assert!(page.contains("Cy Orr") && page.contains(&version), "{page}");
    // The schematic changes: the answers and the signatures were for another version.
    d.put("b.kicad_sch", d.get("a.kicad_sch").replace("\"22k\"", "\"33k\""));
    let (code, said) = go("b.kicad_sch");
    assert!(code == 5 && said.contains("another version of the schematic") && said.contains("so these names may be for another one"), "{code} {said}");
    // An action that is closed by nobody is open.
    d.put("act.csv", d.get("act.csv").replace("closed,Ben", "closed,"));
    assert!(go("a.kicad_sch").1.contains("It is closed, with no name under Closed by."));
}

#[test]
fn row_130_the_tests_to_do_again_after_a_change() {
    // R3 goes from 1k to 1k5. By hand: R3 lies on +5V and REF. REF has R3 and R4, +5V has J1, R1 and R3. So the test on REF and
    // the one on J1 are to be done again. FB is on neither net, so its test is not.
    let d = Dir::new("130");
    board(&d, "a.kicad_sch");
    d.put("b.kicad_sch", d.get("a.kicad_sch").replace("\"1k\"", "\"1k5\"")).put("t.csv", "Test,On,Requirement\nFB voltage,FB,PWR-002\nReference voltage,REF,PWR-003\nInput current,J1,PWR-004\n");
    let go = || d.say(&["change", "a.kicad_sch", "b.kicad_sch", "--tests", "t.csv", "--sheet", "retest.csv"]);
    let (code, said) = go();
    assert!(code == 5 && said.contains("2 tests to do again, 1 not touched.") && said.contains("Reference voltage [PWR-003] (touched: REF). It was not done again yet.") && said.contains("Input current [PWR-004] (touched: J1). It was not done again yet."), "{code} {said}");
    assert!(said.contains("Not touched, as far as the wires show: FB voltage [PWR-002]."), "{said}");
    // The list is kept as a sheet: a test that failed fails it, and the open one stays open.
    let sheet = d.get("retest.csv");
    assert!(sheet.contains("Reference voltage") && sheet.contains("Input current") && !sheet.contains("FB voltage"), "{sheet}");
    answer(&d, "retest.csv", "1", "not ok,Ada,3.1 V");
    let (code, said) = go();
    assert!(code == 3 && said.contains("[FAIL]") && said.contains("It was not done again yet."), "{code} {said}");
}

/// A sheet that was saved empty has no net and no component. Nothing was found on it because there was nothing to look at.
#[test]
fn a_review_of_an_empty_sheet_passes_nothing() {
    let d = Dir::new("empty");
    d.put("e.kicad_sch", "(kicad_sch (version 20230121) (generator \"eeschema\") (uuid \"e\") (paper \"A4\") (lib_symbols))\n");
    let (code, said) = d.say(&["review", "e.kicad_sch"]);
    assert!(code == 5 && !said.contains("[PASS]") && !said.contains("none found"), "{code} {said}");
    assert!(said.lines().any(|l| l.starts_with("[not checked]") && l.contains("ERC of e.kicad_sch") && l.contains("nothing to look at")), "{said}");
}
