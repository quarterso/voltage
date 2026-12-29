//! Through the real program. By hand: 2 m of 0.5 mm² copper is 0.01724 * 2 / 0.5 = 0.06896 ohm; there and back at 3 A that is
//! 0.41376 V, 3.448 % of 12 V.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn say(&self, wires: &str, connectors: &str, args: &[&str]) -> (i32, String) {
        std::fs::write(self.0.join("w.csv"), format!("Wire,From,To,Signal,Color,Area mm2,Length mm,Amps,Most amps,Volts,Return,Bundle\n{wires}")).unwrap();
        std::fs::write(self.0.join("c.csv"), format!("Connector,Part number,Cavities,Unused,Wires each\n{connectors}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["harness", "w.csv", "c.csv"]).args(args).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}

const WIRES: &str = "W1,X1.1,X2.1,+12V,RD,0.5,2000,3,5,12,W2,A\nW2,X1.2,X2.2,GND,BK,0.5,2000,,,,,A\nW3,X1.3,X2.4,SDA <1>,BU,0.25,1500,,,,,A\n";
const CONNECTORS: &str = "X1,P-3,3,,\nX2,P-4,4,3,\n";

#[test]
fn row_46_a_wire_harness_is_checked_and_drawn() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-harness-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    let (code, said) = d.say(WIRES, CONNECTORS, &["--drop", "3.5", "--extra", "20", "--svg", "h.svg", "--to", "h.html"]);
    assert!(code == 0 && said.contains("0.414 V, 3.45 %") && said.contains("Cut W3: 1520 mm of 0.25 mm² BU, X1.3 to X2.4") && said.contains("3 wires, 2 connectors, 5.560 m"), "{code} {said}");
    let svg = std::fs::read_to_string(d.0.join("h.svg")).unwrap();
    assert!(svg.matches("<path").count() == 3 && svg.matches("width=\"120\"").count() == 7 && svg.contains("SDA &lt;1&gt;") && !svg.contains("<1>"), "{svg}");
    let page = std::fs::read_to_string(d.0.join("h.html")).unwrap();
    assert!(page.contains("Wires to cut") && page.contains("Wire to buy"));
    let (code, said) = d.say(WIRES, CONNECTORS, &["--drop", "3.4"]);
    assert!(code == 3 && said.contains("[FAIL]        W1 loses"), "{code} {said}");

    // What is wrong with a harness, one thing at a time.
    for (from, to, why) in [
        ("X2.4,SDA", "X2.5,SDA", "X2 has no cavity 5"),
        ("X2.4,SDA", "X3.1,SDA", "there is no connector X3"),
        ("X2.4,SDA", "X2.3,SDA", "cavity 3 of X2 is said to be unused"),
        ("X2.4,SDA", "X2.2,SDA", "2 has W2 and W3"),
        ("BU", "BK", "W2 and W3 are BK in A"),
        ("3,5,12", "3,2.5,12", "carries 3 A: at most 2.5 A"),
    ] {
        let (code, said) = d.say(&WIRES.replace(from, to), CONNECTORS, &[]);
        assert!(code == 3 && said.contains(why), "{why}: {code} {said}");
    }
    let (code, said) = d.say(WIRES, "X1,P-3,4,,\nX2,P-4,4,3,\n", &[]);
    assert!(code == 3 && said.contains("X1 has a wire in each cavity that is not listed as unused: 4"), "{code} {said}");
    // Two wires may be in one cavity when it holds two, and carry one signal.
    let (code, said) = d.say(&format!("{WIRES}W4,X1.2,X2.2,GND,GN,0.5,2000,,,,,A\n"), "X1,P-3,3,,2\nX2,P-4,4,3,2\n", &[]);
    assert_eq!(code, 0, "{said}");
    // Without the names of the signals nobody knows whether two wires in one cavity, or two black wires, belong together.
    let (code, said) = d.say(&format!("{WIRES}W4,X1.2,X2.2,,GN,0.5,2000,,,,,A\n"), "X1,P-3,3,,2\nX2,P-4,4,3,2\n", &[]);
    assert!(code == 5 && said.contains("Signal is empty for a wire in cavity 2."), "{code} {said}");
    let (code, said) = d.say(&WIRES.replace(",GND,", ",,").replace("SDA <1>,BU", ",BK"), CONNECTORS, &[]);
    assert!(code == 5 && said.contains("No signal is given for W2, W3"), "{code} {said}");
    // Two black wires of one ground are alike, and wires in no bundle are not told apart by color.
    assert_eq!(d.say(&format!("{WIRES}W4,X1.2,X2.2,GND,BK,0.5,2000,,,,,A\n"), "X1,P-3,3,,2\nX2,P-4,4,3,2\n", &[]).0, 0);
    assert_eq!(d.say(&WIRES.replace("BU", "BK").replace(",A\n", ",\n"), CONNECTORS, &[]).0, 0);
    // A limit for the voltage lost, and no wire that it can be worked out for.
    let (code, said) = d.say(&WIRES.replace("3,5,12,W2", "3,5,,W2"), CONNECTORS, &["--drop", "3.5"]);
    assert!(code == 5 && said.contains("not both given for W1") && said.contains("No current is given for W2, W3"), "{code} {said}");
    assert_eq!(d.say(&WIRES.replace("3,5,12,W2", ",,,W2"), CONNECTORS, &["--drop", "3.5"]).0, 5);
    // Without the wire back, or without what a wire may carry, there is no pass.
    assert_eq!(d.say(&WIRES.replace("12,W2,A", "12,,A"), CONNECTORS, &["--drop", "3.5"]).0, 5);
    assert_eq!(d.say(&WIRES.replace("3,5,12", "3,,12"), CONNECTORS, &[]).0, 5);
    // A wire that may carry 5 A, and nobody says what it carries.
    let (code, said) = d.say(&WIRES.replace("3,5,12", ",5,12"), CONNECTORS, &[]);
    assert!(code == 5 && said.contains("W1 carries at most 5 A") && said.contains("Amps is empty."), "{code} {said}");
    for (w, c) in [(WIRES.replace("X1.1", "X1"), CONNECTORS.to_string()), (WIRES.replace("W2,X1", "W1,X1"), CONNECTORS.into()), (WIRES.replace("RD,0.5", "RD,0"), CONNECTORS.into()), (WIRES.replace("12,W2,A", "12,W9,A"), CONNECTORS.into()), (WIRES.into(), CONNECTORS.replace("P-4,4,3", "P-4,4,9"))] {
        assert_eq!(d.say(&w, &c, &[]).0, 2, "{w} {c}");
    }
    std::fs::remove_dir_all(&d.0).ok();
}
