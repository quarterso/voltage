//! Held against KiCad itself, where it is installed: it opens what is drawn here without an error, and joins the same
//! pins. Without KiCad these tests say so and are left out.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use quarter_board::{Doc, check, wired};

const KICAD: &str = "/Applications/KiCad/KiCad.app/Contents/MacOS/kicad-cli";

fn kicad() -> Option<PathBuf> {
    let k = std::env::var_os("KICAD_CLI").map_or(KICAD.into(), PathBuf::from);
    if !k.is_file() {
        println!("KiCad is not here, so this is not checked");
        return None;
    }
    Some(k)
}

/// A folder that goes away again.
struct Room(PathBuf);

impl Room {
    fn new(name: &str) -> Room {
        let d = std::env::temp_dir().join(format!("quarter-board-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Room(d)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(k: &Path, args: &[&str], out: &Path, file: &Path) -> Result<String, String> {
    let o = Command::new(k).args(args).arg("-o").arg(out).arg(file).output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).lines().chain(String::from_utf8_lossy(&o.stdout).lines()).filter(|l| !l.contains("Fontconfig")).collect::<Vec<_>>().join(" "));
    }
    std::fs::read_to_string(out).map_err(|e| e.to_string())
}

type Nets = BTreeSet<BTreeSet<(String, String)>>;

/// The nets of KiCad's netlist: each a list of part and pin.
fn theirs(k: &Path, room: &Path, file: &Path) -> Result<Nets, String> {
    let text = run(k, &["sch", "export", "netlist"], &room.join("out.net"), file)?;
    let root = quarter_board::node::parse(&text)?;
    Ok(root.one("nets").map_or(Nets::new(), |n| n.all("net").map(|n| n.all("node").map(|p| (p.one("ref").unwrap().at(1).to_string(), p.one("pin").unwrap().at(1).to_string())).collect()).collect()))
}

fn ours(d: &Doc) -> Nets {
    nets(&d.wired())
}

fn nets(w: &wired::Wired) -> Nets {
    let mut all = vec![BTreeSet::new(); w.nets.len()];
    for u in &w.units {
        u.pins.iter().for_each(|p| _ = all[p.net].insert((u.name.clone(), p.number.clone())));
    }
    all.into_iter().filter(|n| !n.is_empty()).collect()
}

/// What KiCad's own rules say: how bad, which rule, and the words.
fn erc(k: &Path, room: &Path, file: &Path) -> Vec<(String, String, String)> {
    let text = run(k, &["sch", "erc", "--format", "json", "--severity-all"], &room.join("erc.json"), file).unwrap();
    // Each finding has its words, its severity and its type in this order.
    let said = |l: &str| l.split_once(": \"").map(|x| x.1.trim_end_matches(',').trim_end_matches('"').to_string()).unwrap_or_default();
    let (mut out, mut words, mut bad) = (vec![], String::new(), String::new());
    for l in text.lines().map(str::trim) {
        if l.starts_with("\"description\"") { words = said(l) }
        if l.starts_with("\"severity\"") { bad = said(l) }
        if l.starts_with("\"type\"") { out.push((bad.clone(), said(l), words.clone())) }
    }
    out
}

pub fn first_board() -> Doc {
    let mut d = Doc::new();
    for l in include_str!("first_board.txt").lines().filter(|l| !l.starts_with("//")) {
        let done = d.say(l).unwrap_or_else(|e| panic!("{l}: {e}"));
        assert!(done.said.is_empty() && done.wrong.is_empty(), "{l}: {done:?}");
    }
    d
}

#[test]
fn the_first_board_is_drawn_by_commands_and_is_right() {
    let d = first_board();
    let net = |p: &[(&str, &str)]| p.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<BTreeSet<_>>();
    let want: Nets = [
        net(&[("J1", "1"), ("U1", "3"), ("C1", "1")]),
        net(&[("J1", "2"), ("U1", "1"), ("C1", "2"), ("C2", "2"), ("D1", "1"), ("J2", "2")]),
        net(&[("U1", "2"), ("C2", "1"), ("R1", "1"), ("J2", "1")]),
        net(&[("R1", "2"), ("D1", "2")]),
    ].into();
    // The output capacitor is the one of the regulator's data sheet, its plus on the output.
    let w = d.wired();
    let c2 = w.units.iter().find(|u| u.name == "C2").unwrap();
    assert_eq!((c2.kind.as_str(), c2.value.as_str(), w.nets[c2.number("1").unwrap().net].name.as_str()), ("Quarter:C_Polarized", "22uF", "+3V3"));
    assert_eq!(ours(&d), want);
    assert_eq!(check::check(&d), []);
    let Some(k) = kicad() else { return };
    let room = Room::new("first");
    let f = room.0.join("first.kicad_sch");
    std::fs::write(&f, d.text()).unwrap();
    assert_eq!(theirs(&k, &room.0, &f).unwrap(), want);
    let said = erc(&k, &room.0, &f);
    println!("{said:#?}");
    assert!(!said.iter().any(|s| s.0 == "error"));
}

/// Every schematic below a folder.
fn all_in(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut list: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    list.sort();
    for p in list {
        if p.is_dir() { all_in(&p, out) } else if p.extension().is_some_and(|e| e == "kicad_sch") { out.push(p) }
    }
}

/// The lines of two texts that differ, when both have as many.
fn other_lines<'a>(a: &'a str, b: &'a str) -> Option<Vec<(&'a str, &'a str)>> {
    (a.lines().count() == b.lines().count()).then(|| a.lines().zip(b.lines()).filter(|(a, b)| a != b).collect())
}

/// KiCad's own templates, and the folders in KICAD_FOLDERS: files that other people made, in every version since 6.
/// What nobody changes comes back byte for byte. One value is changed, and nothing else is. A part is moved, and KiCad
/// finds the same nets.
#[test]
fn nothing_is_lost_in_files_of_other_people() {
    let Some(k) = kicad() else { return };
    let templates = k.ancestors().nth(2).unwrap().join("SharedSupport/template");
    let mut files = vec![];
    all_in(&templates, &mut files);
    for f in std::env::var("KICAD_FOLDERS").unwrap_or_default().split(':').filter(|f| !f.is_empty()) {
        let before = files.len();
        all_in(Path::new(f), &mut files);
        assert!(files.len() > before, "nothing in {f}");
    }
    if files.is_empty() {
        return println!("no schematics here, so this is not checked");
    }
    let room = Room::new("others");
    let (mut versions, mut valued, mut nets_same, mut moved, mut told, mut no_kicad): (std::collections::BTreeMap<u32, usize>, usize, usize, usize, usize, usize) = Default::default();
    let (mut drawn, mut refused, mut parted) = (0, 0, 0);
    let mut bad: Vec<String> = vec![];
    for (n, f) in files.iter().enumerate() {
        let name = f.strip_prefix(f.ancestors().nth(3).unwrap()).unwrap().display().to_string();
        let bytes = std::fs::read(f).unwrap();
        let mut d = match Doc::read(&bytes) {
            Ok(d) => d,
            Err(e) => {
                bad.push(format!("{name}: not read: {e}"));
                continue;
            }
        };
        *versions.entry(d.version()).or_default() += 1;
        let copy = room.0.join(format!("{n}.kicad_sch"));
        d.keep(&copy, Some(f), &quarter_board::Known::at(&room.0.join("drawings.txt"))).unwrap();
        if std::fs::read(&copy).unwrap() != bytes {
            bad.push(format!("{name}: it came back as something else"));
        }
        if let Some(why) = d.locked() {
            bad.push(format!("{name}: {why}"));
            continue;
        }
        // A whole project is copied, so that KiCad finds the other sheets.
        let dir = room.0.join(format!("p{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        let home = f.parent().unwrap();
        let mut sheets = vec![];
        all_in(home, &mut sheets);
        for s in &sheets {
            let to = dir.join(s.strip_prefix(home).unwrap());
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(s, to).unwrap();
        }
        let pro = f.with_extension("kicad_pro");
        if pro.is_file() {
            std::fs::copy(&pro, dir.join(pro.file_name().unwrap())).unwrap();
        }
        let here = dir.join(f.file_name().unwrap());
        let before = theirs(&k, &room.0, &here);
        let names: Vec<(String, String)> = quarter_board::look::things(&d.root()).into_iter().filter(|t| t.kind == quarter_board::look::Kind::Part && !t.name.ends_with('?')).map(|t| (t.id, t.name)).collect();
        let Some((id, part)) = names.first().cloned() else { continue };
        let old = d.text().to_string();
        if let Err(e) = d.say(&format!("value {id} \"QX 1\"")) {
            bad.push(format!("{name}: the value of {part}: {e}"));
            continue;
        }
        valued += 1;
        match other_lines(&old, d.text()) {
            Some(l) if !l.is_empty() && l.len() <= 2 && l.iter().all(|(_, b)| b.contains("\"QX 1\"")) => {}
            l => bad.push(format!("{name}: the value of {part} changed {:?} lines", l.map(|l| l.len()))),
        }
        std::fs::write(&here, d.text()).unwrap();
        let Ok(before) = before else {
            no_kicad += 1;
            continue;
        };
        match theirs(&k, &room.0, &here) {
            Ok(now) if now == before => nets_same += 1,
            Ok(now) => bad.push(format!("{name}: other nets after a new value: {:?}", before.symmetric_difference(&now).take(2).collect::<Vec<_>>())),
            Err(e) => bad.push(format!("{name}: KiCad does not read it any more: {e}")),
        }
        // Some parts from all over the sheet go two steps to the right.
        for (id, part) in names.iter().step_by((names.len() / 4).max(1)).take(4) {
            let mut m = d.clone();
            match m.say(&format!("move {id} by 2.54,0")) {
                // A move that would part two nets is not done, and says why.
                Err(e) if e.contains("no longer connected") && m.text() == d.text() => parted += 1,
                Err(e) => bad.push(format!("{name}: {part} was not moved: {e}")),
                Ok(done) => {
                    moved += 1;
                    std::fs::write(&here, m.text()).unwrap();
                    let now = theirs(&k, &room.0, &here);
                    if !done.wrong.is_empty() {
                        told += 1;
                    } else if now.as_ref() != Ok(&before) {
                        bad.push(format!("{name}: other nets after {part} was moved: {:?}", now.map(|n| before.symmetric_difference(&n).take(2).cloned().collect::<Vec<_>>())));
                    }
                }
            }
        }
        // A small circuit is drawn beside what is there, in the words of the file's own version.
        let mut m = d.clone();
        let far = quarter_board::look::things(&m.root()).iter().map(|t| t.room.1.0.max(0)).max().unwrap_or(0) / 12_700 * 12_700 + 12_700 * 20;
        let at = |dx: i64, y: i64| format!("{},{}", quarter_board::node::mm(far + dx * 12_700), quarter_board::node::mm(y * 12_700));
        let lines = [format!("place R at {} name R9901 value 4k7", at(0, 20)), format!("place C at {} turn 90 name C9902", at(10, 30)), "wire R9901.2 C9902.1".into(), "power GND at C9902.2".into(), format!("label QX_LABEL at {}", at(0, 10)), format!("wire R9901.1 {}", at(0, 10)), "name R9901 R9903".into(), "value R9903 5k1".into()];
        match lines.iter().try_for_each(|l| m.say(l).map(|_| ()).map_err(|e| format!("{l}: {e}"))) {
            // A sheet of a project of KiCad 6 that is not the first one cannot name its parts, and says so.
            Err(e) if d.version() < 20230121 && e.contains("root sheet") || e.contains("times in its project") => refused += 1,
            Err(e) => bad.push(format!("{name}: {e}")),
            Ok(()) => {
                std::fs::write(&here, m.text()).unwrap();
                let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
                match theirs(&k, &room.0, &here) {
                    Err(e) => bad.push(format!("{name}: KiCad does not read what was drawn on it: {e}")),
                    Ok(now) if !now.contains(&[pair("R9903", "2"), pair("C9902", "1")].into()) || !now.contains(&[pair("R9903", "1")].into()) || !now.iter().any(|n| n.contains(&pair("C9902", "2"))) => bad.push(format!("{name}: KiCad joins what was drawn in another way: {:?}", now.iter().filter(|n| n.iter().any(|p| p.0.contains("990"))).collect::<Vec<_>>())),
                    Ok(_) => drawn += 1,
                }
            }
        }
        _ = std::fs::remove_dir_all(&dir);
    }
    println!("{drawn} were drawn on, {refused} refused it; {parted} moves were refused, since they would part a net");
    println!("{} files, by version {versions:?}; {valued} with a new value, {nets_same} of them with the same nets in KiCad, {no_kicad} that KiCad did not read before either; {moved} moves, {told} said that they joined something", files.len());
    bad.iter().for_each(|b| println!("  {}", b.chars().take(400).collect::<String>()));
    assert!(bad.is_empty(), "{} are not right", bad.len());
}

/// Faults that people make, one at a time, in the first board: what KiCad's rules say of each, and what we say. Where the
/// two differ, it stands here.
#[test]
fn twenty_planted_faults_against_kicads_rules() {
    use check::Wrong::{self, *};
    let Some(k) = kicad() else { return };
    let room = Room::new("faults");
    let change = |d: &Doc, from: &str, to: &str| {
        assert!(d.text().contains(from), "{from}");
        Doc::read(d.text().replace(from, to).as_bytes()).unwrap()
    };
    let say = |lines: &[&str]| {
        let mut d = first_board();
        lines.iter().for_each(|l| _ = d.say(l).unwrap_or_else(|e| panic!("{l}: {e}")));
        d
    };
    let r3 = ["place R at 190.5,76.2 name R3"];
    let with = |more: &[&'static str]| say(&[&r3[..], more].concat());
    let faults: Vec<(&str, Doc, &[Wrong], &[&str])> = vec![
        ("the wire to a capacitor is missing", say(&["delete 86.36,78.74"]), &[OpenPin], &["pin_not_connected"]),
        ("the wire between resistor and lamp is missing", say(&["delete 132.08,90.17"]), &[OpenPin, OpenPin], &["pin_not_connected"]),
        ("5 V and 3.3 V are joined", say(&["wire 91.44,76.2 91.44,60.96 114.3,60.96 114.3,76.2"]), &[TwoSupplies, TwoOutputs], &["multiple_net_names", "pin_to_pin"]),
        ("two regulators give to one net", say(&["place Regulator at 101.6,50.8", "wire U2.VOUT U1.VOUT", "wire U2.VIN U1.VIN", "wire U2.GND 101.6,60.96 119.38,60.96 119.38,101.6"]), &[TwoOutputs], &["pin_to_pin"]),
        ("nobody says that 5 V comes in", say(&["delete #FLG01"]), &[NoPower], &["power_pin_not_driven"]),
        ("nobody says that ground comes in", say(&["delete #FLG02"]), &[NoPower], &["power_pin_not_driven"]),
        ("a label stands in the air", say(&["label SDA at 25.4,25.4"]), &[LoneLabel], &["label_dangling"]),
        ("a label has no other end", with(&["no-connect R3.1", "wire R3.2 190.5,88.9", "label SDA at 190.5,88.9"]), &[LoneLabel], &["isolated_pin_label"]),
        ("a label is written in two ways", with(&["place R at 203.2,76.2 name R4", "no-connect R3.1", "no-connect R4.1", "label SDA at R3.2", "label Sda at R4.2"]), &[LoneLabel, LoneLabel], &["isolated_pin_label", "similar_labels"]),
        ("two names on one net", with(&["place R at 203.2,76.2 name R4", "no-connect R3.1", "no-connect R4.1", "wire R3.2 R4.2", "label SDA at R3.2", "label SCL at R4.2"]), &[TwoNames], &["multiple_net_names"]),
        ("two parts have one name", change(&say(&[]), "\"C2\"", "\"C1\""), &[TwoOfOneName], &[]),
        ("a wire ends half a step beside a pin", with(&["no-connect R3.2", "wire 191.77,72.39 203.2,72.39", "label A at 203.2,72.39"]), &[OpenPin, WireBeside, LoneLabel], &["pin_not_connected", "unconnected_wire_endpoint"]),
        ("a wire ends in nothing", say(&["wire 91.44,76.2 91.44,66.04"]), &[WireEnds], &["unconnected_wire_endpoint"]),
        ("a pin that is joined is marked as open", say(&["no-connect C1.1"]), &[MarkedButJoined], &["no_connect_connected"]),
        ("a part has no number", with(&["no-connect R3.1", "no-connect R3.2", "name R3 R?"]), &[NoNumber], &[]),
        ("the dot is missing where a wire meets another", say(&["delete 86.36,76.2"]), &[OpenPin, WireEnds], &["pin_not_connected", "unconnected_wire_endpoint"]),
        ("the inputs of an op amp are open", say(&["place OpAmp at 190.5,76.2", "wire U2.V+ 187.96,60.96 129.54,60.96 129.54,76.2", "wire U2.V- 187.96,106.68 109.22,106.68 109.22,101.6", "no-connect U2.1"]), &[OpenPin, OpenPin], &["pin_not_connected"]),
        ("a lamp is the wrong way around", say(&["mirror D1 x"]), &[], &[]),
        ("a part has no value", say(&["value R1 \"\""]), &[NoValue], &[]),
        ("a part stands beside the grid", with(&["no-connect R3.1", "no-connect R3.2", "move R3 by 0.5,0"]), &[OffGrid], &["endpoint_off_grid"]),
    ];
    let (mut both, mut only, mut kicads, mut none) = (0, 0, 0, 0);
    let mut bad = vec![];
    for (name, d, want, theirs) in &faults {
        let f = room.0.join("fault.kicad_sch");
        std::fs::write(&f, d.text()).unwrap();
        let ours: Vec<Wrong> = check::check(d).iter().map(|f| f.wrong).collect();
        let said: BTreeSet<String> = erc(&k, &room.0, &f).into_iter().map(|s| s.1).filter(|s| s != "lib_symbol_issues").collect();
        match (ours.is_empty(), said.is_empty()) { (false, false) => both += 1, (false, true) => only += 1, (true, false) => kicads += 1, _ => none += 1 }
        println!("{name}: we say {}; KiCad says {}", ours.iter().map(|w| w.word()).collect::<Vec<_>>().join(", "), said.iter().cloned().collect::<Vec<_>>().join(", "));
        if ours != *want || !theirs.iter().all(|t| said.contains(*t)) || theirs.is_empty() != said.is_empty() {
            bad.push(*name);
        }
    }
    println!("{} faults: {both} found by both, {only} only by us, {kicads} only by KiCad, {none} by nobody", faults.len());
    assert!(bad.is_empty(), "another answer than is written here: {bad:?}");
}

/// Symbols of KiCad's own library, through us and back to KiCad: it reads them, and each pin is where KiCad has it.
#[test]
fn symbols_of_the_installed_library_are_drawn_with() {
    let Some(k) = kicad() else { return };
    let Some(f) = quarter_board::library::folder() else { return println!("KiCad's symbols are not here, so this is not checked") };
    let all = quarter_board::library::index(&f);
    assert!(all.len() > 10_000, "{}", all.len());
    let first = |t: &str| quarter_board::library::search(&all, t, 5).first().map(|s| s.name.clone()).unwrap_or_default();
    assert_eq!((first("lm358").as_str(), first("device:r").as_str(), first("ams1117-3.3").as_str()), ("Amplifier_Operational:LM358", "Device:R", "Regulator_Linear:AMS1117-3.3"));
    let room = Room::new("library");
    let mut d = Doc::new();
    for l in ["place Regulator_Linear:AMS1117-3.3 at 50.8,50.8", "place Device:C at 76.2,60.96", "place Amplifier_Operational:LM358 at 101.6,50.8", "place Amplifier_Operational:LM358 at 127,50.8 name U2 unit 2", "place Amplifier_Operational:LM358 at 139.7,76.2 name U2 unit 3", "place MCU_ST_STM32F1:STM32F103C8Tx at 190.5,101.6", "wire U1.VO C1.1", "power GND at C1.2", "wire U1.GND C1.2", "wire U2.1 U2.2", "wire U2.6 U2.7"] {
        d.say(l).unwrap_or_else(|e| panic!("{l}: {e}"));
    }
    assert!(d.say("place Amplifier_Operational:LM358 at 12.7,12.7 name U2 unit 2").unwrap_err().contains("already in use"));
    assert!(d.say("place Amplifier_Operational:LM358 at 12.7,12.7 unit 4").unwrap_err().contains("3 units"));
    let file = room.0.join("library.kicad_sch");
    std::fs::write(&file, d.text()).unwrap();
    assert_eq!(theirs(&k, &room.0, &file).unwrap(), ours(&d));
    // KiCad compares each symbol with its library, and says when one is not the same any more.
    let mut said = erc(&k, &room.0, &file);
    // Our own ground sign is of no library that KiCad knows.
    said.retain(|s| s.1.starts_with("lib_symbol") && !s.2.contains("[GND]"));
    assert!(said.is_empty(), "{said:?}");
}
