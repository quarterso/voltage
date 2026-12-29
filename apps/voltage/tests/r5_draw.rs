//! Rows 31 and 34, through the real program, with a library that is made here in the place of KiCad's. Row 31: a whole board, a 3.3 V
//! supply with a microcontroller, its reset and its header, is drawn, passes the ERC and goes out as a netlist with the nets that
//! were written down by hand. Row 34: a part is found by what it does, placed, and its footprint is held against a library.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;

use voltage::netlist::Netlist;

const SUPPLY: &str = include_str!("../../../crates/board/tests/first_board.txt");

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-whole-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(d.join("symbols")).unwrap();
        std::fs::create_dir_all(d.join("footprints/My.pretty")).unwrap();
        std::fs::write(d.join("mcu.csv"), "Pin,Name,Type,Side,Shape\n1,RST,input,left,\n2,PB3,bidirectional,left,\n3,TX,output,right,\n4,GND,power_in,bottom,\n5,RX,input,right,\n8,VCC,power_in,top,\n").unwrap();
        let d = Dir(d);
        let (code, said) = d.say(&["symbol", "symbols/My.kicad_sym", "MCU", "--pins", "mcu.csv", "--description", "Small microcontroller with a serial port"]);
        assert_eq!(code, 0, "{said}");
        d
    }
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).env("KICAD_SYMBOLS", self.0.join("symbols")).env("KICAD_FOOTPRINTS", self.0.join("footprints")).env("HOME", &self.0).env("XDG_CONFIG_HOME", &self.0).env("APPDATA", &self.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn row_31_a_whole_board_is_drawn_checked_and_handed_on() {
    let d = Dir::new("board");
    let mut args = vec!["draw", "board.kicad_sch"];
    args.extend(SUPPLY.lines().filter(|l| !l.starts_with("//") && !l.trim().is_empty()));
    args.extend([
        "place My:MCU at 203.2,76.2 footprint My:SO8", "power +3V3 at U2.VCC", "power GND at U2.GND", "label RST at U2.RST", "label TX at U2.TX", "label RX at U2.RX", "no-connect U2.PB3",
        "place C at 177.8,139.7 value 100nF footprint My:C", "power +3V3 at C3.1", "power GND at C3.2",
        "place R at 190.5,139.7 value 10k footprint My:R", "power +3V3 at R2.1", "label RST at R2.2",
        "place Conn_4 at 228.6,139.7 value program footprint My:H4", "label RST at J3.1", "label TX at J3.2", "label RX at J3.3", "power GND at J3.4",
    ]);
    let (code, said) = d.say(&args);
    assert_eq!(code, 0, "{said}");
    let (code, said) = d.say(&["netlist", "board.kicad_sch", "--to", "board.net"]);
    assert_eq!(code, 0, "{said}");
    let list = Netlist::read(&std::fs::read_to_string(d.0.join("board.net")).unwrap()).unwrap();
    let nets: BTreeMap<String, BTreeSet<String>> = list.nets.iter().map(|(n, p)| (n.clone(), p.iter().map(|p| format!("{}.{}", p.part, p.pin)).collect())).collect();
    let pins = |s: &str| s.split(' ').map(String::from).collect::<BTreeSet<_>>();
    for (net, want) in [("+5V", "J1.1 U1.3 C1.1"), ("+3V3", "U1.2 J2.1 C2.1 R1.1 U2.8 C3.1 R2.1"), ("GND", "U1.1 C1.2 C2.2 D1.1 J1.2 J2.2 U2.4 C3.2 J3.4"), ("/RST", "U2.1 R2.2 J3.1"), ("/TX", "U2.3 J3.2"), ("/RX", "U2.5 J3.3")] {
        assert_eq!(nets.get(net), Some(&pins(want)), "{net}");
    }
    assert!(nets.values().any(|n| *n == pins("R1.2 D1.2")) && nets.values().any(|n| *n == pins("U2.2")) && nets.len() == 8, "{nets:?}");
    assert_eq!(list.parts.len(), 11);
    // Two outputs on one net is told by the ERC.
    let (code, said) = d.say(&["draw", "board.kicad_sch", "--to", "wrong.kicad_sch", "place My:MCU at 203.2,177.8", "label TX at U3.TX"]);
    assert!(code == 1 && said.contains("Output pins on the same net"), "{code} {said}");
}

#[test]
fn row_34_a_part_is_found_in_a_library_and_placed() {
    let d = Dir::new("library");
    // By its name, and by the words of what it does. All words have to be there.
    for words in [&["mcu"][..], &["serial", "microcontroller"], &["My:MCU"]] {
        let mut args = vec!["parts"];
        args.extend(words);
        let (code, said) = d.say(&args);
        assert!(code == 0 && said.contains("My:MCU  Small microcontroller with a serial port"), "{words:?} {said}");
    }
    assert!(!d.say(&["parts", "serial", "memory"]).1.contains("My:MCU"));
    let pads = |all: &[&str]| format!("(footprint \"SO8\" (layer \"F.Cu\")\n{})\n", all.iter().map(|p| format!(" (pad \"{p}\" smd rect (at {p} 0) (size 0.6 1) (layers \"F.Cu\"))\n")).collect::<String>());
    std::fs::write(d.0.join("footprints/My.pretty/SO8.kicad_mod"), pads(&["1", "2", "3", "4", "5", "8"])).unwrap();
    std::fs::write(d.0.join("footprints/My.pretty/SO4.kicad_mod"), pads(&["1", "2", "3", "4"])).unwrap();
    let (code, said) = d.say(&["draw", "a.kicad_sch", "--json", "place My:MCU at 101.6,76.2 rotate 90 footprint My:SO8"]);
    assert!(code == 1 && said.contains("\"symbol\": \"My:MCU\"") && said.contains("\"name\": \"U1\""), "{code} {said}");
    let (code, said) = d.say(&["footprints", "a.kicad_sch"]);
    assert_eq!(code, 0, "{said}");
    // A footprint with too few pads, and one that is in no library.
    for (name, why) in [("My:SO4", "no pad for pin 5, 8"), ("My:SO9", "the library My has no footprint SO9")] {
        assert!(d.say(&["draw", "a.kicad_sch", &format!("footprint U1 {name}")]).0 < 2);
        let (code, said) = d.say(&["footprints", "a.kicad_sch"]);
        assert!(code == 3 && said.contains(why), "{code} {said}");
    }
    assert_eq!(d.say(&["draw", "a.kicad_sch", "place My:NONE at 50.8,50.8"]).0, 2);
}
