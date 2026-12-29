//! The RC step response from start to end: a capture of a capacitor charging, its time constant with its error, held against
//! R times C with the tolerance of the parts, as a page and an Excel file.
//!
//! Every capture here is made up. Nothing is a scope's file: the answers are the ones the data were made from.

use std::path::PathBuf;
use std::process::Command;

use quarter_report::Answer;
use voltage::captures_sample::{rc_step, RC_TAU_REAL};
use voltage::fit_lab::{expect, rc_expect, report, run, verdict, Ask, Done, Kind};

/// splitmix64 and Box and Muller, as in fit_lab.rs, written again here so that the generator under test is not the sample's.
struct Noise(u64);

impl Noise {
    fn normal(&mut self) -> f64 {
        let mut next = || {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
        };
        let (a, b) = (next().max(1e-300), next());
        (-2. * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
    }
}

/// A 5 V step through `r` and `c`, read by an 8-bit scope at 1 V a division (31.25 mV a step) with `noise` volts of noise,
/// from 1 ms before the step to 8 ms after it, every 10 µs.
fn capture(r: f64, c: f64, noise: f64, seed: u64) -> String {
    let mut n = Noise(seed);
    (0..900).fold(String::from("Time (s),CH1 (V)\n"), |s, k| {
        let t = f64::from((k - 100) * 10) * 1e-6;
        let v = if t < 0. { 0. } else { 5. * (1. - (-t / (r * c)).exp()) };
        s + &format!("{t:.6},{:.5}\n", ((v + noise * n.normal()) / 0.03125).round() * 0.03125)
    })
}

fn ask(expect: Option<String>) -> Ask {
    Ask { x: "Time (s)".into(), y: "CH1 (V)".into(), kind: Kind::Exp, from: Some("0".into()), to: None, y_power: None, expect, derive: None, x_unit: None, y_unit: None, y_is: None }
}

fn tau(d: &Done) -> &voltage::fit_lab::Number {
    d.numbers.iter().find(|n| n.name == "tau").expect("a time constant")
}

#[test]
fn the_time_constant_of_a_made_up_capture_is_the_one_it_was_made_from() {
    // R = 10 kΩ and C = 100 nF: 1 ms. 8-bit steps of 31 mV and 8 mV of noise.
    let d = run(&capture(10e3, 100e-9, 0.008, 3), &ask(None)).unwrap();
    let t = tau(&d);
    assert_eq!(t.unit, "s");
    assert!((t.value - 1e-3).abs() <= 2. * t.error, "{t:?}");
    // And to well under a percent: the page would be useless otherwise.
    assert!((t.value / 1e-3 - 1.).abs() < 0.01, "{t:?}");
    // The converter's steps are known, and they are said to be what they are, not a doubt about the curve.
    assert!(d.doubts.is_empty(), "{:?}", d.doubts);
    // Over many seeds the interval holds about 95 times in 100: at least 16 of 20.
    let inside = (1..=20).filter(|k| { let d = run(&capture(10e3, 100e-9, 0.008, *k * 31), &ask(None)).unwrap(); let t = tau(&d); (t.value - 1e-3).abs() <= t.within }).count();
    assert!(inside >= 16, "{inside} of 20");
}

#[test]
fn r_times_c_is_held_with_the_tolerance_of_both_parts() {
    // 10 kΩ ± 1 % and 100 nF ± 5 %: 1 ms, and together up to 6.05 % over or under it as a worst case.
    let (text, note) = rc_expect("10 kohm +- 1 %", "100 nF +- 5 %").unwrap();
    assert!(text.starts_with("tau=1.000000000e-3 s up 6.0500 % down 5.9500 %"), "{text}");
    assert!(note.contains("R × C") && note.contains("nominal") && note.contains("not measured"), "{note}");
    // The same in other spellings.
    for (r, c) in [("10k ± 1%", "100n ± 5%"), ("10 kΩ ± 1 %", "0.1 uF ± 5 %"), ("10000 ohm +/- 1 %", "100 nF ± 5 %")] {
        assert_eq!(rc_expect(r, c).unwrap().0, text, "{r} {c}");
    }
    // Parts that are not the ones of the circuit are refused with a reason.
    assert!(rc_expect("10 kF", "100 nF").unwrap_err().contains("resistor"));
    assert!(rc_expect("10 kohm", "100 nohm").unwrap_err().contains("capacitor"));
    assert!(rc_expect("10 kohm ± soon", "100 nF").unwrap_err().contains("percent"));
    assert!(rc_expect("", "100 nF").unwrap_err().contains("no resistor"));
    // Real parts at +0.4 % and +4 % (tau 4.4 % up) are inside the 6.05 %: held. The same capture against a 47 nF label is not.
    let data = capture(10.04e3, 104e-9, 0.008, 5);
    let d = run(&data, &ask(Some(text.clone()))).unwrap();
    let r = report(&d, &ask(Some(text)), "rc.csv", data.as_bytes()).unwrap();
    assert_eq!(r.verdicts[0].answer, Answer::Held, "{:?} {:?}", r.verdicts[0], tau(&d));
    assert!((r.verdicts[0].least.unwrap() - 0.9405e-3).abs() < 1e-9 && (r.verdicts[0].most.unwrap() - 1.0605e-3).abs() < 1e-9, "{:?}", r.verdicts[0]);
    let (wrong, _) = rc_expect("10 kohm +- 1 %", "47 nF +- 5 %").unwrap();
    let (e, at) = expect(&wrong, &d.numbers).unwrap();
    assert_eq!(verdict(&d, &d.numbers[at], &e), Answer::Crossed);
    // Parts 10 % off the label (a 20 % capacitor, say) are outside it: crossed, and not smoothed over.
    let loose = run(&capture(10e3, 110e-9, 0.008, 5), &ask(None)).unwrap();
    let (e, at) = expect("tau=1 ms ± 6.05 %", &loose.numbers).unwrap();
    assert_eq!(verdict(&loose, &loose.numbers[at], &e), Answer::Crossed);
}

#[test]
fn the_sample_that_ships_has_the_tau_it_was_made_from() {
    let data = rc_step();
    assert!(data.starts_with("Made up by Quarter") && data.lines().nth(1) == Some("Time (s),CH1 (V)"), "says what it is, then its header");
    assert_eq!(data.lines().count(), 902);
    assert!((RC_TAU_REAL - 1.04416e-3).abs() < 1e-9);
    // The line of words above the header is skipped. Crop at the step.
    let d = run(&data, &ask(None)).unwrap();
    assert_eq!(d.skipped, 0, "nothing was left out for being no number");
    let t = tau(&d);
    assert!((t.value - RC_TAU_REAL).abs() <= 2. * t.error, "{t:?} against {RC_TAU_REAL}");
    assert!((t.value / RC_TAU_REAL - 1.).abs() < 0.01, "{t:?}");
    // Held against the labels with their tolerances: 1.04416 ms is 4.4 % from 1 ms, inside 6.05 %.
    let (text, _) = rc_expect("10 kohm +- 1 %", "100 nF +- 5 %").unwrap();
    let (e, at) = expect(&text, &d.numbers).unwrap();
    assert_eq!(verdict(&d, &d.numbers[at], &e), Answer::Held);
    // With the labels and no tolerance at all, 4.4 % off is a disagreement.
    let (bare, _) = rc_expect("10 kohm", "100 nF").unwrap();
    let (e, at) = expect(&bare, &d.numbers).unwrap();
    assert_eq!(verdict(&d, &d.numbers[at], &e), Answer::Crossed);
}

#[test]
fn from_the_sample_to_a_page_and_an_excel_file_in_two_commands() {
    let dir: PathBuf = std::env::temp_dir().join(format!("voltage-rc-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let voltage = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&dir).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    };
    std::fs::create_dir_all(&dir).unwrap();
    let (code, out, err) = voltage(&["sample", "rc-step", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("Made up") || out.contains("made-up"), "{out}");
    assert!(dir.join("rc-step.csv").exists());
    let fit = |extra: &[&str]| {
        let mut a = vec!["fit", "rc-step.csv", "--x", "Time (s)", "--y", "CH1 (V)", "--model", "exp", "--x-from", "0"];
        a.extend_from_slice(extra);
        voltage(&a)
    };
    let (code, out, err) = fit(&["--r", "10 kohm +- 1 %", "--c", "100 nF +- 5 %", "--to", "rc.html", "--to", "rc.xlsx"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("tau = 1.04") && out.contains("[agree]") && out.contains("acceptable 0.9405 to 1.0605 ms"), "{out}");
    let page = std::fs::read_to_string(dir.join("rc.html")).unwrap();
    assert!(page.contains("tau") && page.contains("R × C") && page.contains("not measured") && page.contains("Student"), "the page says what it holds and how");
    assert!(page.find("Made up by Quarter").is_some_and(|at| at < page.find("What the data give").unwrap()), "the page says that the data are made up, near the top");
    assert!(std::fs::read(dir.join("rc.xlsx")).unwrap().starts_with(b"PK"));
    // Wrong labels disagree, with exit 3, and the file already there stays.
    assert_eq!(fit(&["--r", "10 kohm +- 1 %", "--c", "47 nF +- 5 %"]).0, 3);
    let (code, _, err) = fit(&["--r", "10 kohm +- 1 %", "--c", "100 nF +- 5 %", "--to", "rc.html"]);
    assert_eq!(code, 2);
    assert!(err.contains("--force"), "{err}");
    // Forgetting to cut at the step is not smoothed over: the verdict is not held, and the page says what to do.
    let (code, out, _) = voltage(&["fit", "rc-step.csv", "--x", "Time (s)", "--y", "CH1 (V)", "--model", "exp", "--r", "10 kohm +- 1 %", "--c", "100 nF +- 5 %"]);
    assert_eq!(code, 5, "{out}");
    assert!(out.contains("--x-from"), "{out}");
    // A rate is no m1/s.
    assert!(!out.contains("m1/s") && fit(&["--r", "10 kohm +- 1 %", "--c", "100 nF +- 5 %"]).1.contains(" 1/s"), "{out}");
    // One part alone, or both with --expect, is refused before the work.
    assert_eq!(fit(&["--r", "10 kohm"]).0, 2);
    assert_eq!(fit(&["--r", "10 kohm", "--c", "100 nF", "--expect", "tau=1 ms"]).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}

/// The sample, the fit and the two files of the lab, in a folder of their own.
fn handed_in(extra: &[&str]) -> (PathBuf, String) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("voltage-rc-in-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let voltage = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&dir).output().unwrap();
    assert_eq!(voltage(&["sample", "rc-step", "."]).status.code(), Some(0));
    let mut a = vec!["fit", "rc-step.csv", "--x", "Time (s)", "--y", "CH1 (V)", "--model", "exp", "--x-from", "0", "--r", "10 kohm +- 1 %", "--c", "100 nF +- 5 %", "--to", "rc.html", "--to", "rc.xlsx"];
    a.extend_from_slice(extra);
    let o = voltage(&a);
    let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{said}");
    (dir, said)
}

/// One file of a workbook, by the name of its sheet ("" is the first of them).
fn xlsx_part(dir: &PathBuf, name: &str) -> String {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::fs::File::open(dir.join("rc.xlsx")).unwrap()).unwrap();
    let mut read = |n: &str| { let mut s = String::new(); z.by_name(n).unwrap_or_else(|_| panic!("no {n}")).read_to_string(&mut s).unwrap(); s };
    match name {
        "styles" | "workbook" => read(&format!("xl/{name}.xml")),
        sheet => {
            let book = read("xl/workbook.xml");
            let names: Vec<&str> = book.split("<sheet name=\"").skip(1).filter_map(|p| p.split('"').next()).collect();
            let at = names.iter().position(|n| *n == sheet).unwrap_or_else(|| panic!("no sheet {sheet} in {names:?}"));
            read(&format!("xl/worksheets/sheet{}.xml", at + 1))
        }
    }
}

#[test]
fn the_page_can_be_handed_in() {
    let (dir, _) = handed_in(&["--title", "RC step response", "--author", "A. Student", "--company", "Physics 5C"]);
    let page = std::fs::read_to_string(dir.join("rc.html")).unwrap();
    // A title of the lab, whose it is, who made it and when.
    assert!(page.contains("<h1>RC step response</h1>") && page.contains("A. Student") && page.contains("Physics 5C") && page.contains(&quarter_report::today()), "title, author, company, date");
    // Two plots: the data with the fit over them, and what is left. Both have axes with ticks and units.
    assert_eq!(page.matches("<svg").count(), 2, "data and fit on one plot, and the residuals");
    let (first, second) = (page.split("<svg").nth(1).unwrap(), page.split("<svg").nth(2).unwrap());
    assert!(first.contains("<circle") && first.contains("<polyline"), "the fit is drawn over the data");
    for plot in [first, second] {
        assert!(plot.matches("class=\"tick\"").count() >= 8, "ticks on both axes");
        assert!(plot.contains(">Time (ms)<") && (plot.contains(">CH1 (V)<") || plot.contains(">Residual (")), "units on both axes");
    }
    assert!(second.contains("class=\"zero\""), "a zero line under the residuals");
    // What went in: the parts, the model, the crop and the file with its sum.
    let inputs = &page[page.find("Inputs").expect("a table of inputs")..];
    for want in ["Resistor R", "10 kΩ ± 1 %", "Capacitor C", "100 nF ± 5 %", "Exponential", "x from 0", "rc-step.csv", &quarter_report::sha256(rc_step().as_bytes())] {
        assert!(inputs.contains(want), "inputs: {want}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_workbook_can_be_handed_in() {
    let (dir, _) = handed_in(&["--title", "RC step response", "--company", "Physics 5C"]);
    let data = xlsx_part(&dir, "Data and fit");
    assert!(data.matches("<row").count() >= 801, "every point of the fit");
    for head in ["Time (s)", "Measured (V)", "Fit (V)", "Residual (V)"] {
        assert!(data.contains(&format!(">{head}<")), "{head}");
    }
    // Text that is long wraps. No number is cut to a format that hides a digit: 4.9996 is not 5.000.
    let (styles, about, limits) = (xlsx_part(&dir, "styles"), xlsx_part(&dir, "About"), xlsx_part(&dir, "Limits"));
    assert!(styles.contains("wrapText") && !styles.contains("formatCode"), "wrapping, and no fixed number of decimals");
    assert!(data.split("<c ").skip(1).filter(|c| c.contains("<v>")).all(|c| !c.contains(" s=\"")), "a number is shown as it is");
    assert!(about.contains("s=\"") && about.contains("Physics 5C") && about.contains("RC step response"));
    assert!(!limits.contains(">Reason<"), "an empty column is no column");
    // Without a company there is no empty row for it.
    let (plain, _) = handed_in(&[]);
    assert!(!xlsx_part(&plain, "About").contains(">Company<"), "no empty Company row");
    for d in [dir, plain] {
        std::fs::remove_dir_all(&d).ok();
    }
}

#[test]
fn a_range_is_printed_as_the_verdict_uses_it() {
    let (dir, _) = handed_in(&[]);
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["fit", "rc-step.csv", "--x", "Time (s)", "--y", "CH1 (V)", "--model", "exp", "--x-from", "0", "--r", "10 kohm +- 1 %", "--c", "47 nF +- 5 %"]).current_dir(&dir).output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    // 0.47 ms, 5.95 % under and 6.05 % over: the range of the verdict to the digit that it needs, and no other.
    assert!(out.contains("acceptable 442.035 to 498.435 µs"), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}
