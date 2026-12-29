//! Rows 98, 100 and 103, through the real program, on a made-up board. +5V comes in at J1 and has TP1. U1 makes 3.3 V on
//! /REG_OUT, and R10 (0 ohm) joins that to +3V3, which has TP2. By hand: 5 V within 5 % is 4.75 to 5.25 V, 3.3 V within 3 % is
//! 3.201 to 3.399 V.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-bringup-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("b.kicad_pcb"), board("0R")).unwrap();
        Dir(d)
    }
    fn say(&self, table: &str) -> (i32, String) {
        std::fs::write(self.0.join("rails.csv"), format!("{HEAD}{table}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["bringup", "b.kicad_pcb", "rails.csv"]).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

const HEAD: &str = "Rail,From,Volts,Tolerance %,Least ohm,Limit mA,Link,Test point,Ohm,Measured\n";

fn board(link: &str) -> String {
    let foot = |name: &str, value: &str, nets: &[&str]| {
        let pads: String = nets.iter().enumerate().map(|(i, n)| format!("(pad \"{}\" smd rect (at {i} 0) (size 0.5 0.5) (layers \"F.Cu\") (net \"{n}\"))\n", i + 1)).collect();
        format!("(footprint \"X:Y\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"{name}\") (property \"Value\" \"{value}\")\n{pads})\n")
    };
    let all = [foot("J1", "in", &["+5V", "GND"]), foot("U1", "LDO", &["+5V", "GND", "/REG_OUT"]), foot("R10", link, &["/REG_OUT", "+3V3"]), foot("U2", "MCU", &["+3V3", "GND"]), foot("TP1", "tp", &["+5V"]), foot("TP2", "tp", &["+3V3"])];
    format!("(kicad_pcb (version 20240108)\n{})\n", all.concat())
}

/// Where a step stands in the words.
fn at(said: &str, step: &str) -> usize {
    said.find(step).unwrap_or_else(|| panic!("{step}: {said}"))
}

#[test]
fn row_98_the_plan_has_its_steps_in_order_with_what_to_measure() {
    let d = Dir::new("98");
    // The table has the 3.3 V rail first: the plan puts 5 V before it, for it feeds it.
    let (code, said) = d.say("+3V3,+5V,3.3,3,100,,R10,,,\n+5V,,5,5,1000,200,,,,\n");
    assert_eq!(code, 5, "{said}");
    let steps = ["Power off: measure +5V to ground at TP1. Expect: at least 1000 ohm", "Power off: measure +3V3 to ground at TP2. Expect: at least 100 ohm", "Leave these links open: R10", "Set the bench supply for +5V to 5 V, current limit 200 mA", "Measure +5V at TP1. Expect: 4.7500 V to 5.2500 V", "With R10 open, measure the regulator output /REG_OUT. Expect: 3.2010 V to 3.3990 V", "Close R10", "Measure +3V3 at TP2. Expect: 3.2010 V to 3.3990 V", "Next rail: +5V"];
    let places: Vec<usize> = steps.iter().map(|s| at(&said, s)).collect();
    assert!(places.windows(2).all(|w| w[0] < w[1]), "{places:?} {said}");
    // A ring has no order, a feeder without a row is refused, and so is a unit in a cell.
    assert_eq!(d.say("+3V3,+5V,3.3,3,100,,R10,,,\n+5V,+3V3,5,5,1000,200,,,,\n").0, 2);
    assert_eq!(d.say("+3V3,+5V,3.3,3,100,,R10,,,\n").0, 2);
    assert_eq!(d.say("+5V,,5V,5,1000,200,,,,\n").0, 2);
}

#[test]
fn row_100_every_rail_is_measured_to_ground_before_the_first_power() {
    let d = Dir::new("100");
    // 40 ohm is under 100. The voltage of that rail is inside its band, and is not passed.
    let (code, said) = d.say("+5V,,5,5,1000,200,,,5200,5.01\n+3V3,+5V,3.3,3,100,,R10,,40,3.3\n");
    assert!(code == 3 && said.contains("[FAIL]        +3V3 to ground, power off, at least 100 ohm: 40 ohm"), "{code} {said}");
    assert!(said.contains("[PASS]        +5V to ground, power off, at least 1000 ohm: 5200 ohm") && said.contains("Its resistance to ground was not found good first."), "{said}");
    // A rail of the board that the table does not have is not checked; "-" says that it is none.
    let (code, said) = d.say("+5V,,5,5,1000,200,,,OL,5.01\n");
    assert!(code == 5 && said.contains("[not checked] +3V3 in the table") && said.contains("no reading (OL)"), "{code} {said}");
    let (code, said) = d.say("+5V,,5,5,1000,200,,,OL,5.01\n+3V3,-,,,,,,,,\n");
    assert!(code == 0 && said.contains("No rails, as your table says: +3V3."), "{code} {said}");
}

#[test]
fn row_103_rail_by_rail_with_links_and_test_points() {
    let d = Dir::new("103");
    let (code, said) = d.say("+5V,,5,5,1000,200,,,5200,5.01\n+3V3,+5V,3.3,3,100,,R10,TP2,850,3.201\n");
    assert!(code == 0 && said.contains("R10 parts it from /REG_OUT") && said.contains("Every rail is up."), "{code} {said}");
    // 5 V reads 4.6 V. The rail behind it reads well, and is not passed, for its feeder is not good.
    let (code, said) = d.say("+5V,,5,5,1000,200,,,5200,4.6\n+3V3,+5V,3.3,3,100,,R10,,850,3.3\n");
    assert!(code == 3 && said.contains("+5V, which feeds it, was not found good first.") && said.contains("Next rail: +5V."), "{code} {said}");
    // A test point on another net, and a link of 10 ohm.
    let (code, said) = d.say("+5V,,5,5,1000,200,,,5200,5.01\n+3V3,+5V,3.3,3,100,,R10,TP1,850,3.3\n");
    assert!(code == 3 && said.contains("TP1 is not fitted on this net"), "{code} {said}");
    std::fs::write(d.0.join("b.kicad_pcb"), board("10R")).unwrap();
    let (code, said) = d.say("+5V,,5,5,1000,200,,,5200,5.01\n+3V3,+5V,3.3,3,100,,R10,,850,3.3\n");
    assert!(code == 3 && said.contains("R10 is no 0 ohm resistor"), "{code} {said}");
    // No link in the table: not checked.
    assert_eq!(d.say("+5V,,5,5,1000,200,,,5200,5.01\n+3V3,+5V,3.3,3,100,,,,850,3.3\n").0, 5);
}

#[test]
fn row_103_loads_stay_off_and_a_regulator_is_good_before_its_link_is_closed() {
    let d = Dir::new("103-loads");
    let say = |five: &str, three: &str| {
        let text = format!("Rail,From,Volts,Tolerance %,Least ohm,Limit mA,Link,Ohm,Unfit,Before link,Measured,Loaded\n+5V,,5,5,1000,200,,5200,{five}\n+3V3,+5V,3.3,3,100,,R10,850,{three}\n");
        std::fs::write(d.0.join("rails.csv"), text).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["bringup", "b.kicad_pcb", "rails.csv"]).current_dir(&d.0).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(",,5.01,", "U2,3.31,3.3,3.28");
    assert!(code == 0 && said.contains("Every rail is up."), "{code} {said}");
    let steps = ["Leave these loads off the board: U2.", "With R10 open, measure the regulator output /REG_OUT", "Close R10", "Measure +3V3 at TP2. Expect", "Fit U2. Measure +3V3 to ground at TP2 again", "Measure +3V3 at TP2 with U2 fitted"];
    let places: Vec<usize> = steps.iter().map(|s| at(&said, s)).collect();
    assert!(places.windows(2).all(|w| w[0] < w[1]), "{places:?} {said}");
    // The regulator gave 3.5 V with its link open: what was measured behind the link is not passed.
    let (code, said) = say(",,5.01,", "U2,3.5,3.3,3.28");
    assert!(code == 3 && said.contains("The regulator was not found good before its link was closed.") && said.contains("The rail was not found good without its loads first."), "{code} {said}");
    // With its load the rail falls to 3.1 V; then nobody measured it.
    let (code, said) = say(",,5.01,", "U2,3.31,3.3,3.1");
    assert!(code == 3 && said.contains("voltage with U2 fitted, 3.2010 V to 3.3990 V: 3.1 V") && said.contains("Next rail: +3V3."), "{code} {said}");
    assert_eq!(say(",,5.01,", "U2,3.31,3.3,").0, 5);
    assert_eq!(say(",,5.01,", "U2,,3.3,3.28").0, 5);
    // The link is no load, a connector of another rail is not on this one, and nobody knows U9.
    assert_eq!(say(",,5.01,", "R10,3.31,3.3,3.28").0, 3);
    assert!(say(",,5.01,", "J1,3.31,3.3,3.28").1.contains("J1 is not on this rail"));
    assert_eq!(say(",,5.01,", "U9,3.31,3.3,3.28").0, 5);
    // A value that is held against nothing is refused: 3.1 V under Loaded without a load, 9 V before a link that is not named.
    let (code, said) = say(",,5.01,", ",3.31,3.3,3.1");
    assert!(code == 2 && said.contains("+3V3 has a value under loaded, and nothing under unfit"), "{code} {said}");
    assert_eq!(say(",9,5.01,", "U2,3.31,3.3,3.28").0, 2);
}
