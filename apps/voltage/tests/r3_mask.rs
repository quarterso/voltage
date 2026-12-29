//! Through the real program, on a made-up board. By hand: two pads 0.3 mm wide with a pitch of 0.5 mm have 0.2 mm between
//! them. With a margin of 0.05 mm on every side the dam is 0.1 mm; with 0.1 mm the two openings meet.

use std::process::Command;

/// Two pads on two nets, the margin of the board, what the footprint says, and what else is on the board.
fn board(margin: &str, foot: &str, more: &str) -> String {
    let pad = |n: u32, x: f64, net: &str| format!("(pad \"{n}\" smd rect (at {x} 0) (size 0.3 1) (layers \"F.Cu\" \"F.Mask\") (net \"{net}\"))\n");
    format!("(kicad_pcb (version 20240108)\n(setup (pad_to_mask_clearance {margin}))\n(footprint \"X:Y\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"U1\") (property \"Value\" \"x\") {foot}\n{}{}){more})\n", pad(1, 0., "A"), pad(2, 0.5, "B"))
}

#[test]
fn row_84_solder_mask_openings_and_dams() {
    let dir = std::env::temp_dir().join(format!("voltage-mask-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |board: String, dam: &str| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["mask", "b.kicad_pcb", "--dam", dam, "--cover", "0.05"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(board("0.05", "", ""), "0.1");
    assert!(code == 0 && said.contains("All 2 checks passed"), "{code} {said}");
    let (code, said) = say(board("0.05", "", ""), "0.12");
    assert!(code == 3 && said.contains("U1 pad 1 and U1 pad 2 0.100 mm"), "{code} {said}");
    // The margin of the footprint goes before that of the board.
    let (code, said) = say(board("0", "(solder_mask_margin 0.1)", ""), "0.1");
    assert!(code == 3 && said.contains("U1 pad 1 and U1 pad 2 are one opening"), "{code} {said}");
    assert_eq!(say(board("0.1", "(solder_mask_margin 0)", ""), "0.1").0, 0);
    // One net may be one opening, and a footprint can allow it.
    assert_eq!(say(board("0.06", "", "").replace("\"B\"", "\"A\""), "0.1").0, 0);
    let (code, said) = say(board("0.06", "(attr smd allow_soldermask_bridges)", ""), "0.1");
    assert!(code == 0 && said.contains("1 narrow dams are inside footprints that allow bridges"), "{code} {said}");
    // A track of another net, 0.2 mm wide, with its middle 0.27 mm from the middle of pad 1: 0.27 - 0.1 - 0.15 - 0.05 is below 0.
    let track = |x: f64| format!("(segment (start {x} -3) (end {x} 3) (width 0.2) (layer \"F.Cu\") (net \"C\"))\n");
    let (code, said) = say(board("0.05", "", &track(-0.27)), "0.1");
    assert!(code == 3 && said.contains("the opening of U1 pad 1 lays a track at -0.27, -3.00 bare"), "{code} {said}");
    // At 0.33 mm it is 0.03 mm away, under 0.05; at 0.4 mm it is 0.1 mm.
    let (code, said) = say(board("0.05", "", &track(-0.33)), "0.1");
    assert!(code == 3 && said.contains("the opening of U1 pad 1 is 0.030 mm from a track"), "{code} {said}");
    assert_eq!(say(board("0.05", "", &track(-0.4)), "0.1").0, 0);
    // Corner to corner: the pads end at 0.15, 0.5, and a third one of 0.3 by 1 mm at 0.45, 1.2 begins at 0.3, 0.7. With 0.05 mm on
    // every side the openings are 0.05 and 0.1 mm apart in x and y, hypot = 0.112 mm. Round corners would say 0.150 mm.
    let third = "(footprint \"X:Z\" (layer \"F.Cu\") (at 0.45 1.2) (property \"Reference\" \"U2\") (pad \"1\" smd rect (at 0 0) (size 0.3 1) (layers \"F.Cu\" \"F.Mask\") (net \"C\")))\n";
    let (code, said) = say(board("0.05", "", third), "0.13");
    assert!(code == 3 && said.contains("U1 pad 1 and U2 pad 1 0.112 mm"), "{code} {said}");
    // A via that is not covered opens the mask, and a blind one may not reach this side.
    let via = |kind: &str, x: f64, more: &str| format!("(via {kind} (at {x} 0) (size 0.4) (layers \"F.Cu\" \"B.Cu\") {more} (net \"C\"))\n");
    assert_eq!(say(board("0.05", "", &via("", 5., "(tenting front back)")), "0.1").0, 0);
    let (code, said) = say(board("0.05", "", &via("", 5., "(tenting none)")), "0.1");
    assert!(code == 5 && said.contains("vias are open in the solder mask"), "{code} {said}");
    assert_eq!(say(board("0.05", "", &via("", -0.3, "")), "0.1").0, 3);
    assert_eq!(say(board("0.05", "", &via("blind", -0.3, "")), "0.1").0, 5);
    // A drawing on the mask layer is not measured, and a board without an opening is not passed.
    let (code, said) = say(board("0.05", "", "(gr_rect (start 0 0) (end 1 1) (layer \"F.Mask\"))\n"), "0.1");
    assert!(code == 5 && said.contains("1 drawings on a solder mask layer open it too"), "{code} {said}");
    assert_eq!(say(board("0.05", "", "").replace(" \"F.Mask\"", ""), "0.1").0, 5);
    std::fs::remove_dir_all(&dir).ok();
}
