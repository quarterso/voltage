//! Through the real program, on the made-up converter of `examples/converter`: its files give 88.997 % at 5 A, 1.56 A of
//! inrush and 23.5 dB of gain margin (worked out in tests/converter.rs). The limit at 5 A is 88 % here, and the load of 0.1 A that nobody measured is
//! not asked for, so all of these hold. The protections are held by hand: 6.3 A ± 1 % is 6.237 to 6.363 A, inside 5.5 to 7 A.

use std::path::Path;
use std::process::Command;

const HEAD: &str = "Protection,Trip,Unit,Least,Most,Meter %,Should,Did\n";
const GOOD: &str = "over-current,6.3,A,5.5,7,1,recovers,recovers\nshort-circuit,,,,,,recovers,recovers\nunder-voltage,9.6,V,9,10.2,0.5,recovers,recovers\n";

#[test]
fn row_127_efficiency_inrush_protection_and_loop_in_one_report() {
    let dir = std::env::temp_dir().join(format!("voltage-power-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    for f in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/converter")).unwrap() {
        let f = f.unwrap();
        std::fs::copy(f.path(), dir.join(f.file_name())).unwrap();
    }
    let spec = std::fs::read_to_string(dir.join("converter.txt")).unwrap().replace("efficiency >= 75 % at 0.1 A\n", "").replace("efficiency >= 90 % at 5 A", "efficiency >= 88 % at 5 A");
    std::fs::write(dir.join("converter.txt"), &spec).unwrap();
    let say = |table: Option<&str>, more: &[&str]| {
        std::fs::remove_file(dir.join("protection.csv")).ok();
        if let Some(t) = table {
            std::fs::write(dir.join("protection.csv"), format!("{HEAD}{t}")).unwrap();
        }
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("power").arg(&dir).args(more).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(Some(GOOD), &[]);
    assert_eq!(code, 0, "{said}");
    for held in ["Efficiency", "Inrush", "Phase margin", "Gain margin", "over-current protection acts, 5.5 to 7 A: 6.3 A", "short-circuit: recovers when the fault is gone: it recovers", "under-voltage protection acts, 9 to 10.2 V: 9.6 V"] {
        assert!(said.lines().any(|l| l.starts_with("[PASS]") && l.to_lowercase().contains(&held.to_lowercase())), "{held}: {said}");
    }
    // No protection was tried: each one that is needed is open.
    let (code, said) = say(None, &[]);
    assert!(code == 5 && said.matches("protection.csv has no row for it.").count() == 3, "{code} {said}");
    assert_eq!(say(None, &["--need", "over-voltage"]).1.matches("has no row for it.").count(), 1);
    // It latches where it should recover; it does not act at all; and it acts 0.04 A inside the limit with a meter of 1 %.
    let (code, said) = say(Some(&GOOD.replace("7,1,recovers,recovers", "7,1,recovers,latches")), &[]);
    assert!(code == 3 && said.contains("it latches"), "{code} {said}");
    let (code, said) = say(Some(&GOOD.replace("6.3,A", "none,A")), &[]);
    assert!(code == 3 && said.contains("it did not act"), "{code} {said}");
    // Without a trip it was not tried, and what it did after the fault was a false PASS.
    let (code, said) = say(Some(&GOOD.replace("6.3,A", ",A")), &[]);
    assert!(code == 5 && said.contains("nobody saw what it does after the fault") && !said.lines().any(|l| l.starts_with("[PASS]") && l.contains("over-current")), "{code} {said}");
    let (code, said) = say(Some(&GOOD.replace("6.3,A", "6.96,A")), &[]);
    assert!(code == 5 && said.contains("Too close to the limit to call. The meter may be off by 0.070 A."), "{code} {said}");
    // Numbers without a unit, or in volts for a current, say nothing.
    let (code, said) = say(Some(&GOOD.replace("6.3,A", "6.3,")), &[]);
    assert!(code == 5 && said.contains("Unit is empty"), "{code} {said}");
    let (code, said) = say(Some(&GOOD.replace("6.3,A", "6.3,V")), &[]);
    assert!(code == 5 && said.contains("V is no unit for over-current protection."), "{code} {said}");
    // Per cent of the rated current is a unit too: 120 % ± 1 % is inside 110 to 135 %.
    let (code, said) = say(Some(&GOOD.replace("6.3,A,5.5,7", "120,%,110,135")), &[]);
    assert!(code == 0 && said.contains("110 to 135 %: 120 %"), "{code} {said}");
    // Without a line for the inrush in the specification, the validation is not whole.
    std::fs::write(dir.join("converter.txt"), spec.replace("inrush <= 3 A\n", "")).unwrap();
    let (code, said) = say(Some(GOOD), &[]);
    assert!(code == 5 && said.contains("Inrush current. The specification has no limit for it."), "{code} {said}");
    std::fs::remove_dir_all(&dir).ok();
}
