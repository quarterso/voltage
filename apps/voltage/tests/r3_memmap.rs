//! Through the real program, on a made-up board. U2 is a memory of 16 bytes, 8 bits wide, so it has 4 address lines on
//! A0 to A3 of the processor U1. U3 has 8 words of 16 bits: 3 address lines, and its A0 is on A1 of U1, for U1 counts bytes.

use std::process::Command;

use voltage::memmap::bytes;

/// A part whose pins have these names and nets. The pad numbers are balls called A1, D5 and so on, as on a BGA.
fn foot(name: &str, pins: &[(String, String)]) -> String {
    let pads: String = pins.iter().enumerate().map(|(i, (f, n))| format!("(pad \"D{i}\" smd rect (at {i} 0) (size 0.5 0.5) (layers \"F.Cu\") (net \"{n}\") (pinfunction \"{f}\"))\n")).collect();
    format!("(footprint \"X:Y\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"{name}\") (property \"Value\" \"x\")\n{pads})\n")
}

/// Lines A or D: line n of the part is on the net of line n + up.
fn wires(letter: char, many: u32, up: u32) -> Vec<(String, String)> {
    (0..many).map(|n| (format!("{letter}{n}"), format!("/{letter}{}", n + up))).collect()
}

fn board(second: Vec<(String, String)>) -> String {
    let u1 = [wires('A', 8, 0), wires('D', 16, 0)].concat();
    let u3 = [wires('A', 3, 1), wires('D', 16, 0)].concat();
    format!("(kicad_pcb (version 20240108)\n{}{}{})\n", foot("U1", &u1), foot("U2", &second), foot("U3", &u3))
}

const HEAD: &str = "Region,Base,Size,Width,Part,Decoded\n";
const MAP: &str = "Flash,0x00,64,32,,yes\nRAM,0x40,16,8,U2,yes\nPort,0x60,0x10,16,U3,yes\n";

#[test]
fn row_158_memory_map_and_bus_of_a_processor() {
    assert_eq!([bytes("0x2000_0000"), bytes("64K"), bytes("1M"), bytes("100"), bytes("64 KB"), bytes("K"), bytes("-1")], [Some(0x2000_0000), Some(65536), Some(1048576), Some(100), None, None, None]);
    let dir = std::env::temp_dir().join(format!("voltage-memmap-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let good = [wires('A', 4, 0), wires('D', 8, 0)].concat();
    let put = |second: Vec<(String, String)>| std::fs::write(dir.join("b.kicad_pcb"), board(second)).unwrap();
    let say = |map: &str, more: &[&str]| {
        std::fs::write(dir.join("map.csv"), format!("{HEAD}{map}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["memmap", "map.csv", "--bits", "8"]).args(more).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let bus = ["--design", "b.kicad_pcb", "--cpu", "U1"];
    put(good.clone());
    let (code, said) = say(MAP, &bus);
    assert!(code == 0 && said.contains("RAM 4 address lines for 16 words of 8 bits") && said.contains("Port 3 address lines for 8 words of 16 bits") && said.contains("Free: 0x00000050 to 0x0000005F, between RAM and Port."), "{code} {said}");
    // Without the design the lines are not checked.
    assert_eq!(say(MAP, &[]).0, 5);
    // The RAM begins inside the flash; the last region leaves 8 bits; and 0x48 is no multiple of 16.
    let (code, said) = say(&MAP.replace("RAM,0x40", "RAM,0x30"), &bus);
    assert!(code == 3 && said.contains("it overlaps RAM") && said.contains("it overlaps Flash"), "{code} {said}");
    let (code, said) = say(&MAP.replace("Port,0x60", "Port,0x100"), &bus);
    assert!(code == 3 && said.contains("[FAIL]        Port inside 8 address bits: 0x00000100 to 0x0000010F"), "{code} {said}");
    let (code, said) = say(&MAP.replace("RAM,0x40", "RAM,0x48"), &bus);
    assert!(code == 3 && said.contains("0x48 is no multiple of 0x10"), "{code} {said}");
    // The RAM lies inside the flash, so what is free begins after the flash, at 0x40.
    let (code, said) = say(&MAP.replace("RAM,0x40", "RAM,0x10"), &bus);
    assert!(code == 3 && said.contains("Free: 0x00000040 to 0x0000005F, between Flash and Port.") && !said.contains("Free: 0x00000020"), "{code} {said}");
    // A region of 32 bytes needs A4, which the RAM does not have. One of 8 leaves A3 on a line that moves.
    let (code, said) = say(&MAP.replace("RAM,0x40,16", "RAM,0x40,32"), &bus);
    assert!(code == 3 && said.contains("U2 has no A4"), "{code} {said}");
    let (code, said) = say(&MAP.replace("RAM,0x40,16", "RAM,0x40,8"), &bus);
    assert!(code == 5 && said.contains("The region does not need U2 A3 on /A3"), "{code} {said}");
    // Address lines crossed, and data lines crossed.
    let mut wrong = good.clone();
    (wrong[0].1, wrong[1].1) = ("/A1".into(), "/A0".into());
    put(wrong);
    let (code, said) = say(MAP, &bus);
    assert!(code == 3 && said.contains("U2 A0 is on /A1, and U1 A0 on /A0"), "{code} {said}");
    let mut swapped = good.clone();
    (swapped[4].1, swapped[5].1) = ("/D1".into(), "/D0".into());
    put(swapped);
    let (code, said) = say(MAP, &bus);
    assert!(code == 5 && said.contains("Data lines are swapped: D0 on D1, D1 on D0."), "{code} {said}");
    assert_eq!(say(&MAP.replace("0x40", "40"), &bus).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}
