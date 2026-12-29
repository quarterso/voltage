//! A net has a voltage only when a steady current can reach it from ground. Everywhere else there is no number, and it is
//! said once why: in the window, on the command line and in the JSON.

use std::process::Command;
use std::sync::atomic::AtomicBool;

use quarter_board::Doc;
use voltage::rest::{Rest, rest};

fn drawn(lines: &[&str]) -> Doc {
    let mut d = Doc::new();
    lines.iter().for_each(|l| _ = d.say(l).unwrap_or_else(|e| panic!("{l}: {e}")));
    d
}

/// The voltages, sorted. The ground itself has no number on the sheet.
fn at_rest(lines: &[&str]) -> (Rest, Vec<f64>) {
    let r = rest(&drawn(lines).wired(), &|_| None, &AtomicBool::new(false)).unwrap();
    let mut volts: Vec<f64> = r.volts.iter().map(|v| (v.1 * 1000.).round() / 1000.).collect();
    volts.sort_by(f64::total_cmp);
    (r, volts)
}

const R1: &str = "place R at 50.8,50.8";
const R2: &str = "place R at 76.2,50.8";
const NO_GROUND: &str = "Not calculated: no ground. Place a GND symbol where 0 V is.";

/// What is said of missing numbers, if anything.
fn why(r: &Rest) -> Vec<&str> {
    r.said.iter().map(String::as_str).filter(|s| s.starts_with("Not calculated")).collect()
}

#[test]
fn parts_without_a_ground_have_no_voltage() {
    let (r, volts) = at_rest(&[R1, R2]);
    assert_eq!((volts, why(&r)), (vec![], vec![NO_GROUND]));
    // Also when they are joined, and when they have names.
    let (r, volts) = at_rest(&[R1, R2, "wire R1.1 R2.1", "label OUT at R1.2"]);
    assert_eq!((volts, why(&r)), (vec![], vec![NO_GROUND]));
}

#[test]
fn a_ground_without_a_source_is_zero_volts_everywhere() {
    let (r, volts) = at_rest(&[R1, "power GND at R1.2"]);
    assert_eq!((volts, why(&r)), (vec![0.], vec![]));
}

#[test]
fn an_open_end_behind_a_resistor_has_the_voltage_of_its_supply() {
    // No current runs, so nothing drops at the resistor. Two open ends and the supply.
    let (r, volts) = at_rest(&[R1, R2, "power +5V at R1.1", "power +5V at R2.1", "place R at 101.6,50.8", "power +5V at R3.1", "power GND at R3.2"]);
    assert_eq!((volts, why(&r)), (vec![5., 5., 5.], vec![]));
}

#[test]
fn a_part_that_floats_has_none_while_the_rest_has_its_own() {
    let (r, volts) = at_rest(&[R1, "power +5V at R1.1", "power GND at R1.2", R2]);
    assert_eq!((volts, why(&r)), (vec![5.], vec!["Not calculated: no DC path to ground for R2 pin 1, R2 pin 2."]));
}

#[test]
fn a_capacitor_is_no_way_to_ground() {
    // 5 V, a capacitor, a resistor, a capacitor, ground: what lies between the two capacitors is open to everything.
    let between = ["place C at 50.8,50.8", "place R at 76.2,50.8", "place C at 101.6,50.8", "power +5V at C1.1", "wire C1.2 R1.1", "label MID at R1.2", "label MID at C2.1", "power GND at C2.2"];
    let (r, volts) = at_rest(&between);
    assert_eq!(volts, [5.]);
    assert_eq!(why(&r), ["Not calculated: no DC path to ground for C1 pin 2, net MID."]);
    // With a resistor beside the second one there is a way, and 0 V is true.
    let (r, volts) = at_rest(&[&between[..], &["place R at 127,50.8", "label MID at R2.1", "power GND at R2.2"]].concat());
    assert_eq!((volts, why(&r)), (vec![0., 0., 5.], vec![]));
}

/// A chip that nobody simulates, as four symbols of our own whose pins get other kinds and names.
fn chip(d: &Doc, kind: &str, name: &str) -> Doc {
    // A connector with one pin becomes U1.
    let t = d.text().replace("\"J1\"", "\"U1\"").replacen("(pin passive line", &format!("(pin {kind} line"), 1);
    let i = t.find(&format!("(pin {kind} line")).unwrap();
    let j = i + t[i..].find("(name \"").unwrap() + 7;
    let k = j + t[j..].find('"').unwrap();
    Doc::read(format!("{}{name}{}", &t[..j], &t[k..]).as_bytes()).unwrap()
}

fn volts(d: &Doc) -> (Rest, Vec<f64>) {
    let r = rest(&d.wired(), &|_| None, &AtomicBool::new(false)).unwrap();
    let mut v: Vec<f64> = r.volts.iter().map(|v| (v.1 * 1000.).round() / 1000.).collect();
    v.sort_by(f64::total_cmp);
    (r, v)
}

#[test]
fn what_a_chip_drives_that_is_not_simulated_has_no_voltage() {
    // A pin, a resistor, an LED, ground.
    let lamp = drawn(&["place Conn_1 at 25.4,50.8 rotate 180 reference J1", "place R at 50.8,50.8", "place LED at 76.2,50.8", "label PIN at J1.1", "label PIN at R1.1", "wire R1.2 D1.A", "power GND at D1.K"]);
    for kind in ["output", "bidirectional", "tri_state", "open_collector", "open_emitter", "power_out", "unspecified"] {
        let (r, v) = volts(&chip(&lamp, kind, "PA4"));
        assert_eq!((v, why(&r)), (vec![], vec!["Not calculated: depends on U1 pin 1 (PA4), and U1 is not simulated."]), "{kind}");
    }
    // An input draws a small current that is ignored, and a connector is open: a divider keeps its voltage at both.
    let divider = drawn(&["place Conn_1 at 25.4,50.8 rotate 180 reference J1", "place R at 50.8,50.8 value 1k", "place R at 76.2,50.8 value 1k", "power +5V at R1.1", "label PIN at R1.2", "label PIN at R2.1", "label PIN at J1.1", "power GND at R2.2"]);
    for kind in ["input", "passive", "power_in"] {
        let (r, v) = volts(&chip(&divider, kind, "PA4"));
        assert_eq!((v, why(&r)), (vec![2.5, 5.], vec![]), "{kind}");
    }
    let (r, v) = volts(&chip(&divider, "output", "PA4"));
    assert_eq!((v, why(&r).len()), (vec![5.], 1), "{:?}", r.said);
}

#[test]
fn a_supply_holds_its_net_whatever_a_chip_drives_there() {
    // As behind the regulator of the first board: +5V is taken from its name, and what hangs on it is worked out.
    let d = drawn(&["place Conn_1 at 25.4,50.8 rotate 180 reference J1", "place R at 50.8,50.8 value 1k", "place R at 76.2,50.8 value 1k", "power +5V at R1.1", "wire J1.1 R1.1", "wire R1.2 R2.1", "power GND at R2.2"]);
    let (r, v) = volts(&chip(&d, "power_out", "VOUT"));
    assert_eq!((v, why(&r)), (vec![2.5, 5.], vec![]));
}

#[test]
fn a_gate_that_a_chip_drives_leaves_the_drain_open_to_everything() {
    let d = drawn(&["place Conn_1 at 25.4,50.8 rotate 180 reference J1", "place Q_NMOS at 76.2,50.8", "place R at 101.6,50.8", "label GATE at J1.1", "label GATE at Q1.G", "power GND at Q1.S", "label OUT at Q1.D", "label OUT at R1.2", "power +5V at R1.1"]);
    let (r, v) = volts(&chip(&d, "output", "PA4"));
    assert_eq!((v, why(&r).len()), (vec![5.], 1), "{:?}", r.said);
}

#[test]
fn a_value_that_cannot_be_read_and_a_supply_without_a_number_are_not_guessed() {
    let (r, v) = at_rest(&["place R at 50.8,50.8 value special", "place R at 76.2,50.8", "power +5V at R1.1", "wire R1.2 R2.1", "power GND at R2.2"]);
    assert_eq!((v, why(&r)), (vec![], vec!["Not calculated: depends on R1 pin 2, and R1 is not simulated: value not recognized."]));
    let (r, v) = at_rest(&[R1, R2, "power VCC at R1.1", "wire R1.2 R2.1", "power GND at R2.2"]);
    assert_eq!((v, why(&r)), (vec![], vec!["Not calculated: depends on VCC, whose voltage is not known."]));
}

#[test]
fn behind_a_diode_there_is_only_leakage() {
    // A supply from outside, over a diode, on a connector that nothing is plugged into. It had "7.035 V".
    let (r, v) = at_rest(&["place D at 50.8,50.8", R2, "label EXT at D1.A", "power +12V at D1.K", "power +12V at R1.1", "power GND at R1.2"]);
    assert_eq!((v, why(&r)), (vec![12.], vec!["Not calculated: only diodes lead to net EXT."]));
    // With a resistor to ground there is a way, and the diode is shut.
    let (r, v) = at_rest(&["place D at 50.8,50.8", R2, "label EXT at D1.A", "power +12V at D1.K", "label EXT at R1.1", "power GND at R1.2"]);
    assert_eq!((v, why(&r)), (vec![0., 12.], vec![]));
    // An LED at its resistor has its voltage, as on the first board.
    let (r, v) = at_rest(&[R1, "place LED at 76.2,50.8", "power +5V at R1.1", "wire R1.2 D1.A", "power GND at D1.K"]);
    assert!(v.len() == 2 && (1.5..2.5).contains(&v[0]) && v[1] == 5. && why(&r).is_empty(), "{v:?}");
}

#[test]
fn the_command_line_and_the_json_say_the_same() {
    let file = std::env::temp_dir().join(format!("voltage-rest-{}.kicad_sch", std::process::id()));
    let run = |lines: &[&str], more: &[&str]| {
        std::fs::write(&file, drawn(lines).text()).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("bring").arg(&file).args(more).output().unwrap();
        String::from_utf8(o.stdout).unwrap()
    };
    let loose = [R1, "label OUT at R1.1", "label IN at R1.2"];
    let said = run(&loose, &[]);
    assert!(said.contains(NO_GROUND) && !said.contains("0 V\n") && !said.contains("DC operating point"), "{said}");
    let j: serde_json::Value = serde_json::from_str(&run(&loose, &["--json"])).unwrap();
    assert_eq!((j["not_calculated"][0]["why"].as_str(), j["at_rest"].as_array().unwrap().len()), (Some(NO_GROUND), 0), "{j}");
    let part = [R1, "power +5V at R1.1", "power GND at R1.2", R2, "label LOOSE at R2.1"];
    let said = run(&part, &[]);
    assert!(said.contains("no DC path to ground for net LOOSE, R2 pin 2.") && !said.contains("  LOOSE"), "{said}");
    let j: serde_json::Value = serde_json::from_str(&run(&part, &["--json"])).unwrap();
    assert!(j["at_rest"].as_array().unwrap().iter().all(|n| n["net"] != "LOOSE") && j["not_calculated"][0]["nets"] == serde_json::json!(["net LOOSE", "R2 pin 2"]), "{j}");
    _ = std::fs::remove_file(&file);
}
