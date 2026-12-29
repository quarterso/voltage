//! Through the real program: a divider is drawn as a schematic of its own and becomes a sheet of another one, twice. The nets
//! over the edge of the sheet are read from the netlist of the whole project.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use voltage::netlist::Netlist;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-sheet-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).env("KICAD_FOOTPRINTS", "none").env("HOME", &self.0).env("XDG_CONFIG_HOME", &self.0).env("APPDATA", &self.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
    fn nets(&self, file: &str) -> BTreeSet<BTreeSet<String>> {
        let (code, said) = self.say(&["netlist", file, "--to", "x.net", "--force"]);
        assert!(code == 0 || code == 3, "{said}");
        let list = Netlist::read(&std::fs::read_to_string(self.0.join("x.net")).unwrap()).unwrap();
        list.nets.values().map(|n| n.iter().map(|p| format!("{}.{}", p.part, p.pin)).collect()).collect()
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
fn row_32_a_schematic_of_several_sheets_is_drawn() {
    let d = Dir::new("all");
    // The child: IN over R1 to OUT, and over R2 to GND. The root: a connector and a resistor that is called R1 too.
    let (code, said) = d.say(&["draw", "div.kicad_sch", "place R at 76.2,54.61 value 10k", "place R at 76.2,67.31 value 22k", "wire R1.2 R2.1", "label IN at R1.1", "label OUT at 76.2,60.96", "power GND at R2.2"]);
    assert!(code < 2, "{said}");
    let (code, said) = d.say(&["draw", "main.kicad_sch", "place Conn_2 at 50.8,50.8 mirror y value in", "place R at 152.4,54.61 value 1k", "power GND at J1.2", "power GND at R1.2"]);
    assert!(code < 2, "{said}");
    let (main, div) = (std::fs::read(d.0.join("main.kicad_sch")).unwrap(), std::fs::read(d.0.join("div.kicad_sch")).unwrap());

    // What is refused changes no file.
    for bad in [
        ["--name", "Div", "--at", "88.9,45.72", "--pins", "IN:input,OUT:out"],
        ["--name", "Div", "--at", "88.9,45.72", "--pins", "IN:input,MID:output"],
        ["--name", "Div", "--at", "88.9,45.7", "--pins", "IN:input,OUT:output"],
        ["--name", "A/B", "--at", "88.9,45.72", "--pins", "IN:input,OUT:output"],
        ["--name", "Div", "--at", "48.26,48.26", "--pins", "IN:input,OUT:output"],
    ] {
        let mut args = vec!["sheet", "main.kicad_sch", "div.kicad_sch"];
        args.extend(bad);
        let (code, said) = d.say(&args);
        assert_eq!(code, 2, "{bad:?} {said}");
    }
    assert_eq!(d.say(&["sheet", "main.kicad_sch", "main.kicad_sch", "--name", "Me", "--at", "88.9,45.72", "--pins", "IN:input"]).0, 2);
    assert_eq!((std::fs::read(d.0.join("main.kicad_sch")).unwrap(), std::fs::read(d.0.join("div.kicad_sch")).unwrap()), (main.clone(), div));

    let (code, said) = d.say(&["sheet", "main.kicad_sch", "div.kicad_sch", "--name", "Div", "--at", "88.9,45.72", "--pins", "IN:input,OUT:output"]);
    assert!(code == 0 && said.contains("IN at 88.9,48.26") && said.contains("R1 is now R3"), "{code} {said}");
    assert_eq!(std::fs::read(d.0.join("main.kicad_sch.before")).unwrap(), main);
    let out = said.split("OUT at ").nth(1).unwrap().split('.').take(3).collect::<Vec<_>>().join(".");
    let (code, said) = d.say(&["draw", "main.kicad_sch", "wire J1.1 88.9,48.26", &format!("wire {out} R1.1")]);
    assert!(code < 2, "{out} {said}");
    let one = BTreeSet::from([set(&["J1.1", "R3.1"]), set(&["R3.2", "R2.1", "R1.1"]), set(&["J1.2", "R1.2", "R2.2"])]);
    assert_eq!(d.nets("main.kicad_sch"), one);

    // The same file once more, with references of its own, and nothing joined to it yet but the ground.
    let (code, said) = d.say(&["sheet", "main.kicad_sch", "div.kicad_sch", "--name", "Second", "--at", "88.9,101.6", "--pins", "IN:input,OUT:output"]);
    assert!(code == 0 && said.contains("In this use of the file: R2 is now R4, R3 is now R5"), "{code} {said}");
    let nets = d.nets("main.kicad_sch");
    assert!(nets.contains(&set(&["J1.2", "R1.2", "R2.2", "R4.2"])) && nets.contains(&set(&["R5.2", "R4.1"])) && nets.contains(&set(&["J1.1", "R3.1"])), "{nets:?}");
}
