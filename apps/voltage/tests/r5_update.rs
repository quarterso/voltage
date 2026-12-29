//! Through the real program: a divider with its connector goes to an empty board, the schematic changes and the board follows, and
//! what is changed on the board goes back. What the boards have to hold is read with Voltage's own reader of boards, pad by pad.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;

use voltage::netlist::Netlist;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-update-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(d.join("lib/My.pretty")).unwrap();
        for (n, half) in [("R", 1.0), ("H", 2.0), ("BIG", 3.0)] {
            std::fs::write(d.join(format!("lib/My.pretty/{n}.kicad_mod")), format!("(footprint \"{n}\"\n\t(version 20240108)\n\t(generator \"pcbnew\")\n\t(layer \"F.Cu\")\n\t(property \"Reference\" \"REF**\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"a\"))\n\t(property \"Value\" \"{n}\" (at 0 2 0) (layer \"F.Fab\") (uuid \"b\"))\n\t(pad \"1\" smd rect (at -{half} 0) (size 1 1) (layers \"F.Cu\") (uuid \"c\"))\n\t(pad \"2\" smd rect (at {half} 0) (size 1 1) (layers \"F.Cu\") (uuid \"d\"))\n)\n")).unwrap();
        }
        Dir(d)
    }
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).env("KICAD_SYMBOLS", "none").env("KICAD_FOOTPRINTS", self.0.join("lib")).env("HOME", &self.0).env("XDG_CONFIG_HOME", &self.0).env("APPDATA", &self.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
    fn draw(&self, lines: &[&str]) {
        let mut args = vec!["draw", "a.kicad_sch"];
        args.extend(lines);
        let (code, said) = self.say(&args);
        assert!(code < 2, "{said}");
    }
    fn change(&self, file: &str, from: &str, to: &str) {
        let text = std::fs::read_to_string(self.0.join(file)).unwrap();
        assert!(text.contains(from), "{file} does not hold {from}");
        std::fs::write(self.0.join(file), text.replace(from, to)).unwrap();
    }
    fn board(&self, file: &str) -> voltage::pcb::Pcb {
        voltage::pcb::load(&self.0.join(file)).unwrap()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn pads(b: &voltage::pcb::Pcb) -> BTreeMap<String, String> {
    b.feet.iter().flat_map(|f| f.pads.iter().map(move |p| (format!("{}.{}", f.reference, p.number), p.net.clone()))).collect()
}

fn want(all: &[(&str, &str)]) -> BTreeMap<String, String> {
    all.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn there_and_back(name: &str, version: u32, nets: &str) {
    let d = Dir::new(name);
    d.draw(&["place Conn_2 at 50.8,50.8 mirror y value in footprint My:H", "place R at 76.2,54.61 value 10k footprint My:R", "place R at 76.2,67.31 value 22k footprint My:R", "wire J1.1 R1.1", "wire R1.2 R2.1", "label FB at 76.2,60.96", "wire R2.2 55.88,71.12 J1.2", "power +5V at R1.1", "power GND at R2.2"]);
    std::fs::write(d.0.join("e.kicad_pcb"), format!("(kicad_pcb\n\t(version {version})\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t(2 \"B.Cu\" signal)\n\t)\n{nets}\t(gr_rect (start 0 0) (end 50 30) (layer \"Edge.Cuts\"))\n)\n")).unwrap();
    let (code, said) = d.say(&["update", "a.kicad_sch", "e.kicad_pcb", "--to", "b.kicad_pcb"]);
    assert!(code == 0 && said.contains("R2 is new"), "{code} {said}");
    let b = d.board("b.kicad_pcb");
    assert_eq!(pads(&b), want(&[("J1.1", "+5V"), ("J1.2", "GND"), ("R1.1", "+5V"), ("R1.2", "/FB"), ("R2.1", "/FB"), ("R2.2", "GND")]));
    assert!(b.feet.iter().all(|f| f.at.0 > 50.) && b.feet.iter().map(|f| (f.reference.as_str(), f.value.as_str())).collect::<BTreeSet<_>>() == BTreeSet::from([("J1", "in"), ("R1", "10k"), ("R2", "22k")]));
    // Once more, and nothing is new.
    let (code, said) = d.say(&["update", "a.kicad_sch", "b.kicad_pcb", "--to", "same.kicad_pcb"]);
    assert!(code == 0 && said.contains("Nothing had changed."), "{code} {said}");
    assert_eq!(std::fs::read(d.0.join("same.kicad_pcb")).unwrap(), std::fs::read(d.0.join("b.kicad_pcb")).unwrap());

    // A track on FB. Then FB gets another name, R1 another value, R2 a larger footprint, and R3 comes to it.
    let net = if nets.is_empty() { "\"/FB\"".to_string() } else { let t = std::fs::read_to_string(d.0.join("b.kicad_pcb")).unwrap(); t.lines().find_map(|l| l.trim().strip_prefix("(net ")?.strip_suffix(" \"/FB\")")).unwrap().to_string() };
    d.change("b.kicad_pcb", "\t(gr_rect", &format!("\t(segment (start 1 1) (end 9 1) (width 0.2) (layer \"F.Cu\") (net {net}))\n\t(gr_rect"));
    let r2 = d.board("b.kicad_pcb").feet.iter().find(|f| f.reference == "R2").unwrap().at;
    d.change("a.kicad_sch", "\"FB\"", "\"MID\"");
    d.draw(&["value R1 4k7", "footprint R2 My:BIG", "place R at 101.6,54.61 value 1M footprint My:R", "label MID at R3.1", "power GND at R3.2"]);
    let (code, said) = d.say(&["update", "a.kicad_sch", "b.kicad_pcb", "--to", "c.kicad_pcb"]);
    assert!(code == 0 && said.contains("R1: value 10k is now 4k7") && said.contains("Net /FB is now /MID") && said.contains("R3 is new"), "{code} {said}");
    let c = d.board("c.kicad_pcb");
    assert_eq!(pads(&c), want(&[("J1.1", "+5V"), ("J1.2", "GND"), ("R1.1", "+5V"), ("R1.2", "/MID"), ("R2.1", "/MID"), ("R2.2", "GND"), ("R3.1", "/MID"), ("R3.2", "GND")]));
    let new = c.feet.iter().find(|f| f.reference == "R2").unwrap();
    assert!(c.tracks.len() == 1 && c.tracks[0].net == "/MID" && new.package == "BIG" && new.at == r2, "{new:?}");

    // A part that left the schematic is listed, and goes when that is asked for.
    d.draw(&["delete R3"]);
    let (code, said) = d.say(&["update", "a.kicad_sch", "c.kicad_pcb", "--to", "d.kicad_pcb"]);
    assert!(code == 5 && said.contains("R3 is on the board and not in the schematic"), "{code} {said}");
    let (code, said) = d.say(&["update", "a.kicad_sch", "c.kicad_pcb", "--to", "d.kicad_pcb", "--force", "--remove"]);
    assert!(code == 0 && d.board("d.kicad_pcb").feet.len() == 3, "{code} {said}");

    // Back: on the board R2 is called R12, and R1 has another value.
    d.change("d.kicad_pcb", "\"R2\"", "\"R12\"");
    d.change("d.kicad_pcb", "\"4k7\"", "\"5k1\"");
    let before = std::fs::read(d.0.join("a.kicad_sch")).unwrap();
    let (code, said) = d.say(&["update", "a.kicad_sch", "d.kicad_pcb", "--back"]);
    assert!(code == 0 && said.contains("R2 is now R12.") && said.contains("R1: the value is now 5k1."), "{code} {said}");
    assert_eq!(std::fs::read(d.0.join("a.kicad_sch.before")).unwrap(), before);
    assert!(d.say(&["netlist", "a.kicad_sch", "--to", "a.net"]).0 != 2);
    let list = Netlist::read(&std::fs::read_to_string(d.0.join("a.net")).unwrap()).unwrap();
    assert!(list.part("R2").is_none() && list.part("R12").unwrap().value == "22k" && list.part("R1").unwrap().value == "5k1");
    let (code, said) = d.say(&["update", "a.kicad_sch", "d.kicad_pcb", "--to", "z.kicad_pcb"]);
    assert!(code == 0 && said.contains("Nothing had changed."), "{code} {said}");
    // Two parts of one name are no way back.
    d.change("d.kicad_pcb", "\"R12\"", "\"R1\"");
    assert_eq!(d.say(&["update", "a.kicad_sch", "d.kicad_pcb", "--back"]).0, 2);
    // A footprint without the pads of its symbol, and one that is in no library.
    d.draw(&["place Conn_3 at 127,50.8 footprint My:R"]);
    let (code, said) = d.say(&["update", "a.kicad_sch", "z.kicad_pcb", "--to", "y.kicad_pcb"]);
    assert!(code == 2 && said.contains("no pad for pin 3"), "{code} {said}");
    d.draw(&["footprint J2 My:NONE"]);
    assert_eq!(d.say(&["update", "a.kicad_sch", "z.kicad_pcb", "--to", "y.kicad_pcb"]).0, 2);
    assert!(!d.0.join("y.kicad_pcb").exists());
}

#[test]
fn row_41_the_board_follows_the_schematic_and_back() {
    there_and_back("eight", 20240108, "\t(net 0 \"\")\n");
}

/// KiCad 10 writes its nets by name, without a list of numbers.
#[test]
fn row_41_the_same_with_the_nets_of_kicad_10() {
    there_and_back("ten", 20260206, "");
}
