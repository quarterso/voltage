//! What somebody who opens Voltage for the first time runs into. Each test is one of those, driven in GPUI's test
//! window. The window is opened and asked the way a person would, and its words and its layout are read.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};

use crate::state::{Below, Volt};

fn window(cx: &mut TestAppContext) -> (Entity<Volt>, &mut VisualTestContext) {
    cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
    cx.add_window_view(|window, cx| Volt::new(None, window, cx))
}

fn settle(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
}

fn place(cx: &mut VisualTestContext, name: String) -> Bounds<Pixels> {
    cx.debug_bounds(Box::leak(name.clone().into_boxed_str())).unwrap_or_else(|| panic!("{name} is not drawn"))
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("voltage-ui-first-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The captures of one board with its limits: six verdicts, one FAIL and one Not checked.
fn captures(tag: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../voltage/tests/data/units/board-01");
    let dir = temp(tag).join("board-01");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(from.join("rail.csv"), dir.join("rail.csv")).unwrap();
    let limits = std::fs::read_to_string(from.join("limits.txt")).unwrap();
    std::fs::write(dir.join("limits.txt"), format!("{limits}CH2 max <= 3.6 V\n")).unwrap();
    let mut clock = String::from("Time (s),CH1 (V),CH2 (V)\n");
    for k in 0..100 {
        clock += &format!("{:.5},5.000,{:.3}\n", f64::from(k) * 1e-5, 3.3 * f64::from(k.min(50)) / 50.);
    }
    std::fs::write(dir.join("clock.csv"), clock).unwrap();
    dir
}

/// One channel that rises over 2 ms, as a scope writes it.
fn capture(tag: &str) -> PathBuf {
    let file = temp(tag).join("scope.csv");
    let mut t = String::from("Time (s),CH1 (V)\n");
    for k in 0..200 {
        t += &format!("{:.5},{:.3}\n", f64::from(k) * 1e-5, f64::from(k) / 100.);
    }
    std::fs::write(&file, t).unwrap();
    file
}

fn sample(v: &Entity<Volt>, cx: &mut VisualTestContext, id: &str) {
    v.update(cx, |v, cx| v.open_sample(voltage::samples::SAMPLES.iter().find(|s| s.id == id).unwrap(), cx));
    settle(cx);
}

fn schematic(tag: &str) -> PathBuf {
    let file = temp(tag).join("board.kicad_sch");
    std::fs::write(&file, include_str!("../../voltage/tests/data/simulate/board.kicad_sch")).unwrap();
    file
}

fn said(v: &Entity<Volt>, cx: &mut VisualTestContext) -> (String, bool) {
    v.read_with(cx, |v, _| v.notice.clone().unwrap_or_default())
}

/// Names of the curves in the chart under the sheet.
fn curves(v: &Entity<Volt>, cx: &mut VisualTestContext) -> Vec<String> {
    v.read_with(cx, |v, cx| v.chart.read(cx).curves.iter().map(|c| c.name.to_string()).collect())
}

/// PASS, FAIL and Not checked are what the page of captures is for. They stand inside the window at its usual size and at
/// its smallest.
#[gpui::test]
fn every_verdict_of_a_capture_is_seen_in_the_window(cx: &mut TestAppContext) {
    let dir = captures("verdicts");
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&dir, cx));
    settle(cx);
    for wide in [1360., 960., 1600.] {
        cx.simulate_resize(size(px(wide), px(800.)));
        cx.run_until_parked();
        for i in 0..6 {
            let (row, word) = (place(cx, format!("verdict {i}")), place(cx, format!("result {i}")));
            assert!(word.right() <= row.right() && word.right() <= px(wide), "window {wide}: the result of row {i} ends at {:?}, the row at {:?}", word.right(), row.right());
        }
    }
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// At the smallest window every tab under the sheet can still be pressed.
#[gpui::test]
fn every_tab_under_the_sheet_is_seen_in_a_narrow_window(cx: &mut TestAppContext) {
    let (v, cx) = window(cx);
    sample(&v, cx, "divider");
    cx.simulate_resize(size(px(960.), px(600.)));
    cx.run_until_parked();
    let below = place(cx, "below".into());
    for tab in ["Curves", "Steps", "Lab table", "Problems", "Limits", "Ratings", "Netlist", "Ask"] {
        let b = place(cx, format!("tab {tab}"));
        assert!(b.left() >= below.left() && b.right() <= below.right() && b.bottom() <= below.bottom(), "{tab}: {b:?} is outside {below:?}");
    }
}

/// A menu holds only what does something on what is in front.
#[gpui::test]
fn the_menus_hold_only_what_does_something(cx: &mut TestAppContext) {
    let sch = schematic("menus");
    let (v, cx) = window(cx);
    let offered = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.offered());
    let check = |front: &str, list: Vec<&str>, has: &[&str], not: &[&str]| {
        for id in has {
            assert!(list.contains(id), "{front}: {id} is missing from the menus");
        }
        for id in not {
            assert!(!list.contains(id), "{front}: {id} does nothing here and is in the menus");
        }
    };
    let start = offered(&v, cx);
    check("start", start, &["file.new", "file.open", "view.sums", "app.settings", "help.about"], &["file.save", "file.save-as", "edit.undo", "run", "part.res", "view.fit", "view.commands"]);
    sample(&v, cx, "divider");
    let circuit = offered(&v, cx);
    check("circuit", circuit, &["file.save", "file.report", "edit.undo", "run", "run.all", "part.res", "view.fit", "view.steps"], &["tool.power", "tool.no-connect", "edit.value", "edit.flip-down", "edit.annotate", "edit.annotate-all", "view.commands", "run.stop", "view.next", "view.last"]);
    v.update_in(cx, |v, _, cx| v.open(&sch, cx));
    settle(cx);
    let board = offered(&v, cx);
    check("KiCad file", board, &["file.open"], &["file.save", "edit.undo", "run", "view.fit", "part.res", "tool.wire"]);
    v.update_in(cx, |v, _, cx| v.new_paper(cx));
    settle(cx);
    let paper = offered(&v, cx);
    check("board schematic", paper, &["file.save", "tool.power", "edit.value", "view.commands"], &["run", "edit.copy", "part.voltage", "view.steps"]);
}

/// A report is of what is in front. On the page of a KiCad file, Ctrl+E wrote one of the drawing that was open before.
#[gpui::test]
fn a_report_is_never_of_a_drawing_that_is_not_in_front(cx: &mut TestAppContext) {
    let sch = schematic("report");
    let (v, cx) = window(cx);
    sample(&v, cx, "divider");
    v.update_in(cx, |v, _, cx| v.open(&sch, cx));
    settle(cx);
    assert!(v.read_with(cx, |v, _| v.bench.is_some()), "the KiCad file is in front");
    assert!(!v.read_with(cx, |v, _| v.offered().contains(&"file.report")), "Save report is in the menu of a KiCad file");
    v.update_in(cx, |v, w, cx| v.command("file.report", w, cx));
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_new_path(), "a report of the hidden drawing was about to be written");
}

/// A parts list is a CSV file too. It was said to have no rows.
#[gpui::test]
fn a_parts_list_is_called_a_parts_list(cx: &mut TestAppContext) {
    let file = temp("bom").join("bom.csv");
    std::fs::write(&file, "Reference,Value,Footprint,Qty\nR1,10k,R_0402,1\nC1,100nF,C_0402,1\n").unwrap();
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&file, cx));
    settle(cx);
    let (text, good) = said(&v, cx);
    assert!(!good && text.contains("bom.csv is a parts list") && !text.contains("no rows"), "{text}");
}

/// A capture laid over a drawing that has no run in time cannot be seen, and that is said. Over a sweep it was drawn with
/// seconds on an axis of volts.
#[gpui::test]
fn a_capture_that_cannot_be_drawn_is_said_to_be_so(cx: &mut TestAppContext) {
    let file = capture("unseen");
    let (v, cx) = window(cx);
    sample(&v, cx, "divider");
    v.update_in(cx, |v, _, cx| v.add_measured(&file, cx));
    settle(cx);
    let (text, good) = said(&v, cx);
    assert!(!good && text.contains("not shown") && text.contains("Time"), "{text}");
    v.update_in(cx, |v, _, cx| {
        v.desk.set_command(".dc V1 0 10 1");
        v.changed(cx);
        v.run(Duration::ZERO, cx);
    });
    settle(cx);
    assert!(v.read_with(cx, |v, _| v.plot().is_some_and(|p| p.axis_unit == "V")), "a sweep is on show");
    let shown = curves(&v, cx);
    assert!(!shown.is_empty() && !shown.iter().any(|n| n.ends_with("measured")), "seconds on an axis of volts: {shown:?}");
}

/// A capture that is dropped beside the sheet, or on the page of captures, was called a broken drawing.
#[gpui::test]
fn a_dropped_capture_is_never_called_a_broken_drawing(cx: &mut TestAppContext) {
    let dir = captures("drop");
    let file = capture("dropped");
    let (v, cx) = window(cx);
    sample(&v, cx, "rc");
    v.update_in(cx, |v, _, cx| v.open(&file, cx));
    settle(cx);
    let text = said(&v, cx).0;
    assert!(!text.contains("LTspice"), "on a circuit: {text}");
    assert!(curves(&v, cx).iter().any(|n| n.ends_with("measured")), "on a circuit it is laid over the curves: {:?}", curves(&v, cx));
    v.update_in(cx, |v, _, cx| v.open(&dir, cx));
    settle(cx);
    v.update_in(cx, |v, _, cx| v.open(&dir.join("rail.csv"), cx));
    settle(cx);
    let text = said(&v, cx).0;
    assert!(!text.contains("LTspice"), "on the captures: {text}");
    assert!(v.read_with(cx, |v, _| v.captures.as_ref().is_some_and(|k| k.folder == dir)), "the captures of its folder are on show");
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// One capture dropped on the first page opens with its numbers, and leaves what else lies in its folder alone. It was told to
/// put it in a folder first.
#[gpui::test]
fn one_capture_dropped_on_the_first_page_shows_its_numbers(cx: &mut TestAppContext) {
    let file = capture("alone");
    let dir = file.parent().unwrap().to_path_buf();
    std::fs::write(dir.join("bank.csv"), "Date,Amount\nMonday,3\n").unwrap();
    std::fs::write(dir.join("other.tsv"), std::fs::read_to_string(&file).unwrap().replace(',', "\t")).unwrap();
    let (v, cx) = window(cx);
    let on_show = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.captures.as_ref().map(|k| (k.at.clone(), k.name(), k.files())));
    v.update_in(cx, |v, _, cx| v.open(&file, cx));
    settle(cx);
    assert_eq!(on_show(&v, cx), Some((file.clone(), "scope.csv".into(), vec!["scope.csv".into()])), "{:?}", said(&v, cx));
    place(cx, "row 0".into());
    assert!(place(cx, "curve-panel".into()).size.height > px(0.));
    // The window comes back, and nothing changed.
    v.update(cx, |v, cx| v.look_at_captures(cx));
    settle(cx);
    assert_eq!(on_show(&v, cx).unwrap().2, ["scope.csv"]);
    // One capture is no board, and nothing is written.
    v.update(cx, |v, cx| v.hand_over_captures(cx));
    settle(cx);
    assert!(said(&v, cx).0.contains("One capture is open"), "{:?}", said(&v, cx));
    assert!(!dir.join("measured.quarter.txt").exists());
    // The next one is opened by itself too.
    v.update_in(cx, |v, _, cx| v.open(&dir.join("other.tsv"), cx));
    settle(cx);
    assert_eq!(on_show(&v, cx).unwrap().2, ["other.tsv"]);
    // One press goes to the folder.
    let button = place(cx, "its-folder".into());
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    settle(cx);
    let (at, _, files) = on_show(&v, cx).unwrap();
    assert_eq!((at, files), (dir.clone(), vec!["bank.csv".to_string(), "other.tsv".into(), "scope.csv".into()]));
    assert!(cx.debug_bounds("its-folder").is_none(), "the folder is open already");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Files that the folder reads and the first page did not open as a capture: a DHO800 with its time only in the head came up as
/// logic without a wire, and a table with decimal commas and two channels was refused.
#[gpui::test]
fn a_capture_opens_by_itself_when_the_folder_reads_it(cx: &mut TestAppContext) {
    let dir = capture("kinds").parent().unwrap().to_path_buf();
    let dho = (0..500).fold("CH1V,t0 =-5.000000e-04, tInc = 2.000000e-06,\n".to_string(), |a, i| a + &format!("{:e},,\n", if i % 100 < 50 { 0.0046 } else { 3.3 }));
    let comma = (0..500).fold("Time;Channel A;Channel B\n(us);(mV);(V)\n\n".to_string(), |a, i| a + &format!("{},50;0,0{};1,5\n", i, 10 + i % 7));
    let long = (0..9000).fold("Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:.6},{}\n", f64::from(i) * 1e-6, if i < 8500 { 0. } else { 3.3 }));
    let logic = "Time [s],Clock,Reset\n0.0,0,1\n0.001,1,1\n0.002,0,0\n";
    let (v, cx) = window(cx);
    for (name, text, channels) in [("dho.csv", &dho, 1), ("comma.csv", &comma, 2), ("long.csv", &long, 1)] {
        std::fs::write(dir.join(name), text).unwrap();
        v.update_in(cx, |v, _, cx| v.open(&dir.join(name), cx));
        settle(cx);
        assert_eq!(v.read_with(cx, |v, _| v.captures.as_ref().map(|k| k.name())), Some(name.to_string()), "{:?}", said(&v, cx));
        place(cx, format!("row {}", channels - 1).into());
        assert!(cx.debug_bounds(Box::leak(format!("row {channels}").into_boxed_str())).is_none(), "{name}");
    }
    // The table of a logic analyser is still one.
    std::fs::write(dir.join("logic.csv"), logic).unwrap();
    v.update_in(cx, |v, _, cx| v.open(&dir.join("logic.csv"), cx));
    settle(cx);
    assert!(v.read_with(cx, |v, _| v.captures.is_none() && v.chip.is_some()), "{:?}", said(&v, cx));
    // With a limit for one channel the other one still has its line and its curve.
    std::fs::write(dir.join("limits.txt"), "Channel B max <= 2 V\n").unwrap();
    v.update_in(cx, |v, _, cx| v.open(&dir.join("comma.csv"), cx));
    settle(cx);
    let row = place(cx, "row 0".into());
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    settle(cx);
    assert_eq!(v.read_with(cx, |v, _| v.captures.as_ref().and_then(|k| k.on_show())), Some("Channel A".to_string()));
    // A capture that is still being read does not come up over the folder that was opened after it.
    v.update_in(cx, |v, _, cx| {
        v.open_design(&dir.join("long.csv"), cx);
        v.open(&dir, cx);
    });
    settle(cx);
    assert_eq!(v.read_with(cx, |v, _| v.captures.as_ref().map(|k| k.at.clone())), Some(dir.clone()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A measured curve that was laid over the sheet can be taken away again, without opening the drawing anew.
#[gpui::test]
fn a_measured_curve_can_be_taken_away(cx: &mut TestAppContext) {
    let file = capture("away");
    let (v, cx) = window(cx);
    sample(&v, cx, "rc");
    cx.simulate_resize(size(px(1360.), px(860.)));
    v.update_in(cx, |v, _, cx| v.add_measured(&file, cx));
    settle(cx);
    assert!(curves(&v, cx).iter().any(|n| n.ends_with("measured")), "{:?}", curves(&v, cx));
    let button = place(cx, "measured-x".into());
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    settle(cx);
    let shown = curves(&v, cx);
    assert!(!shown.is_empty() && !shown.iter().any(|n| n.ends_with("measured")), "{shown:?}");
    assert!(v.read_with(cx, |v, _| v.measured.is_empty()));
}

/// Run on the start page, and a report from the calculators that lie over a circuit, do nothing: both say why, and no
/// report of the circuit behind is written.
#[gpui::test]
fn a_press_that_does_nothing_says_why(cx: &mut TestAppContext) {
    let (v, cx) = window(cx);
    v.update_in(cx, |v, w, cx| v.command("run", w, cx));
    let (text, good) = said(&v, cx);
    assert!(!good && text.contains("No circuit is open"), "{text}");
    sample(&v, cx, "divider");
    v.update_in(cx, |v, w, cx| {
        v.open_sums(cx);
        v.command("file.report", w, cx);
    });
    cx.run_until_parked();
    let (text, good) = said(&v, cx);
    assert!(!good && text.contains("no simulation report"), "{text}");
    assert!(!cx.did_prompt_for_new_path(), "a report of the circuit behind the calculators was about to be written");
}

/// A drawing whose file may be cut off opened without a word and showed PASS. The cut is after a whole line on purpose:
/// nothing but the missing line break tells it. Saved by a person who looked at it, it is checked.
#[gpui::test]
fn a_drawing_that_may_be_cut_off_has_no_pass_until_it_is_saved(cx: &mut TestAppContext) {
    let file = temp("cut").join("rc.asc");
    let sheet = voltage::samples::SAMPLES.iter().find(|s| s.id == voltage::samples::WORKED).unwrap().sheet();
    std::fs::write(&file, sheet.write().trim_end()).unwrap();
    let words = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.limits.verdicts.iter().map(|x| x.answer.word()).collect::<Vec<_>>());
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&file, cx));
    settle(cx);
    let (text, good) = said(&v, cx);
    assert!(!good && text.contains("no line break at its end"), "{text}");
    assert_eq!(words(&v, cx), ["Not checked"; 3], "the two limits and the drawing itself");
    v.update_in(cx, |v, _, cx| v.run_spread(cx));
    settle(cx);
    assert!(v.read_with(cx, |v, _| v.spread.result.is_none() && v.spread.refused.as_ref().is_some_and(|w| w.starts_with("Not checked"))));
    v.update_in(cx, |v, _, cx| v.save(false, cx));
    settle(cx);
    assert_eq!(words(&v, cx), ["PASS", "FAIL"]);
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// A person who kept a limit beside a drawing that may be cut off was taken to say that the drawing is whole: its file got the
/// missing line break, and every check of it passed.
#[gpui::test]
fn saving_only_the_limits_does_not_call_a_cut_drawing_whole(cx: &mut TestAppContext) {
    let file = temp("cut-limits").join("rc.asc");
    let sheet = voltage::samples::SAMPLES.iter().find(|s| s.id == voltage::samples::WORKED).unwrap().sheet();
    let text = sheet.write().trim_end().to_string();
    std::fs::write(&file, &text).unwrap();
    let words = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.limits.verdicts.iter().map(|x| x.answer.word()).collect::<Vec<_>>());
    let (v, cx) = window(cx);
    for (closing, limit) in [(false, "V(out) max <= 9 V"), (true, "V(out) max <= 8 V")] {
        v.update_in(cx, |v, _, cx| v.open(&file, cx));
        settle(cx);
        v.update_in(cx, |v, w, cx| {
            v.limits.text.update(cx, |a, cx| a.set(limit, cx));
            if closing {
                // Not written yet: the question is about the limits.
                assert_eq!(v.close_question(cx).as_deref(), Some("the limits of \"rc\""));
                v.left_by(0, |_, _| {}, cx);
            } else {
                // As the box does at each key.
                v.keep_limits(cx);
                v.command("file.save", w, cx);
            }
        });
        settle(cx);
        assert_eq!(std::fs::read_to_string(file.with_extension("limits.txt")).unwrap(), limit);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text, "the drawing was written, closing: {closing}");
        let now = words(&v, cx);
        assert!(v.read_with(cx, |v, _| v.cut) && !now.is_empty() && now.iter().all(|w| *w == "Not checked"), "closing: {closing}: {now:?}");
        let (told, good) = said(&v, cx);
        assert!(!good && told.contains("use Save as"), "{told}");
    }
    // A limit that came back after a crash was not typed in this window. The first Save keeps it, and the second one still does
    // not say that the drawing is whole.
    v.update_in(cx, |v, _, cx| v.open(&file, cx));
    settle(cx);
    v.update_in(cx, |v, _, cx| {
        v.limits.text.update(cx, |a, cx| a.set("V(out) max <= 9 V", cx));
        v.typed_beside = false;
        v.save(false, cx);
        v.save(false, cx);
    });
    settle(cx);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text, "the second Save wrote the drawing");
    assert!(v.read_with(cx, |v, _| v.cut));
    // Save as under the same name says that it is whole.
    v.update_in(cx, |v, _, cx| v.save(true, cx));
    let name = file.clone();
    cx.simulate_new_path_selection(move |_| Some(name));
    settle(cx);
    assert!(words(&v, cx).contains(&"PASS"), "{:?}", said(&v, cx));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// A lab table that could not be written was said to be saved with the drawing, and the window closed over it without a
/// question.
#[gpui::test]
fn a_lab_table_that_was_not_written_is_said_and_asked_about(cx: &mut TestAppContext) {
    let file = temp("lab-read-only").join("rc.asc");
    std::fs::write(&file, voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write()).unwrap();
    let table = file.with_extension("lab.csv");
    let kept = "Quantity,By hand,Measured\nV(out),1,\n";
    std::fs::write(&table, kept).unwrap();
    let mut rights = std::fs::metadata(&table).unwrap().permissions();
    rights.set_readonly(true);
    std::fs::set_permissions(&table, rights).unwrap();
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&file, cx));
    settle(cx);
    v.update_in(cx, |v, _, cx| {
        v.save(false, cx);
        assert!(v.notice.as_ref().is_some_and(|n| n.1), "nothing was typed in the table: {:?}", v.notice);
        assert_eq!(v.close_question(cx), None);
        v.lab_add("V(in)", cx);
        v.save(false, cx);
    });
    let (text, good) = said(&v, cx);
    assert!(!good && text.starts_with("Saved ") && text.contains("The lab table was not saved") && text.contains("read-only"), "{text}");
    v.update_in(cx, |v, _, cx| {
        assert_eq!(v.close_question(cx).as_deref(), Some("the lab table"));
        assert!(v.unsaved_work(cx).iter().any(|w| w.file == table && w.text.contains("V(in)")), "it is not kept for a crash");
        // Don't save goes back to what the file holds.
        v.left_by(1, |_, _| {}, cx);
        assert_eq!((v.close_question(cx), v.lab.rows.len()), (None, 1));
    });
    assert_eq!(std::fs::read_to_string(&table).unwrap(), kept);
    // Another program changed the table and nothing was typed here: Save has nothing to say about it, and leaves it.
    let mut rights = std::fs::metadata(&table).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    rights.set_readonly(false);
    std::fs::set_permissions(&table, rights).unwrap();
    std::fs::write(&table, "Quantity,By hand,Measured\nV(out),2,\n").unwrap();
    v.update_in(cx, |v, _, cx| v.save(false, cx));
    let (text, good) = said(&v, cx);
    assert!(good && !text.contains("typed here"), "{text}");
    assert!(std::fs::read_to_string(&table).unwrap().contains("V(out),2"));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// Saved over the name of another drawing that has a table and limits of its own: those stay, and it is said at every Save
/// that the ones on the screen are in no file. The second Save said "Saved" and nothing more, and closing did not ask.
#[gpui::test]
fn a_table_and_limits_beside_another_drawing_are_kept_and_said_each_time(cx: &mut TestAppContext) {
    let dir = temp("beside-another");
    let (mine, other) = (dir.join("rc.asc"), dir.join("old.asc"));
    let text = voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write();
    for (f, volts) in [(&mine, 1), (&other, 5)] {
        std::fs::write(f, &text).unwrap();
        std::fs::write(f.with_extension("lab.csv"), format!("Quantity,By hand,Measured\nV(out),{volts},\n")).unwrap();
        std::fs::write(voltage::sim_check::beside(f), format!("V(out) max <= {volts} V\n")).unwrap();
    }
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&mine, cx));
    settle(cx);
    v.update_in(cx, |v, _, cx| v.save_to(&other, cx));
    for round in ["Save as", "Save"] {
        let (said, good) = said(&v, cx);
        assert!(!good && said.contains("lab table is already there") && said.contains("Other limits are already in"), "{round}: {said}");
        assert!(v.read_with(cx, |v, cx| v.close_question(cx)).is_some(), "{round}: closing asks nothing");
        v.update_in(cx, |v, _, cx| v.save(false, cx));
    }
    assert!(std::fs::read_to_string(other.with_extension("lab.csv")).unwrap().contains("V(out),5"));
    assert!(std::fs::read_to_string(voltage::sim_check::beside(&other)).unwrap().contains("<= 5 V"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Limits that came back after a crash were a pass, while the file beside the drawing held others.
#[gpui::test]
fn limits_that_come_back_beside_other_limits_are_no_pass_alone(cx: &mut TestAppContext) {
    let dir = temp("limits-back");
    let file = dir.join("rc.asc");
    std::fs::write(&file, voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write()).unwrap();
    let limits = voltage::sim_check::beside(&file);
    quarter_kit::drafts::keep(&dir, &limits, "V(out) max <= 900 V\n", "V(out) max <= 1000 V\n").unwrap();
    std::fs::write(&limits, "V(out) max <= 0.001 V\n").unwrap();
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| {
        v.drafts.dir = Some(dir.clone());
        v.open(&file, cx);
    });
    settle(cx);
    let (typed, other, held) = v.read_with(cx, |v, cx| (v.limits.text.read(cx).text().to_string(), v.limits.other, v.limits.verdicts.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>().join("\n")));
    assert!(typed.contains("900") && other && held.contains("The limits file"), "{typed} {other} {held}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Limits that another program wrote with its own line ends are not written anew by a Save when nobody typed in them.
#[gpui::test]
fn limits_that_nobody_typed_in_are_left_as_they_are(cx: &mut TestAppContext) {
    let dir = temp("limits-crlf");
    let f = dir.join("rc.asc");
    std::fs::write(&f, voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write()).unwrap();
    let (at, text) = (voltage::sim_check::beside(&f), "V(out) max <= 9 V\r\nV(out) min >= -9 V\r\n");
    std::fs::write(&at, text).unwrap();
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&f, cx));
    settle(cx);
    v.update_in(cx, |v, _, cx| v.save(false, cx));
    let (said, good) = said(&v, cx);
    assert!(good, "{said}");
    assert_eq!(std::fs::read_to_string(&at).unwrap(), text);
    let _ = std::fs::remove_dir_all(dir);
}

/// Another program wrote stricter limits while the drawing was open, and nothing was typed here. Save said "Saved" and no more,
/// and the PASS of the old limits stood.
#[gpui::test]
fn a_save_says_that_another_program_changed_the_limits(cx: &mut TestAppContext) {
    let dir = temp("limits-other");
    let f = dir.join("rc.asc");
    std::fs::write(&f, voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write()).unwrap();
    let (at, new) = (voltage::sim_check::beside(&f), "V(out) max <= 0.001 V\n");
    std::fs::write(&at, "V(out) max <= 1000 V\n").unwrap();
    let words = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.limits.verdicts.iter().map(|x| x.answer.word()).collect::<Vec<_>>());
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&f, cx));
    settle(cx);
    assert_eq!(words(&v, cx), ["PASS"]);
    std::fs::write(&at, new).unwrap();
    v.update_in(cx, |v, _, cx| v.save(false, cx));
    let (text, good) = said(&v, cx);
    assert!(!good && text.starts_with("Saved ") && text.contains("changed by another program"), "{text}");
    assert_eq!(std::fs::read_to_string(&at).unwrap(), new, "the limits of the other program were written over");
    assert_eq!(words(&v, cx), ["PASS", "Not checked"]);
    let line = v.read_with(cx, |v, _| voltage::sim_check::headline(&v.limits.verdicts, v.limits.count));
    assert!(line.starts_with("Not everything was checked"), "{line}");
    // Nor does the worst case say that all of it held.
    v.update_in(cx, |v, _, cx| v.run_spread(cx));
    settle(cx);
    let line = v.read_with(cx, |v, _| v.spread.result.as_ref().map(|w| w.headline())).expect("the worst case was worked out");
    assert!(line.starts_with("Not everything was checked"), "{line}");
    // Opened again, the new limits are the ones that are held.
    v.update_in(cx, |v, _, cx| v.open(&f, cx));
    settle(cx);
    assert_eq!(words(&v, cx), ["FAIL"]);
    // The same for a file that came where there was none.
    std::fs::remove_file(&at).unwrap();
    v.update_in(cx, |v, _, cx| v.open(&f, cx));
    settle(cx);
    std::fs::write(&at, new).unwrap();
    v.update_in(cx, |v, _, cx| v.save(false, cx));
    let (text, good) = said(&v, cx);
    assert!(!good && text.contains("Other limits are already in") && !text.contains("yours"), "{text}");
    assert_eq!(words(&v, cx), ["Not checked"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Saved over a copy of the drawing whose limits are the same but for Windows line ends, the window said at every Save that other
/// limits are there, and closing asked about them.
#[gpui::test]
fn the_same_limits_with_other_line_ends_are_the_same(cx: &mut TestAppContext) {
    let dir = temp("limits-copy");
    let (mine, copy) = (dir.join("rc.asc"), dir.join("copy.asc"));
    let drawing = voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write();
    let text = "V(out) max <= 9 V\r\nV(out) min >= -9 V\r\n";
    for f in [&mine, &copy] {
        std::fs::write(f, &drawing).unwrap();
        std::fs::write(voltage::sim_check::beside(f), text).unwrap();
    }
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&mine, cx));
    settle(cx);
    v.update_in(cx, |v, _, cx| v.save_to(&copy, cx));
    let at = voltage::sim_check::beside(&copy);
    for round in ["Save as", "Save"] {
        let (said, good) = said(&v, cx);
        assert!(good && !said.contains("Other limits"), "{round}: {said}");
        assert_eq!(v.read_with(cx, |v, cx| v.close_question(cx)), None, "{round}");
        assert_eq!(std::fs::read_to_string(&at).unwrap(), text, "{round}");
        v.update_in(cx, |v, _, cx| v.save(false, cx));
    }
    // Another program changed only the line ends: what is typed now is written.
    std::fs::write(&at, text.replace("\r\n", "\n")).unwrap();
    v.update_in(cx, |v, _, cx| {
        v.limits.text.update(cx, |a, cx| a.set("V(out) max <= 8 V\n", cx));
        v.keep_limits(cx);
    });
    assert_eq!(std::fs::read_to_string(&at).unwrap(), "V(out) max <= 8 V\n", "{:?}", said(&v, cx));
    let _ = std::fs::remove_dir_all(dir);
}

/// A capture with decimal commas was split at them when it was laid over a drawing: 3,16 V became 16 V of a channel "col3".
#[gpui::test]
fn a_capture_with_decimal_commas_is_laid_over_with_its_own_values(cx: &mut TestAppContext) {
    let file = temp("comma-over").join("scope.csv");
    std::fs::write(&file, "Time (s);CH1 (V)\n0,000000;0,00\n0,001000;3,16\n0,002000;4,32\n").unwrap();
    let (v, cx) = window(cx);
    sample(&v, cx, "rc");
    v.update_in(cx, |v, _, cx| v.open(&file, cx));
    settle(cx);
    let laid = v.read_with(cx, |v, _| v.measured.iter().map(|c| (c.name.to_string(), c.y.to_vec())).collect::<Vec<_>>());
    assert_eq!(laid, [("CH1 measured".to_string(), vec![0., 3.16, 4.32])], "{:?}", said(&v, cx));
    // The same file by the Limits tab.
    v.update_in(cx, |v, _, cx| v.add_capture(&file, cx));
    settle(cx);
    v.read_with(cx, |v, _| {
        let k = v.limits.capture.as_ref().expect("the capture was read");
        assert_eq!((k.channels.len(), k.channels[0].0.as_str(), k.channels[0].1.as_str(), k.untimed.as_deref()), (1, "CH1", "V", None));
        assert_eq!(k.channels[0].2, [0., 3.16, 4.32]);
    });
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The dialog for a name was still open when another drawing was opened, and that one was written under the name.
#[gpui::test]
fn save_as_never_writes_another_drawing(cx: &mut TestAppContext) {
    let dir = temp("save-as");
    let (v, cx) = window(cx);
    sample(&v, cx, "divider");
    v.update_in(cx, |v, _, cx| v.save(true, cx));
    sample(&v, cx, "rc");
    let to = dir.join("divider.asc");
    let name = to.clone();
    cx.simulate_new_path_selection(move |_| Some(name));
    settle(cx);
    let (text, good) = said(&v, cx);
    assert!(!to.exists() && !good && text.contains("Another drawing"), "{text}");
    // The same for a schematic of a board.
    v.update_in(cx, |v, _, cx| {
        v.new_paper(cx);
        v.paper_save(true, cx);
        v.new_paper(cx);
    });
    cx.run_until_parked();
    let to = dir.join("board.kicad_sch");
    let name = to.clone();
    cx.simulate_new_path_selection(move |_| Some(name));
    settle(cx);
    let (text, good) = said(&v, cx);
    assert!(!to.exists() && !good && text.contains("Another drawing"), "{text}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Save replaced a drawing that is write-protected, and turned a link into a file of its own.
#[gpui::test]
fn save_refuses_a_read_only_drawing_and_keeps_a_link(cx: &mut TestAppContext) {
    let file = temp("read-only").join("rc.asc");
    let text = voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write();
    std::fs::write(&file, &text).unwrap();
    let (v, cx) = window(cx);
    let change = |v: &Entity<Volt>, cx: &mut VisualTestContext, at: &Path| {
        v.update_in(cx, |v, _, cx| {
            v.open(at, cx);
            v.desk.place("res", (960, 960), quarter_schematic::Turn::default());
            v.save(false, cx);
        });
        settle(cx);
    };
    #[cfg(unix)]
    {
        let link = file.with_file_name("link.asc");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        change(&v, cx, &link);
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink(), "the link is a copy now");
        assert_ne!(std::fs::read_to_string(&file).unwrap(), text, "the file behind the link has the change");
    }
    let was = std::fs::read(&file).unwrap();
    let mut rights = std::fs::metadata(&file).unwrap().permissions();
    rights.set_readonly(true);
    std::fs::set_permissions(&file, rights).unwrap();
    change(&v, cx, &file);
    let (text, good) = said(&v, cx);
    assert!(!good && text.starts_with("Not saved") && text.contains("read-only"), "{text}");
    assert_eq!(std::fs::read(&file).unwrap(), was);
    assert!(v.read_with(cx, |v, _| v.desk.is_dirty()));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// A new drawing was in no file when the app crashed. A start with a file said nothing of it, and one that cannot be read any
/// more went without a word.
#[gpui::test]
fn new_work_of_last_time_is_named_and_never_dropped(cx: &mut TestAppContext) {
    use quarter_kit::drafts::{keep, unfiled};
    let dir = temp("last-time");
    let file = dir.join("rc.asc");
    std::fs::write(&file, voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write()).unwrap();
    keep(&dir, &unfiled("drawing"), "an hour of work", "").unwrap();
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| {
        v.drafts.dir = Some(dir.clone());
        v.open_first(&file, cx);
    });
    let (text, good) = said(&v, cx);
    assert!(!good && text.contains("Start Voltage without a file"), "{text}");
    v.update_in(cx, |v, _, cx| v.save(false, cx));
    settle(cx);
    assert_eq!(v.read_with(cx, |v, _| v.drafts.left()), [unfiled("drawing")], "a save of another drawing let go of it");
    v.update_in(cx, |v, _, cx| v.restore_left(cx));
    settle(cx);
    let (text, good) = said(&v, cx);
    assert!(!good && text.contains("cannot be read any more. Its text is in "), "{text}");
    let kept: Vec<_> = std::fs::read_dir(dir.join("drafts")).unwrap().flatten().filter_map(|f| std::fs::read_to_string(f.path()).ok()).collect();
    assert_eq!(kept, ["an hour of work"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The line about a drawing that cannot be read any more went away under the next one, or the next one was never said.
#[gpui::test]
fn what_cannot_be_read_is_said_beside_what_comes_back(cx: &mut TestAppContext) {
    use quarter_kit::drafts::{keep, unfiled};
    let dir = temp("unread");
    let file = dir.join("rc.asc");
    std::fs::write(&file, voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write()).unwrap();
    let table = dir.join("rc.lab.csv");
    // A start without a file: the drawing that is lost, and the drawing whose table and limits wait.
    keep(&dir, &unfiled("drawing"), "an hour of work", "").unwrap();
    keep(&dir, &dir.join("rc.limits.txt"), "V(out) max <= 9 V", "").unwrap();
    keep(&dir, &table, "Quantity,By hand,Measured\nV(out),1,\n", "").unwrap();
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| {
        v.drafts.dir = Some(dir.clone());
        v.restore_left(cx);
    });
    let (text, good) = said(&v, cx);
    assert!(!good && text.contains("cannot be read any more") && text.contains("Not saved last time: ") && text.contains("rc.asc") && !text.contains("rc.lab.csv"), "{text}");
    // The same with a schematic of a board, which cannot be read either: it is shown, and both are said.
    keep(&dir, &unfiled("drawing"), "an hour of work", "").unwrap();
    keep(&dir, &unfiled("schematic"), "a day of work", "").unwrap();
    v.update_in(cx, |v, _, cx| {
        v.notice = None;
        v.restore_left(cx);
    });
    let (text, _) = said(&v, cx);
    assert!(v.read_with(cx, |v, _| v.paper.is_some()) && text.matches("cannot be read any more").count() == 2, "{text}");
    // The file is opened: its drawing is lost, and its limits and its table are back.
    keep(&dir, &file, "an hour of work", "").unwrap();
    v.update_in(cx, |v, _, cx| v.open(&file, cx));
    let (text, good) = said(&v, cx);
    assert!(!good && text.contains("cannot be read any more") && text.contains("the limits of rc.asc is back") && text.contains("the lab table of rc.asc is back"), "{text}");
    assert_eq!(v.read_with(cx, |v, _| v.lab.rows.len()), 1);
    v.update_in(cx, |v, _, cx| v.save(false, cx));
    assert!(std::fs::read_to_string(&table).unwrap().contains("V(out),1"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A kept drawing that cannot be read, and no room to put its text aside: the window says where it is and what to do.
#[cfg(unix)]
#[gpui::test]
fn kept_work_with_no_room_for_its_text_is_said_to_be_so(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp("no-room");
    let file = dir.join("rc.asc");
    std::fs::write(&file, voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write()).unwrap();
    quarter_kit::drafts::keep(&dir, &file, "an hour of work", "").unwrap();
    let rights = |m| std::fs::set_permissions(dir.join("drafts"), std::fs::Permissions::from_mode(m)).unwrap();
    let (v, cx) = window(cx);
    rights(0o500);
    v.update_in(cx, |v, _, cx| {
        v.drafts.dir = Some(dir.clone());
        v.open(&file, cx);
    });
    rights(0o700);
    let (text, good) = said(&v, cx);
    assert!(!good && text.contains("It is still kept") && text.contains("Make room on the disk"), "{text}");
    // With room again, opening the file puts the text aside.
    v.update_in(cx, |v, _, cx| v.open(&file, cx));
    let (text, _) = said(&v, cx);
    assert!(text.contains("Its text is in ") && !text.contains("Make room on the disk"), "{text}");
    let _ = std::fs::remove_dir_all(dir);
}

/// With "Work it out while I draw" on, the steps of the drawing before a change stayed until the new ones were written, and
/// could be copied.
#[gpui::test]
fn the_steps_go_with_the_drawing_that_they_are_of(cx: &mut TestAppContext) {
    cx.update(|cx| quarter_kit::settings::init("Voltage", crate::PAGES, cx));
    let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
    sample(&v, cx, "divider");
    v.update(cx, |v, cx| v.show_below(Below::Steps, cx));
    settle(cx);
    let before = v.read_with(cx, |v, _| voltage::steps::text(&v.steps));
    assert!(!before.is_empty());
    v.update(cx, |v, cx| {
        let i = v.desk.sheet.parts().find(|(_, p)| p.name() == "R2").unwrap().0;
        if let quarter_schematic::Item::Part(p) = &mut v.desk.sheet.items[i] {
            p.set("Value", "1k");
        }
        v.changed(cx);
        // A part is picked while the run is under way: there are no numbers for it yet.
        v.desk.picked = [i].into();
        v.picked(cx);
        assert!(v.working && v.steps.is_empty(), "the steps of the drawing before the change are on show");
    });
    settle(cx);
    let after = v.read_with(cx, |v, _| voltage::steps::text(&v.steps));
    assert!(!after.is_empty() && after != before, "{after}");
}

/// While a changed circuit was worked out, the curves of the one before were written as CSV.
#[gpui::test]
fn no_curves_are_written_while_the_circuit_is_worked_out(cx: &mut TestAppContext) {
    let (v, cx) = window(cx);
    sample(&v, cx, "rc");
    assert!(!curves(&v, cx).is_empty());
    v.update_in(cx, |v, _, cx| {
        v.run(Duration::ZERO, cx);
        v.export(cx);
    });
    assert!(!cx.did_prompt_for_new_path(), "the old curves were about to be written");
    let (text, good) = said(&v, cx);
    assert!(!good && text.contains("being worked out"), "{text}");
}

/// In front, as a window that a person works in.
fn in_front(cx: &mut VisualTestContext) {
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
}

/// One look of the clock.
fn tick(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(quarter_kit::inputs::EVERY);
    cx.run_until_parked();
}

fn verdicts(v: &Entity<Volt>, cx: &mut VisualTestContext) -> Vec<&'static str> {
    v.read_with(cx, |v, _| v.limits.verdicts.iter().map(|x| x.answer.word()).collect())
}

fn why(v: &Entity<Volt>, cx: &mut VisualTestContext) -> String {
    v.read_with(cx, |v, _| v.limits.verdicts.iter().map(|x| x.answer.why().to_string()).collect::<Vec<_>>().join(" "))
}

/// The limits beside the drawing were changed in an editor while the window was in front, and the old PASS stood.
#[gpui::test]
fn limits_changed_on_disk_are_held_without_a_click(cx: &mut TestAppContext) {
    let dir = temp("follow-limits");
    let f = dir.join("rc.asc");
    std::fs::write(&f, voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write()).unwrap();
    let at = voltage::sim_check::beside(&f);
    std::fs::write(&at, "V(out) max <= 1000 V\n").unwrap();
    let typed = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, cx| v.limits.text.read(cx).text().to_string());
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&f, cx));
    settle(cx);
    in_front(cx);
    assert_eq!(verdicts(&v, cx), ["PASS"]);
    std::fs::write(&at, "V(out) max <= 0.001 V\n").unwrap();
    tick(cx);
    assert_eq!(verdicts(&v, cx), ["Not checked"], "the old PASS stands while the file is written");
    settle(cx);
    settle(cx);
    assert_eq!(verdicts(&v, cx), ["FAIL"]);
    assert_eq!(typed(&v, cx), "V(out) max <= 0.001 V\n");
    // What is typed and not saved stays, the change is told, and nothing passes.
    let mine = "V(out) max <= 900 V";
    v.update_in(cx, |v, _, cx| {
        v.limits.text.update(cx, |a, cx| a.set(mine, cx));
        v.hold_limits(cx);
    });
    let theirs = "V(out) min >= -900 V\nV(out) max <= 800 V\n";
    std::fs::write(&at, theirs).unwrap();
    settle(cx);
    settle(cx);
    assert_eq!(verdicts(&v, cx), ["Not checked"]);
    assert_eq!(typed(&v, cx), mine);
    assert_eq!(std::fs::read_to_string(&at).unwrap(), theirs);
    let (told, good) = said(&v, cx);
    assert!(!good && told.contains("rc.limits.txt changed on disk") && told.contains("not saved"), "{told}");
    // A file that is gone is named.
    std::fs::remove_file(&at).unwrap();
    settle(cx);
    settle(cx);
    assert_eq!(verdicts(&v, cx), ["Not checked"]);
    assert!(why(&v, cx).contains("rc.limits.txt is no longer there"), "{}", why(&v, cx));
    assert_eq!(typed(&v, cx), mine);
    let _ = std::fs::remove_dir_all(dir);
}

/// The drawing is followed too: else limits that changed with it were held against the answer of the old drawing.
#[gpui::test]
fn a_drawing_changed_on_disk_is_read_again_but_never_over_unsaved_work(cx: &mut TestAppContext) {
    let dir = temp("follow-drawing");
    let f = dir.join("rc.asc");
    let rc = voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write();
    std::fs::write(&f, &rc).unwrap();
    std::fs::write(voltage::sim_check::beside(&f), "V(out) max <= 1000 V\n").unwrap();
    let items = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.desk.sheet.items.len());
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&f, cx));
    settle(cx);
    in_front(cx);
    let before = items(&v, cx);
    std::fs::write(&f, format!("{rc}TEXT 32 400 Left 2 ;a note of another program\n")).unwrap();
    tick(cx);
    assert_eq!(verdicts(&v, cx), ["Not checked"]);
    settle(cx);
    settle(cx);
    assert_eq!((items(&v, cx), verdicts(&v, cx)), (before + 1, vec!["PASS"]));
    // Now something is drawn and not saved.
    v.update_in(cx, |v, _, cx| {
        v.desk.step();
        v.desk.sheet.items.pop();
        v.changed(cx);
    });
    settle(cx);
    std::fs::write(&f, &rc).unwrap();
    settle(cx);
    settle(cx);
    assert_eq!((items(&v, cx), verdicts(&v, cx)), (before, vec!["Not checked"]));
    assert!(why(&v, cx).contains("rc.asc changed on disk"), "{}", why(&v, cx));
    v.update_in(cx, |v, w, cx| v.command("file.report", w, cx));
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_new_path(), "a report of a drawing that is not the file was about to be written");
    let _ = std::fs::remove_dir_all(dir);
}

/// A report asked for before the clock has looked reads the file first.
#[gpui::test]
fn a_report_is_never_of_limits_that_changed_a_moment_ago(cx: &mut TestAppContext) {
    let dir = temp("follow-report");
    let f = dir.join("rc.asc");
    std::fs::write(&f, voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write()).unwrap();
    let at = voltage::sim_check::beside(&f);
    std::fs::write(&at, "V(out) max <= 1000 V\n").unwrap();
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&f, cx));
    settle(cx);
    std::fs::write(&at, "V(out) max <= 0.001 V\n").unwrap();
    v.update_in(cx, |v, w, cx| v.command("file.report", w, cx));
    assert!(!cx.did_prompt_for_new_path(), "the report had the old PASS");
    let (told, good) = said(&v, cx);
    assert!(!good && told.contains("Nothing was written"), "{told}");
    settle(cx);
    assert_eq!(verdicts(&v, cx), ["FAIL"]);
    v.update_in(cx, |v, w, cx| v.command("file.report", w, cx));
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path(), "{:?}", said(&v, cx));
    let _ = std::fs::remove_dir_all(dir);
}

/// Until a change was seen, read when nobody writes any more, and worked out.
fn follow(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        settle(cx);
    }
}

/// The RC sample as a file with its limits beside it, open in a window that is not in front.
fn followed<'a>(tag: &str, more: &str, limits: Option<&str>, cx: &'a mut TestAppContext) -> (PathBuf, PathBuf, Entity<Volt>, &'a mut VisualTestContext) {
    let f = temp(tag).join("rc.asc");
    std::fs::write(&f, voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write() + more).unwrap();
    let at = voltage::sim_check::beside(&f);
    if let Some(l) = limits {
        std::fs::write(&at, l).unwrap();
    }
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&f, cx));
    settle(cx);
    (f, at, v, cx)
}

fn typed(v: &Entity<Volt>, cx: &mut VisualTestContext) -> String {
    v.read_with(cx, |v, cx| v.limits.text.read(cx).text().to_string())
}

/// The clock looked only in a window that was in front, and an editor beside the app is the usual case.
#[gpui::test]
fn a_window_behind_an_editor_follows_its_files_too(cx: &mut TestAppContext) {
    let (f, at, v, cx) = followed("follow-behind", "", Some("V(out) max <= 1000 V\n"), cx);
    assert_eq!(verdicts(&v, cx), ["PASS"]);
    std::fs::write(&at, "V(out) max <= 0.001 V\n").unwrap();
    tick(cx);
    assert_eq!(verdicts(&v, cx), ["Not checked"], "the old PASS stands beside the editor");
    follow(cx);
    assert_eq!(verdicts(&v, cx), ["FAIL"]);
    let _ = std::fs::remove_dir_all(f.parent().unwrap());
}

/// The file of a drawing was deleted while it was open. The window had the only copy, and closing asked nothing.
#[gpui::test]
fn a_drawing_whose_file_is_gone_is_asked_about(cx: &mut TestAppContext) {
    let (f, _, v, cx) = followed("only-copy", "", None, cx);
    let whole = v.read_with(cx, |v, _| v.desk.sheet.bytes());
    let asked = |cx: &mut VisualTestContext| v.read_with(cx, |v, cx| v.close_question(cx));
    assert_eq!(asked(cx), None, "its file is there");
    std::fs::remove_file(&f).unwrap();
    assert_eq!(asked(cx).as_deref(), Some("the drawing \"rc\""));
    // The answer Save writes it at once: nothing is there to write over.
    v.update(cx, |v, cx| v.left_by(0, |_, _| {}, cx));
    assert_eq!((std::fs::read(&f).unwrap(), asked(cx)), (whole.clone(), None));
    // So does Save while the window closes, also from the start page, whose own Save writes nothing.
    std::fs::remove_file(&f).unwrap();
    v.update(cx, |v, _| v.home = true);
    assert!(v.update_in(cx, |v, w, cx| v.save_at_close(w, cx)));
    assert_eq!((std::fs::read(&f).unwrap(), asked(cx)), (whole, None));
    // Don't save lets go of it, asks no more and writes nothing.
    std::fs::remove_file(&f).unwrap();
    v.update(cx, |v, cx| v.left_by(1, |_, _| {}, cx));
    assert!(asked(cx).is_none() && !f.exists());
    let _ = std::fs::remove_dir_all(f.parent().unwrap());
}

/// The file of a drawing was deleted and then the app crashed. Nothing was kept of the only copy, and a file that is gone could not
/// be opened to get it back.
#[gpui::test]
fn a_drawing_whose_file_is_gone_comes_back_after_a_crash(cx0: &mut TestAppContext) {
    let (f, whole) = {
        let (f, _, v, cx) = followed("only-copy-crash", "", Some("V(out) max <= 1000 V\n"), cx0);
        v.update(cx, |v, _| v.drafts.dir = f.parent().map(Path::to_path_buf));
        let whole = v.read_with(cx, |v, _| v.desk.sheet.bytes());
        std::fs::remove_file(&f).unwrap();
        follow(cx);
        // The window goes without a question, as when the power does.
        cx.update(|w, _| w.remove_window());
        (f, whole)
    };
    cx0.run_until_parked();
    let (v, cx) = window(cx0);
    v.update(cx, |v, cx| {
        v.drafts.dir = f.parent().map(Path::to_path_buf);
        v.restore_left(cx);
    });
    follow(cx);
    let (told, good) = said(&v, cx);
    assert!(!good && told.contains("rc.asc is no longer there") && told.contains("is back") && !told.contains("Not saved last time"), "{told}");
    assert_eq!(v.read_with(cx, |v, _| (v.file.clone(), v.desk.sheet.bytes())), (Some(f.clone()), whole.clone()));
    assert!(v.read_with(cx, |v, cx| v.close_question(cx)).is_some(), "closing lets go of the only copy");
    assert_eq!(verdicts(&v, cx), ["Not checked"]);
    // Undo does not go back to a blank sheet, which counted as saved.
    v.update_in(cx, |v, w, cx| v.command("edit.undo", w, cx));
    follow(cx);
    assert_eq!(v.read_with(cx, |v, _| (v.desk.sheet.bytes(), v.drafts.left())), (whole.clone(), vec![f.clone()]));
    assert!(v.read_with(cx, |v, cx| v.close_question(cx)).is_some(), "one Undo lets go of the only copy");
    // Saved, it is a drawing like any other.
    v.update(cx, |v, cx| v.save(false, cx));
    settle(cx);
    assert_eq!((std::fs::read(&f).unwrap(), verdicts(&v, cx)), (whole, vec!["PASS"]));
    assert!(v.read_with(cx, |v, cx| v.close_question(cx).is_none() && v.drafts.left().is_empty()));
    let _ = std::fs::remove_dir_all(f.parent().unwrap());
}

/// The same with a drawing that was changed and not saved before its file went: Undo stops at what came back.
#[gpui::test]
fn undo_stops_at_a_changed_drawing_whose_file_is_gone(cx: &mut TestAppContext) {
    let dir = temp("only-copy-undo");
    let file = dir.join("rc.asc");
    let text = voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write();
    quarter_kit::drafts::keep(&dir, &file, &text, "as it was saved").unwrap();
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| {
        v.drafts.dir = Some(dir.clone());
        v.restore_left(cx);
    });
    v.update_in(cx, |v, w, cx| v.command("edit.undo", w, cx));
    follow(cx);
    assert_eq!(v.read_with(cx, |v, _| (v.desk.sheet.write(), v.drafts.left())), (text, vec![file]));
    assert!(v.read_with(cx, |v, cx| v.desk.is_dirty() && v.close_question(cx).is_some()));
    let _ = std::fs::remove_dir_all(dir);
}

/// The file of a drawing that nobody changed was gone when the app stopped, and a checkout put another drawing there before the next
/// start. The old one came back over it, and its PASS was shown for a file that fails.
#[gpui::test]
fn a_kept_drawing_that_nobody_changed_does_not_cover_a_new_file(cx0: &mut TestAppContext) {
    let (f, drawing) = {
        let (f, _, v, cx) = followed("gone-crash-other", "", Some("V(out) max <= 1000 V\n"), cx0);
        assert_eq!(verdicts(&v, cx), ["PASS"]);
        v.update(cx, |v, _| v.drafts.dir = f.parent().map(Path::to_path_buf));
        let drawing = std::fs::read_to_string(&f).unwrap();
        std::fs::remove_file(&f).unwrap();
        follow(cx);
        assert_eq!(v.read_with(cx, |v, _| v.drafts.left()), [f.clone()]);
        cx.update(|w, _| w.remove_window());
        (f, drawing)
    };
    cx0.run_until_parked();
    let other = drawing.replace("PULSE(0 5 0", "PULSE(0 5000 0");
    assert_ne!(other, drawing);
    std::fs::write(&f, &other).unwrap();
    let (v, cx) = window(cx0);
    v.update(cx, |v, cx| {
        v.drafts.dir = f.parent().map(Path::to_path_buf);
        v.restore_left(cx);
    });
    let (told, _) = said(&v, cx);
    assert!(!told.contains("Not saved last time"), "{told}");
    v.update_in(cx, |v, _, cx| v.open(&f, cx));
    follow(cx);
    let (told, _) = said(&v, cx);
    assert!(!told.contains("is back"), "{told}");
    assert_eq!((v.read_with(cx, |v, _| v.desk.sheet.write()), verdicts(&v, cx)), (other, vec!["FAIL"]));
    assert!(v.read_with(cx, |v, cx| v.close_question(cx).is_none() && v.drafts.left().is_empty()));
    let _ = std::fs::remove_dir_all(f.parent().unwrap());
}

/// The same when the limits file went with the drawing, and a checkout put other limits there too. The old limits came back into the box
/// and were held against the new drawing, and the new ones were not read.
#[gpui::test]
fn kept_limits_that_nobody_changed_do_not_cover_a_new_limits_file(cx0: &mut TestAppContext) {
    let (f, at, drawing) = {
        let (f, at, v, cx) = followed("gone-crash-limits", "", Some("V(out) max <= 1000 V\r\n"), cx0);
        assert_eq!(verdicts(&v, cx), ["PASS"]);
        v.update(cx, |v, _| v.drafts.dir = f.parent().map(Path::to_path_buf));
        let drawing = std::fs::read_to_string(&f).unwrap();
        std::fs::remove_file(&f).unwrap();
        std::fs::remove_file(&at).unwrap();
        follow(cx);
        follow(cx);
        assert_eq!(v.read_with(cx, |v, _| v.drafts.left()), [f.clone(), at.clone()]);
        cx.update(|w, _| w.remove_window());
        (f, at, drawing)
    };
    cx0.run_until_parked();
    let new = "V(out) max <= 100000 V\n";
    std::fs::write(&f, drawing.replace("PULSE(0 5 0", "PULSE(0 5000 0")).unwrap();
    std::fs::write(&at, new).unwrap();
    let (v, cx) = window(cx0);
    v.update(cx, |v, cx| {
        v.drafts.dir = f.parent().map(Path::to_path_buf);
        v.restore_left(cx);
    });
    let (told, _) = said(&v, cx);
    assert!(!told.contains("Not saved last time"), "{told}");
    v.update_in(cx, |v, _, cx| v.open(&f, cx));
    follow(cx);
    let (told, _) = said(&v, cx);
    assert!(!told.contains("is back"), "{told}");
    assert_eq!((typed(&v, cx).as_str(), verdicts(&v, cx)), (new, vec!["PASS"]));
    assert!(v.read_with(cx, |v, cx| v.close_question(cx).is_none() && v.drafts.left().is_empty()));
    let _ = std::fs::remove_dir_all(f.parent().unwrap());
}

/// What is kept while the file of a drawing is gone does not come back over another drawing that a checkout then puts there.
#[gpui::test]
fn a_drawing_that_comes_back_is_not_covered_by_the_kept_one(cx: &mut TestAppContext) {
    let (f, _, v, cx) = followed("gone-back-other", "", None, cx);
    v.update(cx, |v, _| v.drafts.dir = f.parent().map(Path::to_path_buf));
    let before = v.read_with(cx, |v, _| v.desk.sheet.items.len());
    let drawing = std::fs::read_to_string(&f).unwrap();
    std::fs::remove_file(&f).unwrap();
    follow(cx);
    assert_eq!(v.read_with(cx, |v, _| v.drafts.left()), [f.clone()], "a crash lets go of the only copy");
    std::fs::write(&f, format!("{drawing}TEXT 32 400 Left 2 ;a note of another program\n")).unwrap();
    // The window comes to the front, before anything else happened in it.
    v.update(cx, |v, cx| v.look_behind(true, cx));
    assert_eq!(v.read_with(cx, |v, _| v.desk.sheet.items.len()), before + 1, "{:?}", said(&v, cx));
    assert!(v.read_with(cx, |v, cx| v.close_question(cx).is_none() && v.drafts.left().is_empty()));
    let _ = std::fs::remove_dir_all(f.parent().unwrap());
}

/// A drawing that never had a file, such as an example nobody changed, is still not asked about.
#[gpui::test]
fn an_example_without_a_file_is_not_asked_about(cx: &mut TestAppContext) {
    let (v, cx) = window(cx);
    sample(&v, cx, "rc");
    settle(cx);
    assert!(v.read_with(cx, |v, cx| v.file.is_none() && !v.desk.sheet.items.is_empty() && v.close_question(cx).is_none()));
}

/// The limits file was deleted and the box had the only copy. It counted as saved, and a drawing that changed with it was opened
/// again and emptied the box.
#[gpui::test]
fn limits_whose_file_is_gone_are_unsaved_work(cx: &mut TestAppContext) {
    let limits = "V(out) max <= 1000 V\n";
    let (f, at, v, cx) = followed("limits-only-copy", "", Some(limits), cx);
    let drawing = std::fs::read_to_string(&f).unwrap();
    std::fs::remove_file(&at).unwrap();
    std::fs::write(&f, format!("{drawing}TEXT 32 400 Left 2 ;a note of another program\n")).unwrap();
    follow(cx);
    assert_eq!((typed(&v, cx).as_str(), verdicts(&v, cx)), (limits, vec!["Not checked", "Not checked"]));
    assert!(v.read_with(cx, |v, cx| v.close_question(cx)).is_some_and(|q| q.contains("the limits")), "closing lets go of the only copy");
    assert!(v.read_with(cx, |v, cx| v.unsaved_work(cx).iter().any(|w| w.file == at && w.text == limits)), "a crash lets go of the only copy");
    let (told, good) = said(&v, cx);
    assert!(!good && told.contains("The limits stay in the box") && told.contains("rc.asc changed on disk"), "{told}");
    // Kept again, they are in a file.
    v.update_in(cx, |v, _, cx| v.keep_limits(cx));
    assert_eq!(std::fs::read_to_string(&at).unwrap(), limits);
    assert_eq!(v.read_with(cx, |v, cx| v.close_question(cx)), None);
    let _ = std::fs::remove_dir_all(f.parent().unwrap());
}

/// The limits file and the drawing changed in a checkout, and the limits were away for longer than two looks. Nobody typed, but the window
/// said so, and read neither of them.
#[gpui::test]
fn limits_that_come_back_with_other_text_are_read(cx: &mut TestAppContext) {
    let (f, at, v, cx) = followed("limits-back-other", "", Some("V(out) max <= 1000 V\n"), cx);
    let items = |cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.desk.sheet.items.len());
    let before = items(cx);
    let drawing = std::fs::read_to_string(&f).unwrap();
    std::fs::remove_file(&at).unwrap();
    std::fs::write(&f, format!("{drawing}TEXT 32 400 Left 2 ;a note of another program\n")).unwrap();
    follow(cx);
    assert_eq!((items(cx), typed(&v, cx).as_str()), (before, "V(out) max <= 1000 V\n"), "the box has the only copy");
    let new = "V(out) max <= 0.001 V\n";
    std::fs::write(&at, new).unwrap();
    follow(cx);
    assert_eq!((typed(&v, cx).as_str(), verdicts(&v, cx), items(cx)), (new, vec!["FAIL"], before + 1), "{:?}", said(&v, cx));
    assert_eq!(v.read_with(cx, |v, cx| v.close_question(cx)), None);
    let _ = std::fs::remove_dir_all(f.parent().unwrap());
}

/// A limits file that could not be read when the drawing was opened counted as no limits, and nothing said so.
#[gpui::test]
fn limits_that_cannot_be_read_are_not_no_limits(cx: &mut TestAppContext) {
    let dir = temp("limits-shut");
    let f = dir.join("rc.asc");
    let at = voltage::sim_check::beside(&f);
    std::fs::write(&f, voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet().write()).unwrap();
    // A folder in the place of the file cannot be read either.
    std::fs::create_dir(&at).unwrap();
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| v.open(&f, cx));
    let (told, good) = said(&v, cx);
    assert!(!good && told.contains("Could not read rc.limits.txt"), "{told}");
    settle(cx);
    assert_eq!(verdicts(&v, cx), ["Not checked"]);
    assert!(why(&v, cx).contains("Could not read rc.limits.txt"), "{}", why(&v, cx));
    v.update_in(cx, |v, _, cx| {
        v.limits.text.update(cx, |a, cx| a.set("V(out) max <= 9 V", cx));
        v.keep_limits(cx);
    });
    let (told, good) = said(&v, cx);
    assert!(!good && told.contains("was not written over"), "{told}");
    assert_eq!(verdicts(&v, cx), ["Not checked"]);
    // Nothing is typed, and the file can be read now: no click is needed.
    v.update_in(cx, |v, _, cx| v.limits.text.update(cx, |a, cx| a.set("", cx)));
    std::fs::remove_dir(&at).unwrap();
    std::fs::write(&at, "V(out) max <= 0.001 V\n").unwrap();
    follow(cx);
    assert_eq!((typed(&v, cx).as_str(), verdicts(&v, cx)), ("V(out) max <= 0.001 V\n", vec!["FAIL"]));
    let _ = std::fs::remove_dir_all(dir);
}

/// The clock opened the changed drawing again, and the curves that were typed and the run that was kept went without a word.
#[gpui::test]
fn typed_curves_and_the_kept_run_stay_when_the_drawing_is_read_again(cx: &mut TestAppContext) {
    let (f, _, v, cx) = followed("follow-curves", "", None, cx);
    v.update_in(cx, |v, _, cx| {
        v.tune.added.push(crate::tune::Added { text: "V(in,out)".into(), got: None, before: vec![] });
        v.work_added(cx);
    });
    settle(cx);
    v.update_in(cx, |v, _, cx| {
        v.keep_run(cx);
        v.tune.ask.update(cx, |i, cx| i.set("V(ou", cx));
    });
    let drawing = std::fs::read_to_string(&f).unwrap();
    std::fs::write(&f, format!("{drawing}TEXT 32 400 Left 2 ;a note of another program\n")).unwrap();
    tick(cx);
    tick(cx);
    let (told, _) = said(&v, cx);
    assert!(told.contains("rc.asc changed on disk and was read again"), "{told}");
    settle(cx);
    v.read_with(cx, |v, cx| {
        assert_eq!((v.tune.texts(), v.tune.kept.is_some(), v.tune.ask.read(cx).text()), (vec!["V(in,out)".to_string()], true, "V(ou"));
        let a = &v.tune.added[0];
        assert!(matches!(&a.got, Some(Ok(all)) if !all.is_empty()) && !a.before.is_empty(), "the curve is worked out from the new drawing");
    });
    // Another drawing still lets go of them.
    sample(&v, cx, "divider");
    assert!(v.read_with(cx, |v, _| v.tune.added.is_empty() && v.tune.kept.is_none()));
    let _ = std::fs::remove_dir_all(f.parent().unwrap());
}

/// The model that a drawing includes was changed, and the PASS of the old one stood.
#[gpui::test]
fn a_model_file_that_changes_takes_the_pass_away(cx: &mut TestAppContext) {
    let (f, _, v, cx) = followed("follow-models", "TEXT 96 900 Left 2 !.include m.lib\n", Some("V(out) max <= 1000 V\n"), cx);
    let model = f.with_file_name("m.lib");
    // It was not there at first.
    assert_eq!(verdicts(&v, cx), ["Not checked"]);
    std::fs::write(&model, ".model MYD D(Is=1e-14)\n").unwrap();
    v.update_in(cx, |v, _, cx| v.run(Duration::ZERO, cx));
    settle(cx);
    assert_eq!(verdicts(&v, cx), ["PASS"]);
    let new = ".model MYD D(Is=2e-14 N=1.1)\n";
    std::fs::write(&model, new).unwrap();
    tick(cx);
    assert_eq!(verdicts(&v, cx), ["Not checked"]);
    assert!(why(&v, cx).contains("m.lib changed on disk"), "{}", why(&v, cx));
    follow(cx);
    assert_eq!(verdicts(&v, cx), ["PASS"]);
    assert_eq!(v.read_with(cx, |v, _| v.answer.files.iter().map(|f| f.1.clone()).collect::<Vec<_>>()), [quarter_report::sha256(new.as_bytes())]);
    std::fs::remove_file(&model).unwrap();
    follow(cx);
    assert_eq!(verdicts(&v, cx), ["Not checked"]);
    std::fs::write(&model, new).unwrap();
    follow(cx);
    assert_eq!(verdicts(&v, cx), ["PASS"], "{}", why(&v, cx));
    let _ = std::fs::remove_dir_all(f.parent().unwrap());
}

/// Save as into another folder kept the PASS of the models in the old one, also in a report.
#[gpui::test]
fn save_as_into_another_folder_takes_the_models_of_that_folder(cx: &mut TestAppContext) {
    let (f, _, v, cx) = followed("models-here", "TEXT 96 900 Left 2 !.include m.lib\n", Some("V(out) max <= 1000 V\n"), cx);
    std::fs::write(f.with_file_name("m.lib"), ".model MYD D(Is=1e-14)\n").unwrap();
    v.update_in(cx, |v, _, cx| v.run(Duration::ZERO, cx));
    settle(cx);
    assert_eq!(verdicts(&v, cx), ["PASS"]);
    // The same folder has the same models.
    v.update_in(cx, |v, _, cx| v.save_to(&f.with_file_name("copy.asc"), cx));
    assert_eq!(verdicts(&v, cx), ["PASS"]);
    let (there, none) = (temp("models-there"), temp("models-none"));
    let other = ".model MYD D(Is=2e-14 N=1.1)\n";
    std::fs::write(there.join("m.lib"), other).unwrap();
    v.update_in(cx, |v, _, cx| v.save_to(&there.join("rc.asc"), cx));
    assert_eq!(verdicts(&v, cx), ["Not checked"], "the PASS is of the models in the old folder");
    settle(cx);
    assert_eq!(verdicts(&v, cx), ["PASS"], "{}", why(&v, cx));
    assert_eq!(v.read_with(cx, |v, _| v.answer.files.iter().map(|f| f.1.clone()).collect::<Vec<_>>()), [quarter_report::sha256(other.as_bytes())]);
    v.update_in(cx, |v, _, cx| v.save_to(&none.join("rc.asc"), cx));
    settle(cx);
    assert_eq!(verdicts(&v, cx), ["Not checked"], "there is no m.lib in this folder");
    for d in [f.parent().unwrap(), there.as_path(), none.as_path()] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// The CSV file of the curves had the samples of a capture that was saved anew meanwhile.
#[gpui::test]
fn curves_are_not_written_with_an_older_capture(cx: &mut TestAppContext) {
    let file = temp("export-capture").join("scope.csv");
    let rows = |volts: f64| (0..=2000).fold(String::from("Time (s),CH1 (V)\n"), |s, i| s + &format!("{:.5},{volts}\n", f64::from(i) * 1e-5));
    std::fs::write(&file, rows(1.)).unwrap();
    let (v, cx) = window(cx);
    sample(&v, cx, "rc");
    v.update_in(cx, |v, _, cx| v.add_capture(&file, cx));
    cx.run_until_parked();
    assert!(v.read_with(cx, |v, _| v.limits.capture.is_some()), "{:?}", said(&v, cx));
    v.update_in(cx, |v, _, cx| v.export(cx));
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path(), "{:?}", said(&v, cx));
    std::fs::write(&file, rows(500.)).unwrap();
    let to = file.with_file_name("curves.csv");
    let name = to.clone();
    cx.simulate_new_path_selection(move |_| Some(name));
    cx.run_until_parked();
    let (told, good) = said(&v, cx);
    assert!(!good && told.contains("scope.csv changed on disk") && !to.exists(), "{told}");
    // Changed just before, too.
    follow(cx);
    std::fs::write(&file, rows(20.)).unwrap();
    v.update_in(cx, |v, _, cx| v.export(cx));
    let (told, good) = said(&v, cx);
    assert!(!good && told.contains("scope.csv changed on disk") && told.contains("Nothing was written") && !cx.did_prompt_for_new_path(), "{told}");
    // It was read again meanwhile.
    follow(cx);
    v.update_in(cx, |v, _, cx| v.export(cx));
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path(), "{:?}", said(&v, cx));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// A capture laid over the curves was read once, and "Inside the band" stood when the scope saved another one.
#[gpui::test]
fn a_laid_capture_that_changes_is_held_again(cx: &mut TestAppContext) {
    let file = temp("follow-capture").join("scope.csv");
    let rows = |volts: f64| (0..=2000).fold(String::from("Time (s),CH1 (V)\n"), |s, i| s + &format!("{:.5},{volts}\n", f64::from(i) * 1e-5));
    std::fs::write(&file, rows(1.)).unwrap();
    let (v, cx) = window(cx);
    sample(&v, cx, "rc");
    v.update_in(cx, |v, _, cx| v.add_capture(&file, cx));
    cx.run_until_parked();
    let exit = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.limits.capture.as_ref().and_then(|k| k.band.as_ref()).map(|b| b.exit()));
    let words = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.limits.capture.as_ref().map(|k| k.said.clone()).unwrap_or_default());
    v.update_in(cx, |v, _, cx| {
        v.limits.band.update(cx, |i, cx| i.set("100 V", cx));
        v.limits.capture.as_mut().unwrap().trace = Some("V(out)".into());
        v.hold_capture(cx);
    });
    assert_eq!(exit(&v, cx), Some(0), "{}", words(&v, cx));
    std::fs::write(&file, rows(500.)).unwrap();
    tick(cx);
    assert_eq!((exit(&v, cx), words(&v, cx).as_str()), (None, "Not checked: scope.csv changed on disk."));
    follow(cx);
    assert_eq!(exit(&v, cx), Some(3), "{}", words(&v, cx));
    std::fs::remove_file(&file).unwrap();
    follow(cx);
    assert_eq!((exit(&v, cx), words(&v, cx).as_str()), (None, "Not checked: scope.csv is no longer there."));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The dialog for the name of a report stood open while the limits were changed, and the report had the old PASS.
#[gpui::test]
fn a_report_looks_once_more_after_its_dialog(cx: &mut TestAppContext) {
    let (f, at, v, cx) = followed("follow-dialog", "", Some("V(out) max <= 1000 V\n"), cx);
    v.update_in(cx, |v, w, cx| v.command("file.report", w, cx));
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path(), "{:?}", said(&v, cx));
    std::fs::write(&at, "V(out) max <= 0.001 V\n").unwrap();
    let to = f.with_file_name("report.html");
    let name = to.clone();
    cx.simulate_new_path_selection(move |_| Some(name));
    cx.run_until_parked();
    let (told, good) = said(&v, cx);
    assert!(!good && told.contains("rc.limits.txt changed on disk") && !to.exists(), "{told}");
    // So do the curves, which no limit is part of.
    follow(cx);
    v.update_in(cx, |v, _, cx| v.export(cx));
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path(), "{:?}", said(&v, cx));
    let drawing = std::fs::read_to_string(&f).unwrap();
    std::fs::write(&f, format!("{drawing}TEXT 32 400 Left 2 ;a note of another program\n")).unwrap();
    let to = f.with_file_name("curves.csv");
    let name = to.clone();
    cx.simulate_new_path_selection(move |_| Some(name));
    cx.run_until_parked();
    let (told, good) = said(&v, cx);
    assert!(!good && told.contains("rc.asc changed on disk") && !to.exists(), "{told}");
    let _ = std::fs::remove_dir_all(f.parent().unwrap());
}

/// After a crash the window says to open limits.txt of a folder of captures, and opening it was refused.
#[gpui::test]
fn the_limits_of_a_captures_folder_open_with_their_captures(cx: &mut TestAppContext) {
    let dir = temp("crash-captures").join("board");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rail.csv"), "Time (s),CH1 (V)\n0,3.3\n0.001,3.3\n").unwrap();
    let (file, was, typed) = (dir.join("limits.txt"), "CH1 max <= 3.6 V\n", "CH1 max <= 9 V\n");
    std::fs::write(&file, was).unwrap();
    let drafts = dir.with_file_name("kept");
    quarter_kit::drafts::keep(&drafts, &file, typed, was).unwrap();
    let (v, cx) = window(cx);
    v.update_in(cx, |v, _, cx| {
        v.drafts.dir = Some(drafts.clone());
        v.open(&file, cx);
    });
    settle(cx);
    assert!(v.read_with(cx, |v, _| v.captures.is_some()), "{:?}", said(&v, cx));
    assert!(v.read_with(cx, |v, cx| v.unsaved_work(cx).iter().any(|w| w.file == file && w.text == typed)), "{:?}", said(&v, cx));
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// A person closes Voltage and starts it again: the folder of captures, or the one capture, is under Recent and opens from
/// there with its limits. Driven: the open of the window's own, and not the press on the card.
#[gpui::test]
fn captures_that_were_opened_are_under_recent(cx: &mut TestAppContext) {
    let (dir, file) = (captures("recent"), capture("recent-one"));
    let (v, cx) = window(cx);
    for at in [&dir, &file] {
        v.update_in(cx, |v, _, cx| v.open(at, cx));
        settle(cx);
        assert_eq!(v.read_with(cx, |v, _| v.recent.first().cloned()).as_ref(), Some(at), "{:?}", said(&v, cx));
        v.update(cx, |v, cx| v.leave_captures(cx));
        settle(cx);
        assert!(v.read_with(cx, |v, _| v.captures.is_none()));
        let again = v.read_with(cx, |v, _| v.recent[0].clone());
        v.update_in(cx, |v, _, cx| v.open(&again, cx));
        settle(cx);
        assert!(v.read_with(cx, |v, _| v.captures.as_ref().is_some_and(|k| !k.files().is_empty())), "{:?}", said(&v, cx));
        assert_eq!(v.read_with(cx, |v, _| v.recent.iter().filter(|r| *r == at).count()), 1, "it is listed once");
        v.update(cx, |v, cx| v.leave_captures(cx));
        settle(cx);
    }
    // What could not be opened is not listed.
    let empty = temp("recent-empty");
    v.update(cx, |v, cx| v.open_captures(&empty, cx));
    settle(cx);
    let (told, good) = said(&v, cx);
    assert!(!good && told.contains("Save the captures of your scope there as CSV"), "{told}");
    assert!(v.read_with(cx, |v, _| !v.recent.contains(&empty)));
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
    let _ = std::fs::remove_dir_all(&empty);
}
