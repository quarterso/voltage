//! Rows 45 and 42, through the real program. The schematic is drawn here: 5 V over 10k and 22k with the middle called FB. The board is
//! made up: R1 at 10, 10 on the top and R2 at 20, 10 on the bottom.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-paper-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).env("KICAD_FOOTPRINTS", "none").env("HOME", &self.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
    fn divider(&self) {
        let (code, said) = self.say(&["draw", "a.kicad_sch", "place Conn_2 at 50.8,50.8 mirror y value in", "place R at 76.2,54.61 value 10k", "place R at 76.2,67.31 value 22k", "wire J1.1 R1.1", "wire R1.2 R2.1", "label FB at 76.2,60.96", "wire R2.2 55.88,71.12 J1.2", "power +5V at R1.1", "power GND at R2.2"]);
        assert!(code < 2, "{said}");
    }
    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn row_45_a_schematic_is_printed_at_its_size() {
    let d = Dir::new("plot");
    d.divider();
    let (code, said) = d.say(&["plot", "a.kicad_sch", "--to", "a.svg"]);
    assert!(code == 0 && said.contains("1 sheet, 3 components"), "{code} {said}");
    let svg = d.read("a.svg");
    for held in ["width=\"297mm\" height=\"210mm\" viewBox=\"0 0 297 210\"", ">10k</text>", ">22k</text>", ">FB</text>", ">R2</text>", "Sheet 1 of 1: /", ">a.kicad_sch</text>"] {
        assert!(svg.contains(held), "{held} is not in the page");
    }
    assert!(svg.trim_end().ends_with("</svg>") && !svg.contains("NaN"));
    // Its own title block and paper, and words that would be tags.
    let text = d.read("a.kicad_sch").replace("(paper \"A4\")", "(paper \"A3\" portrait) (title_block (title \"In < out\") (rev \"C\") (date \"2026-12-24\"))");
    std::fs::write(d.0.join("b.kicad_sch"), text).unwrap();
    let (code, said) = d.say(&["plot", "b.kicad_sch", "--to", "b.html"]);
    assert_eq!(code, 0, "{said}");
    let page = d.read("b.html");
    assert!(page.contains("size: 297mm 420mm") && page.contains("In &lt; out") && page.contains("Rev C   2026-12-24") && !page.contains("In < out"));
    // A part beyond the paper is said, and a page that is there is not written over.
    let (code, said) = d.say(&["draw", "a.kicad_sch", "place R at 400.05,50.8 value 1k"]);
    assert!(code < 2, "{said}");
    let (code, said) = d.say(&["plot", "a.kicad_sch", "--to", "c.svg"]);
    assert!(code == 5 && said.contains("over the edge of the paper"), "{code} {said}");
    assert_eq!(d.say(&["plot", "b.kicad_sch", "--to", "b.html"]).0, 2);
    assert_eq!(d.say(&["plot", "b.kicad_sch", "--to", "b.pdf"]).0, 2);
}

/// The schematic of a real board: every sheet of it is a page, and every part that KiCad lists is on one.
#[test]
fn row_45_every_sheet_of_a_real_schematic_is_a_page() {
    let d = Dir::new("real");
    let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/real-kicad/glasgow-revC3");
    let (code, said) = d.say(&["plot", &real.join("glasgow.kicad_sch").to_string_lossy(), "--to", "g.html"]);
    assert!(code == 0 || code == 5, "{said}");
    let page = d.read("g.html");
    let sheets = page.matches("<svg ").count();
    assert!(sheets > 1 && said.contains(&format!("{sheets} sheets")) && page.contains(&format!("Sheet {sheets} of {sheets}")), "{said}");
    let net = std::fs::read_to_string(real.join("kicad-cli-10.0.8.net")).unwrap();
    let parts: Vec<&str> = net.split("(comp").skip(1).filter_map(|c| c.split("(ref \"").nth(1)?.split('"').next()).collect();
    assert!(parts.len() >= 257);
    for p in parts {
        assert!(page.contains(&format!("data-p=\"{p}\"")), "{p} is on no page");
    }
}

fn board() -> String {
    let part = |name: &str, layer: &str, x: f64, a: &str, b: &str| format!("(footprint \"R:R\" (layer \"{layer}\") (at {x} 10) (property \"Reference\" \"{name}\") (property \"Value\" \"x\")\n (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"{layer}\") (net \"{a}\"))\n (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"{layer}\") (net \"{b}\")))\n");
    format!("(kicad_pcb (version 20240108)\n (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal))\n (gr_rect (start 0 0) (end 30 20) (layer \"Edge.Cuts\"))\n{}{} (segment (start 11 10) (end 19 10) (width 0.2) (layer \"F.Cu\") (net \"/FB\")))\n", part("R1", "F.Cu", 10., "+5V", "/FB"), part("R2", "B.Cu", 20., "/FB", "GND"))
}

#[test]
fn row_42_a_part_a_pin_and_a_net_are_found_in_both() {
    let d = Dir::new("where");
    d.divider();
    std::fs::write(d.0.join("b.kicad_pcb"), board()).unwrap();
    let find = |more: &[&str]| {
        let mut args = vec!["where", "a.kicad_sch", "b.kicad_pcb"];
        args.extend(more);
        d.say(&args)
    };
    let (code, said) = find(&["R2"]);
    assert!(code == 0 && said.contains("Schematic: R2 (22k) on sheet / at 76.20, 67.31") && said.contains("Board: R2 (x) on the bottom at 20.00, 10.00"), "{code} {said}");
    let (code, said) = find(&["FB"]);
    assert!(code == 0 && said.contains("Schematic: net /FB: R1.2 on sheet / at 76.20, 58.42") && said.contains("Board: net /FB: R1.2 at 11.00, 10.00; R2.1 at 19.00, 10.00"), "{code} {said}");
    // From a place on the board to the pin of the schematic.
    let (code, said) = find(&["--at", "19.2,10.1"]);
    assert!(code == 0 && said.contains("R2 pad 1, net /FB") && said.contains("Schematic: R2.1 on sheet / at 76.20, 63.50, net /FB"), "{code} {said}");
    assert_eq!(find(&["--at", "15,3"]).0, 2);
    let (code, said) = find(&["J1"]);
    assert!(code == 3 && said.contains("Board: J1 is not there."), "{code} {said}");
    assert_eq!(find(&["R9"]).0, 2);
    // The page with both: the same words mark a part and a net in each half.
    let (code, said) = find(&["R1.2", "--to", "both.html"]);
    assert_eq!(code, 0, "{said}");
    let page = d.read("both.html");
    let halves: Vec<&str> = page.split("<div class=\"half\">").skip(1).collect();
    assert_eq!(halves.len(), 2);
    for half in &halves {
        assert!(half.contains("data-p=\"R1\"") && half.contains("data-p=\"R2\"") && half.contains("data-n=\"/FB\""), "{half}");
    }
    assert!(page.contains("data-start=\"R1\""));
}
