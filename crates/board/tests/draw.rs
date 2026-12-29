//! The commands: each does what it says and nothing else, wires stay joined, and every step goes back.

use std::collections::BTreeSet;

use quarter_board::check::{Wrong, check, check_in, powered};
use quarter_board::look::{Kind, catch, things};
use quarter_board::{Command, Doc, Known};

fn drawn(lines: &[&str]) -> Doc {
    let mut d = Doc::new();
    for l in lines {
        d.say(l).unwrap_or_else(|e| panic!("{l}: {e}"));
    }
    d
}

type Nets = BTreeSet<BTreeSet<String>>;

fn nets(d: &Doc) -> Nets {
    let w = d.wired();
    let mut all = vec![BTreeSet::new(); w.nets.len()];
    for u in w.units.iter().chain(&w.signs) {
        u.pins.iter().for_each(|p| _ = all[p.net].insert(format!("{}.{}", u.name, p.number)));
    }
    all.into_iter().filter(|n| !n.is_empty()).collect()
}

fn wires(d: &Doc) -> usize {
    things(&d.root()).iter().filter(|t| t.kind == Kind::Wire).count()
}

fn first_board() -> Doc {
    drawn(&include_str!("first_board.txt").lines().filter(|l| !l.starts_with("//")).collect::<Vec<_>>())
}

#[test]
fn a_command_is_the_same_as_words_and_as_a_value() {
    for l in [
        "place R at 101.6,50.8", "place Conn_2 at 10.16,20.32 rotate 90 mirror y value \"5 V in\" reference J7 footprint A:B", "place Amplifier_Operational:LM358 at 1.27,0 reference U1 unit 2", "power +3V3 at U1.VOUT", "power GND at 1.27,2.54 rotate 180", "wire R1.2 C1.1 5.08,7.62", "label SDA at 63.5,50.8 rotate 90", "no-connect J1.3",
        "junction 63.5,50.8", "move R1 C1 by 2.54,-1.27", "move R1 to 101.6,50.8", "rotate R1 90", "rotate R1 R2 180", "mirror Q1 y", "rotate R1 180 anyway", "mirror R1 R2 x anyway", "move R1 by 0,1.27 anyway", "delete R1 R2", "value R1 4k7", "value R1 \"a \\\"b\\\" c\"", "reference R1 R10", "footprint R1 \"\"", "annotate", "annotate all",
    ] {
        let c: Command = l.parse().unwrap_or_else(|e| panic!("{l}: {e}"));
        assert_eq!(c.to_string(), l);
    }
    // Commands that were written with the words of before go on working, and are shown in those of today.
    for (old, new) in [
        ("turn R1", "rotate R1 90"), ("turn R1 R2 180 anyway", "rotate R1 R2 180 anyway"), ("name R1 R10", "reference R1 R10"), ("number", "annotate"), ("number all", "annotate all"), ("place R at 1.27,0 turn 90 name R7", "place R at 1.27,0 rotate 90 reference R7"),
        ("power GND at 1.27,0 turn 180", "power GND at 1.27,0 rotate 180"), ("label A at 1.27,0 turn 90", "label A at 1.27,0 rotate 90"),
    ] {
        assert_eq!(old.parse::<Command>().unwrap().to_string(), new);
    }
    for (l, why) in [
        ("", "no command"), ("draw R", "unknown command draw"), ("place R", "incomplete"), ("place R at", "incomplete"), ("place R at here", "not a position"), ("place R at 1,2 turn 45", "not a valid rotation"), ("place R on 1,2", "no option"), ("place R at 1,2 at 3,4", "twice"), ("place R at 1,2 turn 90 rotate 90", "twice"), ("wire R1.1", "incomplete"), ("wire 1,1 x", "not a position"),
        ("move R1 at 1,2", "by or to"), ("move R1 by R2.1", "not a position"), ("mirror R1 z", "mirror axis"), ("value R1 10 k", "quotes"), ("value R1 \"10", "closing quote"), ("number some", "annotate"), ("place R at 1e9,0", "not a position"), ("place R at NaN,0", "not a position"), ("junction 1,1 2,2", "one position"),
    ] {
        let e = l.parse::<Command>().unwrap_err();
        assert!(e.contains(why), "{l}: {e}");
    }
}

#[test]
fn what_cannot_be_done_is_refused_and_leaves_nothing() {
    let mut d = drawn(&["place R at 50.8,50.8", "place Regulator at 76.2,50.8", "no-connect U1.VIN"]);
    let before = d.text().to_string();
    for (l, why) in [
        ("value R9 1k", "R9 not found"), ("wire R1.3 50.8,50.8", "no pin 3"), ("wire U1.X R1.1", "VOUT"), ("wire R1.1 R1.1", "two different positions"), ("place Flux at 1,1", "Flux not found"), ("place R at 1,1 name R1", "already in use"), ("place R at 1,1 name R", "not a valid reference"), ("name R1 U1", "already in use"), ("name R1 12", "not a valid reference"), ("name R1 \"R 2\"", "not a valid reference"),
        ("power \"my net\" at 1,1", "not a valid power symbol"), ("label \"a b\" at 1,1", "not a valid net name"), ("no-connect U1.VIN", "already has"), ("move R1 U1 to 1,1", "one item"), ("delete 1,1", "1,1 not found"),
    ] {
        let e = d.say(l).unwrap_err();
        assert!(e.contains(why), "{l}: {e}");
        assert_eq!(d.text(), before, "{l}");
    }
    assert_eq!(d.steps().0.len(), 3);
}

#[test]
fn every_step_goes_back_to_the_same_bytes() {
    let mut d = Doc::new();
    let mut seen = vec![d.text().to_string()];
    let lines: Vec<&str> = include_str!("first_board.txt").lines().filter(|l| !l.starts_with("//")).chain(["move U1 by 0,-5.08", "turn R1", "mirror J1 x", "value C1 22uF", "name C2 C9", "footprint R1 X:Y", "label OUT at J2.1", "no-connect 10.16,10.16", "delete D1", "number all", "move R1 C1 U1 by 2.54,2.54"]).collect();
    for l in &lines {
        d.say(l).unwrap_or_else(|e| panic!("{l}: {e}"));
        seen.push(d.text().to_string());
    }
    assert_eq!(d.steps().0.len(), lines.len());
    for s in seen.iter().rev().skip(1) {
        assert!(d.undo());
        assert!(d.text() == s);
    }
    assert!(!d.undo());
    for s in seen.iter().skip(1) {
        assert!(d.redo());
        assert!(d.text() == s);
    }
    assert!(!d.redo());
}

#[test]
fn a_wire_goes_straight_and_turns_once() {
    let mut d = drawn(&["place R at 50.8,50.8", "place C at 76.2,63.5"]);
    d.say("wire R1.1 C1.1").unwrap();
    assert_eq!(wires(&d), 2);
    assert!(nets(&d).contains(&["R1.1".to_string(), "C1.1".to_string()].into()));
    assert!(d.say("wire R1.1 C1.1").unwrap_err().contains("already"));
    // Straight down from pin 1 would go through the part and join its two ends.
    d.say("wire R1.2 50.8,30.48").unwrap();
    assert!(!nets(&d).iter().any(|n| n.contains("R1.1") && n.contains("R1.2")), "{:?}", nets(&d));
}

#[test]
fn ends_that_meet_a_wire_get_a_dot_and_crossing_wires_stay_two() {
    let dots = |d: &Doc| things(&d.root()).iter().filter(|t| t.kind == Kind::Dot).map(|t| t.at).collect::<Vec<_>>();
    let mut d = drawn(&["wire 10.16,10.16 50.8,10.16", "wire 30.48,20.32 30.48,10.16"]);
    assert_eq!(dots(&d), [(304_800, 101_600)]);
    d.say("delete 30.48,15.24").unwrap();
    assert_eq!(dots(&d), []);
    d.say("wire 20.32,0 20.32,20.32").unwrap();
    assert_eq!(dots(&d), []);
}

/// Every part goes around by many ways, alone and in groups. The nets stay, and at the end all of it can go back.
#[test]
fn what_is_moved_stays_joined() {
    let first = first_board();
    let want = nets(&first);
    let parts = ["J1", "U1", "C1", "C2", "R1", "D1", "J2", "#PWR01", "#PWR02", "#PWR03", "#FLG01", "#FLG02"];
    let (mut moves, mut told) = (0, 0);
    for p in parts {
        for (x, y) in [(1, 0), (0, 1), (-1, 0), (0, -1), (2, 3), (-3, 2), (4, -5), (-2, -2), (10, 0), (0, -12), (0, 30)] {
            let mut d = first.clone();
            let text = d.text().to_string();
            let done = match d.say(&format!("move {p} by {},{}", f64::from(x) * 1.27, f64::from(y) * 1.27)) {
                Ok(d) => d,
                Err(e) => {
                    assert!(e.contains("no longer connected") && d.text() == text, "{e}");
                    continue;
                }
            };
            moves += 1;
            if nets(&d) == want {
                assert!(done.wrong.is_empty(), "{p} {x} {y}: {:?}", done.wrong);
            } else {
                // Put right onto another wire or pin it does join it, and says so. Nothing is ever lost in silence.
                assert!(!done.wrong.is_empty(), "{p} by {x},{y} changed the nets and said nothing");
                println!("{p} by {x},{y}: {:?}", done.wrong);
                assert!(done.wrong.iter().all(|s| s.contains(" now connected ")), "{p} by {x},{y}: {:?}", done.wrong);
                told += 1;
            }
        }
    }
    println!("{moves} moves, {told} landed on another net and said so");
    assert!(told * 4 < moves, "{told} of {moves}");
    // Groups, and there and back many times: no staircase of small wires is left.
    let mut d = first.clone();
    let before = wires(&d);
    for k in 0..40 {
        let by = [(2.54, 0.), (0., 2.54), (-2.54, 0.), (0., -2.54)][k % 4];
        d.say(&format!("move R1 D1 by {},{}", by.0, by.1)).unwrap();
        assert_eq!(nets(&d), want, "{k}");
    }
    assert!(wires(&d) <= before + 6, "{} wires became {}", before, wires(&d));
    let mut d = first.clone();
    d.say("move J1 U1 C1 C2 R1 D1 J2 by 0,-2.54").unwrap();
    assert_eq!(nets(&d), want);
}

#[test]
fn turned_and_mirrored_parts_stay_joined_and_come_back() {
    let first = first_board();
    let want = nets(&first);
    for p in ["J1", "U1", "C1", "R1", "D1", "J2", "#PWR03"] {
        let mut d = first.clone();
        for l in ["turn", "turn", "turn", "turn", "mirror"] {
            let (before, text) = (nets(&d), d.text().to_string());
            let l = format!("{l} {p}{}", if l == "mirror" { " x" } else { "" });
            match d.say(&l) {
                Ok(_) => assert_eq!(nets(&d), before, "{l}"),
                Err(e) => assert!(e.contains("connected") && d.text() == text, "{l}: {e}"),
            }
        }
        assert_eq!(nets(&d), want);
        // Who knows what comes of it may do it.
        let mut d = first.clone();
        d.say(&format!("turn {p} 180 anyway")).unwrap();
    }
    // Four quarters are none, and twice the same mirror is none: to the last byte, when no wire is there.
    let d = drawn(&["place Regulator at 50.8,50.8", "place Q_NPN at 76.2,50.8 turn 90 mirror y"]);
    for l in [["turn U1", "turn U1", "turn U1", "turn U1"], ["mirror U1 x", "mirror U1 x", "mirror U1 y", "mirror U1 y"], ["turn Q1", "turn Q1", "turn Q1", "turn Q1"], ["mirror Q1 x", "mirror Q1 y", "mirror Q1 y", "mirror Q1 x"]] {
        let mut e = d.clone();
        l.iter().for_each(|l| _ = e.say(l).unwrap());
        let pins = |d: &Doc| d.wired().units.iter().flat_map(|u| u.pins.iter().map(|p| p.at).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(pins(&d), pins(&e), "{l:?}");
        // A quarter and one mirror can be written in two ways that lie the same.
        assert!(d.text() == e.text() || l[0] != l[1], "{l:?}");
    }
}

#[test]
fn pins_that_are_joined_to_nothing_inside_stay_apart() {
    // Four such pins on one place, as chips with many balls have them, and then with a wire that joins them outside.
    let d = drawn(&["place Conn_4 at 50.8,50.8"]);
    let mut t = d.text().replace("(pin passive line", "(pin no_connect line");
    for y in ["2.54", "-2.54", "-5.08"] {
        t = t.replace(&format!("(at -5.08 {y} 0)"), "(at -5.08 0 0)");
    }
    let mut d = Doc::read(t.as_bytes()).unwrap();
    assert_eq!(nets(&d).len(), 4);
    d.say("wire J1.1 30.48,50.8").unwrap();
    assert_eq!(nets(&d).len(), 1);
}

#[test]
fn two_signs_on_one_pin_do_not_lie_on_each_other() {
    let d = drawn(&["place R at 50.8,50.8", "power +5V at R1.1", "power PWR_FLAG at R1.1", "power GND at R1.2", "power PWR_FLAG at R1.2"]);
    let turns: Vec<_> = d.root().all("symbol").filter(|s| s.field(&["Reference"]).starts_with('#')).map(|s| (s.spot(), s.field(&["Value"]), s.one("at").unwrap().at(3).to_string())).collect();
    // The first sign on each pin stands as always. The flag looks away from it, and not into the part.
    assert_eq!((turns[0].2.as_str(), turns[2].2.as_str()), ("0", "0"), "{turns:?}");
    assert!([1, 3].iter().all(|k| matches!(turns[*k].2.as_str(), "90" | "270")), "{turns:?}");
}

/// Files from KiCad 6 can have power symbols without a value. Their net is called as their pin.
#[test]
fn power_symbols_without_a_value_are_not_one_net() {
    let d = drawn(&["place C at 50.8,50.8", "power +5V at C1.1", "power GND at C1.2", "power PWR_FLAG at C1.1", "power PWR_FLAG at C1.2"]);
    let mut t = d.text().to_string();
    for name in ["+5V", "GND"] {
        t = t.replace(&format!("(property \"Value\" \"{name}\""), "(property \"Value\" \"\"");
        let lib = t.find(&format!("(symbol \"{name}_1_1\"")).unwrap();
        t.replace_range(lib.., &t[lib..].replacen("(name \"~\"", &format!("(name \"{name}\""), 1));
    }
    let d = Doc::read(t.as_bytes()).unwrap();
    let w = d.wired();
    let on = |k: usize| w.nets[w.units[0].pins[k].net].name.clone();
    assert_eq!((on(0).as_str(), on(1).as_str()), ("+5V", "GND"));
    assert_eq!(check(&d), []);
}

/// What KiCad 10.0.8 gives as its netlist: in the middle of a wire a label is connected, and a pin or a power symbol only
/// where a junction is.
#[test]
fn in_the_middle_of_a_wire_a_pin_needs_a_junction() {
    let base = ["place R at 50.8,50.8", "place R at 101.6,50.8", "wire R1.1 R2.1"];
    let with = |more: &str| drawn(&[&base[..], &[more]].concat());
    let cut = |d: &Doc| {
        let root = d.root();
        let n = root.all("junction").next().expect("a junction was set").place();
        let mut t = d.text().to_string();
        t.replace_range(n, "");
        Doc::read(t.as_bytes()).unwrap()
    };
    let joined = |d: &Doc, a: &str, b: &str| nets(d).iter().any(|n| n.contains(a) && n.contains(b));
    let d = with("place C at 76.2,50.8");
    assert!(joined(&d, "C1.1", "R1.1") && joined(&d, "R1.1", "R2.1"));
    let d = cut(&d);
    assert!(!joined(&d, "C1.1", "R1.1") && joined(&d, "R1.1", "R2.1"));
    assert!(check(&d).iter().any(|f| f.wrong == Wrong::OpenPin && f.text.starts_with("C1 pin 1")));
    let d = cut(&with("power +5V at 76.2,46.99"));
    assert!(!joined(&d, "#PWR01.1", "R1.1"));
    assert!(check(&d).iter().any(|f| f.wrong == Wrong::OpenPin && f.text.starts_with("Power symbol +5V")), "{:?}", check(&d));
    let d = with("label A at 76.2,46.99");
    assert_eq!(d.root().all("junction").count(), 0);
    let w = d.wired();
    assert_eq!(w.nets[w.units[0].pins[0].net].name, "/A");
}

#[test]
fn numbers_are_given_once() {
    let mut d = drawn(&["place R at 50.8,50.8 name R?", "place R at 30.48,50.8 name R7", "place R at 76.2,50.8 name R?", "place C at 10.16,50.8"]);
    assert!(d.say("value R? 1k").unwrap_err().contains("2 components"));
    assert_eq!(check(&d).iter().filter(|f| f.wrong == Wrong::NoNumber).count(), 2);
    d.say("number").unwrap();
    let names = |d: &Doc| things(&d.root()).iter().map(|t| t.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&d), ["R1", "R7", "R2", "C1"]);
    d.say("number all").unwrap();
    assert_eq!(names(&d), ["R2", "R1", "R3", "C1"]);
    // The project's own note of the name goes with it.
    assert!(d.wired().units.iter().map(|u| u.name.as_str()).eq(["R2", "R1", "R3", "C1"]));
}

#[test]
fn what_is_wrong_is_found_at_its_place() {
    let found = |lines: &[&str]| check(&drawn(lines)).into_iter().map(|f| (f.wrong, f.at)).collect::<Vec<_>>();
    let r = "place R at 50.8,50.8";
    assert_eq!(found(&[r, "no-connect R1.1"]), [(Wrong::OpenPin, (508_000, 546_100))]);
    assert_eq!(found(&[r, "wire R1.1 R1.2", "no-connect R1.1"]), [(Wrong::BothLegs, (508_000, 508_000)), (Wrong::MarkedButJoined, (508_000, 469_900))]);
    assert_eq!(found(&[r, "no-connect R1.1", "no-connect R1.2", "wire 53.34,54.61 63.5,54.61"]), [(Wrong::WireBeside, (533_400, 546_100)), (Wrong::WireEnds, (635_000, 546_100))]);
    assert_eq!(found(&[r, "no-connect R1.1", "label A at R1.2"]), [(Wrong::LoneLabel, (508_000, 546_100))]);
    // The mark may stand at the end of a short wire.
    assert_eq!(found(&[r, "no-connect R1.1", "wire R1.2 50.8,60.96", "no-connect 50.8,60.96"]), []);
    assert_eq!(found(&["label A at 1.27,1.27"]), [(Wrong::LoneLabel, (12_700, 12_700))]);
    assert_eq!(found(&[r, "power GND at R1.1", "power PWR_FLAG at R1.1", "power +5V at R1.2"]), [(Wrong::NoPower, (508_000, 546_100))]);
    assert_eq!(found(&[r, "power GND at R1.1", "power +5V at R1.1", "power PWR_FLAG at R1.1", "no-connect R1.2"])[0].0, Wrong::TwoSupplies);
    assert!(found(&["place Regulator at 50.8,50.8", "place Regulator at 101.6,50.8", "wire U1.VOUT U2.VOUT"]).iter().any(|f| f.0 == Wrong::TwoOutputs));
    let twice = drawn(&[r, "place R at 76.2,50.8"]).text().replace("\"R2\"", "\"R1\"");
    assert!(check(&Doc::read(twice.as_bytes()).unwrap()).iter().any(|f| f.wrong == Wrong::TwoOfOneName && f.at == (762_000, 508_000)));
}

/// A sheet of a larger project, as KiCad writes it: its parts are named by the path from the first sheet.
#[test]
fn a_sheet_of_a_larger_project_keeps_its_place_in_it() {
    let own = |d: &Doc| format!("/{}", d.root().uuid());
    let d = drawn(&["place Regulator at 50.8,50.8", "label IN at U1.VIN"]);
    let far = d.text().replace("(project \"\"", "(project \"tank\"").replace(&format!("(path \"{}\"", own(&d)), "(path \"/aaaa/bbbb\"");
    let mut d = Doc::read(far.as_bytes()).unwrap();
    d.say("place R at 76.2,50.8").unwrap();
    assert_eq!(d.text().matches("(project \"tank\"\n\t\t\t\t(path \"/aaaa/bbbb\"").count(), 2);
    // Used twice, each part has two names, and one command gives only one.
    let twice = far.replacen("(project \"tank\"", "(project \"tank\" (path \"/aaaa/cccc\" (reference \"U7\") (unit 1))", 1);
    let mut d = Doc::read(twice.as_bytes()).unwrap();
    assert!(d.say("place R at 76.2,50.8").unwrap_err().contains("used 2 times"));
    assert!(d.say("name U1 U9").unwrap_err().contains("used 2 times"));
    assert_eq!(d.text(), twice);
    // A part that was copied from another project brings the name that it had there. That one stays.
    let mut d = Doc::read(far.as_bytes()).unwrap();
    d.say("place R at 76.2,50.8").unwrap();
    let copied = d.text().replacen("(instances", "(instances (project \"old\" (path \"/dddd\" (reference \"U3\") (unit 1)))", 1);
    let mut d = Doc::read(copied.as_bytes()).unwrap();
    d.say("place R at 88.9,50.8").unwrap();
    d.say("name U1 U9").unwrap();
    assert!(d.text().contains("(reference \"U3\")") && d.text().contains("(reference \"U9\")") && d.text().matches("(path \"/aaaa/bbbb\"").count() == 3);
    // What leads to another sheet may get its power there, and may have its other end there.
    let found = |t: &str| check(&Doc::read(t.as_bytes()).unwrap()).iter().map(|f| (f.wrong, f.at.0)).collect::<Vec<_>>();
    let (pin, rest) = (431_800, [(Wrong::OpenPin, 584_200), (Wrong::OpenPin, 508_000)]);
    assert!(found(&far).contains(&(Wrong::LoneLabel, pin)));
    let leads = found(&far.replace("(label \"IN\"", "(hierarchical_label \"IN\" (shape input)"));
    assert!(!leads.iter().any(|f| f.1 == pin) && rest.iter().all(|f| leads.contains(f)), "{leads:?}");
    // With a second part on it, it is a net that takes power and has none here.
    let mut d = Doc::read(far.as_bytes()).unwrap();
    d.say("place C at 43.18,60.96").unwrap();
    d.say("wire C1.1 U1.VIN").unwrap();
    assert!(found(d.text()).contains(&(Wrong::NoPower, pin)));
    assert!(!found(&d.text().replace("(label \"IN\"", "(hierarchical_label \"IN\" (shape input)")).iter().any(|f| f.0 == Wrong::NoPower));
}

#[test]
fn the_pointer_is_told_what_a_wire_will_meet() {
    let d = drawn(&["place Regulator at 50.8,50.8", "wire U1.VOUT 88.9,50.8", "power GND at U1.GND", "label OUT at 76.2,50.8"]);
    let all = things(&d.root());
    let at = |x: f64, y: f64| catch(&all, ((x * 1e4) as i64, (y * 1e4) as i64), 15_000);
    assert_eq!(at(58.0, 51.2), ((584_200, 508_000), Some("U1 pin 2 (VOUT)".into())));
    assert_eq!(at(76.0, 50.2), ((762_000, 508_000), Some("label OUT".into())));
    assert_eq!(at(66.4, 51.5), ((660_400, 508_000), Some("wire".into())));
    assert_eq!(at(89.0, 50.0), ((889_000, 508_000), Some("end of a wire".into())));
    assert_eq!(at(20.5, 20.1), ((203_200, 203_200), None));
}

#[test]
fn files_are_written_only_where_they_may_be() {
    let dir = std::env::temp_dir().join(format!("quarter-board-keep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b, known) = (dir.join("a.kicad_sch"), dir.join("b.kicad_sch"), Known::at(&dir.join("list/drawings.txt")));
    let mut d = drawn(&["place R at 50.8,50.8"]);
    d.keep(&a, None, &known).unwrap();
    assert!(!d.is_dirty());
    d.say("value R1 1k").unwrap();
    assert_eq!(d.keep(&a, Some(&a), &known), Ok(vec![]));
    assert!(drawn(&[]).keep(&a, None, &known).unwrap_err().contains("already exists"));
    // Somebody else wrote it meanwhile.
    let text = d.text().to_string();
    std::fs::write(&a, text.replace("1k", "2k")).unwrap();
    d.say("value R1 3k").unwrap();
    assert!(d.keep(&a, Some(&a), &known).unwrap_err().contains("changed on disk"));
    // Opened again it is still the person's own, whoever saved it: the number and the place are known.
    let theirs = text.replace("quarter_voltage", "eeschema").replace("1k", "2k");
    std::fs::write(&a, &theirs).unwrap();
    let mut d = Doc::open(&a, &known).unwrap();
    d.say("value R1 4k").unwrap();
    let said = d.keep(&a, Some(&a), &known).unwrap();
    assert!(said.len() == 1 && said[0].contains("eeschema"), "{said:?}");
    assert_eq!(std::fs::read_to_string(dir.join("a.kicad_sch.before")).unwrap(), theirs);
    // A file that only says that it is ours is not. Nor is ours with another number.
    let stranger = drawn(&["place C at 50.8,50.8"]).text().to_string();
    std::fs::write(&b, &stranger).unwrap();
    let mut d = Doc::open(&b, &known).unwrap();
    d.say("value C1 1n").unwrap();
    assert!(!d.ours() && d.keep(&b, Some(&b), &known).unwrap_err().contains("no record of creating this file on this computer"));
    std::fs::write(&a, &stranger).unwrap();
    assert!(!Doc::open(&a, &known).unwrap().ours());
    let mut d = Doc::open(&b, &known).unwrap();
    let c = dir.join("c.kicad_sch");
    d.keep(&c, Some(&b), &known).unwrap();
    assert_eq!(std::fs::read_to_string(&b).unwrap(), stranger);
    // The copy can be changed on and on, and the file that it came from still cannot, though both are the same bytes.
    assert!(Doc::open(&c, &known).unwrap().ours() && !Doc::open(&b, &known).unwrap().ours());
    let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).filter(|n| n.contains("tmp")).collect();
    assert!(names.is_empty(), "no half files stay: {names:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A write that failed once kept undo away for good, and took the version before the last run with it.
#[test]
fn a_write_that_failed_leaves_undo_as_it_was() {
    let dir = std::env::temp_dir().join(format!("quarter-board-failed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, before, known) = (dir.join("a.kicad_sch"), dir.join("a.kicad_sch.before"), Known::at(&dir.join("list/drawings.txt")));
    let texts = || (std::fs::read_to_string(&a).unwrap(), std::fs::read_to_string(&before).unwrap());
    let mut d = drawn(&["place R at 50.8,50.8"]);
    d.keep(&a, None, &known).unwrap();
    d.say("value R1 1k").unwrap();
    d.keep(&a, Some(&a), &known).unwrap();
    let (newer, older) = texts();
    assert!(newer != older);
    let both = |a: &str, b: &str| (a.to_string(), b.to_string());
    // The new text finds no place beside the file, as on a full disk: a folder has its name.
    let half = dir.join(format!("a.kicad_sch.{}.tmp", std::process::id()));
    std::fs::create_dir(&half).unwrap();
    let mut d = Doc::open(&a, &known).unwrap();
    d.say("value R1 3k").unwrap();
    assert!(d.keep(&a, Some(&a), &known).is_err());
    assert_eq!(texts(), both(&newer, &older));
    assert!(Doc::go_back(&a, &known).is_err());
    assert_eq!(texts(), both(&newer, &older));
    std::fs::remove_dir(&half).unwrap();
    #[cfg(windows)]
    {
        // The new text lies there, and somebody who only shares reading holds the file for longer than it is waited for.
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::File::options().read(true).share_mode(1).open(&a).unwrap();
        assert!(d.keep(&a, Some(&a), &known).is_err());
        assert_eq!(texts(), both(&newer, &older));
        assert!(Doc::go_back(&a, &known).is_err());
        assert_eq!(texts(), both(&newer, &older));
        drop(held);
    }
    // Undo still goes back one version, and forth again.
    assert_eq!(Doc::go_back(&a, &known), Ok(vec![]));
    assert_eq!(texts(), both(&older, &newer));
    assert_eq!(Doc::go_back(&a, &known), Ok(vec![]));
    assert_eq!(texts(), both(&newer, &older));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Programs that hold a file open without letting it be replaced, as only Windows has them.
#[cfg(windows)]
#[test]
fn a_file_that_another_program_holds_loses_nothing() {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    let dir = std::env::temp_dir().join(format!("quarter-board-held-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, before, known) = (dir.join("a.kicad_sch"), dir.join("a.kicad_sch.before"), Known::at(&dir.join("list/drawings.txt")));
    let mut d = drawn(&["place R at 50.8,50.8"]);
    d.keep(&a, None, &known).unwrap();
    let first = std::fs::read_to_string(&a).unwrap();
    d.say("value R1 1k").unwrap();
    d.keep(&a, Some(&a), &known).unwrap();
    let second = std::fs::read_to_string(&a).unwrap();
    // Undo while the version before is open to somebody who only shares reading it: the newest one is still on the disk.
    let held = std::fs::File::options().read(true).share_mode(1).open(&before).unwrap();
    let said = Doc::go_back(&a, &known).unwrap();
    drop(held);
    assert!(said.len() == 1 && said[0].contains("could not be replaced"), "{said:?}");
    assert_eq!(std::fs::read_to_string(&a).unwrap(), first);
    let texts: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()).filter(|p| p.is_file()).map(|p| std::fs::read_to_string(p).unwrap()).collect();
    assert!(texts.contains(&second));
    // Another program saves in place while this one waits for the file. Its save stays.
    let mut d = Doc::open(&a, &known).unwrap();
    d.say("value R1 3k").unwrap();
    let theirs = second.replace("1k", "2k");
    let mut other = std::fs::File::options().write(true).share_mode(1).open(&a).unwrap();
    let text = theirs.clone();
    let writes = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        other.set_len(0).unwrap();
        other.write_all(text.as_bytes()).unwrap();
    });
    assert!(d.keep(&a, Some(&a), &known).unwrap_err().contains("changed on disk"));
    writes.join().unwrap();
    assert_eq!(std::fs::read_to_string(&a).unwrap(), theirs);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// For looking at one case: `SHOW="turn R1;turn R1" cargo test ... show -- --ignored --nocapture`.
#[test]
#[ignore = "only shows the wires after some commands"]
fn show() {
    let list = |d: &Doc| things(&d.root()).iter().filter(|t| t.kind == Kind::Wire).map(|t| t.points.iter().map(|p| format!("{:.2},{:.2}", p.0 as f64 / 1e4, p.1 as f64 / 1e4)).collect::<Vec<_>>().join(" - ")).collect::<BTreeSet<_>>();
    for run in std::env::var("SHOW").unwrap().split('|') {
        let mut d = first_board();
        for l in run.split(';') {
            let before = list(&d);
            let done = d.say(l).unwrap();
            let now = list(&d);
            println!("{l}: {:?}", done.said);
            before.difference(&now).for_each(|w| println!("  - {w}"));
            now.difference(&before).for_each(|w| println!("  + {w}"));
        }
    }
}

/// A wire goes on into a bus at the end of a bus entry, on whichever side the bus is. An entry that touches no bus leads nowhere.
#[test]
fn a_wire_that_ends_on_a_bus_entry_does_not_end_in_nothing() {
    let base = drawn(&["place R at 50.8,50.8", "wire R1.1 76.2,46.99"]);
    let with = |more: &str| {
        let t = base.text().trim_end().strip_suffix(')').unwrap().to_string() + more + "\n)\n";
        check(&Doc::read(t.as_bytes()).unwrap()).into_iter().filter(|f| matches!(f.wrong, Wrong::WireEnds | Wrong::WireBeside)).count()
    };
    let entry = |at: &str, size: &str| format!("(bus_entry (at {at}) (size {size}) (stroke (width 0) (type default)) (uuid \"e1\"))");
    let bus = "(bus (pts (xy 78.74 40.64) (xy 78.74 60.96)) (stroke (width 0) (type default)) (uuid \"b1\"))";
    assert_eq!(with(""), 1);
    assert_eq!(with(&(entry("76.2 46.99", "2.54 2.54") + bus)), 0);
    // Written from the bus to the wire.
    assert_eq!(with(&(entry("78.74 49.53", "-2.54 -2.54") + bus)), 0);
    // No bus, a bus elsewhere, an entry elsewhere.
    assert_eq!(with(&entry("76.2 46.99", "2.54 2.54")), 1);
    assert_eq!(with(&(entry("76.2 46.99", "2.54 2.54") + &bus.replace("78.74", "81.28"))), 1);
    assert_eq!(with(&(entry("76.2 52.07", "2.54 2.54") + bus)), 1);
}

/// One supply name is one net on all sheets of a project, so a flag on one sheet is there on the others, and only for its own name.
#[test]
fn a_supply_that_another_sheet_gives_is_a_supply() {
    let base = ["place R at 50.8,50.8", "power +5V at R1.1", "power GND at R1.2"];
    let user = drawn(&base);
    let none = |d: &Doc, on: &BTreeSet<String>| check_in(d, on).iter().filter(|f| f.wrong == Wrong::NoPower).count();
    let giver = drawn(&[&base[..], &["power PWR_FLAG at R1.1"]].concat());
    assert_eq!(powered(&giver), BTreeSet::from(["+5V".to_string()]));
    assert_eq!(powered(&user), BTreeSet::new());
    assert_eq!(check(&user).iter().filter(|f| f.wrong == Wrong::NoPower).count(), 2);
    assert_eq!(none(&user, &powered(&giver)), 1);
    assert_eq!(none(&user, &BTreeSet::from(["+3V3".to_string()])), 2);
    // Signs without a value are not one supply.
    let t = giver.text().replace("(property \"Value\" \"+5V\"", "(property \"Value\" \"\"");
    assert_eq!(powered(&Doc::read(t.as_bytes()).unwrap()), BTreeSet::new());
}
