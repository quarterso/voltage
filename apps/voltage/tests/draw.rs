//! `voltage draw` as an agent uses it, and the voltages at rest of what was drawn.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::AtomicBool;

use quarter_board::Doc;

const BOARD: &str = include_str!("../../../crates/board/tests/first_board.txt");

struct Room(PathBuf);

impl Room {
    fn new(name: &str) -> Room {
        let d = std::env::temp_dir().join(format!("voltage-draw-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Room(d)
    }

    fn voltage(&self, args: &[&str], input: &str) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).env("HOME", &self.0).env("XDG_CONFIG_HOME", &self.0).env("APPDATA", &self.0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(input.as_bytes()).ok();
        c.wait_with_output().unwrap()
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_board_is_begun_changed_and_read_on_the_command_line() {
    let r = Room::new("cli");
    let file = r.0.join("a.kicad_sch");
    let o = r.voltage(&["draw", "a.kicad_sch", "--json", "-"], BOARD);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let j: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(j["wrong"].as_array().unwrap().len(), 0);
    assert_eq!(j["yours"], true);
    let u1 = j["parts"].as_array().unwrap().iter().find(|p| p["name"] == "U1").unwrap();
    assert_eq!(u1["pins"][1], serde_json::json!({"number": "2", "name": "VOUT", "at": "109.22,76.2", "net": "+3V3"}));
    // A drawing with an open pin is written, and the exit code says that something is open.
    let o = r.voltage(&["draw", "a.kicad_sch", "place R at 190.5,76.2"], "");
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stdout).contains("ERC at 190.5,72.39: R2 pin 1 is unconnected. Connect it, or add a no-connect flag."));
    // One wrong command, and none of them is written.
    let before = std::fs::read(&file).unwrap();
    let o = r.voltage(&["draw", "a.kicad_sch", "value R1 2k", "value R7 1k"], "");
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("Command 2 failed (value R7 1k): R7 not found in this schematic"), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

/// One file under two names once made the run wait 20 seconds for its own lock, and refuse.
#[test]
fn a_copy_to_the_same_file_under_another_name_is_a_plain_change() {
    let r = Room::new("twice");
    std::fs::create_dir_all(r.0.join("sub")).unwrap();
    assert_eq!(r.voltage(&["draw", "a.kicad_sch", "-"], BOARD).status.code(), Some(0));
    let again = if cfg!(windows) { "A.KICAD_SCH" } else { "sub/../a.kicad_sch" };
    let o = r.voltage(&["draw", "a.kicad_sch", "--to", again, "value R1 4k7"], "");
    assert_ne!(o.status.code(), Some(2), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(std::fs::read_to_string(r.0.join("a.kicad_sch")).unwrap().contains("\"4k7\""));
    // A file of its own is still a file of its own.
    assert_ne!(r.voltage(&["draw", "a.kicad_sch", "--to", "b.kicad_sch", "value R1 5k6"], "").status.code(), Some(2));
    assert!(!std::fs::read_to_string(r.0.join("a.kicad_sch")).unwrap().contains("\"5k6\""));
}

#[test]
fn a_file_of_somebody_else_is_never_written_over() {
    let r = Room::new("theirs");
    let file = r.0.join("b.kicad_sch");
    // Drawn by somebody else on another computer.
    let other = Room::new("theirs-other");
    other.voltage(&["draw", "b.kicad_sch", "-"], BOARD);
    let theirs = std::fs::read_to_string(other.0.join("b.kicad_sch")).unwrap().replace("quarter_voltage", "eeschema");
    std::fs::write(&file, &theirs).unwrap();
    let o = r.voltage(&["draw", "b.kicad_sch", "value R1 2k"], "");
    assert!(o.status.code() == Some(2) && String::from_utf8_lossy(&o.stderr).contains("--to COPY.kicad_sch"));
    let o = r.voltage(&["draw", "b.kicad_sch", "--to", "c.kicad_sch", "value R1 2k"], "");
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    // And no other file either.
    let o = r.voltage(&["draw", "b.kicad_sch", "--to", "c.kicad_sch", "value R1 3k"], "");
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
    assert!(std::fs::read_to_string(r.0.join("c.kicad_sch")).unwrap().contains("\"2k\""));
    // Looking at it changes nothing.
    assert_eq!(r.voltage(&["draw", "b.kicad_sch"], "").status.code(), Some(0));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
    for (name, text, why) in [("d.kicad_sch", "(kicad_sch (version 20990101) (uuid \"a\"))", "is newer than"), ("e.kicad_sch", "(kicad_sch", "before its brackets"), ("f.kicad_sch", "", "before its brackets")] {
        std::fs::write(r.0.join(name), text).unwrap();
        let o = r.voltage(&["draw", name, "--to", "g.kicad_sch", "power GND at 1.27,1.27"], "");
        assert!(o.status.code() == Some(2) && String::from_utf8_lossy(&o.stderr).contains(why), "{name}: {}", String::from_utf8_lossy(&o.stderr));
        assert!(!r.0.join("g.kicad_sch").exists());
    }
    assert_eq!(r.voltage(&["draw", "none.kicad_sch"], "").status.code(), Some(2));
    assert_eq!(r.voltage(&["draw", "a.txt", "power GND at 1.27,1.27"], "").status.code(), Some(2));
}

#[test]
fn the_voltages_stand_at_their_nets() {
    let mut d = Doc::new();
    BOARD.lines().filter(|l| !l.starts_with("//")).for_each(|l| _ = d.say(l).unwrap());
    let rest = |d: &Doc| voltage::rest::rest(&d.wired(), &|_| None, &AtomicBool::new(false)).unwrap();
    // The voltage whose place lies on a wire or a pin of this net.
    let at = |r: &voltage::rest::Rest, d: &Doc, part: &str, pin: usize| {
        let w = d.wired();
        let net = w.units.iter().find(|u| u.name == part).unwrap().pins[pin].net;
        let inside = |v: i64, a: i64, b: i64| (a.min(b)..=a.max(b)).contains(&v);
        let here = |p: quarter_board::At| w.wires.iter().any(|x| x.net == net && inside(p.0, x.from.0, x.to.0) && inside(p.1, x.from.1, x.to.1)) || w.units.iter().flat_map(|u| &u.pins).any(|q| q.net == net && q.at == p);
        r.volts.iter().find(|v| here(v.0)).map(|v| v.1)
    };
    let r = rest(&d);
    // What a sign says by its name is not worked out, and is told apart.
    assert_eq!(r.volts.iter().filter(|v| v.2).count(), 2);
    assert_eq!(r.volts.iter().filter(|v| !v.2).count(), 1, "{:?}", r.volts);
    assert!((at(&r, &d, "C1", 0).unwrap() - 5.).abs() < 1e-6 && (at(&r, &d, "C2", 0).unwrap() - 3.3).abs() < 1e-6, "{r:?}");
    // The net between the resistor and the lamp has no name, and still its voltage comes back: that of a green LED.
    let lamp = at(&r, &d, "R1", 1).unwrap();
    assert!((1.5..3.2).contains(&lamp), "{lamp}");
    // A larger resistor takes less current, so the lamp has a little less voltage.
    d.say("value R1 100k").unwrap();
    assert!(at(&rest(&d), &d, "R1", 1).unwrap() < lamp);
    assert!(r.said.iter().any(|s| s.contains("U1") && s.contains("not included: no simulation model")));
}
