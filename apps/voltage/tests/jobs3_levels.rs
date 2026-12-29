//! Through the real program, on a made-up board. TX goes from U1 at 3.3 V to U2 at 1.8 V: 3.3 V is above the 1.98 V
//! that U2 stands. SDA is open drain with 4k7 to 3V3: (3.3 - 0.4) / 4700 = 0.617 mA, under 3 mA. With 470 ohm it is 6.170 mA.

use std::process::Command;

fn board(pull: &str) -> String {
    let pad = |n: u32, net: &str| format!("(pad \"{n}\" smd rect (at {n} 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\"))\n");
    let foot = |name: &str, value: &str, pads: String| format!("(footprint \"X:Y\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"{name}\") (property \"Value\" \"{value}\")\n{pads})\n");
    format!("(kicad_pcb (version 20240108)\n{}{}{})\n", foot("U1", "mcu", pad(1, "/TX") + &pad(2, "/SDA")), foot("U2", "sensor", pad(1, "/TX") + &pad(2, "/SDA")), foot("R1", pull, pad(1, "/SDA") + &pad(2, "+3V3")))
}

const TABLE: &str = "Part,Pin,Type,Voh,Vol,Vih,Vil,Vomax,Vimax,Iol\nU1,1,out,2.9,0.4,,,3.3,,\nU2,1,in,,,1.17,0.63,,1.98,\nU1,2,od,,0.4,2.31,0.99,,3.6,3mA\nU2,2,od,,0.4,2.31,0.99,,3.6,3mA\n";

#[test]
fn row_157_levels_between_parts() {
    let dir = std::env::temp_dir().join(format!("voltage-levels-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |pull: &str, table: &str, more: &[&str]| {
        std::fs::write(dir.join("b.kicad_pcb"), board(pull)).unwrap();
        std::fs::write(dir.join("levels.csv"), table).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["levels", "b.kicad_pcb", "levels.csv"]).args(more).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let rail = ["--rail", "+3V3=3.3"];
    let (code, said) = say("4k7", TABLE, &rail);
    assert!(code == 3 && said.contains("Vomax of U1 1 3.3 V is above Vimax of U2 1 1.98 V") && said.contains("1 of 2 checks failed"), "{code} {said}");
    let (code, said) = say("470", TABLE, &rail);
    assert!(code == 3 && said.contains("U1 2 has to sink 6.170 mA through the pull-up, above its Iol 3.000 mA"), "{code} {said}");
    // Without the voltage of the rail an open drain is not checked.
    let only: String = TABLE.lines().filter(|l| !l.starts_with("U1,1") && !l.starts_with("U2,1")).map(|l| format!("{l}\n")).collect();
    let (code, said) = say("4k7", &only, &[]);
    assert!(code == 5 && said.contains("R1 goes from /SDA to +3V3: give its voltage with --rail"), "{code} {said}");
    assert_eq!(say("4k7", &only, &rail).0, 0);
    assert_eq!(say("4k7", &only.replace("3mA", "3"), &rail).0, 2);
    // A pull-up to a rail that is called VSYS is not passed over.
    std::fs::write(dir.join("b.kicad_pcb"), board("4k7").replace("+3V3", "VSYS")).unwrap();
    std::fs::write(dir.join("levels.csv"), TABLE).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["levels", "b.kicad_pcb", "levels.csv"]).current_dir(&dir).output().expect("run voltage");
    assert!(String::from_utf8_lossy(&o.stdout).contains("R1 goes from /SDA to VSYS: give its voltage with --rail"), "{o:?}");
    std::fs::remove_dir_all(&dir).ok();
}
