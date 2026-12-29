//! Through the real program: a symbol is made from a table, read back by the reader of KiCad files, changed through the
//! table, and written again beside another one. By hand: left has 2 pins, so they stand at 2.54 and 0 mm. "VIN" and "OUT" are 6
//! letters of 1.2 mm, and with a step of room on each side that is 12.28 mm, so half the box is 3 steps, 7.62 mm, and the
//! pins end at 10.16 mm.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("symbol").args(args).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }
    fn get(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

const PINS: &str = "Pin,Name,Type,Side,Shape\n1,VIN,power_in,left,line\n3,EN,input,left,line\n5,OUT,power_out,right,line\n2,GND,power_in,bottom,line\n";

#[test]
fn row_35_a_symbol_is_made_from_its_pins_and_changed() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-symbol-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    d.put("pins.csv", PINS);
    let (code, said) = d.say(&["my.kicad_sym", "LDO-3V3", "--pins", "pins.csv", "--footprint", "Pkg:SOT-23-5"]);
    assert!(code == 0 && said.contains("LDO-3V3 with 4 pins, read back."), "{code} {said}");
    let lib = d.get("my.kicad_sym");
    let root = quarter_board::node::parse(&lib).unwrap();
    let symbol = root.one("symbol").unwrap();
    assert_eq!((symbol.at(1), symbol.field(&["Reference"]).as_str(), symbol.field(&["Footprint"]).as_str()), ("LDO-3V3", "U", "Pkg:SOT-23-5"));
    let unit = symbol.all("symbol").find(|s| s.at(1) == "LDO-3V3_1_1").unwrap();
    let places: Vec<(&str, &str, &str)> = unit.all("pin").map(|p| (p.one("number").unwrap().at(1), p.one("at").unwrap().at(1), p.one("at").unwrap().at(2))).collect();
    assert_eq!(places[..3].to_vec(), vec![("1", "-10.16", "2.54"), ("3", "-10.16", "0"), ("5", "10.16", "2.54")]);
    // The way back gives the same table.
    assert_eq!(d.say(&["my.kicad_sym", "LDO-3V3", "--read", "back.csv"]).0, 0);
    assert_eq!(d.get("back.csv"), PINS);
    // A second symbol joins the library. The first is changed through its table, with --force only, and keeps its fields.
    assert_eq!(d.say(&["my.kicad_sym", "OTHER", "--pins", "pins.csv", "--reference", "J"]).0, 0);
    d.put("pins.csv", &format!("{PINS}4,PG,open_collector,right,line\n"));
    let before = d.get("my.kicad_sym");
    let (code, said) = d.say(&["my.kicad_sym", "LDO-3V3", "--pins", "pins.csv"]);
    assert!(code == 2 && said.contains("Use --force to replace it") && d.get("my.kicad_sym") == before, "{code} {said}");
    assert_eq!(d.say(&["my.kicad_sym", "LDO-3V3", "--pins", "pins.csv", "--force"]).0, 0);
    let lib = d.get("my.kicad_sym");
    let root = quarter_board::node::parse(&lib).unwrap();
    let names: Vec<&str> = root.all("symbol").map(|s| s.at(1)).collect();
    assert_eq!(names, ["LDO-3V3", "OTHER"]);
    assert_eq!(root.one("symbol").unwrap().field(&["Footprint"]), "Pkg:SOT-23-5");
    assert!(lib.contains("open_collector") && d.get("my.kicad_sym.before") == before);
    // A symbol that is not in the BOM stays out of it.
    d.put("bom.kicad_sym", "(kicad_symbol_lib (version 20231120) (symbol \"X\" (exclude_from_sim yes) (in_bom no) (on_board yes) (symbol \"X_1_1\")))\n");
    assert_eq!(d.say(&["bom.kicad_sym", "X", "--pins", "pins.csv", "--force"]).0, 0);
    let kept = d.get("bom.kicad_sym");
    assert!(kept.contains("(in_bom no)") && kept.contains("(exclude_from_sim yes)") && !kept.contains("(in_bom yes)"), "{kept}");
    // A pin twice, a type that KiCad does not have, and a symbol of two units are refused, and nothing is changed.
    for bad in ["1,A,input,left,\n1,B,input,left,\n", "1,A,inout,left,\n", "1,A,input,middle,\n"] {
        d.put("bad.csv", &format!("Pin,Name,Type,Side,Shape\n{bad}"));
        assert_eq!(d.say(&["my.kicad_sym", "BAD", "--pins", "bad.csv"]).0, 2, "{bad}");
    }
    assert_eq!(d.get("my.kicad_sym"), lib);
    d.put("two.kicad_sym", "(kicad_symbol_lib (version 20231120) (symbol \"X\" (symbol \"X_1_1\") (symbol \"X_2_1\")))\n");
    let (code, said) = d.say(&["two.kicad_sym", "X", "--pins", "pins.csv", "--force"]);
    assert!(code == 2 && said.contains("more than one unit"), "{code} {said}");
}

/// A double op-amp in KiCad's own form: triangles, a second body, a hidden pin and another name of a pin. Two pins are changed,
/// and every other letter of the library stays.
#[test]
fn row_35_a_drawn_symbol_is_changed_where_it_stands_and_units_have_a_box_each() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-symbol-change-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    let pin = |kind: &str, name: &str, number: &str, more: &str| format!("(pin {kind} line (at 0 0 0) (length 2.54){more} (name \"{name}\" (effects (font (size 1.27 1.27)))) (number \"{number}\" (effects (font (size 1.27 1.27)))))");
    let library = |minus: &str, supply: &str, sheet: &str| {
        format!(
            "(kicad_symbol_lib (version 20231120) (generator \"x\")\n (symbol \"AMP\" (in_bom yes) (on_board yes)\n  (property \"Reference\" \"U\" (at 0 5 0)) (property \"Datasheet\" \"{sheet}\" (at 0 0 0) (hide yes))\n  (symbol \"AMP_1_1\" (polyline (pts (xy 0 0) (xy 1 1))) {minus} {})\n  (symbol \"AMP_1_2\" {minus})\n  (symbol \"AMP_2_1\" {})\n  (symbol \"AMP_3_1\" {supply}))\n)\n",
            pin("output", "~", "1", " (alternate \"SO\" input line)"),
            pin("output", "~", "7", ""),
        )
    };
    let was = library(&pin("input", "-", "2", ""), &pin("passive", "V+", "8", " hide"), "~");
    d.put("amp.kicad_sym", &was);
    d.put("c.csv", "Pin,New pin,Name,Type\n2,3,IN-,\n8,,,power_in\n");
    let (code, said) = d.say(&["amp.kicad_sym", "AMP", "--change", "c.csv", "--datasheet", "amp.pdf"]);
    assert!(code == 0 && said.contains("pin 2: 2 - input line is now 3 IN- input line") && said.contains("Datasheet is now amp.pdf"), "{code} {said}");
    assert_eq!(d.get("amp.kicad_sym"), library(&pin("input", "IN-", "3", ""), &pin("power_in", "V+", "8", " hide"), "amp.pdf"));
    assert_eq!(d.get("amp.kicad_sym.before"), was);
    // A pin that is not there, a number that is taken, a type that KiCad does not have: nothing is changed.
    let now = d.get("amp.kicad_sym");
    for bad in ["9,,X,\n", "3,1,,\n", "7,1,,\n", "3,,,inout\n"] {
        d.put("c.csv", &format!("Pin,New pin,Name,Type\n{bad}"));
        assert_eq!(d.say(&["amp.kicad_sym", "AMP", "--change", "c.csv"]).0, 2, "{bad}");
    }
    assert_eq!(d.get("amp.kicad_sym"), now);
    // Three units from a table, a box for each, and the table comes back.
    let units = "Pin,Name,Type,Side,Shape,Unit\n2,IN-,input,left,line,1\n1,OUT,output,right,line,1\n6,IN-,input,left,line,2\n7,OUT,output,right,line,2\n8,V+,power_in,top,line,3\n4,V-,power_in,bottom,line,3\n";
    d.put("units.csv", units);
    assert_eq!(d.say(&["new.kicad_sym", "DUAL", "--pins", "units.csv"]).0, 0);
    let made = d.get("new.kicad_sym");
    let root = quarter_board::node::parse(&made).unwrap();
    let boxes: Vec<(&str, usize, usize)> = root.one("symbol").unwrap().all("symbol").map(|u| (u.at(1), u.all("rectangle").count(), u.all("pin").count())).collect();
    assert_eq!(boxes, [("DUAL_1_1", 1, 2), ("DUAL_2_1", 1, 2), ("DUAL_3_1", 1, 2)]);
    assert_eq!(d.say(&["new.kicad_sym", "DUAL", "--read", "back.csv"]).0, 0);
    assert_eq!(d.get("back.csv"), units);
    // A unit that is left out.
    d.put("units.csv", &units.replace(",line,2", ",line,4"));
    assert_eq!(d.say(&["new.kicad_sym", "GAP", "--pins", "units.csv"]).0, 2);
}
