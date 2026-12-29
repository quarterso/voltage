//! Jobs 52, 129, 116, 122, 5, 18, 22 and 61, each from a file or a line through the command to what a person reads: the
//! words, the exit code and the saved page read back. Every capture here is made up unless its test names a real file; the
//! expected numbers are worked by hand next to each assertion.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        // Tests run side by side: a name of its own for each folder, or one test would clear another's.
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-round2-{name}-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn file(&self, name: &str, text: &str) -> &Dir {
        std::fs::create_dir_all(self.0.join(name).parent().unwrap()).unwrap();
        std::fs::write(self.0.join(name), text).unwrap();
        self
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Ran {
    fn said(&self) -> String {
        format!("{}{}", self.out, self.err)
    }
}

fn voltage(args: &[&str], at: &Path) -> Ran {
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(at).output().unwrap();
    Ran { code: o.status.code().unwrap_or(-1), out: String::from_utf8_lossy(&o.stdout).into_owned(), err: String::from_utf8_lossy(&o.stderr).into_owned() }
}

/// The rows of one sheet of a saved workbook, each as its cells by the names in the first row. An empty cell is not in a row.
fn sheet_rows(book: &[u8], sheet: &str) -> Vec<BTreeMap<String, String>> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(book)).unwrap();
    let mut read = |n: &str| {
        let mut s = String::new();
        z.by_name(n).unwrap_or_else(|_| panic!("no {n}")).read_to_string(&mut s).unwrap();
        s
    };
    let names = read("xl/workbook.xml");
    let at = names.split("<sheet name=\"").skip(1).position(|s| s.starts_with(&format!("{sheet}\""))).unwrap_or_else(|| panic!("no sheet {sheet} in {names}"));
    let xml = read(&format!("xl/worksheets/sheet{}.xml", at + 1));
    let cells = |row: &str| -> Vec<(String, String)> {
        row.split("<c r=\"").skip(1).filter_map(|c| {
            let col = c.chars().take_while(char::is_ascii_alphabetic).collect();
            let text = c.split_once("<v>").and_then(|(_, t)| t.split_once("</v>")).or_else(|| c.split_once("<t xml:space=\"preserve\">").and_then(|(_, t)| t.split_once("</t>")))?.0;
            (!text.is_empty()).then(|| (col, text.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">")))
        }).collect()
    };
    let rows: Vec<Vec<(String, String)>> = xml.split("<row ").skip(1).map(cells).collect();
    let head = rows[0].clone();
    rows[1..].iter().map(|r| r.iter().filter_map(|(col, text)| Some((head.iter().find(|h| h.0 == *col)?.1.clone(), text.clone()))).collect()).collect()
}

fn num(row: &BTreeMap<String, String>, col: &str) -> f64 {
    row.get(col).unwrap_or_else(|| panic!("no {col}: {row:?}")).parse().unwrap_or_else(|_| panic!("{col} is no number: {row:?}"))
}

fn near(got: f64, want: f64, by: f64, what: &str) {
    assert!((got - want).abs() <= by, "{what}: got {got}, by hand {want}");
}

// ---------------------------------------------------------------------------------------------------------------------
// Job 52: step a part value, temperature or source (`voltage run DRAWING --step`).

use quarter_schematic::{Item, Placed, Sheet};

/// Parts by their symbol, name, value and the nets of their pins, with the commands of the drawing.
fn asc(parts: &[(&str, &str, &str, &[&str])], commands: &[&str]) -> String {
    let mut s = Sheet::default();
    for (k, (sym, name, value, nets)) in parts.iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(*nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    for (k, t) in commands.iter().enumerate() {
        s.items.push(Item::Text { at: (0, 400 + 48 * k as i32), text: (*t).into(), command: true, look: "Left 2".into() });
    }
    s.write()
}

/// 10 V over R1 = 1 kΩ from a to out, and R2 from out to ground.
fn divider(r2: &str, commands: &[&str]) -> String {
    asc(&[("voltage", "V1", "10", &["a", "0"]), ("res", "R1", "1k", &["a", "out"]), ("res", "R2", r2, &["out", "0"])], commands)
}

/// By hand, V(out) = V1 × R2 / (R1 + R2):
/// R2 of 500 Ω, 1 kΩ, 3 kΩ: 3.333, 5, 7.5 V. V1 of 5 and 20 V with R2 = 1 kΩ: 2.5 and 10 V.
/// R2 = 1 kΩ with tc1 = 0.01 at 27 °C and 127 °C is 1 kΩ and 2 kΩ: 5 and 6.667 V.
/// The file is not changed by a run.
#[test]
fn run_steps_a_part_a_source_and_the_temperature_without_changing_the_file() {
    let d = Dir::new("step");
    d.file("a.asc", &divider("1k", &[".op"])).file("warm.asc", &divider("1k tc1=0.01", &[".op"]));
    let before = std::fs::read(d.0.join("a.asc")).unwrap();
    for (file, step, want) in [
        ("a.asc", "R2=500,1k,3k", &["[R2_value=500] V(a) = 10 V, V(out) = 3.333 V", "[R2_value=1k] V(a) = 10 V, V(out) = 5 V", "[R2_value=3k] V(a) = 10 V, V(out) = 7.5 V"][..]),
        ("a.asc", "v1=5,20", &["[V1=5] V(a) = 5 V, V(out) = 2.5 V", "[V1=20] V(a) = 20 V, V(out) = 10 V"]),
        ("warm.asc", "temp=27,127", &["[temp=27] V(a) = 10 V, V(out) = 5 V", "[temp=127] V(a) = 10 V, V(out) = 6.667 V"]),
    ] {
        let r = voltage(&["run", file, "--step", step], &d.0);
        assert_eq!(r.code, 0, "{}", r.said());
        assert!(r.out.starts_with(&format!("{} runs. At rest:", want.len())), "{}", r.out);
        want.iter().for_each(|w| assert!(r.out.contains(w), "{w}:\n{}", r.out));
        assert!(!r.out.contains("Every run gave the same"), "{}", r.out);
    }
    assert_eq!(std::fs::read(d.0.join("a.asc")).unwrap(), before, "the drawing is the person's");
    // A temperature that nothing depends on: said, and not left for the reader to see.
    let r = voltage(&["run", "a.asc", "--step", "temp=0,85"], &d.0);
    assert!(r.code == 0 && r.out.contains("Every run gave the same numbers: nothing in this circuit depends on temp."), "{}", r.said());
    // Two steps, one inside the other: 2 × 2 runs. 5 V over 1 k and 3 k is 3.75 V.
    let r = voltage(&["run", "a.asc", "--step", "R2=1k,3k", "--step", "V1=5,10"], &d.0);
    assert!(r.out.starts_with("4 runs.") && r.out.contains("[R2_value=3k, V1=5] V(a) = 5 V, V(out) = 3.75 V"), "{}", r.said());
}

/// 5 V through R1 into 100 nF: the time to 63.21 % (3.1606 V) is R × C, 0.5, 1 and 2 ms for 5, 10 and 20 kΩ. The .step line in
/// the drawing itself gives the same as the option. In an AC run the corner of 10 kΩ and 100 nF is 1 / (2π · 1 ms) = 159.2 Hz,
/// and 318.3 Hz with half of the capacitor.
#[test]
fn run_gives_the_meas_of_each_step_and_the_corner_of_each_curve() {
    let d = Dir::new("step-time");
    let rc = |r: &str, more: &[&str]| asc(&[("voltage", "V1", "PULSE(0 5 0 1n 1n 50m 100m)", &["a", "0"]), ("res", "R1", r, &["a", "out"]), ("cap", "C1", "100n", &["out", "0"])], &[&[".tran 0 12m 0 5u", ".meas TRAN t63 WHEN V(out)=3.1606"], more].concat());
    d.file("a.asc", &rc("10k", &[])).file("b.asc", &rc("{X}", &[".param X=10k", ".step param X list 5k 10k 20k"]));
    d.file("ac.asc", &asc(&[("voltage", "V1", "AC 1", &["a", "0"]), ("res", "R1", "10k", &["a", "out"]), ("cap", "C1", "100n", &["out", "0"])], &[".ac dec 100 1 100k"]));
    for (args, name) in [(&["run", "a.asc", "--step", "R1=5k,10k,20k"][..], "R1_value"), (&["run", "b.asc"], "X")] {
        let r = voltage(args, &d.0);
        assert_eq!(r.code, 0, "{}", r.said());
        for (k, ms) in [("5k", 0.5), ("10k", 1.), ("20k", 2.)] {
            let line = r.out.lines().find(|l| l.contains(&format!("t63 [{name}={k}] = "))).unwrap_or_else(|| panic!("{k}: {}", r.out));
            let v = line.split(" = ").nth(1).unwrap();
            let us = v.split_once(' ').map(|(n, u)| n.parse::<f64>().unwrap() * if u == "ms" { 1e3 } else { assert_eq!(u, "µs", "{line}"); 1. }).unwrap();
            near(us, ms * 1e3, 3., "t63 in µs");
        }
    }
    let r = voltage(&["run", "ac.asc", "--step", "C1=50n,100n"], &d.0);
    assert!(r.code == 0 && r.out.contains("V(out) [C1_value=50n]: at most") && r.out.contains("-3 dB at 318.3 Hz") && r.out.contains("-3 dB at 159.2 Hz"), "{}", r.said());
}

/// What cannot be stepped is refused with its reason, and nothing looks like a result: no such part, one value, a value twice,
/// a wave (its DC value has no say in a run in time), a resistor of nothing, and "1M", which SPICE reads as a thousandth.
#[test]
fn run_refuses_a_step_that_would_mislead() {
    let d = Dir::new("step-bad");
    d.file("a.asc", &divider("1k", &[".op"])).file("w.asc", &asc(&[("voltage", "V1", "SINE(0 1 1k)", &["a", "0"]), ("res", "R1", "1k", &["a", "0"])], &[".tran 1m"])).file("empty.asc", "");
    for (file, step, why) in [
        ("a.asc", "R9=1k,2k", "no part R9"), ("a.asc", "R2=1k", "two values"), ("a.asc", "R2=1k,1000", "twice"), ("a.asc", "R2=1k,", "not a number"), ("a.asc", "R2", "NAME=VALUE"),
        ("a.asc", "R2=0,1k", "above 0"), ("a.asc", "R2=1k,1M", "1Meg"), ("a.asc", "R2=nan,1k", "not a number"), ("a.asc", "temp=-300,25", "-273.15"), ("w.asc", "V1=1,2", "not a plain DC value"), ("empty.asc", "R2=1k,2k", "not opened"),
    ] {
        let r = voltage(&["run", file, "--step", step], &d.0);
        assert!(r.code == 2 && r.out.is_empty() && r.err.contains(why), "{step}: {} {}", r.code, r.said());
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Jobs 5 and 18, and the amplifier of job 61: the calculators, from the line to the words, and beside the simulator.

/// The numbers of `voltage calc`, by the name of the output, and the answer of each, from its JSON.
fn calc(args: &[&str]) -> (i32, serde_json::Value, String) {
    let r = voltage(&[&["calc"], args, &["--json"]].concat(), &std::env::temp_dir());
    let j = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("{e}: {}", r.said()));
    (r.code, j, r.said())
}

fn output(j: &serde_json::Value, name: &str) -> (f64, String) {
    let o = j["outputs"].as_array().unwrap().iter().find(|o| o["name"].as_str().unwrap() == name).unwrap_or_else(|| panic!("no {name} in {j}"));
    (o["value"].as_f64().unwrap(), o["verdict"].as_str().unwrap_or("").to_string())
}

/// The plots of a netlist that the simulator works out.
fn simulated(net: &str) -> Vec<quarter_spice::Plot> {
    let c = quarter_spice::Circuit::parse(net, &|_| None).unwrap_or_else(|f| panic!("{f:#?}\n{net}"));
    quarter_spice::run(&c, &std::sync::atomic::AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:#?}\n{net}"))
}

/// The complex V(node) at one frequency.
fn at_hertz(net: &str, node: &str, hz: f64) -> (f64, f64) {
    let p = &simulated(&format!("t\n{net}\n.ac lin 1 {hz:e} {hz:e}\n"))[0];
    let s = p.get(node).unwrap();
    (s.values[0], s.imag[0])
}

const STAGE: [&str; 13] = ["connected=not-inverting", "gain=20", "resistor=10k", "tolerance=1", "gain-bandwidth=10M", "slew=5", "supply=5", "output-rests=2.5", "output-stays-above=0.05", "output-stays-below=0.05", "largest=0.1", "highest=20k", "offset=1m"];

/// Job 5, by hand: a gain of 20 with 10 kΩ needs (20 - 1) × 10 kΩ = 190 kΩ. E96 has 187 and 191: 191 kΩ is nearer. The gain is
/// 1 + 19.1 = 20.1. With 1 % resistors at the most 1 + 19.1 × 1.01 / 0.99 = 20.4859, and with that: band 10 MHz / 20.4859 =
/// 488.1 kHz; swing 2.04859 V, offset 20.4859 mV, room 2.5 - 0.05 - 2.04859 - 0.02049 = 0.38092 V; slew 2π × 20 kHz × 2.04859 V
/// = 0.25743 V/µs. Sources: the ideal op amp and its one-pole gain-bandwidth, worked out from the circuit. The parts that it
/// names, put into the simulator, give 20.1 at a low frequency and 20.1 / √2 at 10 MHz / 20.1.
#[test]
fn calc_gain_stage_goes_from_the_gain_to_parts_that_give_it_and_checks_them() {
    let (code, j, said) = calc(&[&["gain-stage"][..], &STAGE].concat());
    assert_eq!(code, 0, "{said}");
    let rf = output(&j, "Feedback resistor").0;
    near(rf, 191e3, 1e-6, "Rf");
    for (name, want, by, answer) in [("Gain with it", 20.1, 1e-9, ""), ("Gain at the most", 20.4859, 1e-4, ""), ("Works up to", 488.14e3, 10., "PASS"), ("Room left for the swing", 0.38092, 1e-5, "PASS"), ("Slew rate it needs", 0.25743, 1e-5, "PASS")] {
        let (v, a) = output(&j, name);
        near(v, want, by, name);
        assert_eq!(a, answer, "{name}");
    }
    let net = format!("V1 p 0 AC 1\nRg m 0 10k\nRf m out {rf:e}\nE1 a 0 p m 1e6\nRo a b 1k\nCo b 0 {:e}\nE2 out 0 b 0 1", 1. / (2. * std::f64::consts::PI * 10. * 1e3));
    let size = |hz: f64| { let (a, b) = at_hertz(&net, "V(out)", hz); a.hypot(b) };
    near(size(1e3), 20.1, 0.001, "simulated gain");
    near(size(10e6 / 20.1), 20.1 / 2f64.sqrt(), 0.01, "simulated gain at the end of the band");
    // Inverting: 20 × 10 kΩ = 200 kΩ, E96 has exactly that. Its noise gain is 21.
    let mut inverting = STAGE;
    inverting[0] = "connected=inverting";
    let (_, j, _) = calc(&[&["gain-stage"][..], &inverting].concat());
    near(output(&j, "Feedback resistor").0, 200e3, 1e-6, "Rf inverting");
}

/// Each limit fails by itself, a part of the answer that was not given leaves it Not checked, and a gain below 1 is refused.
#[test]
fn calc_gain_stage_fails_each_limit_and_never_passes_a_starting_value() {
    let with = |i: usize, w: &'static str| { let mut s = STAGE; s[i] = w; calc(&[&["gain-stage"][..], &s].concat()) };
    // 1.25 V at the input: 25.6 V wanted of 5 V. A signal to 1 MHz is above the band. 0.1 V/µs is less than 0.257.
    for (i, w, name) in [(10, "largest=1.25", "Room left for the swing"), (11, "highest=1M", "Works up to"), (5, "slew=0.1", "Slew rate it needs")] {
        let (code, j, said) = with(i, w);
        assert!(code == 3 && output(&j, name).1 == "FAIL", "{w}: {said}");
    }
    let (code, j, _) = calc(&[&["gain-stage"][..], &STAGE[..12]].concat());
    assert!(code == 5 && j["verdict"] == "Not checked" && !j.to_string().contains("PASS"), "{j}");
    let r = voltage(&["calc", "gain-stage", "gain=0.5"], &std::env::temp_dir());
    assert!(r.code == 2 && r.err.contains("gain of 1 or more") | r.out.contains("gain of 1 or more"), "{}", r.said());
    let r = voltage(&["calc", "gain-stage"], &std::env::temp_dir());
    assert!(r.out.contains("common-mode range"), "{}", r.said());
}

const MAINS: [&str; 10] = ["rectifier=bridge", "winding=12", "load=1", "mains=50", "one-diode=0.9", "ripple=2", "mains-may=10", "the-regulator=12", "capacitor-may=20", "voltage-without=20"];

/// Job 18, by hand: a bridge at 50 Hz has 100 peaks in a second. C = 1 A / (100 Hz × 2 V) = 5000 µF, and of one that may have
/// 20 % less than is printed 5000 / 0.8 = 6250 µF: 6800 µF of E12, which may be 5440 µF. The peak is 12 × √2 - 2 × 0.9 =
/// 15.171 V. The highest voltage is 12 × √2 × 1.1 × 1.2 = 22.40 V, so a capacitor for 25 V. The lowest is where the simulator
/// has it: a sine less two drops of a diode, 5440 µF and 1 A, with the mains 10 % low. A regulator that needs 0.05 V less
/// than that holds, and one that needs 0.05 V more does not. (0.62 of the winding current: Hammond's guide, see calc_design.rs.)
#[test]
fn calc_mains_supply_counts_the_capacitor_at_its_least_and_says_what_is_not_covered() {
    let (code, j, said) = calc(&[&["mains-supply"][..], &MAINS].concat());
    near(output(&j, "Bulk capacitor").0, 6800e-6, 1e-9, "C");
    near(output(&j, "Peak at the capacitor").0, 15.1706, 1e-3, "peak");
    near(output(&j, "Highest voltage, with high mains").0, 22.401, 1e-3, "highest");
    near(output(&j, "Capacitor rated for").0, 25., 1e-9, "rating");
    let low = output(&j, "Lowest voltage, with low mains").0;
    let net = format!("t\nB1 s 0 V=abs({:e}*sin(314.159265*time))-1.8\nD1 s out DI\n.model DI D(IS=1e-9 N=0.05)\nC1 out 0 5440u IC=13\nI1 out 0 1\n.tran 0 100m 0 10u uic\n", 12. * 2f64.sqrt() * 0.9);
    let plots = simulated(&net);
    let p = &plots[0];
    let least = p.x.iter().zip(&p.get("V(out)").unwrap().values).filter(|(t, _)| **t > 0.05).map(|(_, v)| *v).fold(f64::INFINITY, f64::min);
    near(low, least, 0.06, "lowest voltage beside the simulator");
    // 12 V are needed here: less than that is a FAIL, and the sum says which.
    assert_eq!(code, if low >= 12. { 0 } else { 3 }, "{said}");
    for (need, want) in [(low - 0.05, 0), (low + 0.05, 3)] {
        let need = format!("the-regulator={need}");
        let mut a = MAINS;
        a[7] = &need;
        assert_eq!(calc(&[&["mains-supply"][..], &a].concat()).0, want, "{need}");
    }
    // With the capacitor taken at its printed value, the lowest voltage would be higher: this was a PASS that a real part breaks.
    let mut a = MAINS;
    a[8] = "capacitor-may=0";
    let (_, whole, _) = calc(&[&["mains-supply"][..], &a].concat());
    near(output(&whole, "Bulk capacitor").0, 5600e-6, 1e-9, "C without a tolerance");
    // What this is not. In the words, in the JSON, and before the numbers.
    let r = voltage(&["calc", "mains-supply"], &std::env::temp_dir());
    let said = r.out.to_lowercase();
    for w in ["mains voltage kills", "isolation", "fuse", "inrush", "safety standard", "ripple current"] {
        assert!(said.contains(w) && j["not_covered"].as_str().unwrap().to_lowercase().contains(w), "{w}: {}", r.out);
    }
    assert!(said.find("mains voltage kills").unwrap() < said.find("bulk capacitor").unwrap(), "{}", r.out);
}

/// Job 61, the amplifier, by hand for the margin without a capacitor: Rf = 100 kΩ, Rg = 10 kΩ, 20 pF, 10 MHz, an op amp of
/// 90° (one pole). The network has its pole at 1 / (2π × 9.0909 kΩ × 20 pF) = 875.35 kHz and passes 1/11 below it. The loop
/// 10 MHz / (11 f) / √(1 + (f / 875.35 kHz)²) is 1 where f² (1 + f² / 0.76624) = 0.82645 (MHz²): f² = 0.76624 × (√(1 + 4 ×
/// 0.82645 / 0.76624) - 1) / 2 = 0.50004, f = 0.70714 MHz, and the margin is 90 - atan(0.70714 / 0.87535) = 51.07°.
/// The capacitor that it names is then put into the simulator, with the loop cut open at the output of the op amp.
#[test]
fn calc_feedback_capacitor_gives_the_margin_that_the_simulator_measures() {
    let base = ["feedback-capacitor", "circuit=gain", "feedback-resistor=100k", "resistor=10k", "capacitance=20p", "gain-bandwidth=10M"];
    let (code, j, said) = calc(&[&base[..], &["phase-margin-of=90", "phase-margin-you=65", "capacitor-may=0"]].concat());
    assert_eq!(code, 0, "{said}");
    near(output(&j, "Phase margin without it").0, 51.07, 0.02, "without");
    for (own, want) in [("90", "65"), ("60", "60")] {
        let (code, j, said) = calc(&[&base[..], &[&format!("phase-margin-of={own}"), &format!("phase-margin-you={want}"), "capacitor-may=0"]].concat());
        assert_eq!(code, 0, "{said}");
        let (cf, margin, at) = (output(&j, "Capacitor over the feedback resistor").0, output(&j, "Phase margin with it").0, output(&j, "The loop ends at").0);
        // The op amp: 1e6 with a pole at 10 Hz, and the second pole at 10 MHz × sin(own) × tan(own).
        let second = if own == "90" { 1e12 } else { 10e6 * 60f64.to_radians().sin() * 60f64.to_radians().tan() };
        let pi2 = 2. * std::f64::consts::PI;
        let net = |c: f64| format!("V1 m 0 AC 1\nE1 a 0 0 m 1e6\nR1 a b 1k\nC1 b 0 {:e}\nE2 c 0 b 0 1\nR2 c d 1k\nC2 d 0 {:e}\nE3 o 0 d 0 1\nRf o n 100k\nCf o n {c:e}\nRg n 0 10k\nCi n 0 20p", 1. / (pi2 * 1e4), 1. / (pi2 * 1e3 * second));
        let turn = |c: f64, f: f64| { let (a, b) = at_hertz(&net(c), "V(n)", f); (a.hypot(b), b.atan2(a).to_degrees()) };
        let (size, angle) = turn(cf, at);
        near(size, 1., 2e-3, "the loop at its end");
        near(angle, margin, 0.05, "the margin in the simulator");
        assert!(margin >= want.parse::<f64>().unwrap(), "{said}");
        // The next smaller one of E12 does not do it: found again by walking the simulator to where its loop is 1.
        let smaller = cf / 1.25;
        let (mut a, mut b) = (at / 20., at * 20.);
        for _ in 0..60 { let m = (a * b).sqrt(); if turn(smaller, m).0 > 1. { a = m } else { b = m } }
        assert!(turn(smaller, a).1 < want.parse::<f64>().unwrap(), "a smaller one would do: {said}");
    }
    // 85° of an op amp of 45°: no capacitor does that.
    let (code, _, said) = calc(&[&base[..], &["phase-margin-of=20", "phase-margin-you=89", "capacitor-may=5"]].concat());
    assert!(code == 3, "{said}");
}

/// The margin of the op amp is the one at a gain of 1. So a stage with a gain of 1 and nothing at its minus input (a current
/// into 1 Ω) has that margin. With the pole at f2 = GBW × sin(PM) × tan(PM), the loop GBW / (f √(1 + (f / f2)²)) is 1 at
/// f = GBW × sin(PM), where atan(f / f2) = 90° − PM.
///
/// And by hand, an op amp of 45° (f2 = 7.0711 MHz) with 10 kΩ over 10 kΩ: f² (1 + f² / 50) = 25 (MHz²), so f = 4.2780 MHz
/// and the margin is 90 − atan(4.2780 / 7.0711) = 58.83°: under the 60° asked, so a capacitor is needed.
#[test]
fn calc_feedback_capacitor_has_the_entered_margin_at_a_gain_of_1() {
    for own in [30., 45., 60., 75.] {
        let (code, j, said) = calc(&["feedback-capacitor", "circuit=current", "feedback-resistor=1", "capacitance=1f", "gain-bandwidth=10M", &format!("phase-margin-of={own}"), "phase-margin-you=20", "capacitor-may=0"]);
        assert_eq!(code, 0, "{said}");
        near(output(&j, "Phase margin without it").0, own, 0.02, "a gain of 1");
    }
    let (code, j, said) = calc(&["feedback-capacitor", "circuit=gain", "feedback-resistor=10k", "resistor=10k", "capacitance=1f", "gain-bandwidth=10M", "phase-margin-of=45", "phase-margin-you=60", "capacitor-may=0"]);
    assert_eq!(code, 0, "{said}");
    near(output(&j, "Phase margin without it").0, 58.83, 0.02, "without");
    assert!(output(&j, "Capacitor over the feedback resistor").0 > 0., "{said}");
}

// ---------------------------------------------------------------------------------------------------------------------
// Job 129: statistics across units (`voltage units`).

fn boards(n: &[&str]) -> Vec<String> {
    n.iter().map(|n| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/units").join(n).display().to_string()).collect()
}

/// The made-up boards of tests/data/units. The means of their 200 samples, summed in Python: 3.29, 3.31, 3.36 and 3.45 V. Of the
/// first three: mean 3.32 V, s = √((30² + 10² + 40²) / 2) = 36.056 mV, and the nearer limit, 3.4 V, is 80 mV away, 2.2188 s. Of
/// all four: mean 3.3525 V, s = √((62.5² + 42.5² + 7.5² + 97.5²) / 3) = 71.36 mV, and board-04 is 50 mV over 3.4 V: the worst
/// unit, and a FAIL. Each has 40 mV from peak to peak.
#[test]
fn units_gives_the_worst_unit_the_spread_and_the_margin() {
    let d = Dir::new("units");
    let run = |b: &[&str], more: &[&str]| { let b = boards(b); voltage(&[&["units"], &b.iter().map(String::as_str).collect::<Vec<_>>()[..], more].concat(), &d.0) };
    let r = run(&["board-01", "board-02", "board-03"], &["--json"]);
    assert_eq!(r.code, 0, "{}", r.said());
    let j: serde_json::Value = serde_json::from_str(&r.out).unwrap();
    let m = &j["across"][0];
    let v = |k: &str| m[k].as_f64().unwrap();
    near(v("mean"), 3.32, 1e-6, "mean of the units");
    near(v("s"), 0.0360555, 1e-6, "s");
    near(v("margin"), 0.04, 1e-6, "margin");
    near(v("nearer_limit_in_s"), 2.2188, 1e-3, "s to the limit");
    assert_eq!((m["n"].as_u64(), m["worst"][0].as_str()), (Some(3), Some("board-03")));
    // The peak to peak values are equal, so all are the worst and there is no distance in s.
    let p = &j["across"][1];
    assert!(p["worst"].as_array().unwrap().len() == 3 && p["s"].as_f64().unwrap() < 1e-12, "{p}");

    let r = run(&["board-01", "board-02", "board-03", "board-04"], &["--to", "u.html", "--to", "u.xlsx"]);
    assert_eq!(r.code, 3, "{}", r.said());
    assert!(r.out.contains("4 units, 3.29 V to 3.45 V, mean 3.35") && r.out.contains(" V, s 71.36 mV. Worst: board-04, -50.0 mV to the limit"), "{}", r.out);
    assert!(r.out.contains("[FAIL]        board-04 rail.csv CH1 Mean"), "{}", r.out);
    let rows = sheet_rows(&std::fs::read(d.0.join("u.xlsx")).unwrap(), "Across units");
    assert_eq!((rows[0]["Worst unit"].as_str(), rows[0]["Spread s"].as_str(), rows[0]["Units"].parse::<f64>()), ("board-04", "71.36 mV", Ok(4.)));
    assert!(std::fs::read_to_string(d.0.join("u.html")).unwrap().contains("Across units"));
    // The folder that holds them all: board-05 has no unit in its header, so it is not checked, and is not one of the four.
    let r = run(&[""], &[]);
    assert!(r.code == 3 && r.out.contains("4 units, ") && r.out.contains("[not checked] board-05"), "{}", r.said());
}

/// One unit has no spread; a copy and a retest are no second unit; a folder without a capture is not left out in silence;
/// limits that differ, or none, are refused.
#[test]
fn units_never_counts_what_is_not_one_more_unit() {
    let d = Dir::new("units-bad");
    let read = |b: &str, f: &str| std::fs::read_to_string(Path::new(&boards(&[b])[0]).join(f)).unwrap();
    let (one, two, limits) = (read("board-01", "rail.csv"), read("board-02", "rail.csv"), read("board-01", "limits.txt"));
    let run = |a: &[&str]| voltage(&[&["units"], a].concat(), &d.0);
    d.file("one/rail.csv", &one).file("one/limits.txt", &limits);
    let r = run(&["one"]);
    assert!(r.code == 5 && r.out.contains("one unit has no spread") && r.out.contains("A spread needs two or more"), "{}", r.said());
    d.file("copy/rail.csv", &one).file("copy/limits.txt", &limits);
    let r = run(&["one", "copy"]);
    assert!(r.code == 5 && r.out.contains("byte for byte") && r.out.contains("1 of 2 units measured") && r.out.contains(": 1 unit, "), "{}", r.said());
    d.file("s1/rail.csv", &one).file("s1/setup.txt", "Unit: SN 7\n").file("s2/rail.csv", &two).file("s2/setup.txt", "Unit: sn 7\n").file("l.txt", &limits);
    let r = run(&["s1", "s2", "--limits", "l.txt"]);
    assert!(r.code == 5 && r.out.contains("the same serial as s1"), "{}", r.said());
    d.file("s2/setup.txt", "Unit: SN 8\n");
    assert_eq!(run(&["s1", "s2", "--limits", "l.txt"]).code, 0);
    // No capture, and a capture that is cut: that unit is not checked, and the others are not a PASS of all.
    d.file("none/readme.txt", "nothing here");
    let r = run(&["s1", "s2", "none", "--limits", "l.txt"]);
    assert!(r.code == 5 && r.out.contains("[not checked] none") && r.out.contains("[not read]    none"), "{}", r.said());
    d.file("other/rail.csv", &two).file("other/limits.txt", "CH1 mean 3.2..3.5 V\n").file("bare/rail.csv", &two);
    for (a, why) in [(&["one", "other"][..], "different limits"), (&["one", "bare"], "different limits"), (&["bare"], "There are no limits"), (&["one", "one"], "given twice"), (&["nowhere"], "not opened"), (&[], "usage")] {
        let r = run(a);
        assert!(r.code == 2 && r.err.contains(why), "{a:?}: {} {}", r.code, r.said());
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Job 116: voltages at rest of a schematic, to compare with the board (`voltage bring --measured`).

/// 5 V over R1 = 10 kΩ and R2 = 20 kΩ: OUT = 5 × 20 / 30 = 3.33333 V.
fn schematic(d: &Dir) {
    let mut s = quarter_board::Doc::new();
    for l in ["place R at 50.8,50.8 value 10k", "place R at 76.2,50.8 value 20k", "power +5V at R1.1", "label OUT at R1.2", "label OUT at R2.1", "power GND at R2.2"] {
        s.say(l).unwrap_or_else(|e| panic!("{l}: {e}"));
    }
    d.file("a.kicad_sch", s.text());
}

/// The table to fill in has OUT = 3.333333 V. Filled in, with ± 5 % (3.16667 to 3.5 V) and a meter of 0.5 % + 2 counts:
/// 3.30 V holds. 3.00 V is outside. 3.17 V is 3.3 mV inside, and the meter may be off by 0.5 % × 3.17 + 0.02 = 35.9 mV:
/// Not checked. 3300 mV in a column of mV is the same as 3.30 V.
#[test]
fn bring_holds_what_was_measured_on_the_board_beside_the_voltages_at_rest() {
    let d = Dir::new("rest");
    schematic(&d);
    let r = voltage(&["bring", "a.kicad_sch", "--sheet", "bench.csv"], &d.0);
    assert_eq!(r.code, 0, "{}", r.said());
    let table = std::fs::read_to_string(d.0.join("bench.csv")).unwrap();
    assert!(table.starts_with("Net,Worked out (V),Measured (V),Meter ±\n") && table.contains("\nOUT,3.333333,,\n"), "{table}");
    let filled = |v: &str| table.replace("OUT,3.333333,,", &format!("OUT,3.333333,{v},0.5 % + 2 d")).replace("+5V,5,,", "+5V,5,5.01,0.5 % + 2 d");
    let run = |t: &str, more: &[&str]| { d.file("t.csv", t); voltage(&[&["bring", "a.kicad_sch", "--measured", "t.csv"], more].concat(), &d.0) };
    let tol = ["--tol", "5 %"];
    for (v, code, word) in [("3.30", 0, "[PASS]        OUT Voltage at rest is 3.30 V"), ("3.00", 3, "[FAIL]        OUT Voltage at rest is 3.00 V"), ("3.17", 5, "The error of the meter reaches over the limit"), ("", 5, "It was not measured"), ("3.3x", 5, "is not a number"), ("3.3 mA", 5, "in A, not in volts")] {
        let r = run(&filled(v), &tol);
        assert!(r.code == code && r.out.contains(word), "{v}: {} {}", r.code, r.said());
    }
    let r = run(&filled("3.30"), &["--tol", "5 %", "--report", "p.xlsx", "--report", "p.html"]);
    assert!(r.code == 0 && r.out.contains("2 of 2 nets measured") && r.out.contains("+5V: worked out 5.00 V, measured 5.01 V, difference 10.0 mV. A supply"), "{}", r.said());
    let rows = sheet_rows(&std::fs::read(d.0.join("p.xlsx")).unwrap(), "Worked out beside measured");
    let out = rows.iter().find(|r| r["Net"] == "OUT").unwrap();
    assert_eq!((out["Worked out"].as_str(), out["Measured"].as_str()), ("3.333 V", "3.30 V"));
    let r = run("Net;Measured (mV);Meter ±\nout;3300;10 mV\n", &["--tol", "50 mV", "--json"]);
    let j: serde_json::Value = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("{e} {}", r.said()));
    assert!(r.code == 0 && (j["nets"][0]["measured"].as_f64().unwrap() - 3.3).abs() < 1e-12 && j["not_measured"][0] == "+5V", "{j}");
}

/// Nothing passes that was not compared: no tolerance, no unit, a net that is not there, the ground. A table that is no table
/// is refused, and a table that somebody filled in is not written over.
#[test]
fn bring_does_not_pass_a_net_that_it_could_not_compare() {
    let d = Dir::new("rest-bad");
    schematic(&d);
    let run = |t: &str, more: &[&str]| { d.file("t.csv", t); voltage(&[&["bring", "a.kicad_sch", "--measured", "t.csv"], more].concat(), &d.0) };
    let tol = ["--tol", "5 %"];
    for (t, more, why) in [("Net,Measured (V)\nOUT,3.3\n", &[][..], "How far it may be off was not given"), ("Net,Measured\nOUT,3.3\n", &tol, "It has no unit"), ("Net,Measured (V)\nVBAT,3.3\n", &tol, "no net of this name"), ("Net,Measured (V)\nGND,0\n", &tol, "measured against"), ("Net,Measured (V)\nOUT,nan\n", &tol, "not a number"), ("Net,Measured (V),Meter ±\nOUT,3.3,good\n", &tol, "is not understood")] {
        let r = run(t, more);
        assert!(r.code == 5 && r.out.contains(why) && !r.out.contains("[PASS]"), "{t}: {} {}", r.code, r.said());
    }
    for (t, more, why) in [("", &tol[..], "no header"), ("Net,Measured (V)\n", &tol, "no row"), ("Net,Measured (A)\nOUT,3\n", &tol, "not in volts"), ("Net,Measured (V)\nOUT,3.3\n", &["--tol", "5"], "not a tolerance")] {
        let r = run(t, more);
        assert!(r.code == 2 && r.err.contains(why), "{t}: {} {}", r.code, r.said());
    }
    assert_eq!(voltage(&["bring", "a.kicad_sch", "--sheet", "t.csv"], &d.0).code, 2, "the table is there already");
}

// ---------------------------------------------------------------------------------------------------------------------
// Job 122: sleep-state check, rails and current of each low-power state (`voltage states`).

/// 10 ksample/s: (from ms, to ms, current in µA). The current goes m, m + 6 %, m, m - 6 % and the rail 3.30, 3.31, 3.30, 3.29 V.
fn sleeping(parts: &[(usize, usize, f64)]) -> String {
    let mut s = "Time (s),3V3 (V),I(BAT) (A)\n".to_string();
    for (from, to, ua) in parts {
        for i in from * 10..to * 10 {
            let k = [0., 1., 0., -1.][i % 4];
            s += &format!("{:.4},{:.2},{:.4e}\n", i as f64 * 1e-4, 3.3 + 0.01 * k, ua * 1e-6 * (1. + 0.06 * k));
        }
    }
    s
}

const TWO: &str = "accuracy 1 %\nstate Sleep: board.csv from 1 ms to 49 ms\n3V3 mean 3.2..3.4 V\nI(BAT) mean <= 20 uA\nstate Deep sleep: board.csv from 51 ms to 99 ms\n3V3 mean 3.2..3.4 V\nI(BAT) mean <= 5 uA\n";

/// Sleep at 15 µA for 50 ms and deep sleep at 3 µA for 50 ms, by construction. 15 ≤ 20 and 3 ≤ 5 hold. The mean over both,
/// 9 µA, is in neither state. With a limit of 0.5 µA for deep sleep it fails there and only there.
#[test]
fn states_measures_the_rail_and_the_current_in_the_time_of_each_state() {
    let d = Dir::new("states");
    d.file("board.csv", &sleeping(&[(0, 50, 15.), (50, 100, 3.)])).file("states.txt", TWO);
    let r = voltage(&["states", ".", "--json"], &d.0);
    let j: serde_json::Value = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("{e} {}", r.said()));
    assert_eq!(r.code, 0, "{j}");
    let mean = |state: &str, ch: &str| j["measured"].as_array().unwrap().iter().find(|m| m["state"] == state && m["channel"] == ch).unwrap()["mean"].as_f64().unwrap();
    near(mean("Sleep", "I(BAT)"), 15e-6, 2e-8, "sleep current");
    near(mean("Deep sleep", "I(BAT)"), 3e-6, 1e-8, "deep sleep current");
    near(mean("Sleep", "3V3"), 3.3, 1e-3, "rail");
    d.file("states.txt", &TWO.replace("<= 5 uA", "<= 0.5 uA"));
    let r = voltage(&["states", ".", "--to", "s.html", "--to", "s.xlsx"], &d.0);
    assert!(r.code == 3 && r.out.contains("[FAIL]        Deep sleep board.csv I(BAT) Mean") && r.out.contains("[PASS]        Sleep board.csv I(BAT) Mean"), "{}", r.said());
    let rows = sheet_rows(&std::fs::read(d.0.join("s.xlsx")).unwrap(), "Rails and current of each state");
    assert!(rows.iter().any(|r| r["State"] == "Deep sleep" && r["Channel"] == "I(BAT)" && r["Mean"] == "3.00 µA"), "{rows:?}");
}

/// The capture has no sample between 20 and 38 ms, as when the logger dropped a block: the board may have drawn anything in
/// it. Nothing over the time of the first state can pass, and the second state, which has every sample, is judged as before.
/// The mean of what is left is 15 µA and was a PASS.
#[test]
fn states_does_not_pass_a_state_with_a_hole_in_its_time() {
    let d = Dir::new("states-hole");
    d.file("board.csv", &sleeping(&[(0, 20, 15.), (38, 50, 15.), (50, 100, 3.)])).file("states.txt", TWO);
    let r = voltage(&["states", "."], &d.0);
    assert_eq!(r.code, 5, "{}", r.said());
    for ch in ["3V3", "I(BAT)"] {
        assert!(r.out.contains(&format!("[not checked] Sleep board.csv {ch} Mean")) && r.out.contains(&format!("[PASS]        Deep sleep board.csv {ch} Mean")), "{ch}: {}", r.said());
    }
    assert!(r.out.contains("There is no sample from 19.9 ms to 38.0 ms"), "{}", r.said());
    // A state that begins in the hole has the rest of it in its time.
    d.file("states.txt", &TWO.replace("from 1 ms to 49 ms", "from 30 ms to 49 ms"));
    let r = voltage(&["states", "."], &d.0);
    assert!(r.code == 5 && r.out.contains("[not checked] Sleep board.csv I(BAT) Mean"), "{}", r.said());
    // One that begins with the first sample behind it is whole.
    d.file("states.txt", &TWO.replace("from 1 ms to 49 ms", "from 38 ms to 49 ms"));
    let r = voltage(&["states", "."], &d.0);
    assert!(r.code == 0 && r.out.contains("[PASS]        Sleep board.csv I(BAT) Mean"), "{}", r.said());
    // A peak that was seen over its limit has failed, hole or not.
    d.file("states.txt", &TWO.replace("I(BAT) mean <= 20 uA", "I(BAT) highest <= 10 uA"));
    let r = voltage(&["states", "."], &d.0);
    assert!(r.code == 3 && r.out.contains("[FAIL]        Sleep board.csv I(BAT) Max is at least 15.9 µA"), "{}", r.said());
}

/// The same sleep of 15 µA behind 5 ms of 100 mA in one capture. The scope is good to 1 % of its range, 1 mA, so nobody can
/// say from this file that the sleep current is under 20 µA. It was a PASS as long as the range was that of the quiet part.
#[test]
fn states_does_not_pass_a_small_current_beside_a_high_peak() {
    let d = Dir::new("states-range");
    d.file("board.csv", &sleeping(&[(0, 5, 100_000.), (5, 100, 15.)])).file("states.txt", "accuracy 1 %\nstate Sleep: board.csv from 10 ms to 90 ms\n3V3 mean 3.2..3.4 V\nI(BAT) mean <= 20 uA\n");
    let r = voltage(&["states", "."], &d.0);
    assert!(r.code == 5 && r.out.contains("[not checked] Sleep board.csv I(BAT) Mean") && r.out.contains("[PASS]        Sleep board.csv 3V3 Mean"), "{}", r.said());
}

/// The board draws 5 mA in its sleep, 250 times the limit of 20 µA, and the probe is the wrong way round: -5 mA is under every
/// max, and it was a PASS. A battery that may be charged gets a range: -5.3 to -4.7 mA lies in -10 mA to 20 µA.
#[test]
fn states_does_not_pass_a_sleep_current_below_zero() {
    let d = Dir::new("states-turned");
    let text = "accuracy 1 %\nstate Sleep: board.csv\n3V3 mean 3.2..3.4 V\nI(BAT) mean <= 20 uA\n";
    d.file("board.csv", &sleeping(&[(0, 50, -5000.)])).file("states.txt", text);
    let r = voltage(&["states", "."], &d.0);
    assert!(r.code == 5 && r.out.contains("[not checked] Sleep board.csv I(BAT) Mean") && r.out.contains("the wrong way round") && r.out.contains("[PASS]        Sleep board.csv 3V3 Mean"), "{}", r.said());
    // The same in a part of the capture.
    d.file("states.txt", &text.replace("board.csv", "board.csv from 10 ms to 40 ms"));
    let r = voltage(&["states", "."], &d.0);
    assert!(r.code == 5 && r.out.contains("the wrong way round"), "{}", r.said());
    d.file("states.txt", &text.replace("<= 20 uA", "-10..0.02 mA"));
    let r = voltage(&["states", "."], &d.0);
    assert_eq!(r.code, 0, "{}", r.said());
}

/// A state without a limit on its rail or on its current, one that the capture does not hold, and one without a file are Not
/// checked. States that overlap, repeat, or run backwards are refused.
#[test]
fn states_is_not_checked_or_refused_when_a_state_is_not_whole() {
    let d = Dir::new("states-bad");
    d.file("board.csv", &sleeping(&[(0, 50, 15.), (50, 100, 3.)]));
    let run = |t: &str| { d.file("states.txt", t); voltage(&["states", "."], &d.0) };
    let sleep = "state Sleep: board.csv from 1 ms to 49 ms\n";
    for (t, why) in [
        (format!("{sleep}I(BAT) mean <= 20 uA\n"), "There is no limit in V"), (format!("{sleep}3V3 mean 3.2..3.4 V\n"), "There is no limit in A"),
        (TWO.replace("99 ms", "200 ms"), "It does not hold the whole state"), (TWO.replace("Deep sleep: board.csv", "Deep sleep: gone.csv"), "There is no capture gone.csv"),
        (TWO.replace("I(BAT) mean <= 5", "I(VDD) mean <= 5"), "no I(VDD)"), (TWO.replace("from 1 ms to 49 ms", "from 1.0 ms to 1.01 ms"), "too few samples"),
    ] {
        let r = run(&t);
        assert!(r.code == 5 && r.out.contains(why), "{t}: {} {}", r.code, r.said());
    }
    for (t, why) in [
        (TWO.replace("51 ms", "40 ms"), "it lies over Sleep"), (TWO.replace("Deep sleep", "sleep"), "twice"), (TWO.replace("99 ms", "50 ms"), "ends before"), (TWO.replace("99 ms", "99"), "with its unit"),
        ("3V3 mean 3.2..3.4 V\n".into(), "no line such as"), (TWO.replace("mean <= 5", "meen <= 5"), "errors"), (String::new(), "no line such as"),
    ] {
        let r = run(&t);
        assert!(r.code == 2 && r.err.contains(why) && r.out.is_empty(), "{t}: {} {}", r.code, r.said());
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Job 22: 50 ohm trace width on a stackup (`voltage impedance`).

/// The real board Glasgow revC3 (tests/data/real-kicad): F.Cu of 35 µm, 0.48 mm of FR4 with 4.5, In1.Cu a power layer, and the
/// same from below. Hammerstad and Jensen's formulas, typed again in Python: 0.867 mm. The older closed formula of the
/// textbooks (B = 377 π / (2 · 50 · √4.5) = 5.583, w/h = 2/π (B - 1 - ln(2B - 1) + 3.5/9 (ln(B - 1) + 0.39 - 0.61/4.5)) =
/// 1.881), from memory, gives 0.903 mm for thin copper and about 0.05 mm less for 35 µm: 0.855 mm.
#[test]
fn impedance_gives_the_width_of_50_ohms_on_a_real_board() {
    let board = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/real-kicad/glasgow-revC3/glasgow.kicad_pcb")).unwrap();
    let d = Dir::new("ohms");
    let run = |t: &str, more: &[&str]| { d.file("b.kicad_pcb", t); voltage(&[&["impedance", "b.kicad_pcb", "--json"], more].concat(), &d.0) };
    let layers = |r: &Ran| -> Vec<(String, Option<f64>, String)> { let j: serde_json::Value = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("{e} {}", r.said())); j["layers"].as_array().unwrap().iter().map(|l| (l["layer"].as_str().unwrap().into(), l["width_mm"].as_f64(), l["not_checked"].as_str().unwrap_or("").into())).collect() };
    let r = run(&board, &[]);
    let l = layers(&r);
    assert_eq!((r.code, l.len()), (0, 2), "{}", r.said());
    for (l, name) in l.iter().zip(["F.Cu", "B.Cu"]) {
        assert_eq!(l.0, name);
        near(l.1.unwrap(), 0.867, 0.001, name);
    }
    let r = voltage(&["impedance", "b.kicad_pcb"], &d.0);
    assert!(r.out.contains("F.Cu: 0.867 mm wide, microstrip over In1.Cu") && r.out.contains("solder mask"), "{}", r.out);
    // In2.Cu as a layer of signals: it lies in the middle between In1.Cu and B.Cu, and `voltage calc stripline` knows that case.
    let inside = board.replace("(2 \"In2.Cu\" power)", "(2 \"In2.Cu\" signal)");
    let r = run(&inside, &[]);
    assert!(r.code == 5 && layers(&r).iter().any(|l| l.0 == "In2.Cu" && l.1.is_none() && l.2.contains("--plane B.Cu")), "{}", r.said());
    let r = run(&inside, &["--plane", "B.Cu"]);
    let (code, j, _) = calc(&["stripline", "impedance=50", "from=0.995mm", "copper=1", "dielectric=4.5"]);
    assert_eq!((r.code, code), (0, 0));
    near(layers(&r).iter().find(|l| l.0 == "In2.Cu").unwrap().1.unwrap(), j["outputs"][0]["value"].as_f64().unwrap() * 1e3, 0.005, "In2.Cu");
}

/// A layer without a plane, a thickness or a constant has no width; a board without a stackup, and a file that is no board or
/// is cut, are refused.
#[test]
fn impedance_does_not_guess_what_the_board_does_not_say() {
    let board = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/real-kicad/glasgow-revC3/glasgow.kicad_pcb")).unwrap();
    let d = Dir::new("ohms-bad");
    let run = |t: &str, more: &[&str]| { d.file("b.kicad_pcb", t); voltage(&[&["impedance", "b.kicad_pcb"], more].concat(), &d.0) };
    for (from, to, why) in [("(1 \"In1.Cu\" power)", "(1 \"In1.Cu\" signal)", "is not called a plane"), ("(material \"FR4\") (epsilon_r 4.5)", "(material \"FR4\")", "no dielectric constant"), ("(thickness 0.48)", "", "no thickness"), ("(type \"copper\") (thickness 0.035)", "(type \"copper\") (thickness 0)", "no thickness"), ("(epsilon_r 4.5)", "(epsilon_r nan)", "no dielectric constant")] {
        let r = run(&board.replace(from, to), &[]);
        assert!(r.code == 5 && r.out.contains(why), "{to}: {} {}", r.code, r.said());
    }
    let r = run(&board, &["--ohms", "300"]);
    assert!(r.code == 5 && r.out.contains("no width gives it here"), "{}", r.said());
    for (t, more, why) in [(board.replace("(stackup", "(stackdown"), &[][..], "no stackup"), (board[..board.len() / 2].to_string(), &[], "b.kicad_pcb"), (String::new(), &[], "b.kicad_pcb"), ("(kicad_sch)".into(), &[], "not a KiCad board"), (board.clone(), &["--ohms", "zero"], "not an impedance"), (board.clone(), &["--plane", "In9.Cu"], "no copper layer In9.Cu")] {
        let r = run(&t, more);
        assert!(r.code == 2 && r.err.contains(why) && r.out.is_empty(), "{why}: {} {}", r.code, r.said());
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Job 61: loop compensation of a regulator (`voltage compensate`).

/// A sweep of 10 / (1 + j f / 1 kHz), 40 points in a decade from 100 Hz to 1 MHz: a stage in current mode.
fn one_pole(turned: f64) -> String {
    (0..=160).fold("Frequency (Hz),Gain (dB),Phase (deg)\n".to_string(), |s, i| {
        let f = 100. * 10f64.powf(f64::from(i) / 40.);
        s + &format!("{f},{},{}\n", 20. - 10. * (1. + (f / 1e3).powi(2)).log10(), turned - (f / 1e3).atan().to_degrees())
    })
}

/// By hand, 10 kHz and 60°: the plant has 20 - 10 log(101) = -0.0432 dB and -84.29°. Boost 60 - 90 + 84.29 = 54.29°: type II
/// with K = tan(54.29 / 2 + 45) = 3.1043. G = 10^(0.0432 / 20) = 1.00499. With R1 = 10 kΩ: C2 = 1 / (2π · 10 kHz · 1.00499 ·
/// 3.1043 · 10 kΩ) = 510.1 pF, C1 = C2 (K² - 1) = 4.406 nF, R2 = K / (2π · 10 kHz · C1) = 11.21 kΩ. Bought: 470 pF, 4.7 nF,
/// 11.3 kΩ. The same loop in complex numbers in Python, with 10 MHz and 3.3 kΩ to ground: crossover 10.162 kHz, 61.80°, and
/// at the worst of all corners of 1 % and 10 %, 58.84° between 9.860 and 10.485 kHz.
#[test]
fn compensate_gives_parts_that_can_be_bought_and_the_margin_that_they_leave() {
    let d = Dir::new("loop");
    d.file("plant.csv", &one_pole(0.));
    let base = ["compensate", "plant.csv", "--crossover", "10k", "--margin", "60"];
    let amp = ["--gbw", "10M", "--bottom", "3.3k"];
    let r = voltage(&[&base[..], &amp, &["--least", "50", "--json"]].concat(), &d.0);
    let j: serde_json::Value = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("{e} {}", r.said()));
    assert_eq!((r.code, j["verdict"].as_str(), j["type"].as_str()), (0, Some("PASS"), Some("II")), "{j}");
    let n = |a: &str, b: &str| if b.is_empty() { j[a].as_f64().unwrap() } else { j[a][b].as_f64().unwrap() };
    for (a, b, want, part) in [("exact", "C2", 510.14e-12, 1e-3), ("exact", "C1", 4.4060e-9, 1e-3), ("exact", "R2", 11213.5, 1e-3), ("parts", "C2", 470e-12, 1e-9), ("parts", "C1", 4.7e-9, 1e-9), ("parts", "R2", 11.3e3, 1e-9), ("crossover_hz", "", 10162., 2e-3), ("phase_margin_deg", "", 61.80, 2e-3), ("worst_phase_margin_deg", "", 58.84, 2e-3), ("crossover_from_hz", "", 9860., 3e-3), ("crossover_to_hz", "", 10485., 3e-3)] {
        near(n(a, b), want, want * part, &format!("{a} {b}"));
    }
    // 59° have to be left: the worst corner has 58.84. Without the amplifier, or without a limit, nothing is a PASS.
    let run = |more: &[&str]| voltage(&[&base[..], more].concat(), &d.0);
    let r = run(&[&amp[..], &["--least", "59"]].concat());
    assert!(r.code == 3 && r.out.starts_with("FAIL"), "{}", r.said());
    for (more, why) in [(&["--least", "50"][..], "gain-bandwidth"), (&["--gbw", "10M", "--least", "50"], "minus input to ground"), (&amp, "was not given (--least)")] {
        let r = run(more);
        assert!(r.code == 5 && r.out.starts_with("Not checked") && r.out.contains(why), "{}", r.said());
    }
}

/// The filter of a buck in voltage mode as a drawing: 10 µH, 100 µF with 30 mΩ, 1 Ω. At 20 kHz it has -23.15 dB and -153.24°
/// (complex numbers in Python), so 60° need 123.24° of boost: type III, K = tan²(123.24 / 4 + 45) = 15.64. Bought: R2 39.2 kΩ,
/// C1 820 pF, C2 56 pF, R3 681 Ω, C3 2.7 nF. The whole loop is then built in the simulator, with an amplifier of 10 MHz, cut
/// open and measured at the crossover that the command names (18.96 kHz, 56.83°).
#[test]
fn compensate_closes_the_loop_of_a_drawing_as_the_simulator_measures_it() {
    let d = Dir::new("loop-buck");
    d.file("buck.asc", &asc(&[("voltage", "V1", "AC 1", &["ctrl", "0"]), ("ind", "L1", "10u", &["ctrl", "out"]), ("cap", "C1", "100u", &["out", "e"]), ("res", "R1", "30m", &["e", "0"]), ("res", "R2", "1", &["out", "0"])], &[".ac dec 200 100 1Meg"]));
    let r = voltage(&["compensate", "buck.asc", "--from", "V(ctrl)", "--node", "V(out)", "--crossover", "20k", "--margin", "60", "--gbw", "10M", "--bottom", "3.3k", "--least", "45", "--json"], &d.0);
    let j: serde_json::Value = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("{e} {}", r.said()));
    assert_eq!((r.code, j["type"].as_str()), (0, Some("III")), "{j}");
    let p = |n: &str| j["parts"][n].as_f64().unwrap();
    for (n, want) in [("R1", 10e3), ("R2", 39.2e3), ("R3", 681.), ("C1", 820e-12), ("C2", 56e-12), ("C3", 2.7e-9)] {
        near(p(n), want, want * 1e-6, n);
    }
    let (f, pm) = (j["crossover_hz"].as_f64().unwrap(), j["phase_margin_deg"].as_f64().unwrap());
    near(f, 18960.6, 20., "crossover");
    near(pm, 56.83, 0.05, "phase margin");
    near(j["worst_phase_margin_deg"].as_f64().unwrap(), 52.12, 0.1, "worst corner");
    let net = format!("V1 ctrl 0 AC 1\nL1 ctrl out 10u\nC9 out e 100u\nR9 e 0 30m\nR8 out 0 1\nE1 b 0 out 0 1\nR1 b m {:e}\nRb m 0 3.3k\nR3 b y {:e}\nC3 y m {:e}\nR2 m z {:e}\nC1 z q {:e}\nC2 m q {:e}\nE2 u 0 0 m 1e6\nR7 u v 1k\nC7 v 0 {:e}\nE3 q 0 v 0 1", p("R1"), p("R3"), p("C3"), p("R2"), p("C1"), p("C2"), 1. / (2. * std::f64::consts::PI * 1e3 * 10.));
    // V(q) is minus the loop gain, so its angle is the margin.
    let (a, b) = at_hertz(&net, "V(q)", f);
    near(a.hypot(b), 1., 3e-3, "the loop gain at the crossover, simulated");
    near(b.atan2(a).to_degrees(), pm, 0.1, "the phase margin, simulated");
}

/// A plant that inverts, a margin plot, a crossover outside of the sweep, more boost than there is, a cut or empty file.
#[test]
fn compensate_refuses_what_is_not_a_plant() {
    let d = Dir::new("loop-bad");
    let run = |t: &str, f: &str, m: &str| { d.file("p.csv", t); voltage(&["compensate", "p.csv", "--crossover", f, "--margin", m, "--gbw", "10M", "--bottom", "none", "--least", "40"], &d.0) };
    let good = one_pole(0.);
    let far = good.lines().skip(1).fold("Frequency (Hz),Gain (dB),Phase (deg)\n".to_string(), |s, l| { let v: Vec<f64> = l.split(',').map(|v| v.parse().unwrap()).collect(); s + &format!("{},{},{}\n", v[0], v[1], v[2] * 2.4) });
    for (t, f, m, why) in [(one_pole(180.), "10k", "60", "not near 0°"), (good.replace("Phase (deg)", "Phase margin (deg)"), "10k", "60", "called a margin"), (good.clone(), "5M", "60", "is not in it"), (good.clone(), "10k", "0", "not a number above 0"), (good.clone(), "10k", "150", "from 10° to 120°"), (far, "100k", "90", "of boost are needed"), (String::new(), "10k", "60", "no column"), ("Frequency (Hz),Gain (dB),Phase (deg)\n100,1,1\n".into(), "10k", "60", "fewer than two points")] {
        let r = run(&t, f, m);
        assert!(r.code == 2 && r.err.contains(why) && r.out.is_empty(), "{why}: {} {}", r.code, r.said());
    }
    // Cut in the middle of a row: a loop is worked out, and it is no PASS.
    let r = run(&good[..good.len() - 9], "10k", "60");
    assert!(r.code == 5 && r.out.starts_with("Not checked"), "{} {}", r.code, r.said());
}

// ---------------------------------------------------------------------------------------------------------------------
// `voltage fit` on a curve whose residuals are only rounding.

/// 5 V · e^(-t / 1 ms), 500 points of 10 µs, with `more` added.
fn decay(more: impl Fn(f64) -> f64) -> String {
    (0..500).fold("t (s),v (V)\n".to_string(), |s, i| { let t = f64::from(i) * 1e-5; s + &format!("{t:.5},{:.12}\n", 5. * (-t / 1e-3).exp() + more(t)) })
}

/// Residuals of 5e-7 V, a ten-millionth of the amplitude, in a slow wave, keep one sign over long stretches. They cannot move
/// tau by a part in a million, and its limit is 1 % away: PASS, with a note. A limit that lies 1e-8 from tau is within their
/// reach: Not checked. A second exponential of 1 % of the amplitude is a real misfit and is Not checked, also with ± 20 %.
#[test]
fn fit_does_not_doubt_residuals_that_are_only_rounding_and_still_doubts_a_real_misfit() {
    let d = Dir::new("fit-dust");
    d.file("clean.csv", &decay(|t| 5e-7 * (t * 6000.).sin())).file("two.csv", &decay(|t| 0.05 * (-t / 4e-3).exp()));
    let run = |f: &str, e: &str| voltage(&["fit", f, "--x", "t (s)", "--y", "v (V)", "--model", "exp", "--x-from", "0", "--expect", e], &d.0);
    let r = run("clean.csv", "tau=1 ms ± 1 %");
    assert!(r.code == 0 && r.said().contains("so it is not held against the fit"), "{} {}", r.code, r.said());
    let r = run("clean.csv", "tau=1.01 ms ± 9.9999 us");
    assert!(r.code == 5 && r.said().contains("keep one sign"), "{} {}", r.code, r.said());
    for e in ["tau=1 ms ± 5 %", "tau=1 ms ± 20 %"] {
        let r = run("two.csv", e);
        assert!(r.code == 5 && r.said().contains("keep one sign"), "{} {}", r.code, r.said());
    }
}
