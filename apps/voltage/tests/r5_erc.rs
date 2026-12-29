//! Through the real program, on schematics that are drawn here with symbols made here: a chip with an output, an input, an open
//! collector, a tri-state pin and its supply.

use std::path::PathBuf;
use std::process::Command;

const SUPPLY: &str = include_str!("../../../crates/board/tests/first_board.txt");

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-erc-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(d.join("symbols")).unwrap();
        std::fs::write(d.join("p.csv"), "Pin,Name,Type,Side,Shape\n1,OUT,output,right,\n2,IN,input,left,\n3,OC,open_collector,right,\n4,Z,tri_state,right,\n5,GND,power_in,bottom,\n6,VCC,power_in,top,\n").unwrap();
        let d = Dir(d);
        let (code, said) = d.say(&["symbol", "symbols/My.kicad_sym", "GATE", "--pins", "p.csv"]);
        assert_eq!(code, 0, "{said}");
        d
    }
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).env("KICAD_SYMBOLS", self.0.join("symbols")).env("KICAD_FOOTPRINTS", "none").env("HOME", &self.0).env("XDG_CONFIG_HOME", &self.0).env("APPDATA", &self.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
    /// The supply, two gates with their supplies, and more, checked.
    fn erc(&self, file: &str, more: &[&str]) -> (i32, String) {
        let mut args = vec!["draw", file];
        args.extend(SUPPLY.lines().filter(|l| !l.starts_with("//") && !l.trim().is_empty()));
        args.extend(["place My:GATE at 203.2,76.2", "place My:GATE at 203.2,127", "power +3V3 at U2.VCC", "power GND at U2.GND", "power +3V3 at U3.VCC", "power GND at U3.GND"]);
        args.extend(more);
        let (code, said) = self.say(&args);
        assert!(code < 2, "{said}");
        self.say(&["erc", file])
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// One gate drives the other, and what is not used is marked.
const GOOD: [&str; 7] = ["label A at U2.OUT", "label A at U3.IN", "label B at U3.OUT", "label B at U2.IN", "no-connect U2.OC", "no-connect U3.OC", "no-connect U2.Z"];

#[test]
fn row_39_the_electrical_rules_of_a_project() {
    let d = Dir::new("rules");
    let with = |more: &[&'static str]| GOOD.iter().copied().chain(more.iter().copied()).collect::<Vec<&str>>();
    let (code, said) = d.erc("good.kicad_sch", &with(&["no-connect U3.Z"]));
    assert!(code == 0 && !said.contains("[FAIL]") && !said.contains("[not checked]"), "{code} {said}");
    // A sheet with nothing on it breaks no rule, and that is no pass.
    std::fs::write(d.0.join("empty.kicad_sch"), "(kicad_sch (version 20231120) (generator \"eeschema\") (uuid \"e-0000\") (paper \"A4\") (lib_symbols))\n").unwrap();
    let (code, said) = d.say(&["erc", "empty.kicad_sch"]);
    assert!(code == 2 && said.contains("has no component") && !said.contains("[PASS]"), "{code} {said}");
    // One pin that is left open.
    let (code, said) = d.erc("open.kicad_sch", &with(&[]));
    assert!(code == 3 && said.contains("U3 pin 4"), "{code} {said}");
    // An output and a tri-state pin on one net: KiCad warns, and it is no pass.
    let (code, said) = d.erc("look.kicad_sch", &with(&["label A at U3.Z"]));
    assert!(code == 5 && said.contains("/A: U2 pin 1 (OUT) is output and U3 pin 4 (Z) is tri state"), "{code} {said}");
    // An output on an open collector, and two inputs that nothing drives.
    let (code, said) = d.erc("fight.kicad_sch", &["label A at U2.OUT", "label A at U3.OC", "label A at U3.IN", "label B at U3.OUT", "label B at U2.IN", "no-connect U2.OC", "no-connect U2.Z", "no-connect U3.Z"]);
    assert!(code == 3 && said.contains("U2 pin 1 (OUT) is output and U3 pin 3 (OC) is open collector"), "{code} {said}");
    let (code, said) = d.erc("idle.kicad_sch", &["label A at U2.IN", "label A at U3.IN", "no-connect U2.OUT", "no-connect U3.OUT", "no-connect U2.OC", "no-connect U3.OC", "no-connect U2.Z", "no-connect U3.Z"]);
    assert!(code == 3 && said.contains("[FAIL]        Project inputs have a driver: /A: U2 pin 2 (IN)"), "{code} {said}");
    // Names that differ in a capital only: KiCad warns.
    let (code, said) = d.erc("alike.kicad_sch", &["label RST at U2.OUT", "label RST at U3.IN", "label Rst at U3.OUT", "label Rst at U2.IN", "no-connect U2.OC", "no-connect U3.OC", "no-connect U2.Z", "no-connect U3.Z"]);
    assert!(code == 5 && said.contains("RST and Rst"), "{code} {said}");
}

/// Over two sheets: the supply and the input of a gate come from the root, and then a pin loses its label.
#[test]
fn row_39_rules_over_the_edge_of_a_sheet() {
    let d = Dir::new("sheets");
    let gate = |file: &str, more: &[&str]| {
        let mut args = vec!["draw", file, "place My:GATE at 101.6,76.2", "power +3V3 at U1.VCC", "power GND at U1.GND", "no-connect U1.OC", "no-connect U1.Z"];
        args.extend(more);
        let (code, said) = d.say(&args);
        assert!(code < 2, "{said}");
    };
    gate("child.kicad_sch", &["label GO at U1.IN", "label DONE at U1.OUT"]);
    let mut args = vec!["draw", "root.kicad_sch"];
    args.extend(SUPPLY.lines().filter(|l| !l.starts_with("//") && !l.trim().is_empty()));
    args.extend(["place My:GATE at 203.2,76.2", "power +3V3 at U2.VCC", "power GND at U2.GND", "no-connect U2.OC", "no-connect U2.Z"]);
    let (code, said) = d.say(&args);
    assert!(code < 2, "{said}");
    let (code, said) = d.say(&["sheet", "root.kicad_sch", "child.kicad_sch", "--name", "Gate", "--at", "203.2,127", "--pins", "GO:input,DONE:output"]);
    assert_eq!(code, 0, "{said}");
    let place = |name: &str| said.split(&format!("{name} at ")).nth(1).unwrap().split(['\n', ';']).next().unwrap().trim_end_matches('.').to_string();
    let (code, said) = d.say(&["draw", "root.kicad_sch", &format!("label X at {}", place("GO")), "label X at U2.OUT", &format!("label Y at {}", place("DONE")), "label Y at U2.IN"]);
    assert!(code < 2, "{said}");
    let (code, said) = d.say(&["erc", "root.kicad_sch"]);
    assert_eq!(code, 0, "{said}");
    // The label in the child is another one than the pin.
    let child = std::fs::read_to_string(d.0.join("child.kicad_sch")).unwrap();
    std::fs::write(d.0.join("child.kicad_sch"), child.replace("\"DONE\"", "\"READY\"")).unwrap();
    let (code, said) = d.say(&["erc", "root.kicad_sch"]);
    assert!(code == 3 && said.contains("pin DONE of the sheet Gate has no label in child.kicad_sch") && said.contains("label READY in child.kicad_sch has no pin"), "{code} {said}");
}
