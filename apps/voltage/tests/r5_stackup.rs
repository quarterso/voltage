//! Through the real program: the real glasgow board, and a small board of two layers that becomes one of four. By hand: 0.01 + 0.035 + 0.2
//! + 0.0175 + 1.065 + 0.0175 + 0.2 + 0.035 + 0.01 = 1.59 mm.

use std::path::{Path, PathBuf};
use std::process::Command;

const STACK: &str = "Type,Thickness mm,Er,Loss,Material\nmask,0.01,3.5,,\ncopper,0.035,,,\nprepreg,0.2,4.3,0.02,7628\nplane,0.0175,,,\ncore,1.065,4.6,0.02,FR4\nplane,0.0175,,,\nprepreg,0.1,4.3,0.02,2116\nprepreg,0.1,4.1,0.02,2116\ncopper,0.035,,,\nmask,0.01,3.5,,\n";

fn board(back: u32) -> String {
    format!("(kicad_pcb (version 20240108) (generator \"pcbnew\")\n\t(general (thickness 1.6))\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t({back} \"B.Cu\" signal)\n\t\t(44 \"Edge.Cuts\" user)\n\t)\n\t(setup (pad_to_mask_clearance 0.05))\n\t(net 0 \"\") (net 1 \"A\")\n\t(segment (start 0 0) (end 5 0) (width 0.2) (layer \"F.Cu\") (net 1))\n)\n")
}

struct Dir(PathBuf);
impl Dir {
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}

#[test]
fn row_76_the_stackup_and_the_rules_of_a_board() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-stackup-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    let write = |name: &str, text: &str| std::fs::write(d.0.join(name), text).unwrap();
    let read = |name: &str| std::fs::read_to_string(d.0.join(name)).unwrap();
    write("s.csv", STACK);
    write("b.kicad_pcb", &board(31));
    let (code, said) = d.say(&["stackup", "b.kicad_pcb", "s.csv", "--to", "n.kicad_pcb"]);
    assert!(code == 0 && said.contains("4 copper layers, 1.59 mm thick"), "{code} {said}");
    let n = read("n.kicad_pcb");
    assert!(n.contains("(1 \"In1.Cu\" power)") && n.contains("(2 \"In2.Cu\" power)") && n.contains("(31 \"B.Cu\" signal)") && n.contains("(pad_to_mask_clearance 0.05)") && n.contains("(segment (start 0 0) (end 5 0)"), "{n}");
    // What another command of Voltage makes of it: a trace over a plane on each side.
    let (code, said) = d.say(&["impedance", "n.kicad_pcb"]);
    assert!(code == 0 && said.contains("F.Cu") && said.contains("B.Cu"), "{code} {said}");
    // KiCad 9 numbers its layers in another way.
    write("k9.kicad_pcb", &board(2));
    assert_eq!(d.say(&["stackup", "k9.kicad_pcb", "s.csv", "--to", "k9n.kicad_pcb"]).0, 0);
    assert!(read("k9n.kicad_pcb").contains("(4 \"In1.Cu\" power)") && read("k9n.kicad_pcb").contains("(6 \"In2.Cu\" power)"));

    // Tables that are no stackup, a layer too few, and a file that is there.
    for (from, to) in [("core,1.065,4.6", "core,1.065,"), ("plane,0.0175,,,\ncore", "core"), ("copper,0.035,,,\nprepreg", "prepreg"), ("core,1.065", "core,0"), ("mask,0.01,3.5,,\ncopper", "prepreg,0.1,4,,\ncopper"), ("core", "glass"), ("0.035", "0,035")] {
        write("bad.csv", &STACK.replacen(from, to, 1));
        let (code, said) = d.say(&["stackup", "b.kicad_pcb", "bad.csv", "--to", "bad.kicad_pcb"]);
        assert_eq!(code, 2, "{from} {said}");
    }
    write("two.csv", "Type,Thickness mm,Er\ncopper,0.035,\ncore,1.5,4.5\ncopper,0.035,\n");
    let (code, said) = d.say(&["stackup", "n.kicad_pcb", "two.csv", "--to", "bad.kicad_pcb"]);
    assert!(code == 2 && said.contains("In1.Cu"), "{code} {said}");
    assert_eq!(d.say(&["stackup", "b.kicad_pcb", "s.csv", "--to", "n.kicad_pcb"]).0, 2);
    assert!(!d.0.join("bad.kicad_pcb").exists());

    // The real board with its project: the rules go in, and nothing else changes.
    let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/real-kicad/glasgow-revC3");
    for f in ["glasgow.kicad_pcb", "glasgow.kicad_pro"] {
        std::fs::copy(real.join(f), d.0.join(f)).unwrap();
    }
    write("r.csv", "Class,Rule,Value\nBoard,clearance,0.127\nBoard,edge,0.3\nDefault,track,0.2\nUSB,pair width,0.21\nUSB,pair gap,0.18\nUSB,nets,/D+ /D-\n");
    let (code, said) = d.say(&["stackup", "glasgow.kicad_pcb", "s.csv", "--rules", "r.csv", "--to", "g2.kicad_pcb"]);
    assert_eq!(code, 0, "{said}");
    let (old, new): (serde_json::Value, serde_json::Value) = (serde_json::from_str(&read("glasgow.kicad_pro")).unwrap(), serde_json::from_str(&read("g2.kicad_pro")).unwrap());
    let rules = &new["board"]["design_settings"]["rules"];
    assert!(rules["min_clearance"] == 0.127 && rules["min_copper_edge_clearance"] == 0.3 && rules["min_track_width"] == old["board"]["design_settings"]["rules"]["min_track_width"]);
    let classes = new["net_settings"]["classes"].as_array().unwrap();
    let class = |n: &str| classes.iter().find(|c| c["name"] == n).unwrap();
    assert!(classes.len() == 3 && class("USB")["diff_pair_gap"] == 0.18 && class("USB")["clearance"] == 0.1499 && class("Default")["track_width"] == 0.2 && class("Power") == &old["net_settings"]["classes"][1]);
    assert!(new["net_settings"]["netclass_patterns"].as_array().unwrap().contains(&serde_json::json!({"netclass": "USB", "pattern": "/D+"})));
    assert_eq!(new["schematic"], old["schematic"]);
    let same = |t: &str| t.lines().filter(|l| l.trim_start().starts_with("(segment") || l.trim_start().starts_with("(via")).map(String::from).collect::<Vec<_>>();
    assert_eq!(same(&read("g2.kicad_pcb")), same(&read("glasgow.kicad_pcb")));
    write("r.csv", "Class,Rule,Value\nBoard,colour,1\n");
    assert_eq!(d.say(&["stackup", "glasgow.kicad_pcb", "s.csv", "--rules", "r.csv", "--to", "g3.kicad_pcb"]).0, 2);
    assert!(!d.0.join("g3.kicad_pcb").exists());
    std::fs::remove_dir_all(&d.0).ok();
}
