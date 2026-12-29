//! "ERC: no errors" may not stand beside an error that KiCad finds. The cases of two critics, and two sweeps with KiCad as
//! the judge: every item of eight circuits deleted once, and symbols with several pins at one place, open and wired.
//! The sweeps only ask. KiCad answers in `tools/check/kicad.py`, where the reasons for allowed differences stand too.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[path = "../../../crates/board/tests/ask/mod.rs"]
mod ask;
use ask::{ask, asked, word};
use quarter_board::check::{Finding, Wrong, check, scope};
use quarter_board::look::{Kind, things};
use quarter_board::node::mm;
use quarter_board::{Doc, library};

const CIRCUITS: &[(&str, &str)] = &[
    ("first board", include_str!("../../../crates/board/tests/first_board.txt")),
    ("supply", include_str!("../../../crates/board/tests/circuits/supply.txt")),
    ("controller", include_str!("../../../crates/board/tests/circuits/controller.txt")),
    ("amplifier", include_str!("../../../crates/board/tests/circuits/amplifier.txt")),
    ("bus", include_str!("../../../crates/board/tests/circuits/bus.txt")),
    ("half bridge", include_str!("../../../crates/board/tests/circuits/half-bridge.txt")),
    ("usb charger", include_str!("../../../crates/board/tests/circuits/usb-charger.txt")),
    ("rs-485 node", include_str!("../../../crates/board/tests/circuits/rs485.txt")),
];

fn drawn(lines: &[&str]) -> Doc {
    let mut d = Doc::new();
    lines.iter().for_each(|l| _ = d.say(l).unwrap_or_else(|e| panic!("{l}: {e}")));
    d
}

fn lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| !l.starts_with("//") && !l.trim().is_empty()).collect()
}

fn library_here() -> bool {
    let there = library::folder().is_some();
    if !there {
        println!("KiCad's library is not here, so this is not checked");
    }
    there
}

fn kinds(d: &Doc) -> Vec<Wrong> {
    check(d).iter().map(|f| f.wrong).collect()
}

fn find(d: &Doc, w: Wrong) -> Vec<Finding> {
    check(d).into_iter().filter(|f| f.wrong == w).collect()
}

#[test]
fn pins_at_one_place_are_one_place() {
    if !library_here() {
        return;
    }
    let fet = ["place Transistor_FET:BSC040N08NS5 at 101.6,101.6 reference Q1", "place Conn_2 at 50.8,101.6 rotate 180 reference J1", "wire J1.1 Q1.G", "wire J1.2 Q1.D"];
    let d = drawn(&fet);
    let open = find(&d, Wrong::OpenPin);
    assert_eq!(open.len(), 1, "{:?}", check(&d));
    assert!(open[0].text.starts_with("Q1 pins 1, 2, 3 (S) are unconnected."), "{}", open[0].text);
    // With the flag on them they are meant so.
    let mut d = drawn(&fet);
    d.say("no-connect Q1.1").unwrap();
    assert_eq!(kinds(&d), []);
    // A label on them alone is told as before, and not more than that.
    let usb = drawn(&["place Connector:USB_C_Receptacle_USB2.0_16P at 101.6,101.6"]);
    let said: Vec<String> = find(&usb, Wrong::OpenPin).into_iter().map(|f| f.text).collect();
    assert!(said.iter().any(|t| t.contains("VBUS")) && said.iter().any(|t| t.contains("GND")), "{said:?}");
    // Supply pins that are wired to nothing are unconnected. A PWR_FLAG would not help them.
    let chip = drawn(&["place MCU_ST_STM32G0:STM32G030F6Px at 101.6,101.6"]);
    assert!(find(&chip, Wrong::NoPower).is_empty(), "{:?}", find(&chip, Wrong::NoPower));
}

#[test]
fn a_label_is_looked_at_where_it_stands() {
    let d = drawn(&["place R at 50.8,50.8", "place R at 76.2,50.8", "label A at R1.1", "label A at R2.1", "label B at R1.2", "label B at R2.2", "label A at 152.4,50.8"]);
    let lone = find(&d, Wrong::LoneLabel);
    assert_eq!(lone.iter().map(|f| f.at).collect::<Vec<_>>(), [(1_524_000, 508_000)], "{lone:?}");
    // A part takes the labels along that stood only on its pins, and says which.
    let mut d = drawn(&["place R at 50.8,50.8", "place R at 76.2,50.8", "place R at 101.6,50.8", "label A at R1.1", "label A at R2.1", "label B at R1.2", "label B at R2.2", "label A at R3.1", "label B at R3.2"]);
    let done = d.say("delete R3").unwrap();
    assert!(done.said.iter().any(|s| s == "Net labels removed with it: A, B."), "{:?}", done.said);
    assert_eq!(things(&d.root()).iter().filter(|t| t.kind == Kind::Label).count(), 4);
    assert_eq!(kinds(&d), []);
    // One that also stands on a wire stays with the wire.
    let mut d = drawn(&["place R at 50.8,50.8", "place R at 76.2,50.8", "wire R1.1 R2.1", "label A at R1.1", "no-connect R1.2", "no-connect R2.2"]);
    d.say("delete R1").unwrap();
    assert_eq!(things(&d.root()).iter().filter(|t| t.kind == Kind::Label).count(), 1);
    // A part that is put onto a label says which net it got.
    let mut d = drawn(&["place R at 50.8,50.8", "label BUS_A at R1.1", "label BUS_A at 101.6,46.99"]);
    let done = d.say("place C at 101.6,50.8").unwrap();
    assert!(done.said.iter().any(|s| s == "C1 pin 1 is connected to net BUS_A."), "{:?}", done.said);
}

/// A regulator whose input has no power output, by labels that only this sheet can see.
fn regulator(one: &str, other: &str) -> Doc {
    drawn(&["place Regulator at 101.6,76.2", "place Conn_2 at 50.8,76.2 rotate 180", "place C at 127,88.9", &format!("label {one} at U1.VIN"), &format!("label {other} at J1.1"), "wire U1.VOUT C1.1", "power GND at U1.GND", "power GND at C1.2", "power GND at J1.2", "power PWR_FLAG at J1.2"])
}

#[test]
fn a_global_label_on_a_single_sheet_leads_nowhere() {
    let global = |d: &Doc| Doc::read(d.text().replace("(label \"", "(global_label \"").replace("(global_label \"VIN\"", "(global_label \"VIN\" (shape input)").replace("(global_label \"VIM\"", "(global_label \"VIM\" (shape input)").as_bytes()).unwrap();
    let plain = regulator("VIN", "VIN");
    assert_eq!(kinds(&plain), [Wrong::NoPower]);
    assert_eq!(kinds(&global(&plain)), [Wrong::NoPower]);
    let typo = regulator("VIM", "VIN");
    assert_eq!(kinds(&global(&typo)), kinds(&typo));
    assert_eq!(find(&global(&typo), Wrong::LoneLabel).len(), 2);
    // On a sheet of a larger project the same net goes on elsewhere. It is not judged, and that is said with its name.
    let own = format!("(path \"/{}\"", plain.root().uuid());
    let part = Doc::read(global(&plain).text().replace(&own, "(path \"/aaaa/bbbb\"").as_bytes()).unwrap();
    assert_eq!(kinds(&part), []);
    let (_, not) = scope(&part);
    assert!(not.iter().any(|n| n.contains("VIN")), "{not:?}");
    assert!(!scope(&plain).1.iter().any(|n| n.contains("VIN")));
}

#[test]
fn outputs_are_one_only_where_they_are_at_one_place() {
    if !library_here() {
        return;
    }
    let outputs = |d: &Doc| find(d, Wrong::TwoOutputs).into_iter().map(|f| f.text).collect::<Vec<_>>();
    // Q of one flip-flop on Q of the other, and Q on its own inverse, which has the same name.
    let d = drawn(&["place 74xx:74HC74 at 101.6,101.6 reference U1", "place 74xx:74HC74 at 152.4,101.6 reference U1 unit 2", "wire U1.5 U1.9"]);
    assert_eq!(outputs(&d).len(), 1, "{:?}", check(&d));
    let d = drawn(&["place 4xxx_IEEE:4538 at 101.6,101.6 reference U1", "wire U1.6 U1.7"]);
    assert_eq!(outputs(&d).len(), 1, "{:?}", check(&d));
    // Two supply pins of one name can be meant so, and the words say that.
    let d = drawn(&["place MCU_ST_STM32H5:STM32H503CBTx at 101.6,101.6 reference U1", "wire U1.22 U1.46"]);
    let said = outputs(&d);
    assert!(said.len() == 1 && said[0].contains("VCAP") && said[0].contains("data sheet") && !said[0].contains("damage"), "{said:?}");
    // Several legs of one output at one place are one, and that this was assumed is said.
    let d = drawn(&["place Regulator at 50.8,50.8", "wire U1.VOUT 88.9,50.8", "label OUT at 88.9,50.8"]);
    let twice = d.text().replacen("(pin power_out line", "(pin power_out line (at 7.62 0 180) (length 2.54) (name \"VOUT\") (number \"4\")) (pin power_out line", 1);
    let d = Doc::read(twice.as_bytes()).unwrap();
    assert_eq!(outputs(&d), [] as [String; 0]);
    assert!(scope(&d).1.iter().any(|n| n.contains("net OUT")), "{:?}", scope(&d).1);
}

#[test]
fn text_variables_are_named_as_not_checked() {
    let d = drawn(&["place R at 50.8,50.8 value ${FOO}", "no-connect R1.1", "no-connect R1.2"]);
    let (_, not) = scope(&d);
    assert!(not.iter().any(|n| n.contains("${NAME}") && n.contains("R1")), "{not:?}");
}

#[test]
fn kicad_is_asked_for_errors_and_nets_of_the_eight_circuits() {
    if !library_here() || !asked() {
        return;
    }
    for (name, text) in CIRCUITS {
        let d = drawn(&lines(text));
        ask("same circuits", name, &[("a.kicad_sch", d.text())], &ask::list(check(&d).iter().map(|f| word(&f.text))));
        let w = d.wired();
        ask("names circuits", name, &[("a.kicad_sch", d.text())], &ask::names(&w));
        let mut on: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
        for u in &w.units {
            u.pins.iter().for_each(|p| _ = on.entry(p.net).or_default().insert(format!("{}.{}", u.name, p.number)));
        }
        ask("nets circuits", name, &[("a.kicad_sch", d.text())], &ask::nets(&on.into_values().collect()));
    }
}

/// Each item of each circuit is taken out once, from the bare text, so that nothing tidies up behind it. Parts go by the
/// command too.
#[test]
fn every_item_is_deleted_once_and_kicad_is_asked_for_errors() {
    if !library_here() || !asked() {
        return;
    }
    let mut tried = 0;
    for (name, text) in CIRCUITS {
        let d = drawn(&lines(text));
        let root = d.root();
        for t in things(&root) {
            let Some(n) = root.items().iter().find(|n| n.uuid() == t.id) else { continue };
            let mut bare = d.text().to_string();
            bare.replace_range(n.place(), "");
            let mut all = vec![("cut out", Doc::read(bare.as_bytes()).unwrap())];
            if t.kind == Kind::Part {
                let mut e = d.clone();
                e.say(&format!("delete {}", t.id)).unwrap();
                all.push(("deleted", e));
            }
            for (how, e) in all {
                tried += 1;
                ask("clean deletes", &format!("{name}, {} {} {how}", t.name, t.value), &[("a.kicad_sch", e.text())], &ask::list(check(&e).iter().map(|f| word(&f.text))));
            }
        }
    }
    assert!(tried > 500, "{tried}");
}

/// Symbols that have several pins at one place, taken evenly from the whole library.
fn stacked(most: usize) -> Vec<String> {
    let folder: PathBuf = library::folder().unwrap();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "kicad_sym")).collect();
    files.sort();
    let mut all = vec![];
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        let root = quarter_board::node::parse(&text).unwrap();
        for s in root.all("symbol") {
            let mut seen = BTreeSet::new();
            if s.one("power").is_none() && s.all("symbol").filter(|u| !u.at(1).ends_with("_2")).any(|u| u.all("pin").any(|p| !seen.insert((u.at(1).to_string(), p.spot())))) {
                all.push(format!("{}:{}", f.file_stem().unwrap().to_string_lossy(), s.at(1)));
            }
        }
    }
    let step = (all.len() / most).max(1);
    println!("{} symbols with pins at one place, every {step}. is tried", all.len());
    all.into_iter().step_by(step).collect()
}

#[test]
fn symbols_with_stacked_pins_are_open_and_wired_and_kicad_is_asked() {
    if !library_here() || !asked() {
        return;
    }
    let names = stacked(240);
    for wired in [false, true] {
        for name in &names {
            let mut d = Doc::new();
            d.say(&format!("place {name} at 254,254 reference U1")).unwrap_or_else(|e| panic!("{name}: {e}"));
            let place = |p: (i64, i64)| format!("{},{}", mm(p.0), mm(p.1));
            let pins: BTreeMap<String, (i64, i64)> = d.wired().units.iter().flat_map(|u| u.pins.iter().map(|p| (p.number.clone(), p.at)).collect::<Vec<_>>()).collect();
            let spots: BTreeSet<(i64, i64)> = pins.values().copied().collect();
            if wired {
                // Each place gets a net label of its own, all at once: one by one takes long on a large chip.
                let labels: String = spots.iter().enumerate().map(|(i, p)| format!("\t(label \"N{i}\" (at {} {} 0) (effects (font (size 1.27 1.27))) (uuid \"{}\"))\n", mm(p.0), mm(p.1), quarter_board::doc::uuid())).collect();
                d = Doc::read(d.text().replace("\t(sheet_instances", &(labels + "\t(sheet_instances")).as_bytes()).unwrap();
            }
            let open = ask::list(check(&d).iter().filter(|f| f.wrong == Wrong::OpenPin).map(|f| word(&place(f.at))));
            let pins = pins.iter().map(|(n, p)| format!("{}:{}", word(n), word(&place(*p)))).collect::<Vec<_>>().join(",");
            ask("open stacks", &format!("{name}{}", if wired { ", wired" } else { "" }), &[("a.kicad_sch", d.text())], &format!("{{\"pins\":{{{pins}}},\"open\":{open}}}"));
        }
    }
    println!("{} symbols", names.len());
}
