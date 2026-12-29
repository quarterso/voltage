//! `voltage draw` on four real circuits, from outside, as a board designer used it. Nothing may join or part two nets in
//! silence: each change keeps the nets, or it says so and does not end with 0.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

const CIRCUITS: &[(&str, &str)] = &[
    // Only parts of our own, so this one is tried on every computer.
    ("first-board", include_str!("../../../crates/board/tests/first_board.txt")),
    ("supply", include_str!("../../../crates/board/tests/circuits/supply.txt")),
    ("controller", include_str!("../../../crates/board/tests/circuits/controller.txt")),
    ("amplifier", include_str!("../../../crates/board/tests/circuits/amplifier.txt")),
    ("bus", include_str!("../../../crates/board/tests/circuits/bus.txt")),
];

#[path = "../../../crates/board/tests/ask/mod.rs"]
mod ask;

/// A folder of its own, where the program also finds its home, so that nothing of the person is touched.
struct Room(PathBuf);

struct Ran {
    code: i32,
    json: Value,
    err: String,
}

impl Room {
    fn new(name: &str) -> Room {
        let d = std::env::temp_dir().join(format!("voltage-real-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Room(d.canonicalize().unwrap())
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_voltage"));
        c.args(args).current_dir(&self.0).env("HOME", &self.0).env("XDG_CONFIG_HOME", &self.0).env("APPDATA", &self.0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        c
    }

    fn draw(&self, file: &str, commands: &[&str]) -> Ran {
        let mut c = self.command(&["draw", file, "--json", "-"]).spawn().unwrap();
        c.stdin.take().unwrap().write_all(commands.join("\n").as_bytes()).ok();
        let o = c.wait_with_output().unwrap();
        Ran { code: o.status.code().unwrap(), json: serde_json::from_slice(&o.stdout).unwrap_or_default(), err: String::from_utf8_lossy(&o.stderr).into_owned() }
    }

    fn path(&self, file: &str) -> PathBuf {
        self.0.join(file)
    }

    fn text(&self, file: &str) -> String {
        std::fs::read_to_string(self.path(file)).unwrap()
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

type Nets = BTreeSet<BTreeSet<String>>;

/// The nets by what the program says of each pin. Signs have no name that stays, so only parts count.
fn nets(j: &Value) -> Nets {
    let mut all: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for p in j["parts"].as_array().unwrap().iter().filter(|p| !p["name"].as_str().unwrap().starts_with('#')) {
        for q in p["pins"].as_array().unwrap() {
            all.entry(q["net"].as_str().unwrap().into()).or_default().insert(format!("{}.{}", p["name"].as_str().unwrap(), q["number"].as_str().unwrap()));
        }
    }
    all.into_values().collect()
}

fn lines(text: &'static str) -> Vec<&'static str> {
    text.lines().filter(|l| !l.starts_with("//")).collect()
}

/// The circuits that can be drawn here: all four where KiCad's library is.
fn circuits() -> Vec<(&'static str, Vec<&'static str>)> {
    let library = quarter_board::library::folder().is_some();
    if !library {
        println!("KiCad's library is not here, so the circuits with its symbols are left out");
    }
    CIRCUITS.iter().map(|(n, t)| (*n, lines(t))).filter(|(_, l)| library || !l.iter().any(|l| l.starts_with("place ") && l.split(" at ").next().unwrap().contains(':'))).collect()
}

/// Every part turned by each quarter, mirrored both ways and moved by a step each way.
/// KiCad is asked for the nets after each of them, where somebody does.
#[test]
fn every_part_can_be_turned_and_moved_and_no_net_changes_in_silence() {
    let room = Room::new("ours");
    let (mut tried, mut refused, mut told) = (0, 0, 0);
    let mut bad: Vec<String> = vec![];
    for (name, commands) in circuits() {
        let file = format!("{name}.kicad_sch");
        let first = room.draw(&file, &commands);
        assert!(first.code < 2, "{name}: {}", first.err);
        let (before, text) = (nets(&first.json), room.text(&file));
        ask::ask("nets changes", name, &[("a.kicad_sch", &text)], &ask::nets(&before));
        let parts: BTreeSet<String> = first.json["parts"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()).filter(|n| !n.starts_with('#')).collect();
        for p in &parts {
            for c in ["turn P 90", "turn P 180", "turn P 270", "mirror P x", "mirror P y", "move P by 1.27,0", "move P by -1.27,0", "move P by 0,1.27", "move P by 0,-1.27"] {
                let c = c.replacen('P', p, 1);
                std::fs::write(room.path(&file), &text).unwrap();
                let r = room.draw(&file, &[&c]);
                tried += 1;
                if r.code == 2 {
                    refused += 1;
                    println!("  {name}, {c}: {}", r.err.split("change the netlist: ").last().unwrap_or_default().chars().take(90).collect::<String>());
                    if room.text(&file) != text || !r.err.contains("connected") {
                        bad.push(format!("{name}, {c}: refused without its reason, or written all the same: {}", r.err));
                    }
                    continue;
                }
                let now = nets(&r.json);
                ask::ask("nets changes", &format!("{name}, {c}"), &[("a.kicad_sch", &room.text(&file))], &ask::nets(&now));
                let same = now == before;
                told += usize::from(!same);
                if !same && r.code == 0 {
                    bad.push(format!("{name}, {c}: other nets, and it ended with 0. It said {}", r.json["done"][0]["said"]));
                }
            }
        }
    }
    println!("{tried} changes, {refused} refused, {told} changed the nets and said so");
    bad.iter().take(30).for_each(|b| println!("  {}", b.chars().take(300).collect::<String>()));
    assert!(bad.is_empty(), "{} of {tried} are not right", bad.len());
    // Refusing everything would be right too, and of no use.
    assert!((refused + told) * 12 < tried, "{refused} refused and {told} told of {tried}");
}

#[test]
fn the_cases_that_shorted_a_supply() {
    let room = Room::new("short");
    let r = room.draw("a.kicad_sch", &["place C at 101.6,50.8", "power +5V at C1.1", "power GND at C1.2", "power PWR_FLAG at C1.1", "power PWR_FLAG at C1.2"]);
    assert_eq!(r.code, 0, "{}", r.json["wrong"]);
    for c in ["turn C1 180", "turn C1 270", "mirror C1 x", "turn C1"] {
        let r = room.draw("a.kicad_sch", &[c]);
        assert_eq!((r.code, nets(&r.json).len()), (0, 2), "{c}: {} {}", r.err, r.json["wrong"]);
    }
    // A part that is put onto a line does not lie over it: the line is cut, and both its legs are on two nets.
    let line = ["place Conn_2 at 60.96,50.8 turn 180", "place Conn_2 at 160.02,50.8", "wire J1.1 J2.1", "wire J1.2 J2.2"];
    room.draw("b.kicad_sch", &line);
    let r = room.draw("b.kicad_sch", &["place R at 101.6,50.8 turn 90 value 10"]);
    let pair = |a: &str, b: &str| BTreeSet::from([a.to_string(), b.to_string()]);
    let n = nets(&r.json);
    assert!(r.code == 0 && n.len() == 3 && (n.contains(&pair("J1.1", "R1.1")) || n.contains(&pair("J1.1", "R1.2"))), "{n:?} {}", r.json["wrong"]);
    assert!(r.json["done"][0]["said"].to_string().contains("cut"), "{}", r.json["done"]);
    // A part that is moved onto another pin is joined to it, and that does not end with 0.
    let r = room.draw("c.kicad_sch", &["place R at 50.8,50.8", "place C at 101.6,50.8", "label A at R1.1", "label A at C1.1", "label B at R1.2", "label B at C1.2", "place R at 76.2,50.8", "place R at 88.9,50.8", "wire R2.1 R3.1", "wire R2.2 R3.2"]);
    assert_eq!(r.code, 0, "{}", r.json["wrong"]);
    let r = room.draw("c.kicad_sch", &["move R2 by 25.4,7.62"]);
    assert!(r.code == 1 && r.json["wrong"].as_array().unwrap().is_empty() && r.json["done"][0]["nets_changed"].to_string().contains("now connected"), "{} {} {}", r.code, r.json["wrong"], r.json["done"]);
    // Shorted on purpose or not, a part with both legs on one net is told.
    let r = room.draw("b.kicad_sch", &["wire R1.1 R1.2"]);
    assert!(r.code == 1 && r.json["wrong"].to_string().contains("short-circuited"), "{}", r.json["wrong"]);
}

#[test]
fn a_drawing_goes_to_kicad_and_comes_back() {
    let room = Room::new("back");
    let file = "a.kicad_sch";
    room.draw(file, &["place R at 50.8,50.8 value 1k"]);
    // As KiCad saves it: its own name in it, and everything else as it was.
    let theirs = room.text(file).replace("quarter_voltage", "eeschema").replace("\"1k\"", "\"2k\"");
    std::fs::write(room.path(file), &theirs).unwrap();
    let r = room.draw(file, &["value R1 3k"]);
    assert!(r.code < 2, "{}", r.err);
    assert!(room.text(file).contains("\"3k\""));
    // What KiCad had saved lies beside it.
    assert_eq!(room.text("a.kicad_sch.before"), theirs);
    // The same file on another computer is of somebody else, whatever it says of itself.
    let other = Room::new("other");
    std::fs::copy(room.path(file), other.path(file)).unwrap();
    let before = other.text(file);
    let r = other.draw(file, &["value R1 4k"]);
    assert!(r.code == 2 && r.err.contains("--to") && other.text(file) == before, "{}", r.err);
    // Moved without a change it is still ours, and moved and changed by somebody it is not known any more.
    std::fs::rename(room.path(file), room.path("b.kicad_sch")).unwrap();
    assert!(room.draw("b.kicad_sch", &["value R1 5k"]).code < 2);
    let text = room.text("b.kicad_sch").replace("\"5k\"", "\"6k\"");
    std::fs::write(room.path("c.kicad_sch"), text).unwrap();
    assert_eq!(room.draw("c.kicad_sch", &["value R1 7k"]).code, 2);
}

#[test]
fn one_run_can_be_taken_back() {
    let room = Room::new("undo");
    let file = "a.kicad_sch";
    assert_eq!(room.draw(file, &["undo"]).code, 2);
    room.draw(file, &["place R at 50.8,50.8"]);
    let r = room.draw(file, &["undo"]);
    assert!(r.code == 2 && r.err.contains("nothing to undo"), "{}", r.err);
    let first = room.text(file);
    room.draw(file, &["value R1 1k", "turn R1"]);
    let second = room.text(file);
    assert_ne!(first, second);
    assert!(room.draw(file, &["undo"]).code < 2 && room.text(file) == first);
    // And back again.
    assert!(room.draw(file, &["undo"]).code < 2 && room.text(file) == second);
    let r = room.draw(file, &["undo", "value R1 2k"]);
    assert!(r.code == 2 && r.err.contains("on its own") && room.text(file) == second, "{}", r.err);
    // Not over what another program saved since.
    std::fs::write(room.path(file), second.replace("\"1k\"", "\"9k\"")).unwrap();
    let r = room.draw(file, &["undo"]);
    assert!(r.code == 2 && room.text(file).contains("\"9k\""), "{}", r.err);
}

#[test]
fn many_at_once_lose_nothing() {
    let room = Room::new("many");
    room.draw("a.kicad_sch", &["place TestPoint at 12.7,12.7"]);
    let runs: Vec<_> = (1..=24).map(|k| room.command(&["draw", "a.kicad_sch", "--json", &format!("place R at {},50.8", k * 10)]).stdin(Stdio::null()).spawn().unwrap()).collect();
    let ran: Vec<_> = runs.into_iter().map(|c| c.wait_with_output().unwrap()).collect();
    let done = ran.iter().filter(|o| o.status.code() != Some(2)).count();
    let not: Vec<String> = ran.iter().filter(|o| !matches!(o.status.code(), Some(0 | 1))).map(|o| format!("{:?}: {}", o.status.code(), String::from_utf8_lossy(&o.stderr).trim())).collect();
    let there = room.text("a.kicad_sch").matches("(lib_id \"Quarter:R\")").count();
    assert_eq!(done, there, "what was said to be done is there. {not:?}");
    assert_eq!(there, 24, "each waited for its turn. {not:?}");
}

#[test]
fn an_agent_sees_wires_and_labels() {
    let room = Room::new("sees");
    let r = room.draw("a.kicad_sch", &["place R at 50.8,50.8", "place R at 76.2,50.8", "wire R1.1 R2.1", "label SDA at R1.1", "no-connect R1.2", "no-connect R2.2", "wire 25.4,25.4 38.1,25.4", "wire 33.02,25.4 33.02,38.1"]);
    let wires = r.json["wires"].as_array().unwrap();
    let w = wires.iter().find(|w| w["net"] == "SDA").unwrap();
    assert!(w["id"].as_str().unwrap().len() == 36 && w["from"] == "50.8,46.99" && w["to"] == "76.2,46.99", "{w}");
    assert_eq!(r.json["labels"][0]["name"], "SDA");
    assert_eq!((r.json["no_connects"].as_array().unwrap().len(), r.json["junctions"][0]["at"].as_str()), (2, Some("33.02,25.4")));
    let id = w["id"].as_str().unwrap().to_string();
    let r = room.draw("a.kicad_sch", &[&format!("delete {id}")]);
    assert_eq!(r.json["wires"].as_array().unwrap().len(), wires.len() - 1);
}

#[test]
fn what_a_designer_misses_is_told() {
    let room = Room::new("told");
    let wrong = |r: &Ran| r.json["wrong"].as_array().unwrap().iter().map(|w| w["wrong"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    // A part that is taken away takes the signs along that stood only on its pins.
    let r = room.draw("a.kicad_sch", &["place C at 101.6,50.8", "place C at 127,50.8", "power +5V at C1.1", "power GND at C1.2", "power +5V at C2.1", "power GND at C2.2", "power PWR_FLAG at C1.1", "power PWR_FLAG at C1.2"]);
    assert_eq!(r.code, 0, "{}", r.json["wrong"]);
    let r = room.draw("a.kicad_sch", &["delete C2"]);
    assert_eq!((r.code, r.json["parts"].as_array().unwrap().len()), (0, 5), "{}", r.json["parts"]);
    assert!(r.json["done"][0]["said"].to_string().contains("GND"));
    // A sign in the air is open, also when its net is elsewhere.
    let r = room.draw("a.kicad_sch", &["power GND at 152.4,50.8"]);
    assert_eq!(wrong(&r), ["open-pin"]);
    // A label and a sign of other names on one net.
    let r = room.draw("c.kicad_sch", &["place C at 101.6,50.8", "power +5V at C1.1", "power GND at C1.2", "power PWR_FLAG at C1.1", "power PWR_FLAG at C1.2", "label GND_A at C1.1"]);
    assert_eq!(wrong(&r), ["two-names"]);
    if quarter_board::library::folder().is_none() {
        return println!("KiCad's library is not here, so chips in pieces are not checked");
    }
    let tl = "place Amplifier_Operational:TL072 at 101.6,50.8 value TL072CDR footprint X:SO8";
    let r = room.draw("d.kicad_sch", &[tl]);
    assert!(wrong(&r).contains(&"missing-piece".to_string()), "{:?}", wrong(&r));
    let said = r.json["done"][0]["said"].to_string();
    assert!(said.contains("power"), "which unit has the power pins: {said}");
    // The other pieces take the value and the footprint of the first.
    let r = room.draw("d.kicad_sch", &["place Amplifier_Operational:TL072 at 152.4,50.8 name U1 unit 2", "place Amplifier_Operational:TL072 at 177.8,50.8 name U1 unit 3"]);
    assert!(!wrong(&r).iter().any(|w| w == "two-of-one-name" || w == "missing-piece"), "{:?}", wrong(&r));
    assert!(r.json["parts"].as_array().unwrap().iter().all(|p| p["value"] == "TL072CDR" && p["footprint"] == "X:SO8"));
}

#[test]
fn doubles_get_numbers_of_their_own() {
    let room = Room::new("double");
    let file = "a.kicad_sch";
    room.draw(file, &["place R at 50.8,50.8", "place R at 76.2,50.8 name R9", "power GND at R1.1"]);
    for c in ["number", "number all"] {
        let text = room.text(file);
        let last = if text.contains("\"R9\"") { "\"R9\"" } else { "\"R2\"" };
        std::fs::write(room.path(file), text.replace(last, "\"R1\"")).unwrap();
        let r = room.draw(file, &[c]);
        let names: BTreeSet<&str> = r.json["parts"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).filter(|n| n.starts_with('R')).collect();
        assert_eq!(names, BTreeSet::from(["R1", "R2"]), "{c}: {}", r.json["done"]);
    }
}

/// The checks say what they looked at, and what they did not: nobody may take them for KiCad's own.
#[test]
fn the_checks_name_what_ran_and_what_did_not() {
    let room = Room::new("checks");
    let commands = ["place C at 101.6,50.8", "power +5V at C1.1", "power GND at C1.2", "power PWR_FLAG at C1.1", "power PWR_FLAG at C1.2"];
    let r = room.draw("a.kicad_sch", &commands);
    let list = |k: &str| r.json[k].as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!((r.code, list("checked").len()), (0, 15), "{:?}", list("checked"));
    assert!(list("not_checked").iter().any(|s| s.contains("input pins")), "{:?}", list("not_checked"));
    let o = room.command(&["draw", "a.kicad_sch"]).stdin(Stdio::null()).output().unwrap();
    let text = String::from_utf8(o.stdout).unwrap();
    for part in ["ERC: no errors.", "Checked (15): ", "Not checked:", "Run KiCad's ERC before you order", "Whether the circuit is correct is your decision."] {
        assert!(text.contains(part), "{part}: {text}");
    }
    // Part of a larger project: what leaves the sheet is not judged, and that is told.
    let own = quarter_board::Doc::read(room.text("a.kicad_sch").as_bytes()).unwrap().root().uuid().to_string();
    std::fs::write(room.path("b.kicad_sch"), room.text("a.kicad_sch").replace(&format!("(path \"/{own}\""), "(path \"/aaaa/bbbb\"")).unwrap();
    let r = room.draw("b.kicad_sch", &[]);
    let said = r.json["not_checked"].to_string();
    assert!(said.contains("other sheets") && said.contains("units"), "{said}");
    assert_eq!(r.json["checked"].as_array().unwrap().len(), 14);
}

#[test]
fn every_change_of_the_netlist_is_told() {
    let room = Room::new("all");
    room.draw("a.kicad_sch", &["place Conn_8 at 101.6,101.6 reference J1", "place Conn_8 at 152.4,101.6 reference J2"]);
    let text = room.text("a.kicad_sch");
    let r = room.draw("a.kicad_sch", &["move J2 to 101.6,101.6"]);
    assert_eq!((r.code, r.json["done"][0]["nets_changed"].as_array().unwrap().len()), (1, 8));
    // On the screen three are enough, with the number of the others.
    std::fs::write(room.path("a.kicad_sch"), text).unwrap();
    let o = room.command(&["draw", "a.kicad_sch", "move J2 to 101.6,101.6"]).stdin(Stdio::null()).output().unwrap();
    let said = String::from_utf8(o.stdout).unwrap();
    assert!(said.matches("NETLIST CHANGED by").count() == 3 && said.contains("and 5 more netlist changes"), "{said}");
}

#[test]
fn a_read_only_file_stays_as_it_is() {
    let room = Room::new("locked");
    let file = "a.kicad_sch";
    room.draw(file, &["place R at 50.8,50.8"]);
    room.draw(file, &["value R1 1k"]);
    let (text, before) = (room.text(file), room.text("a.kicad_sch.before"));
    let mode = std::fs::metadata(room.path(file)).unwrap().permissions();
    let mut shut = mode.clone();
    shut.set_readonly(true);
    std::fs::set_permissions(room.path(file), shut).unwrap();
    for c in ["value R1 2k", "undo"] {
        let r = room.draw(file, &[c]);
        assert!(r.code == 2 && r.err.contains("is read-only") && r.err.contains("--to"), "{c}: {}", r.err);
        assert!(room.text(file) == text && room.text("a.kicad_sch.before") == before && std::fs::metadata(room.path(file)).unwrap().permissions().readonly());
    }
    // A copy of it can be changed.
    assert!(room.draw(file, &["value R1 2k"]).code == 2 && room.command(&["draw", file, "--to", "b.kicad_sch", "value R1 2k"]).stdin(Stdio::null()).output().unwrap().status.code() != Some(2));
    assert!(!std::fs::metadata(room.path("b.kicad_sch")).unwrap().permissions().readonly());
}

#[cfg(unix)]
#[test]
fn a_link_stays_a_link_and_the_real_file_is_changed() {
    use std::os::unix::fs::PermissionsExt;
    let room = Room::new("link");
    std::fs::create_dir(room.path("real")).unwrap();
    room.draw("real/a.kicad_sch", &["place R at 50.8,50.8 value 1k"]);
    std::fs::set_permissions(room.path("real/a.kicad_sch"), std::fs::Permissions::from_mode(0o640)).unwrap();
    std::os::unix::fs::symlink("real/a.kicad_sch", room.path("l.kicad_sch")).unwrap();
    let r = room.draw("l.kicad_sch", &["value R1 2k"]);
    assert!(r.code < 2 && r.json["notes"].to_string().contains("real/a.kicad_sch"), "{} {}", r.err, r.json["notes"]);
    assert!(std::fs::symlink_metadata(room.path("l.kicad_sch")).unwrap().is_symlink());
    assert!(room.text("real/a.kicad_sch").contains("\"2k\"") && room.path("real/a.kicad_sch.before").is_file() && !room.path("l.kicad_sch.before").exists());
    // The rights of the file stay, and undo works by both names.
    assert_eq!(std::fs::metadata(room.path("real/a.kicad_sch")).unwrap().permissions().mode() & 0o777, 0o640);
    assert!(room.draw("l.kicad_sch", &["undo"]).code < 2 && room.text("real/a.kicad_sch").contains("\"1k\""));
    assert!(room.draw("real/a.kicad_sch", &["undo"]).code < 2 && room.text("l.kicad_sch").contains("\"2k\""));
}

#[test]
fn a_name_with_a_slash_is_a_name_like_any_other() {
    let room = Room::new("slash");
    for (k, name) in ["TX/RX", "A/B/C", "TXRX"].iter().enumerate() {
        let r = room.draw(&format!("{k}.kicad_sch"), &["place R at 50.8,50.8", "place R at 76.2,50.8", &format!("label {name} at R1.1"), &format!("label {name} at R2.1"), "wire R1.2 R2.2"]);
        assert_eq!((r.code, nets(&r.json).len()), (0, 2), "{name}: {}", r.json["done"]);
    }
    // And two other nets are not joined in silence by it.
    let r = room.draw("x.kicad_sch", &["place R at 50.8,50.8", "place R at 76.2,50.8", "label B at R1.1", "label A/B at R2.1"]);
    assert_eq!(nets(&r.json).len(), 4, "{}", r.json["parts"]);
}
