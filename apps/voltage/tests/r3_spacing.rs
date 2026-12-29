//! Through the real program, on a made-up board. The rules are made up too, and from no standard. By hand: L is a pad
//! of 1 by 1 mm at 0, 0 and +5V one at x, 0, so they are x - 1 mm apart. A track of 0.2 mm on +5V whose end is at 2.6, 0 is 2.6 -
//! 0.5 - 0.1 = 2 mm from the pad.

use std::process::Command;

/// The two pads, and what else is on the board.
fn board(x: f64, more: &str) -> String {
    let pad = |name: &str, x: f64, net: &str| format!("(footprint \"X:Y\" (layer \"F.Cu\") (at {x} 0) (property \"Reference\" \"{name}\") (property \"Value\" \"x\")\n (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\") (net \"{net}\")))\n");
    format!("(kicad_pcb (version 20240108)\n{}{}{more}(gr_rect (start -10 -10) (end 30 10) (layer \"Edge.Cuts\"))\n)\n", pad("J1", 0., "L"), pad("U1", x, "+5V"))
}

const RULES: &str = "Up to V,Clearance mm,Creepage mm\n50,0.5,0.6\n250,1.5,2.5\n";

#[test]
fn row_23_clearance_and_creepage_for_a_voltage() {
    let dir = std::env::temp_dir().join(format!("voltage-spacing-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rules.csv"), RULES).unwrap();
    let say = |board: String, pairs: &str| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("pairs.csv"), format!("Net A,Net B,Volts\n{pairs}\n")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["spacing", "b.kicad_pcb", "pairs.csv", "rules.csv"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    // 3 mm is enough for 230 V, also when every other net is asked for. 2 mm is enough through air, and not along the surface.
    let (code, said) = say(board(4., ""), "L,+5V,230");
    assert!(code == 0 && said.contains("clearance for 230 V, at least 1.5 mm: 3.000 mm on F.Cu, J1 pad 1 (L) and U1 pad 1 (+5V)"), "{code} {said}");
    assert_eq!(say(board(4., ""), "L,*,230").0, 0);
    let (code, said) = say(board(3., ""), "L,+5V,230");
    assert!(code == 3 && said.contains("[FAIL]        L to +5V creepage for 230 V, at least 2.5 mm: 2.000 mm on F.Cu") && said.contains("[PASS]        L to +5V clearance"), "{code} {said}");
    assert_eq!(say(board(3., ""), "L,+5V,48").0, 0);
    // A slot in the way makes the surface longer, by how much is not known. It does not help the clearance.
    let slot = "(gr_line (start 1.5 -3) (end 1.5 3) (layer \"Edge.Cuts\"))\n";
    let (code, said) = say(board(3., slot), "L,+5V,230");
    assert!(code == 5 && said.contains("a slot, an edge or a hole lies in it"), "{code} {said}");
    assert_eq!(say(board(2., slot), "L,+5V,230").0, 3);
    // The track is nearer than the pad, and so is the filled zone of a net that the pair does not name.
    let (code, said) = say(board(20., "(segment (start 20 0) (end 2.6 0) (width 0.2) (layer \"F.Cu\") (net \"+5V\"))\n"), "L,+5V,230");
    assert!(code == 3 && said.contains("2.000 mm on F.Cu, J1 pad 1 (L) and a track"), "{code} {said}");
    let zone = "(zone (net 0) (net_name \"GND\") (layer \"F.Cu\") (filled_polygon (layer \"F.Cu\") (pts (xy 1 -5) (xy 9 -5) (xy 9 5) (xy 1 5))))\n";
    let (code, said) = say(board(20., zone), "L,*,230");
    assert!(code == 3 && said.contains("0.500 mm on F.Cu, J1 pad 1 (L) and a zone (GND)"), "{code} {said}");
    assert_eq!(say(board(20., zone), "L,+5V,230").0, 0);
    // In a file of KiCad 5 the zone has a line of 0.3 mm around it: half of it brings the copper to 0.35 mm.
    let old = zone.replace("(filled_polygon", "(min_thickness 0.3) (filled_polygon");
    assert!(say(board(20., &old), "L,*,230").1.contains("0.350 mm on F.Cu"));
    assert!(say(board(20., &old.replace("(min_thickness 0.3)", "(min_thickness 0.3) (filled_areas_thickness no)")), "L,*,230").1.contains("0.500 mm on F.Cu"));
    // A round board around both pads is no slot between them, and a round hole between them is one.
    let round = |r: f64| format!("(gr_circle (center 1.5 0) (end {} 0) (layer \"Edge.Cuts\"))\n", 1.5 + r);
    assert_eq!(say(board(3., &round(8.)), "L,+5V,230").0, 3);
    assert_eq!(say(board(3., &round(0.6)), "L,+5V,230").0, 5);
    // A track without a width is not taken as one of 0.
    assert_eq!(say(board(20., "(segment (start 20 0) (end 10 0) (layer \"F.Cu\") (net \"+5V\"))\n"), "L,+5V,230").0, 5);
    // A zone that is not filled, a drawing in copper, and a voltage beyond the rules are not checked.
    let (code, said) = say(board(20., "(zone (net 0) (net_name \"+5V\") (layer \"F.Cu\") (polygon (pts (xy 1 -5) (xy 9 -5) (xy 9 5))))\n"), "L,+5V,230");
    assert!(code == 5 && said.contains("A zone on +5V has no filled copper in the file."), "{code} {said}");
    assert_eq!(say(board(20., "(gr_line (start 1 0) (end 2 0) (layer \"F.Cu\"))\n"), "L,+5V,230").0, 5);
    assert!(say(board(20., ""), "L,+5V,400").1.contains("rules.csv ends below 400 V."));
    assert_eq!(say(board(20., ""), "L,+12V,230").0, 2);
    std::fs::remove_dir_all(&dir).ok();
}

/// By hand. The pads end at 0.5 and 2.5 mm, and a slot of 1 by 8 mm lies between them. From 1 mm on it counts, and what counts
/// of it is the line x = 1.5 from -3.5 to 3.5: from the corner of a pad at 0.5, 0.5 to its end is hypot(1, 3) = 3.162 mm, and
/// there and back 6.325 mm. Around the slot as it is cut: 2 hypot(0.5, 3.5) + 1 = 8.071 mm. Through a hole of 1 mm whose rim is
/// 0.5 mm from each pad to the other side of a board of 1.6 mm: 2.6 mm, less 0.001 mm for a hole that is worked out with straight sides.
#[test]
fn row_23_creepage_around_a_slot_and_to_the_other_side() {
    let dir = std::env::temp_dir().join(format!("voltage-spacing-slot-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |board: String, creepage: f64, groove: &[&str]| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("pairs.csv"), "Net A,Net B,Volts\nL,+5V,230\n").unwrap();
        std::fs::write(dir.join("rules.csv"), format!("Up to V,Clearance mm,Creepage mm\n250,1.5,{creepage}\n")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["spacing", "b.kicad_pcb", "pairs.csv", "rules.csv"]).args(groove).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let slot = "(gr_rect (start 1 -4) (end 2 4) (layer \"Edge.Cuts\"))\n";
    let one = ["--groove", "1"];
    let (code, said) = say(board(3., slot), 6., &one);
    assert!(code == 0 && said.contains("at least 6.325 mm around a slot, 2.000 mm on F.Cu"), "{code} {said}");
    // Between the two lengths nobody knows, and above both it is too short.
    assert_eq!(say(board(3., slot), 7., &one).0, 5);
    let (code, said) = say(board(3., slot), 9., &one);
    assert!(code == 3 && said.contains("8.071 mm around a slot"), "{code} {said}");
    // A slot that is too narrow for the standard counts for nothing, and neither does one without --groove.
    let (code, said) = say(board(3., slot), 6., &["--groove", "1.2"]);
    assert!(code == 5 && said.contains("The way around counts for 2.000 mm at least"), "{code} {said}");
    let (code, said) = say(board(3., slot), 6., &[]);
    assert!(code == 5 && said.contains("Give --groove"), "{code} {said}");
    // A slot that is open to the edge of the board is no plain slot.
    assert_eq!(say(board(3., &slot.replace("(end 2 4)", "(end 2 12)")), 6., &one).0, 5);
    assert_eq!(say(board(3., slot), 6., &["--groove", "0"]).0, 2);
    // The other side, through a hole without plating.
    let foot = |more: &str| format!("{more}(footprint \"X:H\" (layer \"F.Cu\") (at 1.5 0) (property \"Reference\" \"H1\") (property \"Value\" \"x\")\n (pad \"\" np_thru_hole circle (at 0 0) (size 1 1) (drill 1) (layers \"*.Cu\" \"*.Mask\")))\n(footprint \"X:Y\" (layer \"B.Cu\") (at 3 0) (property \"Reference\" \"U2\") (property \"Value\" \"x\")\n (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"B.Cu\") (net \"+5V\")))\n");
    let thick = foot("(general (thickness 1.6))\n");
    assert_eq!(say(board(20., &thick), 2.5, &one).0, 0);
    let (code, said) = say(board(20., &thick), 2.7, &one);
    assert!(code == 5 && said.contains("to the other side the way may be as short as 2.599 mm"), "{code} {said}");
    let (code, said) = say(board(20., &foot("")), 2.5, &one);
    assert!(code == 5 && said.contains("the file does not say how thick the board is"), "{code} {said}");
    // +5V on the back only: the way through the hole is the shortest there is.
    let back = |more: &str| board(20., more).replacen("(layers \"F.Cu\" \"F.Mask\") (net \"+5V\")", "(layers \"F.Cu\" \"F.Mask\") (net \"N\")", 1);
    let (code, said) = say(back(&thick), 2.5, &one);
    assert!(code == 0 && said.contains("on opposite sides, and far enough"), "{code} {said}");
    assert_eq!(say(back(&thick), 2.7, &one).0, 5);
    // Without an outline, or with a curve in it, nobody knows how near the edge is.
    let outline = "(gr_rect (start -10 -10) (end 30 10) (layer \"Edge.Cuts\"))";
    for other in ["", "(gr_curve (pts (xy 0 1) (xy 1 1) (xy 2 1) (xy 3 1)) (layer \"Edge.Cuts\"))"] {
        let (code, said) = say(board(20., &thick).replace(outline, other), 2.5, &one);
        assert!(code == 5 && said.contains("The outline of the board is not in the file or not understood"), "{code} {said}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
