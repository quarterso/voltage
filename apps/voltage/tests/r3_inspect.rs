//! Through the real program, on a made-up board: J1 and J2 have ground, C1 lies between +5V and ground, D1 is a diode
//! and R9 is not fitted. By hand: label, not fitted, pin 1, cathode, capacitors, connectors, solder, one
//! ground to join, +5V to ground, +3V3 to ground and +3V3 to +5V are 11 points.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn board() -> String {
    let foot = |name: &str, attr: &str, nets: &[&str]| {
        let pads: String = nets.iter().enumerate().map(|(i, n)| format!("(pad \"{}\" smd rect (at {i} 0) (size 0.5 0.5) (layers \"F.Cu\") (net \"{n}\"))\n", i + 1)).collect();
        format!("(footprint \"X:Y\" (layer \"F.Cu\") (at 0 0) (attr smd{attr}) (property \"Reference\" \"{name}\") (property \"Value\" \"x\")\n{pads})\n")
    };
    let all = [foot("J1", "", &["+5V", "GND"]), foot("J2", "", &["+3V3", "GND"]), foot("U1", "", &["+5V", "GND", "+3V3"]), foot("C1", "", &["+5V", "GND"]), foot("D1", "", &["+3V3", "GND"]), foot("R9", " dnp", &["+3V3", "GND"])];
    format!("(kicad_pcb (version 20240108)\n{})\n", all.concat())
}

#[test]
fn row_99_look_continuity_and_shorts_of_one_labelled_board() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-inspect-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    std::fs::write(d.0.join("b.kicad_pcb"), board()).unwrap();
    let say = |serial: &str| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["inspect", "b.kicad_pcb", "--serial", serial, "--rev", "B", "--sheet", "s.csv"]).current_dir(&d.0).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say("SN1");
    assert!(code == 5 && said.contains("Written: s.csv") && said.contains("11 points, 0 closed, 0 failed"), "{code} {said}");
    for held in ["label that reads serial SN1, revision B", "these are not fitted: R9", "pin 1 is at its mark: U1", "cathode or plus side is at its mark: D1", "GND is joined between J1 J2", "no short from +5V to GND, across C1", "no short from +3V3 to GND.", "no short from +3V3 to +5V"] {
        assert!(said.contains(held), "{held}: {said}");
    }
    // Every point is answered by name. That rests on a person's word, so it is 5 and no PASS of Voltage.
    let fresh = std::fs::read_to_string(d.0.join("s.csv")).unwrap();
    let fill = |n: usize, with: &str| fresh.lines().enumerate().map(|(i, l)| if (3..3 + n).contains(&i) { format!("{},{with}\n", l.trim_end_matches(',')) } else { format!("{l}\n") }).collect::<String>();
    std::fs::write(d.0.join("s.csv"), fill(11, "ok,Ada,")).unwrap();
    let (code, said) = say("SN1");
    assert!(code == 5 && said.contains("11 closed, 0 failed") && said.contains("Every point is closed by a person.") && !said.contains("[PASS]"), "{code} {said}");
    // The same sheet does not answer for another board.
    let (code, said) = say("SN2");
    assert!(code == 5 && said.contains("0 closed") && said.contains("The sheet has this point 0 times.") && said.contains("The sheet is of another board"), "{code} {said}");
    // One short: the board is not to be powered.
    std::fs::write(d.0.join("s.csv"), fill(11, "ok,Ada,").replacen("ok,Ada", "not ok,Ada", 1)).unwrap();
    let (code, said) = say("SN1");
    assert!(code == 3 && said.contains("10 closed, 1 failed") && said.contains("Do not power this board."), "{code} {said}");
    // A solder bridge on SN1 is no fault of SN2.
    std::fs::write(d.0.join("s.csv"), fill(11, "not ok,Ada,")).unwrap();
    let (code, said) = say("SN2");
    assert!(code == 5 && said.contains("0 closed, 0 failed"), "{code} {said}");
}
