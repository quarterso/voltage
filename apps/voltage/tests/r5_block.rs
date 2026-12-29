//! Through the real program: a divider with its connector is saved as a schematic of its own and put into another one. What it
//! has to give is read from the netlist that Voltage writes for the board editor.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use voltage::netlist::Netlist;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-block-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).env("KICAD_FOOTPRINTS", "none").env("HOME", &self.0).env("XDG_CONFIG_HOME", &self.0).env("APPDATA", &self.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
    fn divider(&self, name: &str) {
        let (code, said) = self.say(&["draw", name, "place Conn_2 at 50.8,50.8 mirror y value in", "place R at 76.2,54.61 value 10k", "place R at 76.2,67.31 value 22k", "wire J1.1 R1.1", "wire R1.2 R2.1", "label FB at 76.2,60.96", "wire R2.2 55.88,71.12 J1.2", "power +5V at R1.1", "power GND at R2.2"]);
        assert!(code < 2, "{said}");
    }
    /// The pins of a net in the netlist of a schematic.
    fn net(&self, file: &str, net: &str) -> BTreeSet<String> {
        let (code, said) = self.say(&["netlist", file, "--to", "x.net", "--force"]);
        assert!(code == 0 || code == 3, "{said}");
        let list = Netlist::read(&std::fs::read_to_string(self.0.join("x.net")).unwrap()).unwrap();
        list.nets.get(net).into_iter().flatten().map(|p| format!("{}.{}", p.part, p.pin)).collect()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn set(pins: &[&str]) -> BTreeSet<String> {
    pins.iter().map(|p| p.to_string()).collect()
}

#[test]
fn row_43_a_saved_block_is_put_into_a_schematic() {
    let d = Dir::new("all");
    d.divider("block.kicad_sch");
    d.divider("main.kicad_sch");
    let main = std::fs::read(d.0.join("main.kicad_sch")).unwrap();
    let (code, said) = d.say(&["block", "main.kicad_sch", "block.kicad_sch", "--at", "139.7,50.8", "--to", "two.kicad_sch"]);
    assert!(code == 0 && said.contains("R1 is now R3") && said.contains("R2 is now R4") && said.contains("J1 is now J2") && said.contains("Label FB of the block is now FB_2") && said.contains("Connected by name: +5V, GND."), "{code} {said}");
    assert_eq!(d.net("two.kicad_sch", "/FB"), set(&["R1.2", "R2.1"]));
    assert_eq!(d.net("two.kicad_sch", "/FB_2"), set(&["R3.2", "R4.1"]));
    assert_eq!(d.net("two.kicad_sch", "+5V"), set(&["J1.1", "R1.1", "J2.1", "R3.1"]));
    assert_eq!(d.net("two.kicad_sch", "GND"), set(&["J1.2", "R2.2", "J2.2", "R4.2"]));
    // The values came along, no id is there twice, and the first schematic is as it was.
    let text = std::fs::read_to_string(d.0.join("two.kicad_sch")).unwrap();
    assert_eq!((text.matches("\"10k\"").count() >= 2, text.matches("\"22k\"").count() >= 2), (true, true));
    let ids: Vec<&str> = text.split("(uuid \"").skip(1).filter_map(|u| u.split('"').next()).collect();
    assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len());
    assert_eq!(std::fs::read(d.0.join("main.kicad_sch")).unwrap(), main);

    // The middle of both dividers is one net when that is asked for.
    let (code, said) = d.say(&["block", "main.kicad_sch", "block.kicad_sch", "--at", "139.7,50.8", "--to", "joined.kicad_sch", "--join", "FB"]);
    assert!(code == 0 && said.contains("Connected by name: +5V, FB, GND."), "{code} {said}");
    assert_eq!(d.net("joined.kicad_sch", "/FB"), set(&["R1.2", "R2.1", "R3.2", "R4.1"]));

    // A third copy goes on from there.
    let (code, said) = d.say(&["block", "two.kicad_sch", "block.kicad_sch", "--at", "139.7,101.6", "--to", "three.kicad_sch"]);
    assert_eq!(code, 0, "{said}");
    assert_eq!(d.net("three.kicad_sch", "/FB_3"), set(&["R5.2", "R6.1"]));

    // On the parts that are there, a name that is not there, a file that is there, and no place.
    for (more, to) in [(&["--at", "48.26,43.18"][..], "x.kicad_sch"), (&["--at", "139.7,50.8", "--join", "SDA"], "x.kicad_sch"), (&["--at", "139.7,50.8"], "two.kicad_sch"), (&["--at", "here"], "x.kicad_sch")] {
        let mut args = vec!["block", "main.kicad_sch", "block.kicad_sch", "--to", to];
        args.extend(more);
        let (code, said) = d.say(&args);
        assert_eq!(code, 2, "{more:?} {said}");
    }
    assert!(!d.0.join("x.kicad_sch").exists());
}

/// A rule area in the block was left behind without a word, and the program said that all was written.
#[test]
fn row_43_what_cannot_be_copied_is_refused_by_its_name() {
    let d = Dir::new("lost");
    d.divider("block.kicad_sch");
    d.divider("main.kicad_sch");
    let text = std::fs::read_to_string(d.0.join("block.kicad_sch")).unwrap();
    let end = text.rfind(')').unwrap();
    let area = "(rule_area (polyline (pts (xy 50 50) (xy 60 50) (xy 60 60) (xy 50 50))))";
    std::fs::write(d.0.join("block.kicad_sch"), format!("{}{area}\n)\n", &text[..end])).unwrap();
    let (code, said) = d.say(&["block", "main.kicad_sch", "block.kicad_sch", "--at", "139.7,50.8", "--to", "two.kicad_sch"]);
    assert!(code == 2 && said.contains("has a rule area"), "{code} {said}");
    assert!(!d.0.join("two.kicad_sch").exists());
}
