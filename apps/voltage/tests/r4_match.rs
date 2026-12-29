//! Through the real program, on a made-up board. DP runs straight from 0, 0 to 20, 0 and DN beside it at y = 0.4, both 0.2 mm
//! wide: the gap is 0.2 mm and both are 20 mm long. By hand: a detour of 2 mm up, 2 along and 2 down makes DN 24 mm long, and
//! all of it but the first and last 0.05 mm is out of the gap of 0.2 +- 0.05 mm: 5.9 mm.

use std::process::Command;

fn line(net: &str, layer: &str, points: &[(f64, f64)]) -> String {
    points.windows(2).map(|w| format!("(segment (start {} {}) (end {} {}) (width 0.2) (layer \"{layer}\") (net \"{net}\"))\n", w[0].0, w[0].1, w[1].0, w[1].1)).collect()
}

/// Two parts of two pads each, DP straight, and what DN is made of.
fn board(dn: &str) -> String {
    let part = |name: &str, x: f64| format!("(footprint \"X:Y\" (layer \"F.Cu\") (at {x} 0) (property \"Reference\" \"{name}\") (property \"Value\" \"x\")\n (pad \"1\" smd rect (at 0 0) (size 0.3 0.2) (layers \"F.Cu\") (net \"DP\"))\n (pad \"2\" smd rect (at 0 0.4) (size 0.3 0.2) (layers \"F.Cu\") (net \"DN\")))\n");
    format!("(kicad_pcb (version 20240108)\n{}{}{}{dn})\n", part("U1", 0.), part("J1", 20.), line("DP", "F.Cu", &[(0., 0.), (20., 0.)]))
}

#[test]
fn row_79_lengths_pairs_and_limits_of_fast_nets() {
    let dir = std::env::temp_dir().join(format!("voltage-match-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |board: String, rule: &str| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("g.csv"), format!("Group,Nets,Within mm,Most mm,Vias,Gap mm,Gap tolerance mm,Uncoupled mm\n{rule}\n")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["match", "b.kicad_pcb", "g.csv"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let straight = line("DN", "F.Cu", &[(0., 0.4), (12., 0.4), (20., 0.4)]);
    let (code, said) = say(board(&straight), "USB,DP DN,0.1,25,0,0.2,0.05,1");
    assert!(code == 0 && said.contains("0.000 mm, from DP with 20.000 mm") && said.contains("0.00 mm run with another gap"), "{code} {said}");
    // The detour: too long against the other, and too much of it apart.
    let detour = line("DN", "F.Cu", &[(0., 0.4), (8., 0.4), (8., 2.4), (10., 2.4), (10., 0.4), (20., 0.4)]);
    let (code, said) = say(board(&detour), "USB,DP DN,3,25,0,0.2,0.05,7");
    assert!(code == 3 && said.contains("4.000 mm, from DP with 20.000 mm to DN with 24.000 mm") && said.contains("[PASS]        USB runs at a gap"), "{code} {said}");
    let (code, said) = say(board(&detour), "USB,DP DN,4,25,0,0.2,0.05,5");
    assert!(code == 3 && said.contains("5.90 mm run with another gap") && said.contains("[PASS]        USB lengths differ"), "{code} {said}");
    assert_eq!(say(board(&detour), "USB,DP DN,4,23,,,,").0, 3);
    assert_eq!(say(board(&detour), "USB,DP DN,4,,,0.2,0.05,5.95").0, 5);
    // To the back and up again: two vias of 1.6 mm are 3.2 mm, when the file says how thick the board is.
    let back = format!("{}{}{}(via (at 5 0.4) (size 0.4) (drill 0.2) (layers \"F.Cu\" \"B.Cu\") (net \"DN\"))\n(via (at 15 0.4) (size 0.4) (drill 0.2) (layers \"F.Cu\" \"B.Cu\") (net \"DN\"))\n", line("DN", "F.Cu", &[(0., 0.4), (5., 0.4)]), line("DN", "B.Cu", &[(5., 0.4), (15., 0.4)]), line("DN", "F.Cu", &[(15., 0.4), (20., 0.4)]));
    let (code, said) = say(board(&back), "USB,DP DN,4,,2,,,");
    assert!(code == 5 && said.contains("how high their vias are is not known"), "{code} {said}");
    let (code, said) = say(board(&format!("(general (thickness 1.6))\n{back}")), "USB,DP DN,4,,2,,,");
    assert!(code == 0 && said.contains("3.200 mm, from DP"), "{code} {said}");
    assert_eq!(say(board(&back), "USB,DP DN,,,1,,,").0, 3);
    // A branch, a loose end and a gap in the way are no one line.
    for (more, why) in [(line("DN", "F.Cu", &[(12., 0.4), (12., 3.)]), "has a branch"), (line("DN", "F.Cu", &[(5., 5.), (6., 5.)]), "do not make one line")] {
        let (code, said) = say(board(&format!("{straight}{more}")), "USB,DP DN,0.1,,,,,");
        assert!(code == 5 && said.contains(why), "{code} {said}");
    }
    let (code, said) = say(board(&line("DN", "F.Cu", &[(0., 0.4), (18., 0.4)])), "USB,DP DN,5,,,,,");
    assert!(code == 5 && said.contains("ends beside its pads"), "{code} {said}");
    // A net that is not there, one net against itself, a gap without its tolerance, and no rule.
    for bad in ["USB,DP DX,1,,,,,", "USB,DP DP,1,,,,,", "USB,DP DN,,,,0.2,,", "USB,DP DN,,,,,,"] {
        assert_eq!(say(board(&straight), bad).0, 2, "{bad}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
