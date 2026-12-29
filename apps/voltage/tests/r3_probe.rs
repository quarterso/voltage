//! Row 117. By hand: 1 kohm into 10 Mohm loses 1000 / 10001000 = 0.0100 %. 2.2 x 999.9 ohm x 10 pF = 21.998 ns; a probe of
//! 500 MHz has 0.7 ns and a scope of 200 MHz 1.75 ns; together sqrt(21.998^2 + 0.7^2 + 1.75^2) = 22.078 ns. An edge of 100 ns
//! shows as sqrt(100^2 + 22.078^2) = 102.408 ns, 2.41 % more. An edge of 10 ns shows as 24.237 ns, 142 % more.

use std::process::Command;

use voltage::probe::{level_error, own_rise};

const HEAD: &str = "Signal,Peak V,Source ohm,Edge ns,Probe,Probe Mohm,Probe pF,Probe MHz,Probe max V,Probe x,Scope,Scope x,Scope MHz,Probe cal until,Scope cal until,Compensated,Photo\n";
const ROW: &str = "CLK,3.3,1000,100,P1 SN7,10,10,500,300,10,MSO SN2,10,200,2999-01-31,2999-06-30,yes,setup.png\n";

#[test]
fn row_117_the_loading_of_a_probe_by_hand() {
    assert!((level_error(1000., 1e7) - 0.0099990).abs() < 1e-6);
    assert!((own_rise(1000., 1e7, 10., 500., 200.) - 22.078).abs() < 2e-3);
    // No source resistance: only the bandwidths are left, sqrt(0.7^2 + 1.75^2) = 1.8848 ns.
    assert!((own_rise(0., 1e7, 10., 500., 200.) - 1.8848).abs() < 1e-4);
}

#[test]
fn row_117_probe_setup_calibration_and_photo() {
    let dir = std::env::temp_dir().join(format!("voltage-probe-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("setup.png"), b"\x89PNG\r\n\x1a\nmade up").unwrap();
    std::fs::write(dir.join("notes.png"), b"not a picture").unwrap();
    let say = |row: &str| {
        std::fs::write(dir.join("setup.csv"), format!("{HEAD}{row}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["probe", "setup.csv", "--level-error", "1", "--edge-error", "5"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(ROW);
    assert!(code == 0 && said.starts_with("All 8 checks passed") && said.contains("0.010 %") && said.contains("2.41 % (the setup alone rises in 22.08 ns, the edge shows as 102.41 ns)"), "{code} {said}");
    // One thing wrong at a time.
    for (from, to, held) in [
        (",100,P1", ",10,P1", "142"),
        ("CLK,3.3,", "CLK,400,", "the probe stands 400 V: 300 V"),
        ("SN2,10,", "SN2,1,", "probe x10, scope x1"),
        ("2999-01-31", "2020-01-31", "P1 SN7, until 2020-01-31"),
        ("yes", "no", "the table says no"),
        ("setup.png", "notes.png", "notes.png is not a JPEG"),
        ("setup.png", "gone.png", "gone.png was not opened"),
    ] {
        let (code, said) = say(&ROW.replace(from, to));
        assert!(code == 3 && said.contains("1 of 8 checks failed") && said.contains(held), "{to}: {code} {said}");
    }
    // What is not known is not checked, and what cannot be read is refused.
    let (code, said) = say(&ROW.replace(",10,10,500", ",10,,500"));
    assert!(code == 5 && said.contains("[not checked] CLK the edge looks"), "{code} {said}");
    assert_eq!(say(&ROW.replace("setup.png", "")).0, 5);
    assert_eq!(say(&ROW.replace("2999-01-31", "31.01.2999")).0, 2);
    assert_eq!(say(&ROW.replace(",10,10,500", ",10,10pF,500")).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}

/// Three probes for the clock of 100 ns behind 1 kohm. By hand: P1 of 10 pF shows it 2.41 % longer, see above. P2 of 1 pF, 1 Mohm and 1 GHz: R is
/// 999.0 ohm, 2.198 ns, with 0.35 and 1.75 ns together 2.831 ns, so 0.04 % longer, and the level drops by 1000 / 1001000 = 0.0999 %. P3 of
/// 100 pF: 219.98 ns, more than twice as long.
#[test]
fn row_117_the_probe_is_chosen_from_those_at_hand() {
    let dir = std::env::temp_dir().join(format!("voltage-probe-choose-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("setup.png"), b"\x89PNG\r\n\x1a\nmade up").unwrap();
    let say = |rows: &str| {
        std::fs::write(dir.join("setup.csv"), format!("{HEAD}{rows}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["probe", "setup.csv", "--level-error", "1", "--edge-error", "5", "--to", "p.html", "--force"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let active = ROW.replace("P1 SN7,10,10,500,300", "P2 SN8,1,1,1000,8").replace("yes", "n/a");
    let slow = ROW.replace("P1 SN7,10,10,", "P3 SN9,10,100,");
    let all = format!("{ROW}{active}{slow}");
    let (code, said) = say(&all);
    assert!(code == 0 && said.starts_with("All 8 checks passed") && said.contains("1 signals") && said.contains("Probe for CLK: P2 SN8 on MSO SN2.") && said.contains("0.04 % (the setup alone rises in 2.83 ns"), "{code} {said}");
    let page = std::fs::read_to_string(dir.join("p.html")).unwrap();
    assert!(page.contains("it changes the signal more") && page.contains("P3 SN9"));
    // At 12 V the active probe of 8 V is not fit, and the passive one is. Out of calibration, that one is not fit either.
    let high = all.replace("CLK,3.3,", "CLK,12,");
    let (code, said) = say(&high);
    assert!(code == 0 && said.contains("Probe for CLK: P1 SN7 on MSO SN2.") && said.contains("2.41 %"), "{code} {said}");
    let (code, said) = say(&high.replacen("2999-01-31", "2020-01-31", 1));
    assert!(code == 3 && said.contains("Probe for CLK: none of the 3 is known to be fit."), "{code} {said}");
    // Before the setup there is no photo: the choice stands, and the photo is open.
    let (code, said) = say(&all.replace("setup.png", ""));
    assert!(code == 5 && said.contains("Probe for CLK: P2 SN8 on MSO SN2.") && said.contains("[not checked] CLK there is a photo"), "{code} {said}");
    // A probe whose data are not known is not taken before one that is known to be fit.
    let (code, said) = say(&all.replace("P2 SN8,1,1,", "P2 SN8,1,,"));
    assert!(code == 0 && said.contains("Probe for CLK: P1 SN7"), "{code} {said}");
    // One probe twice, and a signal that is not the same in its rows.
    assert_eq!(say(&format!("{ROW}{ROW}")).0, 2);
    assert_eq!(say(&format!("{ROW}{}", active.replace("CLK,3.3,", "CLK,5,"))).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}
