//! Through the real program, on a made-up board: CLK goes 100 mm straight from U1.1 to J1.1 at 6 ps/mm, 0.6 ns. By the lattice
//! of reflections, worked apart with python3 on a time axis of 2,000,000 steps: a driver of 10 ohm on a line of 50 ohm with an open end
//! and an edge of 0.1 ns goes 66.7 % over and falls back by 44.4 %; with an edge of 5 ns it is 8.3 % and 5.6 %. With 40 ohm
//! more at the driver, or a load of 50 ohm, there is nothing of both. The plane under it has a gap from x = 40 to x = 43.

use std::process::Command;

fn board(more: &str, planes: &str) -> String {
    let part = |name: &str, x: f64| format!("(footprint \"X:Y\" (layer \"F.Cu\") (at {x} 0) (property \"Reference\" \"{name}\") (property \"Value\" \"x\")\n (pad \"1\" smd rect (at 0 0) (size 0.4 0.4) (layers \"F.Cu\") (net \"CLK\"))\n (pad \"2\" smd rect (at 0 5) (size 0.4 0.4) (layers \"F.Cu\") (net \"GND\")))\n");
    format!("(kicad_pcb (version 20240108)\n (layers (0 \"F.Cu\" signal) (1 \"In1.Cu\" power) (31 \"B.Cu\" signal))\n{}{}{more}{planes})\n", part("U1", 0.), part("J1", 100.))
}

fn track(layer: &str, a: f64, b: f64) -> String {
    format!("(segment (start {a} 0) (end {b} 0) (width 0.2) (layer \"{layer}\") (net \"CLK\"))\n")
}

fn plane(layer: &str, a: f64, b: f64) -> String {
    format!("(zone (net_name \"GND\") (layer \"{layer}\") (filled_polygon (layer \"{layer}\") (pts (xy {a} -9) (xy {b} -9) (xy {b} 9) (xy {a} 9))))\n")
}

#[test]
fn row_87_reflections_termination_and_return_paths() {
    let dir = std::env::temp_dir().join(format!("voltage-reflect-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |board: String, row: &str| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("n.csv"), format!("Net,Edge ns,Driver ohm,Line ohm,Delay ps/mm,Series ohm,Load ohm,Overshoot %,Ringback %,Planes,Gap mm,Stitch mm\n{row}\n")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["reflect", "b.kicad_pcb", "n.csv"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let straight = || board(&track("F.Cu", 0., 100.), &plane("In1.Cu", -5., 105.));
    let (code, said) = say(straight(), "CLK,0.1,10,50,6,,,20,20,,,");
    assert!(code == 3 && said.contains("66.7 %") && said.contains("44.4 %") && said.contains("0.600 ns one way") && said.contains("resistor of 40.0 ohm"), "{code} {said}");
    let (code, said) = say(straight(), "CLK,5,10,50,6,,,8.4,5.6,,,");
    assert!(code == 0 && said.contains("8.3 %") && said.contains("5.6 %"), "{code} {said}");
    for matched in ["CLK,0.1,10,50,6,40,,1,1,,,", "CLK,0.1,10,50,6,,50,1,1,,,"] {
        let (code, said) = say(straight(), matched);
        assert!(code == 0 && said.matches("0.0 %").count() == 2, "{code} {said}");
    }
    // A branch makes it another line than the one that is worked out.
    let branch = board(&format!("{}(segment (start 50 0) (end 50 4) (width 0.2) (layer \"F.Cu\") (net \"CLK\"))\n{}", track("F.Cu", 0., 50.), track("F.Cu", 50., 100.)), "");
    let (code, said) = say(branch, "CLK,0.1,10,50,6,40,,1,1,,,");
    assert!(code == 5 && said.contains("branch"), "{code} {said}");

    // The plane: whole, with a gap, of a layer that is not named, and not filled.
    let under = "F.Cu=In1.Cu=GND";
    assert_eq!(say(straight(), &format!("CLK,0.1,10,50,6,,,,,{under},1,1")).0, 0);
    // A track without its width was looked at along its middle only.
    let (code, said) = say(straight().replace("(width 0.2) ", ""), &format!("CLK,0.1,10,50,6,,,,,{under},1,"));
    assert!(code == 5 && said.contains("no width"), "{code} {said}");
    let split = || board(&track("F.Cu", 0., 100.), &format!("{}{}", plane("In1.Cu", -5., 40.), plane("In1.Cu", 43., 105.)));
    let (code, said) = say(split(), &format!("CLK,0.1,10,50,6,,,,,{under},1,"));
    assert!(code == 3 && said.contains("3.00 mm from 40.00, 0.00"), "{code} {said}");
    assert_eq!(say(split(), &format!("CLK,0.1,10,50,6,,,,,{under},3.2,")).0, 0);
    assert_eq!(say(split(), &format!("CLK,0.1,10,50,6,,,,,{under},3,")).0, 5);
    assert_eq!(say(straight(), "CLK,0.1,10,50,6,,,,,B.Cu=In1.Cu=GND,1,").0, 5);
    let empty = board(&track("F.Cu", 0., 100.), "(zone (net_name \"GND\") (layer \"In1.Cu\") (polygon (pts (xy 0 0) (xy 1 0) (xy 1 1))))\n");
    assert_eq!(say(empty, &format!("CLK,0.1,10,50,6,,,,,{under},1,")).0, 5);

    // To the back at x = 50 and up again at x = 60, with a via of GND 1.5 mm from the first and 8.5 mm from the second.
    let via = |x: f64, y: f64, net: &str| format!("(via (at {x} {y}) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"{net}\"))\n");
    let change = |more: &str| board(&format!("{}{}{}{}{}{more}", track("F.Cu", 0., 50.), track("B.Cu", 50., 60.), track("F.Cu", 60., 100.), via(50., 0., "CLK"), via(60., 0., "CLK")), &plane("In1.Cu", -5., 105.));
    let both = "CLK,0.1,10,50,6,,,,,F.Cu=In1.Cu=GND B.Cu=In1.Cu=GND,,2";
    let (code, said) = say(change(&via(51.5, 0., "GND")), both);
    assert!(code == 3 && said.contains("8.50 mm at 60.00, 0.00"), "{code} {said}");
    assert_eq!(say(change(&format!("{}{}", via(51.5, 0., "GND"), via(60., 1.5, "GND"))), both).0, 0);
    assert_eq!(say(change(""), both).0, 3);
    // The plane of the back is not named, so where the current goes back there is not known.
    let near = change(&format!("{}{}", via(51.5, 0., "GND"), via(60., 1.5, "GND")));
    let (code, said) = say(near, "CLK,0.1,10,50,6,,,,,F.Cu=In1.Cu=GND,,2");
    assert!(code == 5 && said.contains("the plane under B.Cu"), "{code} {said}");

    for bad in ["CLK,0.1,10,50,6,,,,,,,", "CLK,0.1,10,50,6,,,,,,1,", "CLK,0,10,50,6,,,1,,,,", "CLK,0.1,10,50,6,,0,1,,,,", "CLX,0.1,10,50,6,,,1,,,,", "CLK,0.1,10,50,6,,,,,F.Cu,1,"] {
        assert_eq!(say(straight(), bad).0, 2, "{bad}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
