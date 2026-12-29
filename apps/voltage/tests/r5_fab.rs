//! Through the real program, on a made-up board. By hand: a track of 0.2 mm at y = 1, one of 0.15 mm of another net at
//! y = 1.4: 0.4 - 0.1 - 0.075 = 0.225 mm between them, and 1 - 0.1 = 0.9 mm to the edge. The via is 0.6 with a hole of 0.3: a ring
//! of 0.15, and 1.6 mm through 0.3 mm is 5.33. Holes at 10, 8 (0.3) and 11, 8 (0.5) are 1 - 0.15 - 0.25 = 0.6 apart. The
//! courtyards end at x = 6 and begin at x = 6.4.

use std::process::Command;

fn board(more: &str) -> String {
    let part = |r: &str, x: f64| format!("(footprint \"X:R\" (layer \"F.Cu\") (at {x} 5) (property \"Reference\" \"{r}\") (attr smd)\n (fp_rect (start -1 -0.5) (end 1 0.5) (stroke (width 0.05) (type default)) (fill none) (layer \"F.CrtYd\"))\n (pad \"1\" smd rect (at -0.5 0) (size 0.5 0.5) (layers \"F.Cu\") (net \"A\"))\n (pad \"2\" smd rect (at 0.5 0) (size 0.5 0.5) (layers \"F.Cu\") (net \"B\")))\n");
    format!("(kicad_pcb (version 20240108)\n(general (thickness 1.6))\n(layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user))\n{}{}\
(footprint \"Fiducial:Fiducial_1mm\" (layer \"F.Cu\") (at 15 2) (property \"Reference\" \"FID1\") (attr smd)\n (fp_circle (center 0 0) (end 1 0) (stroke (width 0.05) (type default)) (fill none) (layer \"F.CrtYd\"))\n (pad \"1\" smd circle (at 0 0) (size 1 1) (layers \"F.Cu\")))\n\
(footprint \"TestPoint:TP\" (layer \"F.Cu\") (at 15 7) (property \"Reference\" \"TP1\")\n (fp_circle (center 0 0) (end 1 0) (stroke (width 0.05) (type default)) (fill none) (layer \"F.CrtYd\"))\n (pad \"1\" smd circle (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"A\")))\n\
(gr_rect (start 0 0) (end 20 10) (stroke (width 0.05) (type default)) (fill none) (layer \"Edge.Cuts\"))\n\
(segment (start 2 1) (end 9 1) (width 0.2) (layer \"F.Cu\") (net \"A\"))\n(segment (start 2 1.4) (end 9 1.4) (width 0.15) (layer \"F.Cu\") (net \"B\"))\n\
(via (at 10 8) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"A\"))\n(via (at 11 8) (size 0.9) (drill 0.5) (layers \"F.Cu\" \"B.Cu\") (net \"A\"))\n{more})\n", part("R1", 5.), part("R2", 7.4))
}

const HOUSE: &str = "Rule,Value,From\nTrack width,0.15,Capability page\nClearance,0.2,Capability page\nAnnular ring,0.15,Capability page\nDrill,0.3,Capability page\nHole to hole,0.5,Capability page\nCopper to edge,0.3,Capability page\nAspect ratio,8,Capability page\nCopper layers,4,Capability page\nPart spacing,0.4,Assembly guide\nFiducials,1,Assembly guide\nTest point coverage,50,Test plan\n";

#[test]
fn row_95_a_board_against_the_limits_of_its_houses() {
    let dir = std::env::temp_dir().join(format!("voltage-fab-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |board: &str, house: &str| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("h.csv"), house).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["fab", "b.kicad_pcb", "h.csv"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let good = board("");
    let (code, said) = say(&good, HOUSE);
    assert!(code == 0 && said.contains("All 11 checks passed"), "{code} {said}");
    for is in ["track width is 0.15 mm", "annular ring is 0.15 mm, a via at 10.00, 8.00", "hole to hole is 0.6 mm", "aspect ratio is 5.333", "copper layers is 2", "part spacing is 0.4 mm, R1 and R2", "test point coverage is 50 %, 1 of 2 nets", "clearance: Capability page"] {
        assert!(said.contains(is), "{is}: {said}");
    }
    // A long pad, turned, with its hole 0.6 mm from its middle along it: 1.5 - 0.6 - 0.5 = 0.4 mm at the end and 0.3 mm beside it.
    let pin = |by: &str| board(&format!("(footprint \"X:P\" (layer \"F.Cu\") (at 2.5 8 90) (property \"Reference\" \"J1\") (attr through_hole)\n (fp_rect (start -1.2 -1) (end 2.4 1) (stroke (width 0.05) (type default)) (fill none) (layer \"F.CrtYd\"))\n (pad \"1\" thru_hole oval (at 0 0 90) (size 3 1.6) (drill 1 (offset {by} 0)) (layers \"*.Cu\") (net \"A\")))\n"));
    let (code, said) = say(&pin("0.6"), HOUSE);
    assert!(code == 0 && said.contains("annular ring is 0.15 mm, a via"), "{code} {said}");
    let (code, said) = say(&pin("0.9"), HOUSE);
    assert!(code == 3 && said.contains("annular ring is 0.1 mm, J1 pad 1"), "{code} {said}");
    // Each limit a little over what the board has.
    for (from, to, is) in [
        ("Track width,0.15", "Track width,0.16", "track width is 0.15 mm"),
        ("Clearance,0.2", "Clearance,0.23", "clearance is 0.225 mm"),
        ("Annular ring,0.15", "Annular ring,0.16", "annular ring is 0.15 mm"),
        ("Drill,0.3", "Drill,0.35", "drill is 0.3 mm, at 10.00, 8.00"),
        ("Hole to hole,0.5", "Hole to hole,0.65", "hole to hole is 0.6 mm"),
        ("Copper to edge,0.3", "Copper to edge,0.95", "copper to edge is 0.9 mm"),
        ("Aspect ratio,8", "Aspect ratio,5", "aspect ratio is 5.333"),
        ("Copper layers,4", "Copper layers,1", "copper layers is 2"),
        ("Part spacing,0.4", "Part spacing,0.5", "part spacing is 0.4 mm"),
        ("Fiducials,1", "Fiducials,3", "fiducials is 1, on the top"),
        ("coverage,50", "coverage,80", "test point coverage is 50 %"),
    ] {
        assert!(HOUSE.contains(from));
        let (code, said) = say(&good, &HOUSE.replace(from, to));
        assert!(code == 3 && said.contains("1 of 11 checks failed") && said.contains(is), "{to}: {code} {said}");
    }
    // A track 3 mm beside the board is 3 mm from its edge, and that was a pass.
    let (code, said) = say(&board("(segment (start 23 2) (end 23 8) (width 0.2) (layer \"F.Cu\") (net \"A\"))\n"), HOUSE);
    assert!(code == 3 && said.contains("copper to edge is 0 mm") && said.contains("outside the board"), "{code} {said}");
    // Without a number, or without where it is from, nothing is passed.
    let (code, said) = say(&good, &HOUSE.replace("Drill,0.3,Capability page\n", ""));
    assert!(code == 5 && said.contains("has no number for it"), "{code} {said}");
    assert_eq!(say(&good, &HOUSE.replace("Drill,0.3,Capability page", "Drill,0.3,")).0, 5);
    // Only an outline: there is no copper that could be too near, and that is no pass.
    let outline = "(kicad_pcb (version 20240108)\n(general (thickness 1.6))\n(layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user))\n(gr_rect (start 0 0) (end 20 10) (stroke (width 0.05) (type default)) (fill none) (layer \"Edge.Cuts\"))\n)\n";
    let (code, said) = say(outline, HOUSE);
    assert!(code == 5 && said.matches("the board has no copper").count() == 2 && !said.contains("every two nets") && !said.contains("all copper, or more"), "{code} {said}");
    // One hole has no other one to be too near to. Two that are 10 mm apart have, and pass.
    let hole = |x: f64| format!("(via (at {x} 5) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"A\"))\n(gr_rect");
    let (code, said) = say(&outline.replace("(gr_rect", &hole(5.)), HOUSE);
    assert!(code == 5 && said.contains("the board has only one hole") && !said.contains("every two holes"), "{code} {said}");
    let (_, said) = say(&outline.replace("(gr_rect", &hole(5.)).replace("(gr_rect", &hole(15.)), HOUSE);
    assert!(said.contains("hole to hole is 5 mm, every two holes, or more"), "{said}");
    // With a zone that is not filled there is copper, and nobody knows where.
    let zone = outline.replace("(gr_rect", "(zone (net \"A\") (layer \"B.Cu\") (polygon (pts (xy 1 1) (xy 2 1) (xy 2 2))))\n(gr_rect");
    let (code, said) = say(&zone, HOUSE);
    assert!(code == 5 && said.contains("a zone has no filled copper in the file") && !said.contains("the board has no copper"), "{code} {said}");
    // A zone that is not filled, and a part without a courtyard, leave their rules open.
    let (code, said) = say(&board("(zone (net \"A\") (layer \"B.Cu\") (polygon (pts (xy 1 1) (xy 2 1) (xy 2 2))))\n"), HOUSE);
    assert!(code == 5 && said.contains("a zone has no filled copper in the file"), "{code} {said}");
    let (code, said) = say(&good.replace("(layer \"F.CrtYd\")", "(layer \"F.Fab\")"), HOUSE);
    assert!(code == 5 && said.contains("R1 has no courtyard"), "{code} {said}");
    std::fs::remove_dir_all(&dir).ok();
}
