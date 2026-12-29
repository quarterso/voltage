//! Through the real program, on a made-up board. Worked by hand and with python3: R1 at 10, 10 turned by 90 has its
//! pad 1 (at -0.5, 0) at 10, 10.5; U1.3 is at 20, 11; the distance is hypot(10, 0.5) = 10.012 mm. The net SDA has 5 mm of
//! straight track and a quarter circle of radius 3 (3 pi / 2 = 4.712 mm): 9.712 mm. The outline is 50 by 30 mm.

use std::process::Command;

const BOARD: &str = r#"(kicad_pcb (version 20240108)
 (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
 (net 0 "") (net 1 "/SDA")
 (footprint "R:R_0402" (layer "F.Cu") (at 10 10 90) (property "Reference" "R1") (property "Value" "1k")
  (pad "1" smd rect (at -0.5 0 90) (size 0.6 0.5) (layers "F.Cu") (net 1 "/SDA"))
  (pad "2" smd rect (at 0.5 0 90) (size 0.6 0.5) (layers "F.Cu")))
 (footprint "S:SOIC" (layer "F.Cu") (at 20 10) (property "Reference" "U1") (property "Value" "x")
  (pad "3" smd rect (at 0 1) (size 0.6 0.5) (layers "F.Cu") (net 1 "/SDA")))
 (segment (start 10 10.5) (end 15 10.5) (width 0.2) (layer "F.Cu") (net 1))
 (arc (start 15 10.5) (mid 17.12132 11.37868) (end 18 13.5) (width 0.2) (layer "F.Cu") (net 1))
 (via (at 18 13.5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1))
 (gr_rect (start 0 0) (end 50 30) (layer "Edge.Cuts"))
)
"#;

#[test]
fn row_74_distances_net_lengths_and_statistics() {
    let dir = std::env::temp_dir().join(format!("voltage-measure-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.kicad_pcb"), BOARD).unwrap();
    let say = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(&["measure", "b.kicad_pcb", "--between", "R1.1", "U1.3", "--net", "SDA"]);
    assert_eq!(code, 0, "{said}");
    for held in ["2 footprints (2 top, 0 bottom), 3 pads", "1 vias, 2 track pieces", "2 copper layers", "50.000 mm wide, 30.000 mm high", "R1.1 to U1.3: 10.012 mm", "Net /SDA: 2 pads, 9.712 mm of track", "1 vias."] {
        assert!(said.contains(held), "{held}: {said}");
    }
    let (code, said) = say(&["measure", "b.kicad_pcb", "--between", "R1.1", "U9.1", "--net", "SCL"]);
    assert!(code == 5 && said.contains("0 footprints have the reference U9") && said.contains("there is no net SCL"), "{code} {said}");
    std::fs::remove_dir_all(&dir).ok();
}

/// By hand. The pads of R1 stand upright: 0.5 wide and 0.6 high, pad 1 at 10, 10.5 from y = 10.2 to 10.8, pad 2 at 10, 9.5 up to
/// 9.8, so 0.4 mm are between them. From 10, 13 to the edge of pad 1: 13 - 10.8 = 2.2 mm. The way of SDA ends in the hole of the
/// via and not in the pad of U1, so it is no way from pad to pad; with a track on from there of hypot(2, 2.5) = 3.202 mm it is
/// 9.712 + 3.202 = 12.914 mm.
#[test]
fn row_74_edge_to_edge_a_place_the_holes_and_the_way() {
    let dir = std::env::temp_dir().join(format!("voltage-measure-edge-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |board: &str, args: &[&str]| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["measure", "b.kicad_pcb"]).args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(BOARD, &["--between", "R1.1", "R1.2", "--between", "10,13", "R1.1", "--net", "SDA"]);
    assert_eq!(code, 0, "{said}");
    for held in ["R1.1 to R1.2: 0.400 mm from edge to edge", "10,13 to R1.1: 2.200 mm from edge to edge", "Holes, 0.300 mm: 1 plated, 0 unplated.", "2 with neither attribute"] {
        assert!(said.contains(held), "{held}: {said}");
    }
    assert!(!said.contains("from the middle of one pad"), "{said}");
    let on = BOARD.replace(" (via (at", " (segment (start 18 13.5) (end 20 11) (width 0.2) (layer \"F.Cu\") (net 1))\n (via (at");
    let (code, said) = say(&on, &["--net", "SDA"]);
    assert!(code == 0 && said.contains("Net /SDA: 12.914 mm from the middle of one pad"), "{code} {said}");
    assert_eq!(say(BOARD, &["--between", "10;13", "R1.1"]).0, 5);
    std::fs::remove_dir_all(&dir).ok();
}
