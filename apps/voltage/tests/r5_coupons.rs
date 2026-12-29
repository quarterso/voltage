//! Through the real program. By hand: two foils of 0.035, a core of 1.51 and two masks of 0.01 are 1.6 mm. A microstrip on
//! 1.51 mm of FR-4 (4.5) is near 50 ohm when it is a little under twice as wide as the board is thick (Wheeler, w/h = 1.9 at
//! this constant): 2.8 mm is within 10 %, 1 mm is not.

use std::process::Command;

const BOARD: &str = r#"(kicad_pcb (version 20240108)
(general (thickness 1.6))
(layers (0 "F.Cu" signal) (31 "B.Cu" power) (44 "Edge.Cuts" user))
(setup (stackup
 (layer "F.SilkS" (type "Top Silk Screen"))
 (layer "F.Mask" (type "Top Solder Mask") (thickness 0.01))
 (layer "F.Cu" (type "copper") (thickness 0.035))
 (layer "dielectric 1" (type "core") (thickness 1.51) (material "FR4") (epsilon_r 4.5) (loss_tangent 0.02))
 (layer "B.Cu" (type "copper") (thickness 0.035))
 (layer "B.Mask" (type "Bottom Solder Mask") (thickness 0.01))
 (copper_finish "ENIG")))
(gr_rect (start 0 0) (end 20 10) (stroke (width 0.05) (type default)) (fill none) (layer "Edge.Cuts"))
(segment (start 2 3) (end 9 3) (width 2.8) (layer "F.Cu") (net "RF"))
(via (at 10 8) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net "A"))
(via (at 12 8) (size 0.9) (drill 0.5) (layers "F.Cu" "B.Cu") (net "A"))
)
"#;
const COUPONS: &str = "Coupon,Kind,Layer,Width,Ohms,Tolerance,Drill,Pad,Test\nZ1,impedance,F.Cu,2.8,50,10,,,Measure with a reflectometer\nH1,hole,,,,,0.3,0.6,\"Cut, polish and measure the copper in the hole\"\n";

#[test]
fn row_94_stackup_and_coupon_notes_for_the_fab_house() {
    let dir = std::env::temp_dir().join(format!("voltage-coupons-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |board: &str, coupons: &str, more: &[&str]| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("c.csv"), coupons).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["stackup", "b.kicad_pcb", "c.csv"]).args(more).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(BOARD, COUPONS, &["--to", "notes.html"]);
    assert!(code == 0 && said.contains("1.600 mm, and the board says 1.6 mm") && said.contains("dielectric 1: core, 1.51 mm, FR4, constant 4.5"), "{code} {said}");
    let page = std::fs::read_to_string(dir.join("notes.html")).unwrap();
    for on in ["Stackup, from the top", "Test coupons on the panel", "Measure with a reflectometer", "ENIG"] {
        assert!(page.contains(on), "{on}: {page}");
    }
    // A width that is not on the board; one that is there and is no 50 ohm; a hole that is not the smallest.
    let (code, said) = say(BOARD, &COUPONS.replace(",2.8,", ",2.7,"), &[]);
    assert!(code == 3 && said.contains("0 tracks of 2.7 mm"), "{code} {said}");
    let (code, said) = say(&BOARD.replace("(width 2.8)", "(width 1)"), &COUPONS.replace(",2.8,", ",1,"), &[]);
    assert!(code == 3 && said.contains("[FAIL]        Z1 a line of 1 mm gives its impedance"), "{code} {said}");
    let (code, said) = say(BOARD, &COUPONS.replace("0.3,0.6", "0.5,0.9"), &[]);
    assert!(code == 3 && said.contains("the board has 0.3 mm in a pad of 0.6 mm"), "{code} {said}");
    // Layers that do not add up, a layer without its constant, a board without a stackup, and no coupon for the holes.
    assert_eq!(say(&BOARD.replace("(thickness 1.51)", "(thickness 1.2)"), COUPONS, &[]).0, 3);
    let (code, said) = say(&BOARD.replace("(epsilon_r 4.5)", ""), COUPONS, &[]);
    assert!(code == 5 && said.contains("dielectric 1 has no dielectric constant"), "{code} {said}");
    assert_eq!(say(&BOARD.replace("(stackup", "(other"), COUPONS, &[]).0, 2);
    let (code, said) = say(BOARD, COUPONS.split_once("H1").unwrap().0, &[]);
    assert!(code == 5 && said.contains("no coupon shows how they are plated"), "{code} {said}");
    // The other side has to be a plane, or be named as one.
    let signal = BOARD.replace("\"B.Cu\" power", "\"B.Cu\" signal");
    assert_eq!(say(&signal, COUPONS, &[]).0, 5);
    assert_eq!(say(&signal, COUPONS, &["--planes", "B.Cu"]).0, 0);
    std::fs::remove_dir_all(&dir).ok();
}
