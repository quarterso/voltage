//! A KiCad schematic worked out, on small schematics that are made here. Real ones: tests/kicad_wired.rs and
//! tools/check/kicad_against_ngspice.py.

use std::sync::atomic::AtomicBool;

use quarter_schematic::{Item, Sheet, netlist};
use voltage::bring::{Brought, bring, volts};
use voltage::wired::{Wired, read};
use voltage::work::work;

/// The symbols that the schematics here use, with their pins as KiCad's library has them.
const LIB: &str = r#"(lib_symbols
 (symbol "Device:R" (symbol "R_1_1" (pin passive line (at 0 3.81 270) (length 1.27) (name "~") (number "1")) (pin passive line (at 0 -3.81 90) (length 1.27) (name "~") (number "2"))))
 (symbol "Device:C" (symbol "C_1_1" (pin passive line (at 0 3.81 270) (length 2.8) (name "~") (number "1")) (pin passive line (at 0 -3.81 90) (length 2.8) (name "~") (number "2"))))
 (symbol "Device:LED" (symbol "LED_1_1" (pin passive line (at -3.81 0 0) (length 2.54) (name "K") (number "1")) (pin passive line (at 3.81 0 180) (length 2.54) (name "A") (number "2"))))
 (symbol "Device:Q_NPN_BCE" (symbol "Q_1_1" (pin input line (at -5.08 0 0) (length 5.7) (name "B") (number "1")) (pin passive line (at 2.54 5.08 270) (length 2.54) (name "C") (number "2")) (pin passive line (at 2.54 -5.08 90) (length 2.54) (name "E") (number "3"))))
 (symbol "Amplifier_Operational:LM358" (symbol "LM358_1_1" (pin output line (at 7.62 0 180) (length 2.54) (name "~") (number "1")) (pin input line (at -7.62 -2.54 0) (length 2.54) (name "-") (number "2")) (pin input line (at -7.62 2.54 0) (length 2.54) (name "+") (number "3"))) (symbol "LM358_3_1" (pin power_in line (at -2.54 -7.62 90) (length 3.81) (name "V-") (number "4")) (pin power_in line (at -2.54 7.62 270) (length 3.81) (name "V+") (number "8"))))
 (symbol "MCU:CHIP" (symbol "CHIP_1_1" (pin input line (at 0 0 0) (length 2.54) (name "IO1") (number "1")) (pin power_in line (at 0 2.54 0) (length 2.54) hide (name "VDDH") (number "2"))))
 (symbol "power:GND" (power) (symbol "GND_1_1" (pin power_in line (at 0 0 270) (length 0) hide (name "GND") (number "1"))))
 (symbol "power:PWR_FLAG" (power) (symbol "F_0_0" (pin power_out line (at 0 0 90) (length 0) (name "pwr") (number "1"))))
 (symbol "power:X" (power) (symbol "X_0_1" (pin power_in line (at 0 0 90) (length 0) (name "X") (number "1")))))"#;

fn part(kind: &str, name: &str, value: &str, at: (f64, f64), turn: &str, more: &str) -> String {
    format!("(symbol (lib_id \"{kind}\") (at {} {} {turn}) (unit 1) {more} (uuid \"{name}-id\") (property \"Reference\" \"{name}\") (property \"Value\" \"{value}\"))\n", at.0, at.1)
}

fn power(value: &str, at: (f64, f64)) -> String {
    part(if value == "GND" { "power:GND" } else { "power:X" }, "#PWR", value, at, "0", "")
}

fn wire(a: (f64, f64), b: (f64, f64)) -> String {
    format!("(wire (pts (xy {} {}) (xy {} {})))\n", a.0, a.1, b.0, b.1)
}

fn sheet(body: &str) -> String {
    format!("(kicad_sch (version 20231120) (uuid \"root\") {LIB}\n{body})")
}

fn wired(body: &str) -> Wired {
    read(&sheet(body), &|_| None).unwrap()
}

fn brought(body: &str, given: &[(&str, f64)]) -> Brought {
    let given: Vec<(String, f64)> = given.iter().map(|g| (g.0.into(), g.1)).collect();
    bring(&wired(body), &|_| None, &given).unwrap()
}

/// The volts of a net at rest.
fn at(b: &Brought, net: &str) -> f64 {
    let a = work(&b.sheet, "t", None, &AtomicBool::new(false));
    assert!(a.faults.is_empty(), "{:?}\n{}", a.faults, a.netlist);
    a.plots[0].get(&format!("V({net})")).unwrap_or_else(|| panic!("no net {net}\n{}", a.netlist)).values[0]
}

fn net(w: &Wired, part: &str, pin: &str) -> usize {
    w.units.iter().filter(|u| u.name == part).find_map(|u| u.number(pin)).unwrap_or_else(|| panic!("no {part}.{pin}")).net
}

/// 3.3 V over 10k and 22k, as somebody draws it, with a lamp and a chip beside it.
fn divider() -> String {
    [
        power("+3V3", (50.8, 46.99)),
        part("Device:R", "R1", "10k 1%", (50.8, 50.8), "0", ""),
        wire((50.8, 54.61), (50.8, 57.15)),
        "(label \"FB\" (at 50.8 55.88 0))\n".into(),
        part("Device:R", "R2", "R0603_22K_1%", (50.8, 60.96), "0", ""),
        power("GND", (50.8, 64.77)),
        part("MCU:CHIP", "U1", "ESP32", (76.2, 50.8), "0", ""),
        wire((76.2, 50.8), (91.44, 50.8)),
        part("Device:R", "R3", "1k", (95.25, 50.8), "90", ""),
        wire((99.06, 50.8), (101.6, 50.8)),
        part("Device:LED", "D1", "GREEN", (105.41, 50.8), "180", ""),
        wire((109.22, 50.8), (111.76, 50.8)),
        power("GND", (111.76, 50.8)),
    ]
    .concat()
}

#[test]
fn a_schematic_is_worked_out_as_it_is() {
    let b = brought(&divider(), &[]);
    assert_eq!(b.parts, 5 - 1, "two resistors of the divider, one at the lamp, and the lamp");
    assert_eq!(b.supplies, [("+3V3".to_string(), 3.3)]);
    assert!((at(&b, "FB") - 3.3 * 22. / 32.).abs() < 1e-6, "{}", at(&b, "FB"));
    assert_eq!(b.left.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["U1"]);
    assert!(b.taken.is_empty(), "a green lamp is no guess: {:?}", b.taken);
    assert!(b.unknown.is_empty());
}

/// What is written is an LTspice drawing: read again it is the same circuit.
#[test]
fn the_drawing_goes_out_and_comes_back() {
    let b = brought(&divider(), &[]);
    let text = b.sheet.write();
    assert!(text.starts_with("Version 4\nSHEET 1 ") && text.contains("SYMBOL res ") && text.contains("FLAG"), "{text}");
    let back = Sheet::read(text.as_bytes()).unwrap();
    assert_eq!(netlist(&back, "t"), netlist(&b.sheet, "t"));
    assert!(text.contains(";From KiCad. Not included: U1 ESP32."), "{text}");
}

#[test]
fn a_value_is_read_or_it_is_said_that_it_was_not() {
    let of = |kind: &str, letter: &str, value: &str| {
        let b = brought(&[part("Device:R", "R9", "1k", (10.16, 10.16), "0", ""), part(kind, &format!("{letter}1"), value, (50.8, 50.8), "0", "")].concat(), &[]);
        let text = netlist(&b.sheet, "t").0;
        let line = text.lines().find(|l| l.starts_with(&format!("{letter}1 "))).map(|l| l.split_whitespace().nth(3).unwrap().to_string());
        assert_eq!(line.is_none(), b.left.iter().any(|l| l.0 == format!("{letter}1") && l.2 == "value not recognized"), "{value}: {:?}", b.left);
        line
    };
    for (value, want) in [("10k", "10k"), ("4k7", "4.7k"), ("4,7k", "4.7k"), ("4R7", "4.7"), ("R47", "470m"), ("100R", "100"), ("100", "100"), ("330kR", "330k"), ("1M", "1Meg"), ("10K/0402/1%", "10k"), ("R1206_10K_1%_0.25W_100PPM", "10k"), ("0R", "1m"), ("0", "1m"), ("2m2", "2.2m"), ("10 kΩ", "10k")] {
        assert_eq!(of("Device:R", "R", value).as_deref(), Some(want), "{value}");
    }
    for (value, want) in [("100n", "100n"), ("100nF/50V", "100n"), ("2.2UF", "2.2u"), ("4.7µF 10% X7R", "4.7u"), ("C0402_22PF", "22p"), ("1000uF", "1m")] {
        assert_eq!(of("Device:C", "C", value).as_deref(), Some(want), "{value}");
    }
    // Not guessed: no number, two numbers, the size of a package, and a capacitor without a unit.
    for value in ["DNP", "R", "R1206", "RC0402FR-0710KL", "10k 22k", "", "~"] {
        assert_eq!(of("Device:R", "R", value), None, "{value}");
    }
    for value in ["0.1", "104", "CC0402KRX7R6BB104", "1u/10n"] {
        assert_eq!(of("Device:C", "C", value), None, "{value}");
    }
}

#[test]
fn volts_are_read_from_the_names_of_supplies() {
    for (name, v) in [("+3V3", 3.3), ("+3.3V", 3.3), ("+3,3V", 3.3), ("+5V", 5.), ("-12V", -12.), ("+12VA", 12.), ("1V8", 1.8), ("VBUS", 5.), ("HDMI_+5V", 5.), ("+3V3_PI", 3.3), ("VDD_1V05", 1.05), ("+48V", 48.)] {
        assert_eq!(volts(name), Some(v), "{name}");
    }
    for name in ["VCC", "VDD", "+BATT", "GPIO4", "USB2", "HT", "V3", "5", ""] {
        assert_eq!(volts(name), None, "{name}");
    }
}

#[test]
fn a_supply_without_a_number_is_asked_for() {
    let body = divider().replace("+3V3", "VCC");
    let b = brought(&body, &[]);
    assert_eq!((b.unknown.as_slice(), b.supplies.len()), (&["VCC".to_string()][..], 0));
    let b = brought(&body, &[("vcc", 5.)]);
    assert!(b.unknown.is_empty() && (at(&b, "FB") - 5. * 22. / 32.).abs() < 1e-6);
    // What the person tells beats the name.
    assert!((at(&brought(&divider(), &[("+3V3", 3.)]), "FB") - 3. * 22. / 32.).abs() < 1e-6);
}

/// A transistor and an op amp have other pins in KiCad than here, turned and mirrored too.
#[test]
fn transistors_and_op_amps_stand_on_the_right_nets() {
    for (turn, mirror) in [("0", ""), ("90", ""), ("180", "(mirror x)"), ("270", "(mirror y)"), ("0", "(mirror y)")] {
        let place = |x: f64, y: f64| {
            let (x, y) = match turn { "0" => (x, -y), "90" => (-y, -x), "180" => (-x, y), _ => (y, x) };
            let (x, y) = match mirror { "(mirror x)" => (x, -y), "(mirror y)" => (-x, y), _ => (x, y) };
            (101.6 + x, 101.6 + y)
        };
        let name = |n: &str, p: (f64, f64)| format!("(global_label \"{n}\" (shape input) (at {} {} 0))\n", p.0, p.1);
        let body = [
            part("Device:Q_NPN_BCE", "Q1", "MMBT3904", (101.6, 101.6), turn, mirror),
            name("B", place(-5.08, 0.)),
            name("C", place(2.54, 5.08)),
            name("E", place(2.54, -5.08)),
            part("Device:R", "R1", "1k", (50.8, 50.8), "0", ""), power("+5V", (50.8, 46.99)), name("C", (50.8, 54.61)),
            part("Device:R", "R2", "100k", (60.96, 50.8), "0", ""), power("+5V", (60.96, 46.99)), name("B", (60.96, 54.61)),
            part("Device:R", "R3", "100", (71.12, 50.8), "0", ""), name("E", (71.12, 46.99)), power("GND", (71.12, 54.61)),
        ].concat();
        let b = brought(&body, &[]);
        assert!(b.taken.contains(&"Q1 (MMBT3904) is simulated as 2N3904.".to_string()), "{:?}", b.taken);
        let (c, base, e) = (at(&b, "C"), at(&b, "B"), at(&b, "E"));
        assert!((0.6..0.8).contains(&(base - e)) && c < 1.5 && e > 0.2, "{turn} {mirror}: {c} {base} {e}");
    }
    // A follower: the output goes back to minus, and its supplies are in a unit of their own.
    let body = [
        part("Amplifier_Operational:LM358", "U1", "LM358", (101.6, 101.6), "0", ""),
        wire((109.22, 101.6), (109.22, 109.22)), wire((109.22, 109.22), (93.98, 109.22)), wire((93.98, 109.22), (93.98, 104.14)),
        "(label \"OUT\" (at 109.22 101.6 0))\n(label \"IN\" (at 93.98 99.06 0))\n".into(),
        part("Amplifier_Operational:LM358", "U1", "LM358", (152.4, 101.6), "0", "").replace("(unit 1)", "(unit 3)"),
        power("+5V", (149.86, 93.98)), power("GND", (149.86, 109.22)),
        divider().replace("\"FB\"", "\"IN\"").replace("+3V3", "+3V3"),
    ].concat();
    let b = brought(&body, &[]);
    assert!((at(&b, "OUT") - at(&b, "IN")).abs() < 1e-3 && at(&b, "OUT") > 2., "{} {}", at(&b, "OUT"), at(&b, "IN"));
}

#[test]
fn what_meets_is_joined_as_kicad_joins_it() {
    let r = |name: &str, at: (f64, f64)| part("Device:R", name, "1k", at, "0", "");
    // Two wires that cross are apart, and one junction joins all four ends.
    let cross = [r("R1", (50.8, 54.61)), r("R2", (60.96, 64.77)), wire((50.8, 50.8), (71.12, 50.8)), wire((60.96, 40.64), (60.96, 60.96))].concat();
    let w = wired(&cross);
    assert_ne!(net(&w, "R1", "1"), net(&w, "R2", "1"));
    let w = wired(&(cross.clone() + "(junction (at 60.96 50.8))\n"));
    assert_eq!(net(&w, "R1", "1"), net(&w, "R2", "1"));
    // One name in two spellings; a label and a power sign of one name; a flag that names nothing.
    let w = wired(&[r("R1", (50.8, 54.61)), r("R2", (60.96, 54.61)), "(label \"A{slash}B\" (at 50.8 50.8 0)) (label \"A/B\" (at 60.96 50.8 0))".into()].concat());
    assert_eq!(net(&w, "R1", "1"), net(&w, "R2", "1"));
    let w = wired(&[r("R1", (50.8, 54.61)), r("R2", (60.96, 54.61)), "(label \"VBAT\" (at 50.8 50.8 0))".into(), power("VBAT", (60.96, 50.8))].concat());
    assert_eq!(net(&w, "R1", "1"), net(&w, "R2", "1"));
    let flag = |at: (f64, f64)| part("power:PWR_FLAG", "#FLG", "PWR_FLAG", at, "0", "");
    let w = wired(&[r("R1", (50.8, 54.61)), r("R2", (60.96, 54.61)), flag((50.8, 50.8)), flag((60.96, 50.8))].concat());
    assert_ne!(net(&w, "R1", "1"), net(&w, "R2", "1"));
    // A hidden power pin is on the net of its name.
    let w = wired(&[part("MCU:CHIP", "U1", "X", (101.6, 101.6), "0", ""), r("R1", (50.8, 54.61)), power("VDDH", (50.8, 50.8))].concat());
    assert_eq!(net(&w, "U1", "2"), net(&w, "R1", "1"));
}

/// One sheet used twice: its parts have another name each time, and only what goes through its pins is joined.
#[test]
fn a_sheet_that_is_used_twice_gives_its_parts_twice() {
    let child = format!(
        "(kicad_sch (version 20231120) (uuid \"c\") {LIB} (hierarchical_label \"IN\" (shape input) (at 50.8 46.99 0)) (label \"MID\" (at 50.8 54.61 0)) {} )",
        part("Device:R", "R1", "1k", (50.8, 50.8), "0", "(instances (project \"p\" (path \"/root/s1\" (reference \"R11\") (unit 1)) (path \"/root/s2\" (reference \"R21\") (unit 1))))")
    );
    let boxed = |id: &str, y: f64| format!("(sheet (at 100 {y}) (size 20 10) (uuid \"{id}\") (property \"Sheetname\" \"{id}\") (property \"Sheetfile\" \"part.kicad_sch\") (pin \"IN\" input (at 100 {y} 180)))\n");
    let root = sheet(&[boxed("s1", 50.8), boxed("s2", 76.2), wire((100., 50.8), (100., 76.2))].concat());
    let w = read(&root, &|f| (f == "part.kicad_sch").then(|| child.clone())).unwrap();
    assert_eq!(w.sheets, ["/", "/s1/", "/s2/"]);
    assert_eq!(net(&w, "R11", "1"), net(&w, "R21", "1"));
    assert_ne!(net(&w, "R11", "2"), net(&w, "R21", "2"));
    assert_eq!(w.nets[net(&w, "R21", "2")].name, "/s2/MID");
    // A sheet that is not there is said, and one that holds itself does not go on for ever.
    assert_eq!(read(&root, &|_| None).unwrap_err(), "its sheet part.kicad_sch is not there");
    let own = sheet("(sheet (at 0 0) (size 1 1) (uuid \"x\") (property \"Sheetname\" \"x\") (property \"Sheetfile\" \"self.kicad_sch\"))");
    assert!(read(&own, &|_| Some(own.clone())).unwrap_err().contains("more than 500 sheets"));
}

/// Parts on top of each other would join two nets on a drawing. Then it goes by names alone, and is still right.
#[test]
fn a_crowded_drawing_never_joins_two_nets() {
    let body = [
        power("+3V3", (50.8, 46.99)),
        part("Device:R", "R1", "10k", (50.8, 50.8), "0", ""),
        "(label \"FB\" (at 50.8 54.61 0))\n".into(),
        // Less than a step of the grid beside it, so that both stand on the same places of the drawing.
        part("Device:R", "R2", "22k", (50.81, 50.8), "0", ""),
        "(label \"FB\" (at 50.81 46.99 0))\n".into(),
        power("GND", (50.81, 54.61)),
    ].concat();
    let b = brought(&body, &[]);
    assert!((at(&b, "FB") - 3.3 * 22. / 32.).abs() < 1e-6, "{}\n{}", at(&b, "FB"), b.sheet.write());
}

/// Damaged files, ten thousand of them: read or refused in words, never a crash, and what is read can be drawn.
#[test]
fn random_damage_is_said_or_harmless() {
    let good = sheet(&divider());
    let mut seed = 20261215u64;
    let mut dice = |below: usize| {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % below as u64) as usize
    };
    let bits = ["(", ")", "\"", "\\", " ", "0", "-9e99", "nan", "1e300", "(at 1 2 0)", "(pin", "(uuid)", "Reference", "(symbol)", "+3V3", "{slash}", "é", "(unit 99999999999999999999)", "(mirror x)", "10k"];
    let (mut fine, mut refused) = (0, 0);
    let chars: Vec<char> = good.chars().collect();
    for round in 0..10_000 {
        let mut t = chars.clone();
        for _ in 0..1 + dice(3) {
            let at = dice(t.len());
            match dice(3) {
                0 => _ = t.drain(at..(at + 1 + dice(40)).min(t.len())),
                1 => _ = t.splice(at..at, bits[dice(bits.len())].chars()),
                _ => t[at] = char::from(32 + dice(95) as u8),
            }
        }
        let text: String = t.into_iter().collect();
        match read(&text, &|_| None).and_then(|w| bring(&w, &|_| None, &[])) {
            Ok(b) => {
                fine += 1;
                let (text, left) = netlist(&b.sheet, "t");
                assert!(left.is_empty(), "round {round}: {left:?}\n{text}");
                assert!(b.sheet.items.iter().filter(|i| matches!(i, Item::Part(_))).count() >= b.parts, "round {round}");
            }
            Err(e) => {
                refused += 1;
                assert!(e.len() > 10, "round {round}: {e}");
            }
        }
    }
    assert!(fine > 2000 && refused > 500, "{fine} read, {refused} refused");
}

/// A drawing reads models from its own folder only. One that is written somewhere else takes them along, and a file that
/// is there already stays as it is.
#[test]
fn a_drawing_in_another_folder_takes_its_models_along() {
    let root = std::env::temp_dir().join(format!("voltage-bring-{}", std::process::id()));
    let (from, to) = (root.join("board"), root.join("away"));
    std::fs::create_dir_all(from.join("models")).unwrap();
    std::fs::create_dir_all(&to).unwrap();
    let sim = r#"(property "Sim.Library" "models/mine.lib") (property "Sim.Name" "MINE") (property "Sim.Device" "NPN")"#;
    let body = [
        part("Device:Q_NPN_BCE", "Q1", "MINE", (100., 100.), "0", sim),
        part("Device:R", "R1", "1k", (102.54, 91.11), "0", ""),
        part("Device:R", "R2", "100k", (94.92, 96.19), "0", ""),
        power("+5V", (102.54, 87.3)),
        power("+5V", (94.92, 92.38)),
        power("GND", (102.54, 105.08)),
    ]
    .concat();
    std::fs::write(from.join("q.kicad_sch"), sheet(&body)).unwrap();
    std::fs::write(from.join("models/mine.lib"), ".model MINE NPN(Is=1e-14 Bf=50)\n").unwrap();
    let run = |args: &[&std::ffi::OsStr]| std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).output().unwrap();
    let bring = |out: &std::path::Path| run(&["bring".as_ref(), from.join("q.kicad_sch").as_ref(), "--to".as_ref(), out.as_ref()]);

    let first = bring(&to.join("q.asc"));
    let (said, shown) = (String::from_utf8_lossy(&first.stderr).into_owned(), String::from_utf8_lossy(&first.stdout).into_owned());
    assert!(first.status.success() && said.contains("models/mine.lib went beside the drawing"), "{said}\n{shown}");
    let steps = run(&["steps".as_ref(), to.join("q.asc").as_ref()]);
    assert!(steps.status.success(), "{}", String::from_utf8_lossy(&steps.stderr));

    // The same file again is no news. Another one is the person's own.
    let again = bring(&to.join("q2.asc"));
    assert!(again.status.success() && again.stderr.is_empty(), "{}", String::from_utf8_lossy(&again.stderr));
    std::fs::write(to.join("models/mine.lib"), "* my own\n").unwrap();
    let other = bring(&to.join("q3.asc"));
    assert!(String::from_utf8_lossy(&other.stderr).contains("did not go beside the drawing"));
    assert_eq!(std::fs::read_to_string(to.join("models/mine.lib")).unwrap(), "* my own\n");
    std::fs::remove_dir_all(&root).unwrap();
}

#[path = "../../../crates/board/tests/ask/mod.rs"]
mod ask;

/// The projects in the folder KICAD_FILES, with what `voltage bring` says of them. `tools/check/kicad.py` holds the
/// voltages against ngspice on KiCad's own export.
#[test]
fn ngspice_is_asked_for_the_voltages() {
    let Some(folder) = std::env::var_os("KICAD_FILES").map(std::path::PathBuf::from).filter(|f| f.is_dir() && ask::asked()) else { return };
    let mut next = vec![folder.clone()];
    while let Some(d) = next.pop() {
        let all: Vec<std::path::PathBuf> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.path()).collect();
        next.extend(all.iter().filter(|p| p.is_dir()).cloned());
        // What lies beside: other sheets, and models.
        let mut beside: Vec<(String, String)> = vec![];
        let mut walk = vec![d.clone()];
        while let Some(w) = walk.pop() {
            for p in std::fs::read_dir(&w).unwrap().flatten().map(|e| e.path()) {
                if p.is_dir() { walk.push(p) } else if let Ok(t) = std::fs::read_to_string(&p) { beside.push((p.strip_prefix(&d).unwrap().to_string_lossy().into_owned(), t)) }
            }
        }
        for f in all.iter().filter(|p| p.extension().is_some_and(|e| e == "kicad_sch")) {
            let own = f.file_name().unwrap().to_string_lossy().into_owned();
            let Some((_, text)) = beside.iter().find(|b| b.0 == own) else { continue };
            if !quarter_board::Doc::read(text.as_bytes()).is_ok_and(|d| d.alone()) {
                continue;
            }
            let o = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).arg("bring").arg(f).arg("--json").output().unwrap();
            let said = String::from_utf8(o.stdout).unwrap();
            let files: Vec<(&str, &str)> = std::iter::once((own.as_str(), text.as_str())).chain(beside.iter().filter(|b| b.0 != own).map(|(n, t)| (n.as_str(), t.as_str()))).collect();
            ask::ask("volts files", &f.strip_prefix(&folder).unwrap().to_string_lossy(), &files, if said.trim().is_empty() { "null" } else { said.trim() });
        }
    }
}
