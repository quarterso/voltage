//! `voltage emc` with the export of a receiver as it is, both detectors in two files, and the lines of a port. By hand, 47 CFR
//! 15.107(a) class B at 0.2 MHz: 66 - 10 x log(0.2 / 0.15) / log(0.5 / 0.15) = 63.6 dBuV quasi-peak, and 53.6 average. So 58
//! quasi-peak is 5.6 under, 45 average 8.6 under, and 57 average 3.4 over.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-fric-emc-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    /// As a receiver in Europe writes it: titles, semicolons, decimal commas, and µ as one byte of Latin-1.
    fn put(&self, name: &str, titles: &str, points: &[(f64, f64)]) {
        let text = points.iter().fold(format!("{titles}\nFrequency (MHz);Level (dBµV);Margin (dB)\n"), |s, (f, v)| s + &format!("{f:.4};{v:.1};6.0\n").replace('.', ","));
        std::fs::write(self.0.join(name), text.chars().map(|c| u8::try_from(u32::from(c)).unwrap()).collect::<Vec<u8>>()).unwrap();
    }
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("emc").args(args).args(["--kind", "conducted", "--limit", "B", "--rbw", "9", "--unsure", "2", "--factors", "none"]).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// 0.15 to 30 MHz in steps of 5 kHz at one level, and another one at 0.2 MHz.
fn scan(level: f64, at_200_khz: f64) -> Vec<(f64, f64)> {
    (0..=5970).map(|k| (0.15 + 0.005 * f64::from(k), if k == 10 { at_200_khz } else { level })).collect()
}

const QUASI: &str = "Receiver RX-9;serial 33\nDetector: Quasi-peak\nRBW;9;kHz\n";
const AVERAGE: &str = "Receiver RX-9;serial 33\nDetector: Average\nRBW;9;kHz\n";

#[test]
fn two_exports_of_a_receiver_end_as_one_pass_or_fail() {
    let d = Dir::new("two");
    d.put("qp.csv", QUASI, &scan(30., 58.));
    d.put("av.csv", AVERAGE, &scan(25., 45.));
    for files in [["qp.csv", "av.csv"], ["av.csv", "qp.csv"]] {
        let (code, said) = d.say(&[files[0], files[1], "--detector", "both"]);
        assert!(code == 0 && said.contains("limit 63.6, 5.6 dB under") && said.contains("limit 53.6, 8.6 dB under"), "{code} {said}");
        assert!(said.contains("The heading of qp.csv is in line 5") && said.contains("qp.csv that are not used: Margin (dB)"), "{said}");
    }
    d.put("av.csv", AVERAGE, &scan(25., 57.));
    let (code, said) = d.say(&["qp.csv", "av.csv", "--detector", "both"]);
    assert!(code == 3 && said.contains("3.4 dB over"), "{code} {said}");
    // The average scan alone has a hole, from 0.4 to 0.5 MHz.
    let holed: Vec<(f64, f64)> = scan(25., 45.).into_iter().filter(|p| !(0.4..0.5).contains(&p.0)).collect();
    d.put("av.csv", AVERAGE, &holed);
    let (code, said) = d.say(&["qp.csv", "av.csv", "--detector", "both"]);
    assert!(code == 5 && said.contains("wider than its bandwidth") && said.contains("5 of 6 checks passed"), "{code} {said}");
}

/// An average reading that is taken for a quasi-peak one would pass a limit that it says nothing of.
#[test]
fn a_scan_is_not_taken_for_one_of_another_detector() {
    let d = Dir::new("detector");
    d.put("av.csv", AVERAGE, &scan(25., 45.));
    let (code, said) = d.say(&["av.csv", "--detector", "quasi-peak"]);
    assert!(code == 2 && said.contains("av.csv says that its detector is average"), "{code} {said}");
    // Two files that say nothing: a person gives the order. The wrong one is seen, since 58 is over 45.
    d.put("a.csv", "Receiver RX-9\n", &scan(30., 58.));
    d.put("b.csv", "Receiver RX-9\n", &scan(25., 45.));
    let (code, said) = d.say(&["a.csv", "b.csv", "--detector", "both"]);
    assert!(code == 2 && said.contains("cannot be determined"), "{code} {said}");
    assert_eq!(d.say(&["a.csv", "b.csv", "--detector", "quasi-peak,average"]).0, 0);
    let (code, said) = d.say(&["a.csv", "b.csv", "--detector", "average,quasi-peak"]);
    assert!(code == 2 && said.contains("wrong way round"), "{code} {said}");
    // A level under a name that is not known is not passed over.
    std::fs::write(d.0.join("c.csv"), "MHz,dBuV,Trace 2 (dBuV)\n0.15,30,90\n").unwrap();
    let (code, said) = d.say(&["c.csv", "--detector", "quasi-peak"]);
    assert!(code == 2 && said.contains("Trace 2 (dBuV)"), "{code} {said}");
}

#[test]
fn a_line_without_a_scan_is_not_checked() {
    let d = Dir::new("lines");
    d.put("plus.csv", &format!("{QUASI}Line: plus\n"), &scan(30., 50.));
    let one = |more: &[&str]| {
        let mut a = more.to_vec();
        a.extend(["--detector", "quasi-peak"]);
        d.say(&a)
    };
    // 50 quasi-peak is under the average limit too, 3.6 dB. Nobody named the lines, so the output says that there is one.
    let (code, said) = one(&["plus.csv"]);
    assert!(code == 0 && said.contains("One line was scanned"), "{code} {said}");
    let (code, said) = one(&["plus=plus.csv", "--lines", "plus,minus"]);
    assert!(code == 5 && said.contains("[not checked] minus under the limits") && said.contains("No scan of this line was given") && said.contains("6 of 7 checks passed"), "{code} {said}");
    d.put("minus.csv", &format!("{QUASI}Line: minus\n"), &scan(31., 50.));
    let (code, said) = one(&["plus=plus.csv", "minus=minus.csv", "--lines", "plus,minus"]);
    assert!(code == 0 && said.contains("All 12 checks passed") && said.contains("minus, 0.15 to 0.5 MHz"), "{code} {said}");
    // 70 is 6.4 over 63.6, on the second line only.
    d.put("minus.csv", &format!("{QUASI}Line: minus\n"), &scan(31., 70.));
    let (code, said) = one(&["plus=plus.csv", "minus=minus.csv", "--lines", "plus,minus"]);
    assert!(code == 3 && said.contains("[FAIL]        minus, 0.15 to 0.5 MHz"), "{code} {said}");
    // One scan for both lines, a scan of the other line, and a scan of no line.
    d.put("copy.csv", QUASI, &scan(30., 50.));
    let (code, said) = one(&["plus=plus.csv", "minus=copy.csv", "--lines", "plus,minus"]);
    assert!(code == 2 && said.contains("one of them is a copy"), "{code} {said}");
    let (code, said) = one(&["minus=plus.csv", "--lines", "plus,minus"]);
    assert!(code == 2 && said.contains("plus.csv names the line plus"), "{code} {said}");
    assert_eq!(one(&["plus.csv", "--lines", "plus,minus"]).0, 2);
}

/// The scan with 50 dBuV at 0.2 MHz as text: 13.6 under the quasi-peak limit and 3.6 under the average one, so as a quasi-peak
/// scan it passes. `more` is written behind each row.
fn table(head: &str, more: impl Fn(usize) -> &'static str) -> String {
    scan(30., 50.).iter().enumerate().fold(format!("{head}\n"), |s, (i, (f, v))| s + &format!("{f:.4};{v:.1}{}\n", more(i)))
}

/// An average reading passed as a quasi-peak one when only a column, or the line above the units, named the detector.
#[test]
fn a_detector_that_the_file_names_anywhere_is_read() {
    let d = Dir::new("named");
    let quasi = |text: String| {
        std::fs::write(d.0.join("s.csv"), text).unwrap();
        d.say(&["s.csv", "--detector", "quasi-peak"])
    };
    for head in ["MHz;dBuV;Detector", "MHz;dBuV;Det."] {
        let (code, said) = quasi(table(head, |_| ";QP"));
        assert!(code == 0 && said.contains("13.6 dB under"), "{head}: {code} {said}");
        let (code, said) = quasi(table(head, |_| ";AV"));
        assert!(code == 2 && said.contains("its detector is average"), "{head}: {code} {said}");
        let (code, said) = quasi(table(head, |i| if i == 10 { ";AV" } else { ";QP" }));
        assert!(code == 2 && said.contains("more than one detector"), "{head}: {code} {said}");
        let (code, said) = quasi(table(head, |_| ";RMS"));
        assert!(code == 2 && said.contains("is not recognized as peak"), "{head}: {code} {said}");
    }
    let (code, said) = quasi(table("Frequency;Quasi-peak\nMHz;dBuV", |_| ""));
    assert_eq!(code, 0, "{said}");
    for (head, why) in [
        ("Frequency;Average\nMHz;dBuV", "its detector is average"),
        ("Trace;Average\nMHz;dBuV", "its detector is average"),
        ("Detector: Quasi-peak\nDetector of trace 2: Average\nMHz;dBuV", "more than one detector"),
        ("Detector: Peak, Quasi-peak\nMHz;dBuV", "more than one detector"),
        ("Detector: RMS-Average\nMHz;dBuV", "is not recognized as peak"),
    ] {
        let (code, said) = quasi(table(head, |_| ""));
        assert!(code == 2 && said.contains(why), "{head}: {code} {said}");
    }
}

#[test]
fn a_column_of_the_line_is_compared_with_the_line_that_was_typed() {
    let d = Dir::new("column");
    let l1 = |text: String| {
        std::fs::write(d.0.join("s.csv"), text).unwrap();
        d.say(&["L1=s.csv", "--lines", "L1,N", "--detector", "quasi-peak"])
    };
    let (code, said) = l1(table("MHz;dBuV;Line", |_| ";L1"));
    assert!(code == 5 && said.contains("No scan of this line was given"), "{code} {said}");
    let others: [fn(usize) -> &'static str; 2] = [|_| ";N", |i| if i == 10 { ";N" } else { ";L1" }];
    for more in others {
        let (code, said) = l1(table("MHz;dBuV;Line", more));
        assert!(code == 2 && said.contains("s.csv names the line N"), "{code} {said}");
    }
}

/// 150.1 / 1000 is 0.15009999999999998 and not 0.1501. 50 dBuV average over 40 quasi-peak at one frequency cannot be, and passed
/// both limits, 66 and 56 there, since the two frequencies were not seen as one.
#[test]
fn the_wrong_order_of_two_files_is_seen_across_khz_and_mhz() {
    let d = Dir::new("khz");
    let write = |name: &str, head: &str, per: f64, level: f64, at: f64| {
        let mut points = scan(level, level);
        points.insert(1, (0.1501, at));
        let text = points.iter().fold(format!("{head}\n"), |s, (f, v)| s + &format!("{:.4},{v}\n", f * per));
        std::fs::write(d.0.join(name), text).unwrap();
    };
    write("a.csv", "kHz,dBuV", 1000., 30., 40.);
    write("b.csv", "MHz,dBuV", 1., 25., 38.);
    let typed = ["a.csv", "b.csv", "--detector", "quasi-peak,average"];
    let (code, said) = d.say(&typed);
    assert_eq!(code, 0, "{said}");
    write("b.csv", "MHz,dBuV", 1., 25., 50.);
    let (code, said) = d.say(&typed);
    assert!(code == 2 && said.contains("wrong way round"), "{code} {said}");
    // The same scan in kHz and in MHz is one scan.
    write("b.csv", "MHz,dBuV", 1., 30., 40.);
    let (code, said) = d.say(&typed);
    assert!(code == 2 && said.contains("one of them is a copy"), "{code} {said}");
}
