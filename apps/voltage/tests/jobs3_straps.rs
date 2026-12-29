//! Through the real program, on a made-up board. BOOT0 (pin 1) has 10k to ground. EN (pin 2) has two 10k to 3V3,
//! side by side: 5000 ohm. CFG (pin 3) has no resistor, and R4, which would pull it up, is marked DNP.

use std::process::Command;

fn board() -> String {
    let r = |name: &str, value: &str, attr: &str, a: &str, b: &str| format!("(footprint \"R:R_0402\" (layer \"F.Cu\") (at 0 0) (attr smd{attr}) (property \"Reference\" \"{name}\") (property \"Value\" \"{value}\")\n (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"{a}\"))\n (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (net \"{b}\")))\n");
    let pad = |n: u32, net: &str| format!("(pad \"{n}\" smd rect (at {n} 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\"))\n");
    format!("(kicad_pcb (version 20240108)\n(footprint \"Q:QFP\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"U1\") (property \"Value\" \"MCU\")\n{}{}{})\n{}{}{}{})\n", pad(1, "/BOOT0"), pad(2, "/EN"), pad(3, "/CFG"), r("R1", "10k", "", "/BOOT0", "GND"), r("R2", "10k", "", "+3V3", "/EN"), r("R3", "10k", "", "/EN", "+3V3"), r("R4", "4k7", " dnp", "/CFG", "+3V3"))
}

#[test]
fn row_101_straps_against_the_table_of_the_data_sheet() {
    let dir = std::env::temp_dir().join(format!("voltage-straps-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.kicad_pcb"), board()).unwrap();
    let say = |table: &str| {
        std::fs::write(dir.join("straps.csv"), table).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["straps", "b.kicad_pcb", "straps.csv"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say("Part,Pin,Pull,Rail,Min,Max\nU1,1,down,,1k,100k\nU1,2,up,+3V3,4k,6k\nU1,3,none,,,\n");
    assert!(code == 0 && said.contains("R2 and R3 5000 ohm to +3V3"), "{code} {said}");
    let (code, said) = say("Part,Pin,Pull,Rail,Min,Max\nU1,1,up,+3V3,,\nU1,2,up,+3V3,8k,12k\nU1,3,up,+3V3,,\n");
    assert!(code == 3 && said.contains("R1 pulls the pin the wrong way, to GND") && said.contains("no resistor from /CFG pulls it up"), "{code} {said}");
    assert!(said.contains("3 of 3 checks failed"), "{said}");
    let (code, said) = say("Part,Pin,Pull\nU1,9,down\n");
    assert!(code == 5 && said.contains("U1 has no pin 9"), "{code} {said}");
    assert_eq!(say("Part,Pin,Pull,Min\nU1,1,down,ten\n").0, 2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn row_101_a_net_that_may_be_a_supply_is_never_passed_over() {
    let dir = std::env::temp_dir().join(format!("voltage-straps-rails-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let text = board().replace("+3V3", "VSYS");
    std::fs::write(dir.join("b.kicad_pcb"), text).unwrap();
    let say = |table: &str| {
        std::fs::write(dir.join("straps.csv"), table).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["straps", "b.kicad_pcb", "straps.csv"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    for row in ["U1,2,none", "U1,2,down"] {
        let (code, said) = say(&format!("Part,Pin,Pull\n{row}\n"));
        assert!(code == 5 && said.contains("to VSYS, which may be a supply"), "{row}: {code} {said}");
    }
    std::fs::write(dir.join("b.kicad_pcb"), board().replace("+3V3", "3.3V")).unwrap();
    assert_eq!(say("Part,Pin,Pull\nU1,2,down\n").0, 3);
    std::fs::remove_dir_all(&dir).ok();
}

/// Signals are no supplies: enables, syncs and nets behind an RC filter are judged. A net with a capacitor and no signal
/// pin, such as AON, may still be a rail.
#[test]
fn row_101_signal_names_and_filtered_nets_are_judged() {
    let dir = std::env::temp_dir().join(format!("voltage-straps-signals-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let pad = |n: u32, net: &str, kind: &str| format!("(pad \"{n}\" smd rect (at {n} 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\") (pintype \"{kind}\"))\n");
    let foot = |name: &str, pads: String| format!("(footprint \"X:Y\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"{name}\") (property \"Value\" \"10k\")\n{pads})\n");
    let two = |name: &str, a: &str, b: &str| foot(name, pad(1, a, "passive") + &pad(2, b, "passive"));
    let chip = foot("U1", pad(1, "/1.8V_EN", "input") + &pad(2, "/VSYNC", "input") + &pad(3, "/PWR_EN", "input") + &pad(4, "/MODE", "input"));
    let more = foot("U2", pad(1, "/FILTERED", "input"));
    let parts = two("R1", "/1.8V_EN", "GND") + &two("R2", "/VSYNC", "GND") + &two("R3", "/PWR_EN", "GND") + &two("R4", "/MODE", "/FILTERED") + &two("C1", "/FILTERED", "GND");
    let board = format!("(kicad_pcb (version 20240108)\n{chip}{more}{parts})\n");
    let say = |board: &str, table: &str| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("straps.csv"), table).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["straps", "b.kicad_pcb", "straps.csv"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(&board, "Part,Pin,Pull\nU1,1,down\nU1,2,down\nU1,3,down\nU1,4,none\n");
    assert_eq!(code, 0, "{said}");
    let (code, said) = say(&board.replace("/FILTERED", "/AON").replace("(net \"/AON\") (pintype \"input\")", "(net \"/AON\") (pintype \"passive\")"), "Part,Pin,Pull\nU1,4,none\n");
    assert!(code == 5 && said.contains("to /AON, which may be a supply"), "{code} {said}");
    std::fs::remove_dir_all(&dir).ok();
}
