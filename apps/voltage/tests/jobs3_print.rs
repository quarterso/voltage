//! Through the real program. By hand: the outline is 40 by 30 mm, so the page is (40 + 20) = 70 mm wide (the ruler
//! needs 70 too) and (30 + 20 + 15) = 65 mm high, in a view of the same numbers, which is 1:1. The pad at 10, 10 of size
//! 2 by 1 has its left top corner at 9, 9.5, and the group moves it by 10, 10.

use std::process::Command;

const BOARD: &str = r#"(kicad_pcb (version 20240108)
 (footprint "R:R_0805" (layer "F.Cu") (at 10 10) (property "Reference" "R<1>") (property "Value" "1k")
  (pad "1" smd rect (at 0 0) (size 2 1) (layers "F.Cu")))
 (footprint "H:H" (layer "F.Cu") (at 20 20) (property "Reference" "H1") (property "Value" "M3")
  (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu")))
 (gr_rect (start 0 0) (end 40 30) (layer "Edge.Cuts"))
)
"#;

#[test]
fn row_96_the_board_at_its_true_size() {
    let dir = std::env::temp_dir().join(format!("voltage-print-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.kicad_pcb"), BOARD).unwrap();
    let say = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["print", "b.kicad_pcb"]).args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(&["--to", "b.svg"]);
    assert_eq!(code, 0, "{said}");
    let svg = std::fs::read_to_string(dir.join("b.svg")).unwrap();
    for held in ["width=\"70.0000mm\" height=\"65.0000mm\" viewBox=\"0 0 70.0000 65.0000\"", "translate(10.0000 10.0000)", "<rect x=\"9.0000\" y=\"9.5000\" width=\"2.0000\" height=\"1.0000\"", "R&lt;1&gt;", "width=\"3.2000\" height=\"3.2000\"", "M 10 55.0000 h 50"] {
        assert!(svg.contains(held), "{held}: {svg}");
    }
    assert_eq!(say(&["--to", "b.svg"]).0, 2);
    assert_eq!(say(&["--to", "b.kicad_pcb", "--force"]).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}

/// A custom pad at 10, 10 with a triangle of copper beyond its anchor.
#[test]
fn row_96_the_copper_of_a_custom_pad_is_drawn() {
    let dir = std::env::temp_dir().join(format!("voltage-print-custom-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let board = BOARD.replace("(pad \"1\" smd rect (at 0 0) (size 2 1) (layers \"F.Cu\"))", "(pad \"1\" smd custom (at 0 0) (size 1 1) (layers \"F.Cu\") (options (anchor rect)) (primitives (gr_poly (pts (xy 0 0) (xy 3 0) (xy 3 1)) (width 0))))");
    std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["print", "b.kicad_pcb", "--to", "b.svg"]).current_dir(&dir).output().expect("run voltage");
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    let svg = std::fs::read_to_string(dir.join("b.svg")).unwrap();
    assert!(svg.contains("<polygon points=\"10.0000,10.0000 13.0000,10.0000 13.0000,11.0000\""), "{svg}");
    std::fs::remove_dir_all(&dir).ok();
}
