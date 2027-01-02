//! A board layout that is changed and saved: what was changed is there when it is read again, and everything else is byte for byte
//! what it was. The real board is the Glasgow Interface Explorer revC3, written by KiCad 7.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use voltage::board_edit::{look, put_sample, Editor, Rules, Thing, SAMPLE};
use voltage::pcb::{dist, read, turned};

fn glasgow() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/real-kicad/glasgow-revC3/glasgow.kicad_pcb")
}

fn sample() -> Editor {
    Editor::read(SAMPLE.as_bytes(), Rules::default()).unwrap()
}

fn room(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("voltage-board-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The lines that only one of two texts has, in their order.
fn changed(old: &str, new: &str) -> (Vec<String>, Vec<String>) {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.split('\n').collect(), new.split('\n').collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let part = |v: &[&str]| v[head..v.len() - tail].iter().map(|s| s.to_string()).collect();
    (part(&a), part(&b))
}

fn foot(e: &Editor, name: &str) -> usize {
    e.pcb.feet.iter().position(|f| f.reference == name).unwrap()
}

#[test]
fn a_real_board_that_nobody_changed_is_written_back_byte_for_byte() {
    let d = room("same");
    let (from, to) = (glasgow(), d.join("copy.kicad_pcb"));
    let mut e = Editor::open(&from).unwrap();
    e.keep(&to, Some(&from)).unwrap();
    assert!(std::fs::read(&from).unwrap() == std::fs::read(&to).unwrap());
    std::fs::remove_dir_all(&d).ok();
}

/// One component of the real board is moved and rotated. Only lines of that footprint change, all other parts, tracks, vias and
/// zones are what they were, and undo gives the first text back.
#[test]
fn moving_a_component_of_a_real_board_changes_only_its_footprint() {
    let text = std::fs::read_to_string(glasgow()).unwrap();
    let mut e = Editor::read(text.as_bytes(), Rules::default()).unwrap();
    let was = e.pcb.clone();
    let i = foot(&e, "R22");
    assert_eq!((was.feet[i].at, was.feet[i].turn), ((59., 108.), -90.));
    e.say("move R22 to 60.25,108").unwrap();
    let (old, new) = changed(&text, e.doc().text());
    assert_eq!((old, new), (vec!["    (at 59 108 -90)".to_string()], vec!["    (at 60.25 108 -90)".to_string()]));
    e.say("rotate R22 90").unwrap();
    let now = &e.pcb;
    assert_eq!((now.feet[i].at, now.feet[i].turn), ((60.25, 108.), 0.));
    // Pad 1 lies 0.485 mm to the left of the middle in the library, so it does so on the board at 0 degrees.
    assert!(dist(now.feet[i].pads[0].mid, (59.765, 108.)) < 1e-6, "{:?}", now.feet[i].pads[0]);
    for (k, (a, b)) in was.feet.iter().zip(&now.feet).enumerate().filter(|x| x.0 != i) {
        assert_eq!(format!("{a:?}"), format!("{b:?}"), "component {k}");
    }
    assert_eq!(format!("{:?} {:?} {:?}", was.tracks, was.rings, was.fills), format!("{:?} {:?} {:?}", now.tracks, now.rings, now.fills));
    // Every changed line is inside of that footprint.
    let (old, _) = changed(&text, e.doc().text());
    assert!(old.len() < 60 && old.iter().all(|l| !l.starts_with("  (")), "{old:#?}");
    assert!(e.undo() && e.undo() && !e.undo());
    assert!(e.doc().text() == text && !e.doc().is_dirty());
    assert!(e.redo() && e.redo() && e.pcb.feet[i].turn == 0.);
}

/// A track and a via are drawn on the real board and deleted again: the text is the first one, byte for byte. In between, the new
/// lists are as KiCad 7 writes them.
#[test]
fn a_track_drawn_and_deleted_on_a_real_board_leaves_the_file_as_it_was() {
    let text = std::fs::read_to_string(glasgow()).unwrap();
    let mut e = Editor::read(text.as_bytes(), Rules::beside(&glasgow())).unwrap();
    assert_eq!(e.rules, Rules { clearance: 0.1499, width: 0.15, via: 0.6, hole: 0.3 });
    assert_eq!(e.layers, ["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"]);
    let (tracks, vias) = (e.pcb.tracks.len(), e.pcb.vias.len());
    // A stub of 0.2 mm on a test point of 1 mm stays inside of its own copper.
    let i = foot(&e, "TP5");
    let at = e.pcb.feet[i].pads[0].mid;
    e.track(&[at, (at.0 + 0.2, at.1)], "F.Cu", None).unwrap();
    assert_eq!((e.pcb.tracks.len(), e.pcb.tracks[tracks].net.as_str()), (tracks + 1, "/SCL"));
    let (old, new) = changed(&text, e.doc().text());
    assert!(old.is_empty() && new.len() == 1 && new[0].starts_with("  (segment (start 76.4 105) (end 76.6 105) (width 0.15) (layer \"F.Cu\") (net 4) (tstamp "), "{old:?} {new:?}");
    e.delete(&BTreeSet::from([Thing::Track(tracks)])).unwrap();
    assert!(e.doc().text() == text);
    // One of the file, and all of a net.
    e.delete(&BTreeSet::from([Thing::Track(0), Thing::Via(3)])).unwrap();
    assert_eq!((e.pcb.tracks.len(), e.pcb.vias.len()), (tracks - 1, vias - 1));
    e.say("delete net /SCL").unwrap();
    assert!(!e.pcb.tracks.iter().any(|t| t.net == "/SCL") && !e.pcb.vias.iter().any(|v| v.0 == "/SCL"));
    assert!(e.go_to(0) && e.doc().text() == text);
}

/// The Glasgow board was made and works: nothing on it touches that must not, and nothing is open.
#[test]
fn a_finished_board_has_nothing_left_to_connect() {
    let e = Editor::open(&glasgow()).unwrap();
    let s = look(&e.pcb);
    let open: Vec<String> = s.airs.iter().map(|a| a.text()).collect();
    assert!(open.is_empty(), "{} open: {:#?}", open.len(), &open[..open.len().min(20)]);
    assert!(s.shorts.is_empty(), "{:#?}", &s.shorts[..s.shorts.len().min(20)]);
}

/// Counted by hand on the drawing: VIN 1, GND 4, +3V3 5, SDA 1, SCL 1.
#[test]
fn the_example_is_routed_to_its_end() {
    let mut e = sample();
    let s = look(&e.pcb);
    let count = |s: &voltage::board_edit::State, n: &str| s.airs.iter().filter(|a| a.net == n).count();
    assert_eq!(["VIN", "GND", "+3V3", "/SDA", "/SCL", "/LED"].map(|n| count(&s, n)), [1, 4, 5, 1, 1, 0]);
    assert!(s.shorts.is_empty() && s.overlaps.is_empty(), "{s:?}");
    let note = e.say("track J2.2 R2.2").unwrap();
    assert_eq!(note, None);
    let s = look(&e.pcb);
    assert_eq!(count(&s, "/SDA"), 0);
    // Two places that do not lie at 45 degrees get one corner.
    assert_eq!(e.pcb.tracks.iter().filter(|t| t.net == "/SDA").count(), 2);
    // It reads as the format of KiCad 8 has it.
    assert!(e.doc().text().contains("\t(segment\n\t\t(start 131 106.54)\n"), "{}", e.doc().text());
    assert_eq!(e.doc().steps().0, ["track 131,106.54 127.49,106.54 124,103.05 on F.Cu width 0.2"]);
    // From the front to the back and on: the via connects both.
    e.say("track U1.1 112,102 on F.Cu").unwrap();
    e.say("via 112,102").unwrap();
    e.say("track 112,102 109,108 on B.Cu").unwrap();
    let s = look(&e.pcb);
    assert_eq!(count(&s, "GND"), 3, "{:#?}", s.airs);
    assert!(s.shorts.is_empty());
}

#[test]
fn a_track_never_touches_another_net() {
    let mut e = sample();
    let text = e.doc().text().to_string();
    for (line, why) in [
        ("track J1.1 J1.2", "J1 pad 1 (VIN) and J1 pad 2 (GND) are on different nets"),
        ("track R1.1 113,113 116,115", "would touch"),
        ("track 101,97 102,97", "starts or ends at a pad"),
        ("track R1.1 R1.1", "two different places"),
        ("track R1.1 U1.2 on In1.Cu", "no copper layer In1.Cu. It has F.Cu, B.Cu"),
        ("track R1.9 U1.2", "R1 has no pad 9"),
        ("move R9 to 1,1", "no component R9"),
        ("move R1 to 1;1", "is not x,y in mm"),
        ("rotate R1 much", "not an angle"),
        ("via 101,97", "goes on a pad or a track"),
        ("via 109,108", "connects all layers there already"),
        ("delete track 101,97", "there is no track"),
        ("delete via 101,97", "there is no via"),
        ("move R1 to 5,5 on F.Cu", "words that do not belong"),
        ("draw R1", "is not a command"),
    ] {
        let r = e.say(line).unwrap_err();
        assert!(r.contains(why), "{line}: {r}");
        assert_eq!(e.doc().text(), text, "{line}");
    }
    assert!(!e.doc().is_dirty() && !e.redo());
}

/// By hand: the edge of pad 2 of R1 is at 110.45, with rounded corners that begin 0.25 mm in. A track of 0.2 mm that goes up at
/// 110.25 ends 0.1 mm from it. The clearance is 0.2 mm.
#[test]
fn a_track_that_is_too_near_is_drawn_and_said() {
    let mut e = sample();
    let note = e.track(&[(109.05, 113.), (110.25, 113.)], "F.Cu", None).unwrap().unwrap();
    assert!(note.contains("0.100 mm from R1 pad 2 (/LED)") && note.contains("The clearance is 0.2 mm"), "{note}");
}

/// A connection moves with its component: it is not drawn along, and shows up as open.
#[test]
fn a_moved_component_leaves_its_tracks_and_says_what_is_open() {
    let mut e = sample();
    e.say("move D1 by 0,3").unwrap();
    let s = look(&e.pcb);
    assert!(s.airs.iter().any(|a| a.net == "/LED"), "{:?}", s.airs);
    e.say("move R1 to 116.5,116.3").unwrap();
    let s = look(&e.pcb);
    assert!(!s.shorts.is_empty() && !s.overlaps.is_empty(), "R1 lies on D1: {s:?}");
}

#[test]
fn a_component_goes_to_the_other_side_and_back() {
    let mut e = sample();
    let i = foot(&e, "U1");
    let old = e.pcb.feet[i].clone();
    e.say("flip U1").unwrap();
    let f = &e.pcb.feet[i];
    assert!(f.back && f.pads.iter().all(|p| p.back && !p.front));
    // Up and down change places, left and right do not.
    let own = turned((old.pads[0].mid.0 - old.at.0, old.pads[0].mid.1 - old.at.1), -old.turn);
    assert!(dist(f.pads[0].mid, (old.at.0 + own.0, old.at.1 - own.1)) < 1e-6);
    e.say("flip U1").unwrap();
    assert!(!e.pcb.feet[i].back && dist(e.pcb.feet[i].pads[0].mid, old.pads[0].mid) < 1e-6);
}

#[test]
fn a_press_finds_what_is_there() {
    let e = sample();
    let all = |_: &str| true;
    let front = |l: &str| l == "F.Cu";
    assert_eq!(e.under((106., 104.), 0.1, &all), Some(Thing::Track(0)));
    assert_eq!(e.under((107., 108.), 0.1, &all), Some(Thing::Track(3)));
    assert_eq!(e.under((107., 108.), 0.1, &front), None, "the back is not shown");
    assert_eq!(e.under((109., 108.), 0.1, &all), Some(Thing::Via(0)));
    assert_eq!(e.under((114., 105.5), 0.1, &all), Some(Thing::Foot(foot(&e, "U1"))), "between its pads");
    assert_eq!(e.under((101., 97.), 0.1, &all), None);
    // The tool of the tracks goes to the middle of a pad, and only of the own net.
    let (at, what) = e.catch((114.6, 105.1), 0.3, "F.Cu", None, 0.5);
    assert!(dist(at, (114.9375, 105.)) < 1e-9 && what.as_deref() == Some("U1 pad 3 (VIN)"), "{at:?} {what:?}");
    assert_eq!(e.catch((114.6, 105.1), 0.3, "F.Cu", Some("GND"), 0.5), ((114.5, 105.), None));
    let (at, what) = e.catch((106.02, 104.1), 0.3, "F.Cu", None, 0.5);
    assert!(dist(at, (106.02, 104.)) < 1e-9 && what.as_deref() == Some("a track (VIN)"), "{at:?} {what:?}");
}

#[test]
fn a_locked_component_and_a_newer_file_stay_as_they_are() {
    let locked = SAMPLE.replacen("(attr smd)", "(locked yes)\n\t\t(attr smd)", 1);
    let mut e = Editor::read(locked.as_bytes(), Rules::default()).unwrap();
    assert!(e.say("move C1 by 1,0").unwrap_err().contains("C1 is locked"));
    let newer = SAMPLE.replacen("20240108", "20990101", 1);
    assert!(Editor::read(newer.as_bytes(), Rules::default()).err().unwrap().contains("newer than this version"));
    assert!(Editor::read(b"(kicad_sch (version 20231120))", Rules::default()).err().unwrap().contains("not a KiCad board"));
    assert!(Editor::read(&SAMPLE.as_bytes()[..9000], Rules::default()).is_err(), "cut off");
}

/// Since the format 20251028 of KiCad 10 there is no list of nets, and a track has the name of its net.
#[test]
fn a_board_of_kicad_10_gets_nets_by_name() {
    let mut t = SAMPLE.replacen("20240108", "20260206", 1);
    for (i, n) in ["", "VIN", "GND", "+3V3", "/LED", "/SDA", "/SCL"].iter().enumerate() {
        t = t.replacen(&format!("\t(net {i} \"{n}\")\n"), "", 1).replace(&format!("(net {i} \"{n}\")"), &format!("(net \"{n}\")")).replace(&format!("(net {i})"), &format!("(net \"{n}\")"));
    }
    let mut e = Editor::read(t.as_bytes(), Rules::default()).unwrap();
    e.say("track J2.2 R2.2").unwrap();
    let (_, new) = changed(&t, e.doc().text());
    assert_eq!(new.iter().filter(|l| l.contains("(net \"/SDA\")")).count(), 2, "{new:?}");
    assert!(!look(&e.pcb).airs.iter().any(|a| a.net == "/SDA"));
}

/// A file with the line ends of Windows keeps them, also in what is new.
#[test]
fn line_ends_stay() {
    let t = SAMPLE.replace('\n', "\r\n");
    let mut e = Editor::read(t.as_bytes(), Rules::default()).unwrap();
    e.say("track J2.2 R2.2").unwrap();
    assert_eq!(e.doc().text().matches('\n').count(), e.doc().text().matches("\r\n").count());
    e.say("delete net /SDA").unwrap();
    assert!(e.doc().text() == t);
}

#[test]
fn a_save_keeps_the_board_as_it_was_and_never_writes_over_another_change() {
    let d = room("save");
    let f = put_sample(&d).unwrap();
    let mut e = Editor::open(&f).unwrap();
    e.say("move R1 by 0,1").unwrap();
    let said = e.keep(&f, Some(&f)).unwrap();
    assert!(said.iter().any(|s| s.contains("sensor-supply.kicad_pcb.before")), "{said:?}");
    let before = d.join("board-layout-example/sensor-supply.kicad_pcb.before");
    assert_eq!(std::fs::read_to_string(&before).unwrap(), SAMPLE);
    // The second save of the same session leaves the first board there.
    e.say("move R1 by 0,1").unwrap();
    e.keep(&f, Some(&f)).unwrap();
    assert!(!e.doc().is_dirty());
    assert_eq!(std::fs::read_to_string(&before).unwrap(), SAMPLE);
    assert_eq!(read(&std::fs::read_to_string(&f).unwrap()).unwrap().feet[foot(&e, "R1")].at, (110., 115.));
    // KiCad saved it meanwhile.
    std::fs::write(&f, SAMPLE).unwrap();
    e.say("move R1 by 0,1").unwrap();
    assert!(e.keep(&f, Some(&f)).unwrap_err().contains("changed on disk"));
    assert_eq!(std::fs::read_to_string(&f).unwrap(), SAMPLE);
    let other = d.join("other.kicad_pcb");
    std::fs::write(&other, "mine").unwrap();
    assert!(e.keep(&other, Some(&f)).unwrap_err().contains("already exists"));
    std::fs::remove_dir_all(&d).ok();
}

/// The example with a zone of GND on the front where nothing is, from 102, 110 to 107, 116, filled as KiCad 8 writes it.
fn zoned() -> String {
    let points = "(pts (xy 102 110) (xy 107 110) (xy 107 116) (xy 102 116))";
    let body = SAMPLE.trim_end().strip_suffix(')').unwrap();
    format!("{body}\t(zone\n\t\t(net 2)\n\t\t(net_name \"GND\")\n\t\t(layer \"F.Cu\")\n\t\t(min_thickness 0.25)\n\t\t(filled_areas_thickness no)\n\t\t(fill yes)\n\t\t(polygon {points})\n\t\t(filled_polygon\n\t\t\t(layer \"F.Cu\")\n\t\t\t{points}\n\t\t)\n\t)\n)\n")
}

/// R1 is moved into a filled zone and the board is saved. The zone lies over its pads until KiCad fills it again, and that is said
/// when the board is opened the next time too.
#[test]
fn an_old_zone_is_still_said_after_a_save() {
    let d = room("zone");
    let f = d.join("b.kicad_pcb");
    std::fs::write(&f, zoned()).unwrap();
    let said = |f: &Path| voltage(&["board", f.to_str().unwrap()]).1.contains("The copper zones are filled as before the change");
    let mut e = Editor::open(&f).unwrap();
    assert!(!e.stale() && !said(&f));
    e.say("move R1 to 105,113").unwrap();
    assert!(e.stale());
    e.keep(&f, Some(&f)).unwrap();
    assert!(Editor::open(&f).unwrap().stale() && said(&f));
    // Where it was, it is beside the zone.
    e.say("move R1 to 110,113").unwrap();
    e.keep(&f, Some(&f)).unwrap();
    assert!(!Editor::open(&f).unwrap().stale() && !said(&f));
    std::fs::remove_dir_all(&d).ok();
    // KiCad filled the 32 areas of the real board around all other copper.
    let e = Editor::open(&glasgow()).unwrap();
    assert!(!e.pcb.fills.is_empty() && !e.stale());
}

/// J1 pad 1 is a trapezoid, which is not read, and the via at 109, 108 does not go through the board. Both are said, once each.
#[test]
fn a_pad_and_a_via_that_are_not_understood_are_said() {
    let d = room("unsure");
    let f = d.join("b.kicad_pcb");
    let run = |text: &str, more: &[&str]| {
        std::fs::write(&f, text).unwrap();
        let mut args = vec!["board", f.to_str().unwrap()];
        args.extend(more);
        let (code, out, err) = voltage(&args);
        assert!(code == Some(0) && err.is_empty(), "{out}{err}");
        out
    };
    assert!(!run(SAMPLE, &[]).contains("Not checked"));
    let pad = SAMPLE.replacen("(pad \"1\" thru_hole rect", "(pad \"1\" thru_hole trapezoid", 1);
    let out = run(&pad, &[]);
    assert!(out.matches("Not checked: ").count() == 1 && out.contains("not understood: J1 pad 1."), "{out}");
    let out = run(&SAMPLE.replacen("\t(via\n", "\t(via blind\n", 1), &[]);
    assert!(out.matches("Not checked: ").count() == 1 && out.contains("do not go through all layers, at 109,108."), "{out}");
    let v: serde_json::Value = serde_json::from_str(&run(&pad.replacen("\t(via\n", "\t(via micro\n", 1), &["--json"])).unwrap();
    assert_eq!(v["not_checked"].as_array().unwrap().len(), 2, "{v}");
    std::fs::remove_dir_all(&d).ok();
}

fn voltage(args: &[&str]) -> (Option<i32>, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).output().unwrap();
    (o.status.code(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

#[test]
fn the_command_changes_a_board_and_lists_what_is_open() {
    let d = room("command");
    let f = put_sample(&d).unwrap();
    let (file, copy) = (f.to_str().unwrap(), d.join("copy.kicad_pcb"));
    let (code, out, err) = voltage(&["board", file]);
    assert!(code == Some(0) && err.is_empty() && out.contains("Not connected: 12") && out.contains("Short circuits: 0") && !out.contains("Saved"), "{out}{err}");
    let (code, out, err) = voltage(&["board", file, "track J2.2 R2.2", "move C1 by 0,0.5", "--to", copy.to_str().unwrap()]);
    assert!(code == Some(0) && out.contains("Saved") && err.is_empty(), "{out}{err}");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), SAMPLE, "--to leaves the file as it was");
    let (code, out, _) = voltage(&["board", copy.to_str().unwrap(), "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(code == Some(0) && v["saved"] == false && v["unconnected"].as_array().unwrap().iter().all(|a| a["net"] != "/SDA"), "{out}");
    // One that fails takes all of them back.
    let (code, out, err) = voltage(&["board", file, "move C1 by 0,0.5", "track J1.1 J1.2"]);
    assert!(code == Some(2) && out.is_empty() && err.contains("command 2 failed") && err.contains("File not changed"), "{out}{err}");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), SAMPLE);
    let (code, _, err) = voltage(&["board", "board.kicad_sch"]);
    assert!(code == Some(2) && err.contains(".kicad_pcb"), "{err}");
    std::fs::remove_dir_all(&d).ok();
}
