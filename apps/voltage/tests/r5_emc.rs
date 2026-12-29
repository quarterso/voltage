//! Through the real program. By hand: 100, 150, 200 and 500 uV/m are 40.0, 43.5, 46.0 and 54.0 dBuV/m. A reading of 20 dBuV
//! with an antenna factor of 12 dB/m, 2 dB of cable and no gain is 34 dBuV/m: 6 dB under 40. Class A at 10 m is 90 uV/m, 39.1
//! dBuV/m, and at 3 m 10.5 dB more: 49.5.

use std::process::Command;

/// A scan from one frequency to another with a step, all at one level but for one point.
fn scan(from: f64, to: f64, step: f64, level: f64, one: (f64, f64)) -> String {
    let n = ((to - from) / step).round() as usize;
    (0..=n).map(|k| from + step * k as f64).fold("MHz,dBuV\n".to_string(), |s, f| s + &format!("{f:.4},{}\n", if (f - one.0).abs() < step / 2. { one.1 } else { level }))
}

const RADIATED: [&str; 14] = ["--kind", "radiated", "--limit", "B", "--detector", "peak", "--rbw", "120", "--unsure", "3", "--distance", "3", "--clock", "48"];

#[test]
fn row_140_a_pre_compliance_scan_against_the_limits() {
    let dir = std::env::temp_dir().join(format!("voltage-emc-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("f.csv"), "MHz,Factor dB,Cable dB,Gain dB\n30,12,2,0\n1000,12,2,0\n").unwrap();
    std::fs::write(dir.join("lisn.csv"), "MHz,Factor dB,Cable dB,Gain dB\n0.15,0,0,0\n30,0,0,0\n").unwrap();
    let say = |scan: &str, args: &[&str], factors: &str| {
        std::fs::write(dir.join("s.csv"), scan).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["emc", "s.csv", "--factors", factors]).args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let with = |k: &str, v: &'static str| {
        let mut a = RADIATED;
        let i = a.iter().position(|x| *x == k).unwrap();
        a[i + 1] = v;
        a
    };
    let quiet = scan(30., 1000., 0.1, 10., (50., 20.));
    let (code, said) = say(&quiet, &RADIATED, "f.csv");
    assert!(code == 0 && said.contains("34.0 dBuV/m at 50.000 MHz, limit 40.0, 6.0 dB under") && said.contains("All 4 checks passed") && said.contains("limit 43.5") && said.contains("limit 46.0") && said.contains("limit 54.0"), "{code} {said}");
    // 30 dBuV is 44 dBuV/m, 4 over. The peak alone is no fail; with the quasi-peak detector it is one.
    let loud = scan(30., 1000., 0.1, 10., (50., 30.));
    let (code, said) = say(&loud, &RADIATED, "f.csv");
    assert!(code == 5 && said.contains("Measure this frequency again with the quasi-peak detector"), "{code} {said}");
    let (code, said) = say(&loud, &with("--detector", "quasi-peak"), "f.csv");
    assert!(code == 3 && said.contains("4.0 dB over"), "{code} {said}");
    // Class A at 3 m: 49.5, so 44 is 5.5 under it. At 10 m it is 39.1.
    let (code, said) = say(&loud, &with("--limit", "A"), "f.csv");
    assert!(code == 0 && said.contains("limit 49.5, 5.5 dB under"), "{code} {said}");
    let mut far = with("--limit", "A");
    far[11] = "10";
    assert!(say(&quiet, &far, "f.csv").1.contains("limit 39.1"));
    // 6 dB of room are not enough when a level may be off by 7.
    assert_eq!(say(&quiet, &with("--unsure", "7"), "f.csv").0, 5);
    // A scan with holes, one with a narrow filter, one that ends too early for a clock of 200 MHz.
    let (code, said) = say(&scan(30., 1000., 0.5, 10., (50., 20.)), &RADIATED, "f.csv");
    assert!(code == 5 && said.contains("wider than its bandwidth"), "{code} {said}");
    assert_eq!(say(&quiet, &with("--rbw", "100"), "f.csv").0, 5);
    let (code, said) = say(&quiet, &with("--clock", "200"), "f.csv");
    assert!(code == 5 && said.contains("1000 to 2000 MHz"), "{code} {said}");
    // Too near, and without the antenna factor.
    assert_eq!(say(&quiet, &with("--distance", "1"), "f.csv").0, 2);
    assert_eq!(say(&quiet, &RADIATED, "none.csv").0, 2);
    // On the mains, class B: at 0.2 MHz the quasi-peak limit is 66 - 10 log(0.2/0.15) / log(0.5/0.15) = 63.6, the average 53.6.
    let mains = ["--kind", "conducted", "--limit", "B", "--detector", "quasi-peak", "--rbw", "9", "--unsure", "2"];
    let (code, said) = say(&scan(0.15, 30., 0.005, 30., (0.2, 50.)), &mains, "lisn.csv");
    assert!(code == 0 && said.contains("limit 63.6, 13.6 dB under") && said.contains("limit 53.6, 3.6 dB under"), "{code} {said}");
    // 58 dBuV quasi-peak is under one limit and over the other, which is for an average.
    let (code, said) = say(&scan(0.15, 30., 0.005, 30., (0.2, 58.)), &mains, "lisn.csv");
    assert!(code == 5 && said.contains("again with the average detector"), "{code} {said}");
    assert_eq!(say(&scan(0.15, 30., 0.005, 30., (0.2, 70.)), &mains, "lisn.csv").0, 3);
    // Limits of your own on the mains go as far as their table: a scan that ends at 30 MHz does not pass a band up to 108.
    std::fs::write(dir.join("own.csv"), "From MHz,To MHz,Quasi-peak,Average\n0.15,30,66,56\n30,108,60,50\n").unwrap();
    let mut own = mains;
    own[3] = "own.csv";
    let (code, said) = say(&scan(0.15, 30., 0.005, 30., (0.2, 30.)), &own, "lisn.csv");
    assert!(code == 5 && said.contains("30 to 108 MHz"), "{code} {said}");
    // One band of your own over 30 MHz: its upper part is measured with 120 kHz, and 9 kHz reads a wide disturbance too low there.
    std::fs::write(dir.join("far.csv"), "MHz,Factor dB,Cable dB,Gain dB\n10,0,0,0\n40,0,0,0\n").unwrap();
    std::fs::write(dir.join("over.csv"), "From MHz,To MHz,Quasi-peak,Average\n10,40,60,50\n").unwrap();
    let mut over = mains;
    over[3] = "over.csv";
    let (code, said) = say(&scan(10., 40., 0.005, 30., (20., 30.)), &over, "far.csv");
    assert!(code == 5 && said.contains("The bandwidth is 9 kHz and the limit is for 120 kHz"), "{code} {said}");
    over[7] = "120";
    let (code, said) = say(&scan(10., 40., 0.1, 30., (20., 30.)), &over, "far.csv");
    assert!(code == 0 && said.contains("20.0 dB under"), "{code} {said}");
    // Above 1 GHz class B has 54 for the average and 20 dB more, 74, for the peak. 50 dBuV is 64 dBuV/m: over one and under the
    // other. 76 is 90 dBuV/m, and no average mends that.
    std::fs::write(dir.join("high.csv"), "MHz,Factor dB,Cable dB,Gain dB\n30,12,2,0\n2000,12,2,0\n").unwrap();
    let mut high = with("--clock", "200");
    high[7] = "1000";
    let (code, said) = say(&scan(1000., 2000., 1., 20., (1500., 50.)), &high, "high.csv");
    assert!(code == 5 && said.contains("under the peak limit: 64.0 dBuV/m at 1500.000 MHz, limit 74.0, 10.0 dB under") && said.contains("again with the average detector"), "{code} {said}");
    let (code, said) = say(&scan(1000., 2000., 1., 20., (1500., 76.)), &high, "high.csv");
    assert!(code == 3 && said.contains("limit 74.0, 16.0 dB over"), "{code} {said}");
    // A filter of 1 MHz below 1 GHz reads too high, so a level over the limit is no fail.
    let mut wide = with("--detector", "quasi-peak");
    wide[7] = "1000";
    let (code, said) = say(&loud, &wide, "f.csv");
    assert!(code == 5 && said.contains("a wide disturbance reads too high"), "{code} {said}");
    // Below 1.705 MHz the rules end at 30 MHz, where the radiated limits begin: nothing is passed.
    assert_eq!(say(&quiet, &with("--clock", "1"), "f.csv").0, 2);
    // 0 dBm is 107 dBuV: -87 dBm reads as 20 dBuV.
    let dbm = quiet.replace("dBuV", "dBm").replace(",10\n", ",-97\n").replace(",20\n", ",-87\n");
    assert!(say(&dbm, &RADIATED, "f.csv").1.contains("34.0 dBuV/m at 50.000 MHz"));
    std::fs::remove_dir_all(&dir).ok();
}

/// A scan on the mains with both detectors, 30 and 25 dBuV but for one point at 0.2 MHz.
fn both(quasi: f64, average: f64) -> String {
    (0..=5970).fold("MHz,Quasi-peak dBuV,Average dBuV\n".to_string(), |s, k| {
        let (q, a) = if k == 10 { (quasi, average) } else { (30., 25.) };
        s + &format!("{:.4},{q},{a}\n", 0.15 + 0.005 * f64::from(k))
    })
}

/// 47 CFR 15.107(a), class B, 0.15 to 0.5 MHz: 66 to 56 dBuV quasi-peak and 56 to 46 dBuV average, falling with the logarithm
/// of the frequency: https://www.law.cornell.edu/cfr/text/47/15.107. At 0.2 MHz that is 63.6 and 53.6.
#[test]
fn a_corrected_scan_with_both_detectors_is_judged_in_one_run() {
    let dir = std::env::temp_dir().join(format!("voltage-emc-both-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |scan: &str, more: &[&str]| {
        std::fs::write(dir.join("s.csv"), scan).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["emc", "s.csv", "--limit", "B", "--rbw", "9", "--unsure", "2"]).args(more).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let mains = ["--kind", "conducted", "--detector", "both", "--factors", "none"];
    // 58 dBuV quasi-peak is over the average limit, and the average of 45 beside it says that this is no matter.
    let (code, said) = say(&both(58., 45.), &mains);
    assert!(code == 0 && said.contains("limit 63.6, 5.6 dB under") && said.contains("limit 53.6, 8.6 dB under"), "{code} {said}");
    // 57 dBuV average is 3.4 over, 55 is 1.4 over and within the 2 dB that a level may be off.
    let (code, said) = say(&both(58., 57.), &mains);
    assert!(code == 3 && said.contains("3.4 dB over"), "{code} {said}");
    assert_eq!(say(&both(58., 55.), &mains).0, 5);
    assert_eq!(say(&both(70., 45.), &mains).0, 3);
    // The page says that nobody but the person knows that it is corrected, and which column was held against what.
    let mut page = mains.to_vec();
    page.extend(["--to", "page.html"]);
    assert_eq!(say(&both(58., 45.), &page).0, 0);
    let html = std::fs::read_to_string(dir.join("page.html")).unwrap();
    assert!(html.contains("already corrected") && html.contains("quasi-peak column"), "the page says what was typed");
    // The columns the wrong way round, one detector for two columns, two for one, and no word on the factors.
    let (code, said) = say(&both(45., 58.), &mains);
    assert!(code == 2 && said.contains("wrong way round"), "{code} {said}");
    assert_eq!(say(&both(58., 45.), &["--kind", "conducted", "--detector", "quasi-peak", "--factors", "none"]).0, 2);
    let one = scan(0.15, 30., 0.005, 30., (0.2, 50.));
    assert_eq!(say(&one, &mains).0, 2);
    let (code, said) = say(&one, &["--kind", "conducted", "--detector", "quasi-peak"]);
    assert!(code == 2 && said.contains("--factors none"), "{code} {said}");
    assert_eq!(say(&one, &["--kind", "conducted", "--detector", "quasi-peak", "--factors", "none"]).0, 0);
    // A field in dBuV is not worked out yet, whatever is typed.
    let (code, said) = say(&scan(30., 1000., 0.1, 10., (50., 20.)), &["--kind", "radiated", "--detector", "quasi-peak", "--factors", "none", "--distance", "3", "--clock", "48"]);
    assert!(code == 2 && said.contains("dBuV/m"), "{code} {said}");
    std::fs::remove_dir_all(&dir).ok();
}
