//! Through the real program. Two boards with an answer by hand. A pad over a whole board of 50 by 50 mm heats it evenly:
//! 0.5 W / (2 * 10 W/m2K * 0.0025 m2) = 10 °C. A strip of 100 by 10 mm with copper on both faces and 0.1 W in its first 2.1 mm is a
//! cooling fin: kt = 385 * 70e-6 + 0.3 * 1.6e-3 = 0.02743 W/K, m = sqrt(20 / kt) = 27 per metre, and the formula of the fin gives
//! 13.25 °C at its end. A second program (numpy, a matrix of the same cells) gives 13.2506 on the fine grid and 13.2494 on the coarse one.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn say(&self, board: &str, power: &str, args: &[&str]) -> (i32, String) {
        std::fs::write(self.0.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(self.0.join("p.csv"), format!("Reference,Watts,To board C/W,Most C\n{power}\n")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["heat", "b.kicad_pcb", "p.csv", "--air", "25", "--film", "10", "--outer-um", "35"]).args(args).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}

fn board(w: f64, h: f64, pad: (f64, f64, f64, f64), more: &str) -> String {
    format!("(kicad_pcb (version 20240108)\n (general (thickness 1.6))\n (gr_rect (start 0 0) (end {w} {h}) (layer \"Edge.Cuts\"))\n (footprint \"X:Y\" (layer \"F.Cu\") (at {} {}) (property \"Reference\" \"U1\") (property \"Value\" \"x\")\n  (pad \"1\" smd rect (at 0 0) (size {} {}) (layers \"F.Cu\") (net \"G\")))\n{more})\n", pad.0, pad.1, pad.2, pad.3)
}

fn zone(layer: &str, a: f64, b: f64) -> String {
    format!(" (zone (net_name \"G\") (layer \"{layer}\") (filled_polygon (layer \"{layer}\") (pts (xy {a} 0) (xy {b} 0) (xy {b} 10) (xy {a} 10))))\n")
}

#[test]
fn row_62_the_temperature_of_a_board() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-heat-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    let even = board(50., 50., (25., 25., 50., 50.), "");
    let (code, said) = d.say(&even, "U1,0.5,,35.1", &[]);
    assert!(code == 0 && said.contains("35.0 to 35.0 °C"), "{code} {said}");
    assert_eq!(d.say(&even, "U1,0.5,,34.9", &[]).0, 3);
    // The chip is warmer than the board: 20 C/W * 0.5 W = 10 °C more.
    let (code, said) = d.say(&even, "U1,0.5,20,45.1", &[]);
    assert!(code == 0 && said.contains("45.0 to 45.0 °C"), "{code} {said}");
    assert_eq!(d.say(&even, "U1,0.5,20,44.9", &[]).0, 3);

    let fin = |more: &str| board(100., 10., (1.05, 5., 2.1, 10.), more);
    let whole = fin(&format!("{}{}", zone("F.Cu", 0., 100.), zone("B.Cu", 0., 100.)));
    let (code, said) = d.say(&whole, "U1,0.1,,38.5", &[]);
    assert!(code == 0 && said.contains("U1: 0.1 W, board 38.3 to 38.3 °C."), "{code} {said}");
    assert_eq!(d.say(&whole, "U1,0.1,,38", &[]).0, 3);
    // Inside of what the grid can tell there is neither pass nor fail.
    assert_eq!(d.say(&whole, "U1,0.1,,38.25", &[]).0, 5);
    // A cut of 0.2 mm across both faces, between the nine points of its cells, leaves only the board material there. The end cannot be
    // cooler than with whole copper, and the worse way has to see the cut: 38.5 is no pass any more.
    let cut = fin(&["F.Cu", "B.Cu"].iter().flat_map(|l| [zone(l, 0., 5.45), zone(l, 5.65, 100.)]).collect::<String>());
    let (code, said) = d.say(&cut, "U1,0.1,,38.5", &[]);
    assert!(code == 5 && said.contains("board 38.3 to"), "{code} {said}");
    // Without its copper the end of the strip gets far warmer, so the copper counts.
    assert_eq!(d.say(&fin(""), "U1,0.1,,60", &[]).0, 3);

    // A zone that is not filled is no pass, and no fail when it is cool already.
    let (code, said) = d.say(&fin(&format!("{}{} (zone (net_name \"G\") (layer \"B.Cu\") (polygon (pts (xy 0 0) (xy 9 0) (xy 9 9))))\n", zone("F.Cu", 0., 100.), zone("B.Cu", 0., 100.))), "U1,0.1,,60", &[]);
    assert!(code == 5 && said.contains("no filled copper"), "{code} {said}");
    // Copper that is not in the file could cool it, so a limit that is passed without it is no fail.
    let unfilled = " (zone (net_name \"G\") (layer \"F.Cu\") (polygon (pts (xy 0 0) (xy 100 0) (xy 100 10) (xy 0 10))))\n";
    assert_eq!(d.say(&fin(unfilled), "U1,0.1,,60", &[]).0, 5);
    assert_eq!(d.say(&even, "U1,0.5,,", &[]).0, 5);
    // What cannot be worked out is refused.
    for (b, p) in [(even.clone(), "U2,1,,"), (even.clone(), "U1,-1,,"), (even.clone(), "U1,0,,50"), (even.replace("(general (thickness 1.6))", ""), "U1,1,,50"), (even.replace("Edge.Cuts", "Dwgs.User"), "U1,1,,50"), (fin(&zone("In1.Cu", 0., 100.)), "U1,1,,50")] {
        assert_eq!(d.say(&b, p, &[]).0, 2, "{p}");
    }
    std::fs::remove_dir_all(&d.0).ok();
}
