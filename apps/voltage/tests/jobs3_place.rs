//! Through the real program: the placement file of a made-up board. Expected values by hand: PosX is x less the
//! origin, PosY is the origin less y (y up), a turn of 270 is -90. The second origin of the board is at 100, 80.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-place-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }
    fn get(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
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
 (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
 (setup (aux_axis_origin 100 80))
 (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 110.5 70.25 90) (attr smd) (property "Reference" "R2") (property "Value" "10k"))
 (footprint "Resistor_SMD:R_0402" (layer "B.Cu") (at 120 90 270) (attr smd) (property "Reference" "R10") (property "Value" "4k7"))
 (footprint "Conn:Pin_2" (layer "F.Cu") (at 105 85) (attr through_hole) (property "Reference" "J1") (property "Value" "in"))
 (footprint "H:Hole" (layer "F.Cu") (at 1 1) (attr exclude_from_pos_files) (property "Reference" "H1") (property "Value" "M3"))
 (footprint "R:R_0402" (layer "F.Cu") (at 0 0) (attr smd dnp) (property "Reference" "R3") (property "Value" "0"))
)
"#;

#[test]
fn row_92_the_placement_file_of_a_board() {
    let d = Dir::new("row92");
    d.put("b.kicad_pcb", BOARD);
    let (code, said) = d.say(&["place", "b.kicad_pcb", "--to", "pos.csv"]);
    assert!(code == 0 && said.contains("3 parts written") && said.contains("excluded from position files: H1") && said.contains("marked DNP: R3"), "{code} {said}");
    let rows = d.get("pos.csv");
    assert_eq!(rows.lines().collect::<Vec<_>>(), [
        "Ref,Val,Package,PosX,PosY,Rot,Side",
        "J1,in,Pin_2,105.000000,-85.000000,0.000000,top",
        "R2,10k,R_0402,110.500000,-70.250000,90.000000,top",
        "R10,4k7,R_0402,120.000000,-90.000000,-90.000000,bottom",
    ]);
    // A file that is there stays.
    assert_eq!(d.say(&["place", "b.kicad_pcb", "--to", "pos.csv"]).0, 2);
    let (code, said) = d.say(&["place", "b.kicad_pcb", "--to", "pos.csv", "--aux-origin", "--smd-only", "--force"]);
    assert!(code == 0 && said.contains("not SMD: J1"), "{code} {said}");
    assert_eq!(d.get("pos.csv").lines().skip(1).collect::<Vec<_>>(), ["R2,10k,R_0402,10.500000,9.750000,90.000000,top", "R10,4k7,R_0402,20.000000,-10.000000,-90.000000,bottom"]);
    // A cut board and a reference used twice write nothing.
    d.put("cut.kicad_pcb", &BOARD[..BOARD.len() - 4]);
    assert_eq!(d.say(&["place", "cut.kicad_pcb", "--to", "cut.csv"]).0, 2);
    d.put("twice.kicad_pcb", &BOARD.replace("\"R10\"", "\"R2\""));
    let (code, said) = d.say(&["place", "twice.kicad_pcb", "--to", "twice.csv"]);
    assert!(code == 3 && said.contains("the reference R2"), "{code} {said}");
    assert!(!d.0.join("cut.csv").exists() && !d.0.join("twice.csv").exists());
}
