//! Mounting holes in `voltage measure --between` and `voltage place`, on a made-up board. By hand: H1 at 4, 4 and H2 at 62, 44 are
//! hypot(58, 40) = 70.456 mm apart, and their walls 3.2 mm less, 67.256. J1 at 30, 10 is turned by 90 degrees, so its two holes at
//! -2.89 and 2.89 are at 30, 12.89 and 30, 7.11: 5.780 mm. H3 has a plated hole of 3.2 mm with vias of 0.5 mm around it, and all
//! of them have the pad number 1.

use std::process::Command;

const BOARD: &str = r#"(kicad_pcb (version 20240108)
 (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
 (net 0 "") (net 1 "GND")
 (footprint "MountingHole:MountingHole_3.2mm_M3" (layer "F.Cu") (at 4 4) (attr exclude_from_pos_files) (property "Reference" "H1") (property "Value" "M3")
  (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask")))
 (footprint "MountingHole:MountingHole_3.2mm_M3" (layer "F.Cu") (at 62 44) (attr exclude_from_pos_files) (property "Reference" "H2") (property "Value" "M3")
  (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask")))
 (footprint "MountingHole:MountingHole_3.2mm_M3_Pad_Via" (layer "F.Cu") (at 62 4) (attr exclude_from_pos_files) (property "Reference" "H3") (property "Value" "M3")
  (pad "1" thru_hole circle (at -2.4 0) (size 0.8 0.8) (drill 0.5) (layers "*.Cu") (net 1 "GND"))
  (pad "1" thru_hole circle (at 0 0) (size 6.4 6.4) (drill 3.2) (layers "*.Cu") (net 1 "GND"))
  (pad "1" thru_hole circle (at 2.4 0) (size 0.8 0.8) (drill 0.5) (layers "*.Cu") (net 1 "GND")))
 (footprint "Conn:USB_C" (layer "F.Cu") (at 30 10 90) (attr smd) (property "Reference" "J1") (property "Value" "USB")
  (pad "A1" smd rect (at 0 1 90) (size 0.3 1) (layers "F.Cu") (net 1 "GND"))
  (pad "" np_thru_hole circle (at -2.89 0) (size 0.65 0.65) (drill 0.65) (layers "*.Cu" "*.Mask"))
  (pad "" np_thru_hole circle (at 2.89 0) (size 0.65 0.65) (drill 0.65) (layers "*.Cu" "*.Mask")))
 (footprint "R:R_0402" (layer "F.Cu") (at 20 20) (attr smd) (property "Reference" "R1") (property "Value" "1k")
  (pad "1" smd rect (at 0 0) (size 0.6 0.5) (layers "F.Cu")))
 (gr_rect (start 0 0) (end 66 48) (layer "Edge.Cuts"))
)
"#;

fn say(name: &str, args: &[&str]) -> (i32, String) {
    say_of(BOARD, name, args)
}

fn say_of(board: &str, name: &str, args: &[&str]) -> (i32, String) {
    let dir = std::env::temp_dir().join(format!("voltage-fric-holes-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&dir).output().expect("run voltage");
    let file = std::fs::read_to_string(dir.join("pos.csv")).unwrap_or_default();
    std::fs::remove_dir_all(&dir).ok();
    (o.status.code().expect("exit code"), format!("{}{}{file}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

#[test]
fn two_mounting_holes_give_the_distance_between_their_centers() {
    let (code, said) = say("two", &["measure", "b.kicad_pcb", "--between", "H1", "H2", "--between", "J1.hole1", "J1.hole2", "--between", "H1", "R1.1"]);
    assert_eq!(code, 0, "{said}");
    for held in ["H1 to H2: 70.456 mm between the centers of the holes (58.000 mm across, 40.000 mm up or down)", "H1 to H2: 67.256 mm from edge to edge", "H1: a hole of 3.200 mm, unplated, at 4.000,4.000", "J1.hole1 to J1.hole2: 5.780 mm", "H1 to R1.1: 22.627 mm between the centers ("] {
        assert!(said.contains(held), "{held}: {said}");
    }
    // The plated one: from 62, 4 to 62, 44, and not from one of its vias.
    let (code, said) = say("plated", &["measure", "b.kicad_pcb", "--between", "H3", "H2"]);
    assert!(code == 0 && said.contains("H3 to H2: 40.000 mm between the centers of the holes") && said.contains("H3: a hole of 3.200 mm, plated"), "{code} {said}");
}

/// A name that could be more than one hole, or none, is never measured.
#[test]
fn a_hole_that_is_not_the_only_one_is_not_guessed() {
    for (name, held) in [("H1.1", "H1 has no pad 1. Write H1 for its hole"), ("J1", "J1 has 2 holes without a pad number: write J1.hole1 at 30.000,12.890 or J1.hole2 at 30.000,7.110"), ("R1", "R1 has no hole without a pad number"), ("H3.1", "Write H3 for its hole"), ("H9", "H9 is not on the board"), ("J1.hole3", "J1 has no pad hole3")] {
        let (code, said) = say("none", &["measure", "b.kicad_pcb", "--between", name, "H2"]);
        assert!(code == 5 && said.contains(held) && !said.contains("mm between the"), "{name}: {code} {said}");
    }
}

#[test]
fn the_placement_lists_the_mounting_holes_and_keeps_them_out_of_the_file() {
    let (code, said) = say("place", &["place", "b.kicad_pcb", "--to", "pos.csv"]);
    assert!(code == 0 && said.contains("2 parts written"), "{code} {said}");
    for held in ["Mounting hole H1, not in the file: 3.200 mm, unplated, at 4.000, -4.000.", "Mounting hole H2, not in the file: 3.200 mm, unplated, at 62.000, -44.000.", "Mounting hole H3, not in the file: 3.200 mm, plated, at 62.000, -4.000."] {
        assert!(said.contains(held), "{held}: {said}");
    }
    // The alignment pins of a connector are no mounting holes, and no hole is a row of the file.
    assert!(!said.contains("Mounting hole J1") && !said.contains("\nH1,"), "{said}");
}

/// H2 is not excluded from position files on this board, so it is a row of the file, and the text says so.
#[test]
fn a_mounting_hole_that_is_written_into_the_file_is_not_said_to_be_missing() {
    let board = BOARD.replace("(at 62 44) (attr exclude_from_pos_files)", "(at 62 44)");
    let (code, said) = say_of(&board, "row", &["place", "b.kicad_pcb", "--to", "pos.csv"]);
    assert!(code == 0 && said.contains("3 parts written") && said.contains("\nH2,M3,"), "{code} {said}");
    assert!(said.contains("Mounting hole H2, a row of the file: 3.200 mm, unplated, at 62.000, -44.000.") && !said.contains("H2, not in the file"), "{said}");
    assert!(said.contains("Mounting hole H1, not in the file: ") && said.contains("Mounting hole H3, not in the file: "), "{said}");
    let (_, said) = say_of(&board, "row-json", &["place", "b.kicad_pcb", "--to", "pos.csv", "--json"]);
    assert!(said.matches("\"in_the_file\": true").count() == 1 && said.matches("\"in_the_file\": false").count() == 2, "{said}");
    // Left out for another reason, it is not in the file again.
    let (_, said) = say_of(&board, "row-smd", &["place", "b.kicad_pcb", "--to", "pos.csv", "--smd-only"]);
    assert!(said.contains("Mounting hole H2, not in the file: ") && !said.contains("\nH2,"), "{said}");
}
