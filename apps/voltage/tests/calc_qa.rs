//! Tests of an independent tester for the design calculators (branch voltage/b21-qa-calc). Each one is written to be able to
//! fail. The notes at each test say what the number is held against.
//!
//! Held against: ngspice-style simulation (crates/spice) for the filters, closed forms worked out in a second way (poles of
//! the Chebyshev polynomial, SLYT379's jitter formula, Johnson noise from k, T and R), and the invariants of the rule of the
//! product: PASS, FAIL or Not checked, never a pass for what could not be judged.

use std::f64::consts::PI;
use std::sync::atomic::AtomicBool;

use quarter_spice::{Circuit, run};
use voltage::calc::board::ipc_2221;
use voltage::calc::cli::{cli, key};
use voltage::calc::filter::chebyshev;
use voltage::calc::{ALL, Calc, Out, read, shown};

fn say(line: &[&str]) -> (String, i32) {
    cli(&line.iter().map(|s| (*s).to_string()).collect::<Vec<_>>())
}

fn work(id: &str, set: &[(&str, f64)]) -> Vec<Out> {
    let c = Calc::find(id).unwrap();
    let mut v = c.fields.iter().map(|f| f.at).collect::<Vec<_>>();
    for (name, x) in set {
        let i = c.fields.iter().position(|f| key(f.name) == *name).or_else(|| c.fields.iter().position(|f| key(f.name).starts_with(name))).unwrap_or_else(|| panic!("{id} has no {name}"));
        v[i] = *x;
    }
    c.run(&v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn get(o: &[Out], name: &str) -> f64 {
    o.iter().find(|o| o.name.starts_with(name)).unwrap_or_else(|| panic!("no {name} in {o:#?}")).value
}

#[track_caller]
fn near(a: f64, b: f64, part: f64) {
    assert!((a / b - 1.).abs() <= part, "{a} is not {b} within {part}: it is off by {:.3e}", a / b - 1.);
}

// ---------- 1. a wrong unit must not be read as the right one

#[test]
fn qa_a_wrong_unit_is_refused_and_not_read_as_the_right_one() {
    // "input" is in volts, "one-capacitor" in farads, "corner" in hertz. parse_eng strips any of V, A, H, F, W, Hz, ohm
    // whatever the field asks for, so amperes can be taken for volts and henries for farads.
    for line in [
        &["divider", "input=5A"][..],
        &["divider", "input=5Hz"],
        &["divider", "input=5F"],
        &["rail-impedance", "one-capacitor=10uH"],
        &["rail-impedance", "one-capacitor=10uV"],
        &["filter", "corner=1kV"],
        &["filter", "corner=1kF"],
        &["resistor", "value=10kV"],
        &["resistor", "value=10kF"],
        &["spacing", "voltage=48A"],
    ] {
        let (text, code) = say(line);
        assert_eq!(code, 2, "{line:?} was taken as a number of the right unit: {text}");
    }
}

// ---------- 2. exactly on the limit is a pass

#[test]
fn qa_a_saturation_current_exactly_on_the_margin_passes() {
    // Buck 8 V to 4 V, 1 A, 100 kHz, 1 uH, no loss of inductance: D = 0.5, swing = 4 V * 0.5 / (100 kHz * 1 uH) = 20 A,
    // peak = 1 + 10 = 11 A. With 10 % margin the coil has to hold 12.1 A. A coil of exactly 12.1 A holds it.
    let args = |sat: &'static str| ["inductor-peak", "converter=buck", "input=8", "output=4", "output-current=1", "frequency=100k", "inductor=1u", "inductor-may=0", "margin=10", sat];
    let (text, code) = say(&args("saturates=12.1"));
    assert_eq!(code, 0, "exactly on the limit has to pass: {text}");
    assert!(text.starts_with("PASS"), "{text}");
    // A hair below it does not.
    let (text, code) = say(&args("saturates=12.09"));
    assert_eq!(code, 3, "{text}");
}

#[test]
fn qa_other_limits_exactly_on_the_limit_pass() {
    // Divider of two equal resistors, 50 % parts: the worst output is 3 V and 9 V of 6 V, 50 % off. Allowed 50 %.
    let (text, code) = say(&["divider-worst", "input=12", "upper-resistor=1k", "lower-resistor=1k", "tolerance=50", "output-may=50"]);
    assert_eq!(code, 0, "{text}");
    // Gain 10, 1 MHz: 100 kHz wide. A signal to 100 kHz is inside, and 100.001 kHz is not.
    let base = ["op-amp-stage", "connected=not", "gain=10", "gain-bandwidth=1M", "slew-rate=1000", "supply=5", "output-rests=2.5", "output-stays-above=0", "output-stays-below=0", "largest=0.1", "offset=0"];
    let (text, code) = say(&[&base[..], &["highest=100k"]].concat());
    assert_eq!(code, 0, "{text}");
    let (text, code) = say(&[&base[..], &["highest=100.001k"]].concat());
    assert_eq!(code, 3, "{text}");
    // The swing of 1 V around 2.5 V and 0 V of room to the ground is 1.5 V of room: take the limit away by 1.5 V exactly.
    let tight = ["op-amp-stage", "connected=not", "gain=10", "gain-bandwidth=1M", "slew-rate=1000", "supply=5", "output-rests=2.5", "output-stays-above=1.5", "output-stays-below=0", "largest=0.1", "offset=0", "highest=1k"];
    let (text, code) = say(&tight);
    assert_eq!(code, 0, "no room left but none missing: {text}");
}

// ---------- 3. nothing that was not given may pass

#[test]
fn qa_with_every_input_left_alone_nothing_reads_as_a_pass() {
    for c in ALL {
        let (text, code) = say(&[c.id]);
        assert!(!text.contains("PASS"), "{}: {text}", c.id);
        assert!(code == 0 || code == 5, "{}: exit {code}", c.id);
        let (json, jcode) = say(&[c.id, "--json"]);
        let j: serde_json::Value = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{}: {e}\n{json}", c.id));
        assert_eq!(jcode, code, "{}", c.id);
        assert!(j["verdict"].is_null() || j["verdict"] == "Not checked", "{}: {json}", c.id);
        for o in j["outputs"].as_array().unwrap() {
            assert!(o["verdict"].is_null() || o["verdict"] == "Not checked", "{}: {o}", c.id);
        }
    }
}

/// Every input of a calculator written out, as a line for the command.
fn all_given(c: &Calc) -> Vec<String> {
    let v = c.fields.iter().map(|f| f.at).collect::<Vec<_>>();
    // A field that depends on a choice is left out when the choice is not the one that uses it.
    let used = |v: &[f64], i: usize| c.fields[i].only.is_none_or(|(at, is)| v[at] == is as f64);
    let mut line = vec![c.id.to_string()];
    for i in 0..v.len() {
        if used(&v, i) {
            let f = &c.fields[i];
            line.push(format!("{}={}", key(f.name), if f.pick.is_empty() { format!("{:e}", f.at) } else { key(f.pick[f.at as usize - 1]) }));
        }
    }
    line
}

#[test]
fn qa_the_text_the_json_and_the_exit_code_tell_the_same() {
    for c in ALL {
        let line = all_given(c);
        let strs = line.iter().map(String::as_str).collect::<Vec<_>>();
        let (text, code) = say(&strs);
        let (json, jcode) = say(&[&strs[..], &["--json"]].concat());
        assert_eq!(code, jcode, "{}: {text}", c.id);
        if code == 2 {
            continue;
        }
        let j: serde_json::Value = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{}: {e}\n{json}", c.id));
        let rows = j["outputs"].as_array().unwrap();
        let count = |w: &str| rows.iter().filter(|o| o["verdict"] == w).count();
        let (bad, open, good) = (count("FAIL"), count("Not checked"), count("PASS"));
        // 3 wins over 5, and 5 over a pass; no verdict at all is a fine 0.
        let want = if bad > 0 { 3 } else if open > 0 { 5 } else { 0 };
        assert_eq!(code, want, "{}: {bad} failed, {open} not checked, {good} passed: {text}", c.id);
        let head = text.lines().next().unwrap_or("");
        match want {
            3 => assert!(head.starts_with("FAIL"), "{}: {head}", c.id),
            5 => assert!(head.starts_with("Not checked"), "{}: {head}", c.id),
            _ => assert!(good == 0 || head.starts_with("PASS"), "{}: {head}", c.id),
        }
        // A given input is said to be given, an other one is not.
        for i in j["inputs"].as_array().unwrap() {
            assert_eq!(i["given"], true, "{}: {i}", c.id);
        }
    }
}

// ---------- 4. what the command shows can be typed back

#[test]
fn qa_a_starting_value_can_be_typed_as_it_is_shown() {
    // The window shows "0.4 ps" or "1 MΩ" for a starting value, and a person types it back in.
    for c in ALL {
        for f in c.fields.iter().filter(|f| f.pick.is_empty()) {
            let text = shown(f, f.at);
            let back = read(f, &text).unwrap_or_else(|| panic!("{} {}: {text:?} is not read", c.id, f.name));
            // At a starting value of 0 a part of it is 0/0, so it is compared absolutely.
            let same = if f.at == 0. { back.abs() < 1e-12 } else { (back / f.at - 1.).abs() < 1e-3 };
            assert!(same, "{} {}: {text:?} is read as {back}, not {}", c.id, f.name, f.at);
        }
    }
}

#[test]
fn qa_the_prefixes_of_the_data_sheets_are_read() {
    // Jitter is written in fs and current noise in fA/√Hz in every data sheet.
    let one = |id: &str, name: &str| Calc::find(id).unwrap().fields.iter().find(|f| key(f.name).starts_with(name)).unwrap();
    let jitter = one("adc-system", "jitter");
    near(read(jitter, "400fs").unwrap_or(f64::NAN), 400e-15, 1e-9);
    let current = one("noise", "current");
    near(read(current, "1.6fA/√Hz").unwrap_or(f64::NAN), 1.6e-15, 1e-9);
}

// ---------- 5. worked another way

#[test]
fn qa_chebyshev_from_its_poles() {
    // The poles of a Chebyshev of the second order: s = -sinh(b) sin(45 deg) + j cosh(b) cos(45 deg), b = asinh(1/e) / 2,
    // e = sqrt(10^(ripple/10) - 1). f0 is their distance from the origin, Q = f0 / (2 |real part|).
    for ripple in [0.1, 0.5, 1., 2., 3., 6.] {
        let e = (10f64.powf(ripple / 10.) - 1.).sqrt();
        let b = (1. / e).asinh() / 2.;
        let (re, im) = (-b.sinh() * (PI / 4.).sin(), b.cosh() * (PI / 4.).cos());
        let (f0, q) = chebyshev(ripple);
        near(f0, re.hypot(im), 1e-12);
        near(q, re.hypot(im) / (2. * re.abs()), 1e-12);
    }
    // And the 0.5 dB stage of every filter table: Q 0.8637, f0 1.2313.
    let (f0, q) = chebyshev(0.5);
    near(f0, 1.2313, 1e-4);
    near(q, 0.8637, 1e-4);
}

#[test]
fn qa_a_rail_by_hand() {
    // 1.8 V, 5 %, 1 A: 90 mohm. One 10 uF with 5 mohm and 1 nH: at 100 kHz |j 0.628 mohm... - 159 mohm| = 158.4 mohm, at
    // 20 MHz 125.7 mohm. Two are needed (0.1584 / 0.09 = 1.76), and each rings at 1 / (2 pi sqrt(1 nH * 10 uF)) = 1.5915 MHz.
    let o = work("rail-impedance", &[]);
    near(get(&o, "The rail may have at most"), 0.09, 1e-12);
    assert_eq!(get(&o, "Capacitors"), 2.);
    near(get(&o, "Each rings at"), 1.591_549e6, 1e-6);
    near(get(&o, "All of them at the low end"), 0.079303, 1e-4);
    near(get(&o, "All of them at the high end"), 0.062484, 1e-4);
}

#[test]
fn qa_noise_and_jitter_by_the_constants() {
    // Johnson noise of 1 kohm at 25 C: sqrt(4 * 1.380649e-23 * 298.15 * 1000) = 4.0578 nV/sqrt(Hz).
    let o = work("resistor-noise", &[("resistor", 1e3), ("temperature", 25.), ("band", 1.)]);
    near(get(&o, "Density"), 4.0578e-9, 1e-4);
    // SLYT379: SNR of the clock = -20 log(2 pi f tj) = 71.995 dB at 100 MHz and 400 fs. The converter itself is made as good as
    // it gets, so that nothing else is in the way.
    let o = work("adc-system", &[("bits", 32.), ("frequency", 100e6), ("jitter", 400e-15), ("noise", 0.), ("signal", 0.), ("distortion", -400.)]);
    near(get(&o, "The jitter alone"), 71.9952, 1e-5);
    near(get(&o, "Signal over noise and"), 71.9952, 1e-4);
    // And without jitter, a perfect 12 bit one: 6.02 * 12 + 1.76 = 73.98 dB, and 12 effective bits.
    let o = work("adc-system", &[("bits", 12.), ("frequency", 1e6), ("jitter", 0.), ("noise", 0.), ("signal", 0.), ("distortion", -400.)]);
    near(get(&o, "Signal over noise and"), 74.0081, 1e-5);
    near(get(&o, "Effective"), 12., 1e-4);
}

#[test]
fn qa_spacing_above_500_volts_and_on_the_row_edges() {
    // IPC-2221 table 6-1: 500 V is the last row, and each volt above it adds the amount of its column (B2: 0.005 mm).
    let o = work("spacing", &[("voltage", 600.), ("where", 2.)]);
    near(get(&o, "At least"), 3.0e-3, 1e-9);
    let o = work("spacing", &[("voltage", 500.), ("where", 2.)]);
    near(get(&o, "At least"), 2.5e-3, 1e-9);
    // Just over a row jumps to the next, and the table never gives less for more.
    for place in 1..=8 {
        let mut last = 0.;
        for v in 1..=3000 {
            let now = ipc_2221(f64::from(v), place - 1);
            assert!(now >= last, "place {place}: {v} V asks for less than {} V", v - 1);
            last = now;
        }
    }
}

#[test]
fn qa_an_end_of_a_line_by_hand() {
    // 50 ohm line, 20 ohm driver, open end: a series resistor of 30 ohm (E24 has it), reflection (R - Z0) / (R + Z0), and
    // at rest the divider of driver and load.
    let o = work("termination", &[("impedance", 50.), ("resistance-of-the-driver", 20.), ("resistance-of-the-receiver", 1e6)]);
    near(get(&o, "Resistor at the driver"), 30., 1e-9);
    near(get(&o, "Comes back from the receiver") / 100., (1e6 - 50.) / (1e6 + 50.), 1e-9);
    near(get(&o, "Where it comes to rest"), 3.3 * 1e6 / (1e6 + 20.), 1e-9);
    // 1 ns, a quarter of a metre per ns... the line is a sixth of the rise time long: 1 ns / (6 * sqrt(3.2) / c).
    near(get(&o, "It is a line from"), 1e-9 / (6. * 3.2f64.sqrt() / 299_792_458.), 1e-9);
}

#[test]
fn qa_a_buck_and_a_boost_by_hand() {
    // Buck: D = 3.3 / 12 = 0.275, L = 6.8 uH less 20 % = 5.44 uH: swing = 8.7 * 0.275 / (450 kHz * 5.44 uH) = 0.97732 A.
    let o = work("inductor-peak", &[("converter", 1.), ("saturates", 3.8)]);
    near(get(&o, "Current swings by"), 0.977_32, 1e-4);
    near(get(&o, "Highest inductor current"), 2. + 0.977_32 / 2., 1e-4);
    // Boost 5 V to 12 V, 1 A, 90 %: D = 1 - 5 * 0.9 / 12 = 0.625, input current 12 / (5 * 0.9) = 2.6667 A, swing
    // 5 * 0.625 / (500 kHz * 10 uH) = 0.625 A.
    let o = work("inductor-peak", &[("converter", 2.), ("input", 5.), ("output", 12.), ("output-current", 1.), ("frequency", 500e3), ("inductor", 10e-6), ("inductor-may", 0.), ("efficiency", 90.)]);
    near(get(&o, "Mean current"), 12. / 4.5, 1e-9);
    near(get(&o, "Current swings by"), 0.625, 1e-9);
    near(get(&o, "Switch is on"), 62.5, 1e-9);
}

// ---------- 6. the filters against the simulator, another way: the phase

fn plots(text: &str) -> Vec<quarter_spice::Plot> {
    let c = Circuit::parse(text, &|_| None).unwrap_or_else(|f| panic!("{f:#?}\n{text}"));
    run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:#?}\n{text}"))
}

/// V(out) at one frequency, as (real, imaginary).
fn at(net: &str, hz: f64) -> (f64, f64) {
    let p = &plots(&format!("t\n{net}.ac lin 1 {hz:e} {hz:e}\n"))[0];
    let s = p.get("V(out)").unwrap();
    (s.values[0], s.imag[0])
}

fn net(o: &[Out]) -> String {
    let v = |n: &str| get(o, n);
    let has = |n: &str| o.iter().any(|o| o.name.starts_with(n));
    let mut t = String::from("V1 in 0 AC 1\n");
    if has("R3") {
        t += &format!("R1 in x {:e}\nR2 x out {:e}\nR3 x m {:e}\nC1 m out {:e}\nC2 x 0 {:e}\nRp p 0 1\n", v("R1"), v("R2"), v("R3"), v("C1"), v("C2"));
    } else if has("C3") {
        t += &format!("C1 in x {:e}\nC2 x out {:e}\nC3 x m {:e}\nR1 x 0 {:e}\nR2 m out {:e}\nRp p 0 1\n", v("C1"), v("C2"), v("C3"), v("R1"), v("R2"));
    } else {
        if o[0].name.starts_with("R1") {
            t += &format!("R1 in x {:e}\nR2 x p {:e}\nC1 x out {:e}\nC2 p 0 {:e}\n", v("R1"), v("R2"), v("C1"), v("C2"));
        } else {
            t += &format!("C1 in x {:e}\nC2 x p {:e}\nR1 x out {:e}\nR2 p 0 {:e}\n", v("C1"), v("C2"), v("R1"), v("R2"));
        }
        t += &if has("Rg") { format!("Rg m 0 {:e}\nRf m out {:e}\n", v("Rg"), v("Rf")) } else { "Rm m out 1\n".to_string() };
    }
    t + "E1 out 0 p m 1e8\n"
}

fn filter(circuit: f64, passes: f64, shape: f64, q: f64, corner: f64, gain: f64, near: f64, caps: f64) -> Result<Vec<Out>, String> {
    Calc::find("filter").unwrap().run(&[circuit, passes, shape, q, corner, gain, near, caps])
}

#[test]
fn qa_a_filter_is_90_degrees_at_f0_and_has_the_q_and_the_corner_it_says() {
    // At f0 a second order stage has a phase of -90 degrees (low) or +90 (high), and a size of K Q. An inverting stage
    // is a half turn more. The real part there is then nothing against the size.
    let mut tried = 0;
    for circuit in [1., 2.] {
        for passes in [1., 2.] {
            for (q, gain, near_, corner, caps) in [(5., 1., 1e3, 200., 2.), (3., 2., 1e5, 5e5, 2.), (0.55, 1., 10e3, 1e3, 1.), (8., 1.5, 3.3e3, 20e3, 2.), (1., 10., 10e3, 1e3, 2.)] {
                let Ok(o) = filter(circuit, passes, 6., q, corner, gain, near_, caps) else { continue };
                let (f0, k, g) = (get(&o, "f0 with"), get(&o, "Q with"), get(&o, "Gain with"));
                let what = format!("{circuit} {passes} q={q} gain={gain} near={near_} corner={corner} caps={caps}: {f0} {k} {g}");
                let (re, im) = at(&net(&o), f0);
                near(re.hypot(im), g * k, 2e-3);
                assert!(re.abs() / re.hypot(im) < 1e-2, "{what}: not 90 degrees at f0: {re} {im}");
                // The Q and the gain asked for, within what E96 and E24 allow.
                assert!((k / q - 1.).abs() < 0.05, "{what}: Q is {:+.1} % off", (k / q - 1.) * 100.);
                assert!((g / gain - 1.).abs() < 0.05, "{what}: gain is {:+.1} % off", (g / gain - 1.) * 100.);
                assert!((f0 / corner - 1.).abs() < 0.05, "{what}: f0 is {:+.1} % off", (f0 / corner - 1.) * 100.);
                tried += 1;
            }
        }
    }
    assert!(tried >= 12, "only {tried} of 20 designs were made");
}

#[test]
fn qa_a_filter_with_capacitors_of_e12_says_how_far_its_gain_is() {
    // E12 pairs of capacitors reach a ratio of 2 only within 3.03 % (6.8 / 3.3 is the nearest) and 5 within 2.94 %, so a
    // multiple feedback high pass with a gain of 2 or 5 can be 3 % off at best. It has to say so, and in numbers.
    for gain in [2., 5.] {
        let o = filter(2., 2., 1., 0.7071, 1e3, gain, 10e3, 1.).unwrap();
        let g = get(&o, "Gain with");
        let note = o.iter().find(|o| o.name.starts_with("Gain with")).unwrap().note.clone().unwrap();
        let said = note.split(' ').next().unwrap().parse::<f64>().unwrap();
        assert!((said - (g / gain - 1.) * 100.).abs() < 0.01, "{note} for {g}");
        assert!((g / gain - 1.).abs() < 0.05, "{gain}: gain {g}");
    }
}

// ---------- 7. hostile input through the command

#[test]
fn qa_filter_extremes_are_refused_or_honest() {
    for line in [
        &["filter", "corner=1e-3"][..],
        &["filter", "corner=1e-9"],
        &["filter", "corner=1e12"],
        &["filter", "corner=1e300"],
        &["filter", "gain=1e9"],
        &["filter", "gain=1e300"],
        &["filter", "shape=by-its-q", "q=20"],
        &["filter", "shape=by-its-q", "q=20.0000001"],
        &["filter", "shape=by-its-q", "q=0.5"],
        &["filter", "shape=by-its-q", "q=0.0001"],
        &["filter", "resistors=1e-9"],
        &["filter", "resistors=1e15"],
        &["filter", "circuit=m", "passes=h", "gain=1e6"],
        &["filter", "circuit=m", "passes=l", "gain=1e-9"],
    ] {
        let (text, code) = say(line);
        assert!(matches!(code, 0 | 2), "{line:?}: {code} {text}");
        if code == 0 {
            // It was made, so what it says has to be near what was asked for: no silent answer far from the question.
            let find = |name: &str| text.lines().find(|l| l.trim_start().starts_with(name)).unwrap_or_else(|| panic!("{text}"));
            let off = |l: &str| l.split('+').chain(l.split('-')).filter_map(|p| p.trim().split(' ').next()?.parse::<f64>().ok()).fold(0., f64::max);
            for name in ["f0 with these parts", "Gain with these parts"] {
                let l = text.lines().skip_while(|l| !l.trim_start().starts_with(name)).nth(1).unwrap_or("");
                assert!(off(l) < 10., "{line:?}: {name}: {l:?}\n{text}");
            }
            let _ = find;
        }
    }
}

#[test]
fn qa_the_command_never_panics_on_odd_words() {
    let weird = ["", " ", "=", "==", "a=b=c", "input=", "=5", "input= 5", "input=5 ", "input=\u{0}", "input=٣", "input=5e", "input=0x10", "input=1_000", "input=--5", "input=+-5", "input=.", "input=-", "input=1e", "input=e5", "input=١٢", "--json=1", "-", "--", "input=∞", "input=NaN", "input=-inf"];
    for w in weird {
        for id in ["divider", "filter", "spacing", "inductor-peak"] {
            let (text, code) = say(&[id, w]);
            assert!(matches!(code, 0 | 2 | 3 | 5), "{id} {w:?}: {code} {text}");
            if code == 0 {
                // A word that is not a number cannot have worked.
                assert!(["input=5 ", "input= 5"].contains(&w), "{id} {w:?} was accepted: {text}");
            }
        }
    }
}
