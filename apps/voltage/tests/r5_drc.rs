//! Through the real program, on a made-up board of 30 by 20 mm. By hand: U1 and U2 each have pad 1 (net A) at y = 5 and pad 2 (net
//! B) at y = 6, all 1 by 0.6 mm, so the pads of one part are 1 - 0.6 = 0.4 mm apart. A track of 0.2 mm goes straight from U1.1 to
//! U2.1 and one from U1.2 to U2.2: 1 - 0.2 = 0.8 mm apart, and 1 - 0.1 - 0.3 = 0.6 mm from the pads of the other net. The pads begin
//! at x = 4.5, so the edge is 4.5 mm away. J1 has a round pad of 1.6 mm with a hole of 1 mm: a ring of 0.3 mm.

use std::process::Command;

fn part(name: &str, x: f64, y: f64) -> String {
    format!("(footprint \"X:Y\" (layer \"F.Cu\") (at {x} {y}) (property \"Reference\" \"{name}\") (property \"Value\" \"x\")\n (fp_rect (start -1 -1) (end 1 2) (layer \"F.CrtYd\"))\n (pad \"1\" smd rect (at 0 0) (size 1 0.6) (layers \"F.Cu\") (net \"A\"))\n (pad \"2\" smd rect (at 0 1) (size 1 0.6) (layers \"F.Cu\") (net \"B\")))\n")
}

fn track(net: &str, layer: &str, a: (f64, f64), b: (f64, f64)) -> String {
    format!("(segment (start {} {}) (end {} {}) (width 0.2) (layer \"{layer}\") (net \"{net}\"))\n", a.0, a.1, b.0, b.1)
}

const HEADER: &str = "(footprint \"X:H\" (layer \"F.Cu\") (at 5 15) (property \"Reference\" \"J1\") (property \"Value\" \"x\")\n (fp_circle (center 0 0) (end 1 0) (layer \"F.CrtYd\"))\n (pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 1) (layers \"*.Cu\") (net \"C\")))\n";

fn board(more: &str) -> String {
    format!("(kicad_pcb (version 20240108)\n (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal))\n (gr_rect (start 0 0) (end 30 20) (layer \"Edge.Cuts\"))\n{}{}{HEADER}{more})\n", part("U1", 5., 5.), part("U2", 25., 5.))
}

#[test]
fn row_80_the_design_rules_of_a_layout() {
    let dir = std::env::temp_dir().join(format!("voltage-drc-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |board: String, rules: &str| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("r.csv"), format!("Rule,Least mm\n{rules}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["drc", "b.kicad_pcb", "r.csv"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let all = "clearance,0.4\ntrack,0.2\ndrill,1\nring,0.3\nhole to hole,0.5\nedge,4\n";
    let (a, b) = (track("A", "F.Cu", (5., 5.), (25., 5.)), track("B", "F.Cu", (5., 6.), (25., 6.)));
    let good = format!("{a}{b}");
    let (code, said) = say(board(&good), all);
    assert!(code == 0 && !said.contains("[FAIL]") && !said.contains("[not checked]"), "{code} {said}");
    // Each limit a little above what is there, and only that rule fails.
    for (rule, tight, why) in [("clearance,0.4", "clearance,0.41", "0.400 mm"), ("track,0.2", "track,0.21", "0.2 mm on F.Cu"), ("drill,1", "drill,1.1", "J1 pad 1 1 mm"), ("ring,0.3", "ring,0.31", "J1 pad 1 0.300 mm")] {
        let (code, said) = say(board(&good), &all.replace(rule, tight));
        assert!(code == 3 && said.matches("[FAIL]").count() == 1 && said.contains(why), "{tight}: {code} {said}");
    }
    // The ring of J1 is the nearest to an edge: 5 - 0.8 = 4.2 mm.
    let (code, said) = say(board(&good), &all.replace("edge,4", "edge,4.3"));
    assert!(code == 3 && said.contains("J1 pad 1 on F.Cu 4.200 mm"), "{code} {said}");
    // B is not routed, then goes over the back without a via, then with its vias.
    let (code, said) = say(board(&a), all);
    assert!(code == 3 && said.contains("B: U1 pad 2 and U2 pad 2"), "{code} {said}");
    let under = format!("{a}{}{}{}", track("B", "F.Cu", (5., 6.), (8., 6.)), track("B", "B.Cu", (8., 6.), (20., 6.)), track("B", "F.Cu", (20., 6.), (25., 6.)));
    assert_eq!(say(board(&under), all).0, 3);
    let via = |x: f64| format!("(via (at {x} 6) (size 1.6) (drill 1) (layers \"F.Cu\" \"B.Cu\") (net \"B\"))\n");
    let (code, said) = say(board(&format!("{under}{}{}", via(8.), via(20.))), &all.replace("clearance,0.4", "clearance,0.1"));
    assert_eq!(code, 0, "{said}");
    // Two holes with middles 1.2 mm apart leave 0.2 mm.
    let (code, said) = say(board(&format!("{good}{}{}", via(8.), via(9.2))), &all.replace("clearance,0.4", "clearance,0.1"));
    assert!(code == 3 && said.contains("0.200 mm"), "{code} {said}");
    // A short, and a track that leaves the board.
    let (code, said) = say(board(&format!("{good}{}", track("A", "F.Cu", (15., 5.), (15., 6.)))), all);
    assert!(code == 3 && said.contains("touch"), "{code} {said}");
    let (code, said) = say(board(&format!("{good}{}", track("A", "F.Cu", (31., 5.), (32., 5.)))), all);
    assert!(code == 3 && said.contains("outside the board"), "{code} {said}");
    // Courtyards of 2 by 3 mm: 1.9 mm apart they overlap, 2 mm apart they only share a line.
    let (code, said) = say(board(&format!("{good}{}", part("U3", 25., 9.9).replace("(at 25 9.9)", "(at 26.9 5)").replace("(net \"A\")", "").replace("(net \"B\")", ""))), all);
    assert!(code == 3 && said.contains("U2 and U3"), "{code} {said}");
    let (_, said) = say(board(&format!("{good}{}", part("U3", 27., 5.).replace("(net \"A\")", "").replace("(net \"B\")", ""))), all);
    assert!(!said.contains("U2 and U3"), "{said}");
    // What cannot be judged is no pass: a rule that is not there, text on copper, a zone without its copper, no outline.
    let text = "(gr_text \"V1\" (at 15 12) (layer \"F.Cu\"))\n";
    let zone = "(zone (net \"C\") (net_name \"C\") (layer \"B.Cu\") (polygon (pts (xy 1 1) (xy 9 1) (xy 9 9))))\n";
    for (b, r) in [(board(&good), "clearance,0.4\n"), (board(&format!("{good}{text}")), all), (board(&format!("{good}{zone}")), all), (board(&good).replace("Edge.Cuts", "Dwgs.User"), all)] {
        let (code, said) = say(b, r);
        assert!(code == 5 && !said.contains("[FAIL]"), "{code} {said}");
    }
    for bad in ["clearance,0\n", "clearence,0.2\n", "track,0.2\ntrack,0.3\n", "track,0.2 mm\n"] {
        assert_eq!(say(board(&good), bad).0, 2, "{bad}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
