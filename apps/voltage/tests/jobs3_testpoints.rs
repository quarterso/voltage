//! Rows 144 and 82, through the real program, on a made-up board. By hand: the connected nets are A, B and C (D has one
//! pad). TP1 is on A and TP2 on B, so 2 of 3 = 66.7 %. TP1 and TP2 are 2 mm apart. TP2 at 2, 0 is 0.5 mm from the edge of
//! the 1 by 1 pad of U1.3 at 3, 0.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-testpoints-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("b.kicad_pcb"), BOARD).unwrap();
        Dir(d)
    }
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

const BOARD: &str = r#"(kicad_pcb (version 20240108)
 (footprint "TestPoint:TestPoint_Pad_D1.0mm" (layer "F.Cu") (at 0 0) (property "Reference" "TP1") (property "Value" "A")
  (pad "1" smd circle (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "A")))
 (footprint "TestPoint:TestPoint_Pad_D1.0mm" (layer "F.Cu") (at 2 0) (property "Reference" "TP2") (property "Value" "B")
  (pad "1" smd circle (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "B")))
 (footprint "S:SOIC" (layer "F.Cu") (at 0 0) (property "Reference" "U1") (property "Value" "x")
  (pad "1" smd rect (at 10 0) (size 1 1) (layers "F.Cu") (net 1 "A"))
  (pad "2" smd rect (at 12 0) (size 1 1) (layers "F.Cu") (net 2 "B"))
  (pad "3" smd rect (at 3 0) (size 1 1) (layers "F.Cu") (net 3 "C"))
  (pad "4" smd rect (at 16 0) (size 1 1) (layers "F.Cu") (net 4 "D")))
 (footprint "R:R_0402" (layer "F.Cu") (at 20 0) (property "Reference" "R1") (property "Value" "1k")
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 3 "C")))
)
"#;

#[test]
fn row_144_test_point_coverage() {
    let d = Dir::new("row144");
    let (code, said) = d.say(&["testpoints", "b.kicad_pcb"]);
    assert!(code == 3 && said.contains("2 of 3 nets, 66.7 %") && said.contains("Nets without a test point: C."), "{code} {said}");
    assert_eq!(d.say(&["testpoints", "b.kicad_pcb", "--coverage", "66"]).0, 0);
    assert_eq!(d.say(&["testpoints", "b.kicad_pcb", "--coverage", "101"]).0, 2);
}

#[test]
fn row_82_probe_access_against_the_limits_of_the_fixture() {
    let d = Dir::new("row82");
    let run = |more: &[&str]| {
        let mut args = vec!["testpoints", "b.kicad_pcb", "--coverage", "60"];
        args.extend(more);
        d.say(&args)
    };
    let (code, said) = run(&["--probe", "top", "--min-apart", "1.9", "--min-clear", "0.4"]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = run(&["--min-apart", "2.54"]);
    assert!(code == 3 && said.contains("TP1 and TP2 2.000 mm"), "{code} {said}");
    let (code, said) = run(&["--min-clear", "0.6"]);
    assert!(code == 3 && said.contains("TP2 is 0.500 mm from U1 pad 3"), "{code} {said}");
    let (code, said) = run(&["--probe", "bottom"]);
    assert!(code == 3 && said.contains("not on the bottom: TP1 TP2"), "{code} {said}");
    assert_eq!(run(&["--min-apart", "0"]).0, 2);
}

#[test]
fn row_82_two_test_points_with_one_reference_are_still_two() {
    let d = Dir::new("row82-ref");
    std::fs::write(d.0.join("b.kicad_pcb"), BOARD.replace("\"TP1\"", "\"REF**\"").replace("\"TP2\"", "\"REF**\"")).unwrap();
    let (code, said) = d.say(&["testpoints", "b.kicad_pcb", "--coverage", "60", "--min-apart", "2.54"]);
    assert!(code == 3 && said.contains("REF** and REF** 2.000 mm"), "{code} {said}");
}

/// A custom pad with a circle of copper that is not understood: far off it changes nothing, near a test point it does.
#[test]
fn row_82_only_a_near_custom_pad_leaves_the_clearance_open() {
    let d = Dir::new("row82-custom");
    let with = |x: u32| BOARD.replace("(pad \"4\" smd rect (at 16 0) (size 1 1)", &format!("(pad \"4\" smd custom (at {x} 0) (size 1 1) (options (anchor circle)) (primitives (gr_circle (center 0 0) (end 1 0) (width 0.1)))"));
    let run = |x: u32| {
        std::fs::write(d.0.join("b.kicad_pcb"), with(x)).unwrap();
        d.say(&["testpoints", "b.kicad_pcb", "--coverage", "60", "--min-clear", "0.4"])
    };
    let (code, said) = run(16);
    assert_eq!(code, 0, "{said}");
    let (code, said) = run(1);
    assert!(code != 0 && said.contains("U1 pad 4"), "{code} {said}");
}

/// TP1 and TP2 are round pads of 1 mm at 0, 0 and 2, 0. On a board from -3, -3 to 25, 3 both are 3 mm from an edge.
#[test]
fn row_82_the_metal_is_bare_wide_enough_and_away_from_the_edge() {
    let d = Dir::new("row82-metal");
    let run = |board: String, more: &[&str]| {
        std::fs::write(d.0.join("b.kicad_pcb"), board).unwrap();
        let mut args = vec!["testpoints", "b.kicad_pcb", "--coverage", "60", "--probe", "top"];
        args.extend(more);
        d.say(&args)
    };
    let open = BOARD.replace("smd circle (at 0 0) (size 1 1) (layers \"F.Cu\")", "smd circle (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\")");
    let (code, said) = run(open.clone(), &["--min-size", "1"]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = run(open.clone(), &["--min-size", "1.1"]);
    assert!(code == 3 && said.contains("TP1 is 1.000 mm wide"), "{code} {said}");
    let (code, said) = run(BOARD.into(), &["--min-size", "1"]);
    assert!(code == 3 && said.contains("TP2 is covered by the solder mask"), "{code} {said}");
    let (code, said) = run(open.clone(), &["--min-edge", "3"]);
    assert!(code == 5 && said.contains("not closed"), "{code} {said}");
    let framed = |a: &str, b: &str| open.replacen("(kicad_pcb (version 20240108)", &format!("(kicad_pcb (version 20240108) (gr_rect (start {a}) (end {b}) (layer \"Edge.Cuts\"))"), 1);
    assert_eq!(run(framed("-3 -3", "25 3"), &["--min-edge", "3"]).0, 0);
    let (code, said) = run(framed("-3 -3", "25 3"), &["--min-edge", "3.1"]);
    assert!(code == 3 && said.contains("TP1 is 3.000 mm from it"), "{code} {said}");
    let (code, said) = run(framed("1 -3", "25 3"), &["--min-edge", "0.5"]);
    assert!(code == 3 && said.contains("TP1 is outside the board"), "{code} {said}");
}

/// TP1 at 0, 0 and TP2 at 2, 0 on top. By hand: C1 at 0, 5 has a courtyard of 4 by 4 mm, whose near side is 3 mm from TP1 and hypot(0, 3) = 3 mm
/// from TP2 too, for it goes from -2 to 2. C2 stands on the bottom right under TP1, and is no obstacle from the top.
#[test]
fn row_82_the_bodies_of_components_and_their_height_leave_room_for_the_probes() {
    let d = Dir::new("row82-body");
    let part = |name: &str, side: &str, at: &str| format!(" (footprint \"X:Y\" (layer \"{side}.Cu\") (at {at}) (property \"Reference\" \"{name}\") (property \"Value\" \"x\")\n  (fp_rect (start -2 -2) (end 2 2) (layer \"{side}.CrtYd\"))\n  (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"{side}.Cu\") (net 3 \"C\")))\n");
    let points = BOARD.split_once(" (footprint \"S:SOIC\"").unwrap().0;
    let bare = |more: &str| format!("{points} (footprint \"X:Z\" (layer \"F.Cu\") (at 30 30) (property \"Reference\" \"J1\") (property \"Value\" \"x\")\n  (fp_rect (start -3 -3) (end 3 3) (layer \"F.CrtYd\"))\n  (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net 1 \"A\"))\n  (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (net 2 \"B\")))\n{more})\n");
    let whole = bare(&(part("C1", "F", "0 5") + &part("C2", "B", "0 0")));
    let run = |board: &str, heights: &str, more: &[&str]| {
        std::fs::write(d.0.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(d.0.join("h.csv"), format!("Reference,Height mm\n{heights}")).unwrap();
        let mut args = vec!["testpoints", "b.kicad_pcb", "--coverage", "60", "--probe", "top"];
        args.extend(more);
        d.say(&args)
    };
    let table = "C1,6\nJ1,2\n";
    let (code, said) = run(&whole, table, &["--min-body", "3"]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = run(&whole, table, &["--min-body", "3.1"]);
    assert!(code == 3 && said.contains("TP1 is 3.000 mm from C1; TP2 is 3.000 mm from C1") && !said.contains("C2"), "{code} {said}");
    // A test point under a body.
    let (code, said) = run(&bare(&part("C1", "F", "1 1")), table, &["--min-body", "0.5"]);
    assert!(code == 3 && said.contains("TP1 is 0.000 mm from C1"), "{code} {said}");
    // C1 is 6 mm high: too near for a high one, and near enough for one that is not.
    let tall = |high: &'static str| ["--heights", "h.csv", "--tall", high, "--min-tall", "5"];
    let (code, said) = run(&whole, table, &tall("5"));
    assert!(code == 3 && said.contains("test points at least 5 mm from components higher than 5 mm: TP1 is 3.000 mm from C1"), "{code} {said}");
    assert_eq!(run(&whole, table, &tall("6")).0, 0);
    // Without its height nobody knows; that of J1, which is far away, does not matter here.
    let (code, said) = run(&whole, "J1,2\n", &tall("5"));
    assert!(code == 5 && said.contains("No height in the table: C1."), "{code} {said}");
    assert_eq!(run(&whole, "C1,4\n", &tall("5")).0, 0);
    // The plate of the probes over everything on that side.
    let (code, said) = run(&whole, table, &["--heights", "h.csv", "--max-height", "5.5"]);
    assert!(code == 3 && said.contains("C1 is 6 mm high"), "{code} {said}");
    assert_eq!(run(&whole, table, &["--heights", "h.csv", "--max-height", "6"]).0, 0);
    let (code, said) = run(&whole, "C1,6\n", &["--heights", "h.csv", "--max-height", "6"]);
    assert!(code == 5 && said.contains("No height in the table: J1."), "{code} {said}");
    // A component without a courtyard has no known body.
    let (code, said) = run(&whole.replace("F.CrtYd", "F.Fab"), table, &["--min-body", "1"]);
    assert!(code == 5 && said.contains("No closed courtyard"), "{code} {said}");
    // Heights that nothing asks for, half a limit, and no side.
    assert_eq!(run(&whole, table, &["--heights", "h.csv"]).0, 2);
    assert_eq!(run(&whole, table, &["--heights", "h.csv", "--tall", "5"]).0, 2);
    assert_eq!(run(&whole, "C9,1\n", &["--heights", "h.csv", "--max-height", "6"]).0, 2);
    assert_eq!(d.say(&["testpoints", "b.kicad_pcb", "--min-body", "1"]).0, 2);
}
