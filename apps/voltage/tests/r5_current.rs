//! Through the real program, on a made-up board. By IPC-2221, worked apart with python3: at 10 °C a track of 0.5 mm in 35 µm of
//! copper carries 1.447 A outside, one of 0.25 mm 0.875 A, one of 0.3 mm in 17.5 µm inside 0.302 A, and a via of 0.3 mm with a
//! wall of 20 µm 0.800 A. U1.9 is 2 by 2 mm at 10, 10. In a zone of 10 by 10 mm it meets copper all around, 8.13 mm; by one strip
//! 0.5 mm wide and 4 mm long it meets 0.5 mm of copper, of 2 mm².

use std::process::Command;

fn board(more: &str) -> String {
    format!("(kicad_pcb (version 20240108)\n (layers (0 \"F.Cu\" signal) (1 \"In1.Cu\" signal) (31 \"B.Cu\" signal))\n (footprint \"X:Y\" (layer \"F.Cu\") (at 10 10) (property \"Reference\" \"U1\") (property \"Value\" \"x\")\n  (pad \"9\" smd rect (at 0 0) (size 2 2) (layers \"F.Cu\") (net \"G\"))\n  (pad \"1\" smd rect (at 20 0) (size 1 1) (layers \"F.Cu\") (net \"V\"))\n  (pad \"2\" smd rect (at 30 0) (size 1 1) (layers \"F.Cu\") (net \"V\")))\n{more})\n")
}

fn track(width: f64, layer: &str) -> String {
    format!("(segment (start 30 10) (end 40 10) (width {width}) (layer \"{layer}\") (net \"V\"))\n")
}

fn zone(points: &str) -> String {
    format!("(zone (net_name \"G\") (layer \"F.Cu\") (filled_polygon (layer \"F.Cu\") (pts {points})))\n")
}

#[test]
fn row_81_copper_for_current_and_heat() {
    let dir = std::env::temp_dir().join(format!("voltage-current-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("p.csv"), "x").unwrap();
    let say = |board: String, nets: &str, pads: &str, more: &[&str]| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("n.csv"), format!("Net,Amps,Rise C\n{nets}\n")).unwrap();
        std::fs::write(dir.join("p.csv"), format!("Pad,Area mm2,Vias,Join least mm,Join most mm\n{pads}\n")).unwrap();
        let mut args = vec!["current", "b.kicad_pcb", "n.csv", "--outer-um", "35"];
        if !pads.is_empty() {
            args.extend(["--pads", "p.csv"]);
        }
        args.extend(more);
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(board(&track(0.5, "F.Cu")), "V,1.44,10", "", &[]);
    assert!(code == 0 && said.contains("carries 1.45 A"), "{code} {said}");
    assert_eq!(say(board(&track(0.5, "F.Cu")), "V,1.46,10", "", &[]).0, 3);
    let (code, said) = say(board(&format!("{}{}", track(0.5, "F.Cu"), track(0.25, "F.Cu"))), "V,1,10", "", &[]);
    assert!(code == 3 && said.contains("0.25 mm on F.Cu at 30.00, 10.00 carries 0.88 A"), "{code} {said}");
    // An inner layer needs its own thickness, and carries less.
    let inner = board(&track(0.3, "In1.Cu"));
    assert_eq!(say(inner.clone(), "V,0.3,10", "", &[]).0, 5);
    assert_eq!(say(inner.clone(), "V,0.3,10", "", &["--inner-um", "17.5"]).0, 0);
    assert_eq!(say(inner, "V,0.31,10", "", &["--inner-um", "17.5"]).0, 3);
    // One via carries 0.8 A. Two may share 1 A, which nobody knows, and never carry 1.7 A.
    let via = "(via (at 35 10) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"V\"))\n";
    let two = board(&format!("{}{via}{via}", track(2., "F.Cu")));
    for (amps, code) in [("0.79", 0), ("1", 5), ("1.7", 3)] {
        assert_eq!(say(two.clone(), &format!("V,{amps},10"), "", &["--plate-um", "20"]).0, code, "{amps}");
    }
    // With one of 0.6 mm, 1.292 A, both carry 2.092 A at best: 1.7 A is no fail then, and 2.1 A is.
    let mixed = board(&format!("{}{via}{}", track(2., "F.Cu"), via.replace("(size 0.6) (drill 0.3)", "(size 1) (drill 0.6)")));
    assert_eq!(say(mixed.clone(), "V,1.7,10", "", &["--plate-um", "20"]).0, 5);
    assert_eq!(say(mixed, "V,2.1,10", "", &["--plate-um", "20"]).0, 3);
    assert_eq!(say(two, "V,0.5,10", "", &[]).0, 5);
    // Outside of where the formula is used, a net without a track, and what is no table of currents.
    assert_eq!(say(board(&track(0.5, "F.Cu")), "V,0.1,5", "", &[]).0, 5);
    assert_eq!(say(board(""), "V,0.1,10", "", &[]).0, 5);
    for bad in ["V,0,10", "W,1,10", "V,1,10\nV,2,10"] {
        assert_eq!(say(board(&track(0.5, "F.Cu")), bad, "", &[]).0, 2, "{bad}");
    }
    // The pad under a hot part.
    let plane = format!("{}{}", track(0.5, "F.Cu"), zone("(xy 5 5) (xy 15 5) (xy 15 15) (xy 5 15)"));
    let (code, said) = say(board(&plane), "V,1,10", "U1.9,100,,8,", &[]);
    assert!(code == 0 && said.contains("100.00 mm²") && said.contains("8.1"), "{code} {said}");
    for bad in ["U1.9,101,,,", "U1.9,,1,,", "U1.9,,,8.2,", "U1.9,,,,2"] {
        assert_eq!(say(board(&plane), "V,1,10", bad, &[]).0, 3, "{bad}");
    }
    let vias = "(via (at 10 10) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"G\"))\n(via (at 14 10) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"G\"))\n";
    assert_eq!(say(board(&format!("{plane}{vias}")), "V,1,10", "U1.9,,1,,", &[]).0, 0);
    assert_eq!(say(board(&format!("{plane}{vias}")), "V,1,10", "U1.9,,2,,", &[]).0, 3);
    let strip = format!("{}{}", track(0.5, "F.Cu"), zone("(xy 5 9.75) (xy 9 9.75) (xy 9 10.25) (xy 5 10.25)"));
    assert_eq!(say(board(&strip), "V,1,10", "U1.9,2,,0.48,0.52", &[]).0, 0);
    assert_eq!(say(board(&strip), "V,1,10", "U1.9,,,0.55,", &[]).0, 3);
    assert_eq!(say(board(&strip), "V,1,10", "U1.9,,,,0.45", &[]).0, 3);
    // A zone that was not filled is no answer.
    let empty = format!("{}(zone (net_name \"G\") (layer \"F.Cu\") (polygon (pts (xy 5 5) (xy 15 5) (xy 15 15))))\n", track(0.5, "F.Cu"));
    assert_eq!(say(board(&empty), "V,1,10", "U1.9,100,,,", &[]).0, 5);
    std::fs::remove_dir_all(&dir).ok();
}
