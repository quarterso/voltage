//! Field jobs 10, 15, 16, 21 and 26 (18 December), each done from the command as a person does it: `voltage calc` with
//! every input given. The expected numbers were worked out in Python from the formulas of the books, not with this code.

use std::process::Command;

use serde_json::Value;

/// One calculator with its inputs: the results by their names.
fn calc(id: &str, inputs: &[&str]) -> Vec<(String, f64)> {
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("calc").arg(id).args(inputs).arg("--json").output().expect("run voltage");
    assert_eq!(o.status.code(), Some(0), "{id}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    let v: Value = serde_json::from_slice(&o.stdout).expect("json");
    assert!(v["inputs"].as_array().is_some_and(|i| i.iter().all(|i| i["given"] == true)), "{id}: an input was not given: {v}");
    v["outputs"].as_array().expect("outputs").iter().map(|o| (o["name"].as_str().unwrap_or("").to_string(), o["value"].as_f64().unwrap_or(f64::NAN))).collect()
}

/// Every named result is there, within one part in a million.
fn gives(id: &str, inputs: &[&str], want: &[(&str, f64)]) {
    let got = calc(id, inputs);
    for (name, value) in want {
        let found = got.iter().find(|g| g.0 == *name).unwrap_or_else(|| panic!("{id}: no result {name}: {got:?}")).1;
        assert!((found - value).abs() <= 1e-6 * value.abs(), "{id}, {name}: {found}, not {value}");
    }
}

/// Job 10. A board awake 2 s of every 300 s at 80 mA, asleep at 15 uA, from 2.4 Ah of which 70 % can be used.
#[test]
fn job_10_how_long_a_battery_lasts() {
    gives(
        "battery",
        &["capacity=2.4", "current-awake=0.08", "current-asleep=0.000015", "awake-for=2", "every=300", "part-you-can-use=70"],
        &[("It lasts", 127.68286009606614), ("That is", 3064.3886423055874), ("Mean current", 0.0005482333333333333), ("Of it while asleep", 2.717820879187694)],
    );
}

/// Job 15. 48 V, 6 A, 12 mohm (half as much again when warm), 20 nC at 0.5 A of gate drive, 100 kHz, on 40 % of it.
#[test]
fn job_15_the_conduction_and_switching_loss_of_a_mosfet() {
    gives(
        "mosfet",
        &["voltage=48", "current=6", "resistance-when-on=0.012", "switching-charge=0.00000002", "gate-current=0.5", "frequency=100000", "on-for=40", "thermal-resistance-to-air=35"],
        &[("While it is on", 0.2592), ("While it switches", 1.152), ("One edge takes", 4e-8), ("Heat in all", 1.4112), ("Gets warmer than the air by", 49.392)],
    );
}

/// Job 16. The shunt is a value of E24 and not above the one worked out, so that the full current is still on the scale.
#[test]
fn job_16_a_current_sense_shunt() {
    // 3.3 V / (50 x 8 A) = 8.25 mohm: 8.2 mohm is made.
    gives("shunt", &["highest-current=8", "full-scale-of-the-converter=3.3", "gain-of-the-amplifier=50"], &[("Shunt", 0.0082), ("Heat at full current", 0.5248), ("At the amplifier's output", 3.28), ("Lost for the load", 0.0656)]);
    // 3.27 V / 3 A = 1.09 ohm, which no one makes: the next one down is 1.0 ohm.
    gives("shunt", &["highest-current=3", "full-scale-of-the-converter=3.27", "gain-of-the-amplifier=1"], &[("Shunt", 1.0), ("Heat at full current", 9.0), ("At the amplifier's output", 3.0)]);
}

/// Job 21. A 0.3 mm hole with 25 um of copper through 1.6 mm, 10 C warmer, 3 A wanted. IPC-2221 with the constant of an
/// outer layer, 0.048, over a ring of 39.56 square mils: 1.90 A, so two vias.
#[test]
fn job_21_the_current_of_a_via() {
    gives(
        "via",
        &["hole=0.0003", "plating=0.000025", "through-the-board=0.0016", "may-get-warmer-by=10", "your-current=3"],
        &[("One via carries", 1.9023391641470373), ("Vias for your current", 2.0), ("Resistance of one", 0.0010806473723684532), ("Inductance of one", 1.2992866543012998e-9)],
    );
}

/// Job 26. The three quick sums of a radio: 27 dBm in 50 ohm, the wave at 433.92 MHz, and a link of 2 km at 868 MHz.
#[test]
fn job_26_radio_quick_math() {
    gives("decibel", &["level=27", "impedance=50"], &[("Power", 0.5011872336272725), ("Effective voltage at this impedance", 5.005932648504534), ("From peak to peak", 14.15891568768276)]);
    gives("wave", &["frequency=433920000", "dielectric-constant-on-the-board=4.5"], &[("Wavelength in air", 0.6908933858775811), ("Quarter wave antenna", 0.1640871791459255), ("Wavelength on the board", 0.3256902654873145), ("A trace counts as long from", 0.03256902654873145)]);
    gives(
        "link",
        &["frequency=868000000", "distance=2000", "sender=14", "gain-of-both-antennas=2", "the-receiver-hears-down-to=-120"],
        &[("To spare", 38.76122236130716), ("Lost on the way", 97.23877763869284), ("What arrives", -81.23877763869284), ("Farthest, with 10 dB to spare", 54839.200391328675)],
    );
}
