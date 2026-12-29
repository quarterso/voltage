//! Through the real program, on a made-up board: U1 has PA4 on SPI_CS, PA5 on LED, PB0 open.

use std::process::Command;

const BOARD: &str = r#"(kicad_pcb (version 20240108)
 (net 0 "") (net 1 "/SPI_CS") (net 2 "/LED") (net 3 "GND")
 (footprint "Q:QFP" (layer "F.Cu") (at 0 0) (property "Reference" "U1") (property "Value" "MCU")
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "/SPI_CS") (pinfunction "PA4"))
  (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net 2 "/LED") (pinfunction "PA5"))
  (pad "3" smd rect (at 2 0) (size 1 1) (layers "F.Cu") (pinfunction "PB0"))
  (pad "4" smd rect (at 3 0) (size 1 1) (layers "F.Cu") (net 3 "GND") (pinfunction "VSS")))
 (footprint "S:SOIC" (layer "F.Cu") (at 9 0) (property "Reference" "U2") (property "Value" "flash")
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "/SPI_CS"))
  (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net 2 "/LED")))
)
"#;

#[test]
fn row_156_the_pin_table_of_the_firmware_against_the_board() {
    let dir = std::env::temp_dir().join(format!("voltage-pinmap-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.kicad_pcb"), BOARD).unwrap();
    let say = |table: &str| {
        std::fs::write(dir.join("pins.csv"), table).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["pinmap", "b.kicad_pcb", "pins.csv", "--part", "U1"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say("Pin,Net\nPA4,SPI_CS\n2,LED\nPB0,NC\n");
    assert!(code == 0, "{code} {said}");
    let (code, said) = say("Pin,Net\nPA4,LED\n2,LED\n");
    assert!(code == 3 && said.contains("pin 1 on /SPI_CS"), "{code} {said}");
    let (code, said) = say("Pin,Net\nPA4,SPI_CS\nPC13,LED\n");
    assert!(code == 5 && said.contains("U1 has no pin PC13") && said.contains("Not in your table: pin 2 on /LED"), "{code} {said}");
    // A connected pin that the table forgot is not a pass.
    assert_eq!(say("Pin,Net\nPA4,SPI_CS\n").0, 5);
    assert_eq!(say("Pin,Net\nPA4,SPI_CS\nPA4,LED\n").0, 2);
    assert_eq!(say("Pin,Net\nPA4,SPI_CS").0, 2);
    std::fs::remove_dir_all(&dir).ok();
}
