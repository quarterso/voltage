//! Through the real program, on a made-up board of 20 by 10 mm with a via, two equal pin holes, a slot and a screw hole.

use std::process::Command;

const BOARD: &str = r#"(kicad_pcb (version 20240108)
(general (thickness 1.6))
(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
(net 0 "") (net 1 "A")
(footprint "X:R_0603" (layer "F.Cu") (at 5 5) (property "Reference" "R1") (property "Value" "10k")
 (pad "1" smd rect (at -1 0) (size 1 0.5) (layers "F.Cu") (net 1 "A")))
(footprint "X:Conn" (layer "B.Cu") (at 12 5) (property "Reference" "J1") (property "Value" "USB & power") (attr through_hole dnp)
 (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 1) (layers "*.Cu") (net 1 "A"))
 (pad "2" thru_hole circle (at 2.54 0) (size 1.6 1.6) (drill 1) (layers "*.Cu"))
 (pad "3" thru_hole oval (at 5 0) (size 3 1.6) (drill oval 2 0.6) (layers "*.Cu"))
 (pad "" np_thru_hole circle (at 0 3) (size 3.2 3.2) (drill 3.2) (layers "*.Cu")))
(gr_rect (start 0 0) (end 20 10) (stroke (width 0.05) (type default)) (fill none) (layer "Edge.Cuts"))
(via (at 4 1) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
)
"#;
const NOTES: &str = "Item,Note\nMaterial,\"FR-4, Tg 150 C or more\"\nThickness,1.6 mm\nCopper,35 um outside\nFinish,ENIG\nSolder mask,\"green, both sides\"\nSilkscreen,\"white, both sides\"\nWorkmanship,IPC-A-600 class 2\nSolder,SAC305\nAssembly workmanship,IPC-A-610 class 2\nMarking,Date code on the bottom\n";

#[test]
fn row_93_fabrication_and_assembly_drawings_with_their_notes() {
    let dir = std::env::temp_dir().join(format!("voltage-drawings-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |board: &str, notes: &str, out: &str| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("n.csv"), notes).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["drawings", "b.kicad_pcb", "n.csv", "--title", "Sensor", "--revision", "B", "--by", "Ada", "--out", out]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(BOARD, NOTES, "d.html");
    assert!(code == 0 && said.contains("20.00 by 10.00 mm") && said.contains("5 holes of 4 kinds"), "{code} {said}");
    let page = std::fs::read_to_string(dir.join("d.html")).unwrap();
    // The table of holes, the smallest first: the via, the slot, the two pins, the screw.
    for row in ["<td>A</td><td>1</td><td>0.400</td><td>yes</td>", "<td>B</td><td>1</td><td>2.000 by 0.600 slot</td><td>yes</td>", "<td>C</td><td>2</td><td>1.000</td><td>yes</td>", "<td>D</td><td>1</td><td>3.200</td><td>no</td>"] {
        assert!(page.contains(row), "{row}: {page}");
    }
    // The two pins are marked at 12, 5 and 14.54, 5, and the size of the board stands on the drawing.
    for on in [">C</text>", "x=\"12.200\" y=\"4.800\"", "x=\"14.740\" y=\"4.800\"", ">20.00</text>", ">10.00</text>", "Revision B. Fabrication drawing", "Tg 150 C or more", "Date code on the bottom"] {
        assert!(page.contains(on), "{on}: {page}");
    }
    // The parts, with the one that is not fitted, and the reference on its own side.
    assert!(page.contains("<td>J1</td><td>USB &amp; power</td><td>Conn</td><td>bottom</td><td>DO NOT FIT</td>") && page.contains("<td>R1</td><td>10k</td><td>R_0603</td><td>top</td><td>yes</td>"), "{page}");
    let (top, bottom) = page.split_once("Assembly drawing, bottom side").unwrap();
    assert!(top.contains(">R1</text>") && !top.contains(">J1</text>") && bottom.contains(">J1</text>") && !bottom.contains(">R1</text>"), "{page}");
    // It is not written over.
    assert_eq!(say(BOARD, NOTES, "d.html").0, 2);
    // A note that is missing or open, one against the board, and two parts of one name.
    let (code, said) = say(BOARD, &NOTES.replace("Finish,ENIG\n", ""), "e.html");
    assert!(code == 5 && said.contains("say the finish"), "{code} {said}");
    assert!(std::fs::read_to_string(dir.join("e.html")).unwrap().contains("finish: NOT GIVEN"));
    assert_eq!(say(BOARD, &NOTES.replace("SAC305", "TBD"), "f.html").0, 5);
    // A dash and "TBD." say no more than TBD does.
    assert_eq!(say(BOARD, &NOTES.replace("SAC305", "-"), "j.html").0, 5);
    assert_eq!(say(BOARD, &NOTES.replace("SAC305", "TBD."), "k.html").0, 5);
    let (code, said) = say(BOARD, &NOTES.replace("1.6 mm", "0.8 mm"), "g.html");
    assert!(code == 3 && said.contains("0.8 mm in the notes, 1.6 mm in the board"), "{code} {said}");
    assert_eq!(say(&BOARD.replace("\"J1\"", "\"R1\""), NOTES, "h.html").0, 3);
    assert_eq!(say(&BOARD.replace("(via (at", "(via blind (at"), NOTES, "i.html").0, 5);
    std::fs::remove_dir_all(&dir).ok();
}
