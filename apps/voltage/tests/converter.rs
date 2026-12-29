//! `voltage converter FOLDER`: the report of a DC-DC converter. All data is made up here or in `examples/converter`, and
//! each expected number is worked out by hand beside it or comes from a closed form. What cannot be judged is Not checked,
//! with the reason, and is never a pass.

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

use quarter_report::limits::Answer;
use voltage::converter::{converter, out, spec, Converter, Found};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-converter-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        files.iter().for_each(|(n, t)| std::fs::write(dir.join(n), t).unwrap());
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

const HEAD: &str = "vin 10..14 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\n";

fn read(lines: &str, files: &[(&str, &str)]) -> Converter {
    let text = format!("{HEAD}{lines}");
    let f = Folder::new(&[files, &[("converter.txt", text.as_str())]].concat());
    converter(&f.0).unwrap()
}

/// The answer to the line that begins so.
fn one<'a>(c: &'a Converter, line: &str) -> &'a Found {
    let i = c.spec.wants.iter().position(|w| w.text.starts_with(line)).unwrap_or_else(|| panic!("no line {line}"));
    &c.found[i]
}

fn near(f: &Found, want: f64, by: f64) {
    assert!(f.value.is_some_and(|v| (v - want).abs() <= by), "{f:?} is not {want}");
}

fn open(f: &Found, word: &str) {
    assert!(matches!(&f.answer, Answer::NotChecked(w) if w.contains(word)), "{f:?} should be Not checked and say {word:?}");
}

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/converter")
}

#[test]
fn the_example_fails_one_limit_and_leaves_one_unchecked() {
    let c = converter(&example()).unwrap();
    let r = out::report(&c, "");
    // 5 A at 12 V: 3.2938 x 5 = 16.469 W out, 12 x 1.5421 = 18.5052 W in, 88.997 %. Under 90 % by 1.003.
    let f = one(&c, "efficiency >= 90 % at 5 A");
    near(f, 88.997, 1e-3);
    assert_eq!(f.answer, Answer::Crossed);
    // The four accuracies at their worst: 1.0005 x 1.002 / (0.9995 x 0.998) - 1 = 0.501253 % of it, 0.44610 points.
    assert!((f.doubt - 0.44610).abs() < 1e-4, "{}", f.doubt);
    // 0.1 A was not measured. The smallest load is 0.5 A.
    open(one(&c, "efficiency >= 75 % at 0.1 A"), "the smallest load there is 500 mA");
    // 2.5 A lies in the middle of 2 A (3.3046 x 2 / (12 x 0.6006) = 91.7027 %) and 3 A (3.301 x 3 / (12 x 0.9048) = 91.2080 %).
    let f = one(&c, "efficiency >= 90 % at 2.5 A");
    near(f, 91.4553, 1e-3);
    assert!(f.answer == Answer::Held && f.found.contains("interpolated between 2.00 A and 3.00 A"), "{f:?}");
    // Load: 3.3100 - 3.2938 = 16.2 mV of 3.3 V. Line at 5 A: 3.2968 - 3.2893 = 7.5 mV.
    near(one(&c, "load regulation"), 0.490909, 1e-5);
    near(one(&c, "line regulation"), 0.227273, 1e-5);
    // The sweep is K / (jf (1 + jf/a)(1 + jf/b)) with K = 50 kHz, a = 150 kHz, b = 600 kHz. By Routh it oscillates at
    // K = a + b, so the gain margin is 750 / 50 = 15, which is 23.522 dB. The straight lines between points cost a little.
    near(one(&c, "gain margin"), 20. * 15f64.log10(), 0.02);
    near(one(&c, "inrush"), 1.56, 1e-9);
    // 90 % of 3.30 V is 2.97 V, in the middle between 2.96 V at 4.80 ms and 2.98 V at 4.81 ms. EN comes up in the middle
    // of 0.99 and 1.00 ms. 4.805 - 0.995 = 3.81 ms.
    near(one(&c, "soft-start"), 3.81e-3, 1e-8);
    near(one(&c, "ripple"), 0.030, 1e-9);
    near(one(&c, "switch rating"), 16.2, 1e-9);
    assert!(one(&c, "switch rating").found.contains("rings at 150 MHz"), "{:?}", one(&c, "switch rating"));
    // On the diode for 30 ns.
    near(one(&c, "dead time"), 30e-9, 0.6e-9);
    // The drawing: an ideal switch node into 4.7 uH and 8 uF. The current of the coil swings by (12 - 3.3) x 0.55 us / 4.7 uH
    // = 1.01809 A, and the ripple is that over 8 f C (Erickson, Fundamentals of Power Electronics; from memory, not
    // opened): 1.01809 / (8 x 500 kHz x 8 uF) = 31.815 mV. The formula leaves out what the load takes of the ripple.
    let i = c.spec.wants.iter().position(|w| w.text.starts_with("ripple")).unwrap();
    let sim = c.simulated[i].clone().unwrap().unwrap();
    assert!((sim - 31.815e-3).abs() < 0.02 * 31.815e-3, "{sim}");
    assert!(out::words(&c).contains("[simulated]   Output ripple, peak to peak: measured 30.0 mV, simulated 31."), "{}", out::words(&c));
    let words = |a: fn(&Answer) -> bool| r.verdicts.iter().filter(|v| a(&v.answer)).count();
    assert_eq!((words(|a| *a == Answer::Crossed), words(|a| matches!(a, Answer::NotChecked(_)))), (1, 1), "{}", out::words(&c));
    assert_eq!(r.exit_code(), 3);
    assert_eq!(out::words(&c).lines().next().unwrap(), "1 of 15 checks failed, 1 not checked. Failed: efficiency at 5.00 A: 89.0 %, limit ≥ 90.0 %.");
}

#[test]
fn the_page_and_the_workbook_name_their_files_by_sha256() {
    let c = converter(&example()).unwrap();
    let r = out::report(&c, "Test Company");
    let page = quarter_report::page::page(&r);
    for f in ["converter.txt", "efficiency.csv", "loop.csv", "start.csv", "ripple.csv", "switch.csv", "output-filter.asc"] {
        let sum = quarter_report::sha256(&std::fs::read(example().join(f)).unwrap());
        assert!(page.contains(f) && page.contains(&sum), "{f}");
    }
    for word in ["1 of 15 checks failed", "Efficiency over load", "made-up data", "20.0 MHz bandwidth limit", "Test Company", "Lost (W)", "Measured beside simulated (output-filter.asc)"] {
        assert!(page.contains(word), "{word}");
    }
    // A limit is dots and a measured curve is a line: the lines of the first chart are those of the three inputs.
    let chart = page[page.find("Efficiency over load").unwrap()..].split("</svg>").next().unwrap();
    assert_eq!((chart.matches("<polyline").count(), chart.contains("Limits")), (3, true));
    assert!(!page.contains("NaN") && !page.contains('\u{2014}'), "no NaN and no long dash on the page");
    assert!(quarter_report::book::book(&r).unwrap().starts_with(b"PK"));
    let j = out::json(&c);
    assert_eq!((j["exit_code"].as_i64(), j["checks"].as_array().unwrap().len(), j["loads"].as_array().unwrap().len()), (Some(3), 15, 18));
}

#[test]
fn a_wrong_line_is_refused_with_its_number_and_its_reason() {
    for (line, why) in [
        ("efficiency <= 90 % at 2 A", "takes >="),
        ("efficiency >= 90 %", "at which load"),
        ("efficiency >= 190 % at 2 A", "at most 100"),
        ("efficiency >= 90 % at 2 V", "has to be in A"),
        ("efficiency >= 90 % at 2 A maybe", "\"maybe\" is not understood"),
        ("ripple 50 mV", "needs <=, >= or a range"),
        ("ripple <= nan V", "no number"),
        ("ripple <= inf V", "no number"),
        ("ripple <= 1e999 V", "no number"),
        ("ripple <= -5 mV", "no number"),
        ("ripple <= 50", "no unit"),
        ("soft-start 6..2 ms", "lower end comes first"),
        ("rated 5 A", "written twice"),
        ("vout 5 V ±2 %", "written twice"),
        ("accuracy vin 0.1", "no unit"),
        ("accuracy vin 60 %", "under 50"),
        ("accuracy ohms 1 %", "no accuracy here"),
        ("file table ../secret.csv", "without a path"),
        ("file loop a.csv phase", "phase margin"),
        ("file loop \"a b.csv", "quote"),
        ("file ripple a.csv node SW", "not understood after file ripple"),
        ("magic 5", "the line is not understood"),
        ("phase margin >= 45 ° [bad id!]", "requirement id"),
    ] {
        let e = spec::parse(&format!("{HEAD}{line}\n")).unwrap_err();
        assert!(e.contains("line 4") && e.contains(why), "{line}: {e}");
    }
    assert!(spec::parse("vin 12 V\nvout 5 V ±1 %\nripple <= 1 mV\n").unwrap_err().contains("no rated line"));
    assert!(spec::parse(HEAD).unwrap_err().contains("asks for nothing"));
    assert!(spec::parse("").is_err());
}

#[test]
fn a_line_is_read_as_a_person_writes_it() {
    let s = spec::parse("vin 12 V ± 10 %\nvout 3.3V +/- 0.1V\nrated 500 mA\nefficiency ≥ 90% at 250mA with 13.2 V [PWR-001]\nsoft start 2 .. 6 ms\naccuracy iin 0.2 % + 1 mA\nfile start \"my start.csv\" output +3V3 in V\n").unwrap();
    assert!((s.vin.0 - 10.8).abs() < 1e-12 && (s.vin.1 - 13.2).abs() < 1e-12 && s.nominal == 12.);
    assert_eq!((s.wants[0].requirement.as_deref(), s.wants[0].least), (Some("PWR-001"), Some(90.)));
    assert_eq!((s.wants[1].least, s.wants[1].most), (Some(0.002), Some(0.006)));
    assert_eq!(s.meters[1], Some(spec::Accuracy { part: 0.002, plus: 0.001 }));
    let f = s.file(spec::Kind::Start).unwrap();
    assert_eq!((f.name.as_str(), f.channel.as_ref().unwrap().name.as_str(), f.channel.as_ref().unwrap().unit), ("my start.csv", "+3V3", Some("V")));
}

/// 12 V in: 1 A at 80 % (5 W out, 6.25 W in), 2 A at 90 % (10 W, 11.1111 W), 4 A at 88 % (20 W, 22.72727 W).
const LOADS: &str = "Vin (V),Iin (mA),Vout (V),Iout (A)\n12,520.833333,5,1\n12,925.925926,5,2\n12,1893.939394,5,4\n";

#[test]
fn a_load_that_was_not_measured_is_never_worked_out() {
    let c = read("efficiency >= 50 % at 3 A\nefficiency >= 50 % at 4.5 A\nefficiency >= 50 % at 0.5 A\nefficiency >= 50 % at 2 A with 14 V\nefficiency >= 50 % from 1 A to 5 A\nfile table t.csv\n", &[("t.csv", LOADS)]);
    // The middle of 90 % and 88 %.
    near(one(&c, "efficiency >= 50 % at 3 A"), 89., 1e-5);
    assert!(one(&c, "efficiency >= 50 % at 3 A").found.contains("not measured there"));
    open(one(&c, "efficiency >= 50 % at 4.5 A"), "the largest load there is 4.00 A");
    open(one(&c, "efficiency >= 50 % at 0.5 A"), "the smallest load there is 1.00 A");
    open(one(&c, "efficiency >= 50 % at 2 A with 14 V"), "Nothing was measured with 14.0 V in");
    open(one(&c, "efficiency >= 50 % from 1 A to 5 A"), "5.00 A was not measured");
}

#[test]
fn the_curve_says_where_it_dips_under_its_limit() {
    let c = read("efficiency >= 85 % from 1 A to 4 A\nefficiency >= 80 % from 1 A to 4 A\nfile table t.csv\n", &[("t.csv", LOADS)]);
    // From 80 % at 1 A to 90 % at 2 A it passes 85 % at 1.5 A.
    let f = one(&c, "efficiency >= 85 %");
    near(f, 80., 1e-5);
    assert!(f.answer == Answer::Crossed && f.found.contains("Under 85.0 % from 1.00 A to 1.50 A"), "{f:?}");
    near(one(&c, "efficiency >= 80 %"), 80., 1e-5);
}

#[test]
fn a_pass_inside_the_uncertainty_is_said_as_such_and_does_not_count_as_one() {
    // 2 A: 90 %. The meters: 1.005 x 1.005 / (0.995 x 0.995) - 1 = 2.0201 % of it, 1.8181 points.
    let ask = "efficiency >= 89 % at 2 A\nefficiency >= 91 % at 2 A\nefficiency >= 88 % at 2 A\nefficiency >= 92 % at 2 A\naccuracy vin 0.5 % iin 0.5 % vout 0.5 % iout 0.5 %\nfile table t.csv\n";
    let c = read(ask, &[("t.csv", LOADS)]);
    let f = one(&c, "efficiency >= 89 %");
    assert!((f.doubt - 1.81814).abs() < 1e-4, "{}", f.doubt);
    open(f, "reads as a pass by 1.00 %, inside the uncertainty of ±1.82 %");
    open(one(&c, "efficiency >= 91 %"), "reads as a fail by 1.00 %");
    assert_eq!(one(&c, "efficiency >= 88 %").answer, Answer::Held);
    assert_eq!(one(&c, "efficiency >= 92 %").answer, Answer::Crossed);
    // Without the accuracies the same table passes, and the page says that they are not included.
    let c = read("efficiency >= 89 % at 2 A\nfile table t.csv\n", &[("t.csv", LOADS)]);
    assert_eq!(one(&c, "efficiency").answer, Answer::Held);
    assert!(quarter_report::page::page(&out::report(&c, "")).contains("not given, so it is not included"));
}

#[test]
fn regulation_needs_the_whole_range() {
    let full = "Vin (V),Iin (A),Vout (V),Iout (A)\n10,0.3,5.02,0.4\n10,2.5,4.95,4\n12,0.2,5.03,0.4\n12,2,5.04,2\n12,2.1,4.98,4\n14,0.2,5.03,0.4\n14,1.8,5.00,4\n";
    let ask = "line regulation <= 1.5 %\nline regulation <= 60 mV at 0.4 A\nload regulation <= 1 %\nload regulation <= 50 mV from 2 A\nfile table t.csv\n";
    let c = read(ask, &[("t.csv", full)]);
    // At 4 A: 5.00 - 4.95 = 50 mV of 5 V, 1 %. At 0.4 A: 10 mV.
    near(one(&c, "line regulation <= 1.5"), 1., 1e-9);
    near(one(&c, "line regulation <= 60"), 0.01, 1e-9);
    // At 12 V the highest is in the middle: 5.04 - 4.98 = 60 mV, 1.2 %. From the ends alone it would be 1.0 %.
    near(one(&c, "load regulation <= 1 %"), 1.2, 1e-9);
    assert_eq!(one(&c, "load regulation <= 1 %").answer, Answer::Crossed);
    near(one(&c, "load regulation <= 50"), 0.06, 1e-9);
    // The output at every point: 4.95 V is 50 mV over the low end of 4.9 V, and 5.04 V is 60 mV under the high end.
    near(one(&c, "vout"), 4.95, 1e-9);
    // 14 V was not measured: what was seen passes, and the rest is not known.
    let part = full.replace("14,", "13,");
    let c = read(ask, &[("t.csv", &part)]);
    open(one(&c, "line regulation <= 1.5"), "the range is 10 to 14 V");
    open(one(&c, "vout"), "the range is 10 to 14 V");
    // No light load, and none at the rated current.
    let c = read(ask, &[("t.csv", "Vin (V),Iin (A),Vout (V),Iout (A)\n12,1,5,2\n12,2.1,4.98,4\n")]);
    open(one(&c, "load regulation <= 1 %"), "over 10 % of the rated");
    let c = read(ask, &[("t.csv", "Vin (V),Iin (A),Vout (V),Iout (A)\n12,0.2,5,0.4\n12,1,4.98,2\n")]);
    open(one(&c, "load regulation <= 1 %"), "the largest load there is 2.00 A");
}

#[test]
fn a_bad_row_or_column_is_named_and_not_used() {
    let ask = "efficiency >= 50 % at 2 A\nfile table t.csv\n";
    let c = read(ask, &[("t.csv", "Vin (V),Iin (A),Vout (V),Iout (A)\n12,0.9259,5,2\n12,x,5,3\n12,-1,5,3\n12,0.5,5,3\n12,nan,5,3\n12,inf,5,3\nremark,,,\n")]);
    let r = out::report(&c, "");
    assert_eq!(r.skipped.len(), 5, "{:?}", r.skipped);
    assert!(r.skipped.iter().any(|s| s.1.contains("over 100 %")) && r.skipped.iter().any(|s| s.1.contains("below 0")));
    // Every limit but the tolerance of the output passes, and the report is still not green.
    assert_ne!(r.exit_code(), 0);
    for (text, why) in [
        ("Vin,Iin (A),Vout (V),Iout (A)\n12,1,5,2\n", "the column Vin has no unit"),
        ("Vin (V),Iin (V),Vout (V),Iout (A)\n12,1,5,2\n", "the column Iin is in V"),
        ("Vin (V),Vin (V),Iin (A),Vout (V),Iout (A)\n12,12,1,5,2\n", "2 columns are called Vin"),
        ("Vin (V),Iin (A),Vout (V)\n12,1,5\n", "no header with the four columns"),
        ("Vin (V),Iin (A),Vout (V),Iout (A)\n", "no row with numbers"),
        ("", "no header"),
    ] {
        let c = read(ask, &[("t.csv", text)]);
        open(one(&c, "efficiency"), why);
        assert_eq!(out::report(&c, "").exit_code(), 5);
    }
    // Units in a row of their own, and decimal commas.
    let c = read(ask, &[("t.csv", "Vin;Iin;Vout;Iout\nV;mA;V;A\n12,0;925,925926;5,0;2,0\n")]);
    near(one(&c, "efficiency"), 90., 1e-5);
}

/// The loop K / (s (s + 1)(s + 5)) of the textbooks, s = jw. By Routh it oscillates at K = 30 and w = sqrt 5, so its gain
/// margin is 30 / K. The crossover solves u^3 + 26 u^2 + 25 u = K^2 with u = w^2, done apart from this code by bisection:
/// w = 1.22706 and a phase margin of 25.3898° for K = 10, and w = 3.90728 and -23.6504° for K = 100.
fn textbook(k: f64, to: f64, phase: impl Fn(f64) -> f64, head: &str) -> String {
    let n = 400;
    (0..=n).fold(format!("Frequency (Hz),Gain (dB),{head}\n"), |a, i| {
        let f = 0.01 * (to / 0.01f64).powf(f64::from(i) / f64::from(n));
        let w = TAU * f;
        let gain = 20. * (k / (w * w.hypot(1.) * w.hypot(5.))).log10();
        let lag = 90. + w.atan().to_degrees() + (w / 5.).atan().to_degrees();
        a + &format!("{f:e},{gain},{}\n", phase(lag))
    })
}

#[test]
fn margins_fit_the_closed_form_in_both_ways_to_show_a_phase() {
    let ask = |p: &str| format!("phase margin >= 20 °\ngain margin >= 6 dB\nfile loop l.csv{p}\n");
    let wrap = |d: f64| (d + 180.).rem_euclid(360.) - 180.;
    for (what, text) in [
        (" phase margin", textbook(10., 10., |lag| 180. - lag, "Phase (deg)")),
        (" phase raw", textbook(10., 10., |lag| -lag, "Phase (°)")),
        // On a screen from -180° to 180° it jumps at the edge.
        (" phase raw", textbook(10., 10., |lag| wrap(-lag), "Phase (deg)")),
        // Nothing in the specification, and the header says it.
        ("", textbook(10., 10., |lag| 180. - lag, "Phase margin (deg)")),
    ] {
        let c = read(&ask(what), &[("l.csv", &text)]);
        near(one(&c, "phase margin"), 25.3898, 0.01);
        near(one(&c, "gain margin"), 20. * 3f64.log10(), 0.01);
        assert_eq!((&one(&c, "phase margin").answer, &one(&c, "gain margin").answer), (&Answer::Held, &Answer::Held), "{what}");
    }
    let c = read(&ask(" phase raw"), &[("l.csv", &textbook(100., 10., |lag| wrap(-lag), "Phase (deg)"))]);
    near(one(&c, "phase margin"), -23.6504, 0.01);
    near(one(&c, "gain margin"), 20. * 0.3f64.log10(), 0.01);
    assert_eq!(one(&c, "phase margin").answer, Answer::Crossed);
    assert_eq!(one(&c, "gain margin").answer, Answer::Crossed);
}

#[test]
fn a_phase_that_nobody_explained_is_not_checked() {
    let raw = textbook(10., 10., |lag| -lag, "Phase (deg)");
    let c = read("phase margin >= 20 °\ngain margin >= 6 dB\nfile loop l.csv\n", &[("l.csv", &raw)]);
    open(one(&c, "phase margin"), "differ by 180°");
    open(one(&c, "gain margin"), "differ by 180°");
    let c = read("phase margin >= 20 °\nfile loop l.csv phase raw\n", &[("l.csv", &raw.replace("Phase", "Phase margin"))]);
    open(one(&c, "phase margin"), "One of them is wrong");
}

#[test]
fn a_sweep_that_ends_early_or_jumps_is_not_checked() {
    let ask = "phase margin >= 20 °\ngain margin >= 6 dB\nfile loop l.csv phase raw\n";
    // The phase is at its edge at sqrt 5 / 2 pi = 0.356 Hz. A sweep up to 0.3 Hz has the crossover and not the edge.
    let c = read(ask, &[("l.csv", &textbook(10., 0.3, |lag| -lag, "Phase (deg)"))]);
    near(one(&c, "phase margin"), 25.3898, 0.01);
    open(one(&c, "gain margin"), "lies beyond the sweep");
    // Up to 0.1 Hz it has neither.
    let c = read(ask, &[("l.csv", &textbook(10., 0.1, |lag| -lag, "Phase (deg)"))]);
    open(one(&c, "phase margin"), "the crossover is not in the sweep");
    // It starts under 0 dB.
    let c = read(ask, &[("l.csv", "Frequency (kHz),Gain (dB),Phase (deg)\n1,-3,-90\n2,-6,-100\n")]);
    open(one(&c, "phase margin"), "under 0 dB at the first frequency");
    // Half a turn between two points.
    let c = read(ask, &[("l.csv", "Frequency (Hz),Gain (dB),Phase (deg)\n1,20,-90\n10,10,80\n100,-10,-100\n")]);
    open(one(&c, "phase margin"), "nobody can say which way");
    // Two sweeps in one file.
    let c = read(ask, &[("l.csv", "Frequency (Hz),Gain (dB),Phase (deg)\n1,20,-90\n10,-10,-100\n1,20,-90\n")]);
    open(one(&c, "phase margin"), "several sweeps");
    let c = read(ask, &[("l.csv", "Frequency,Gain,Phase\n1,20,-90\n")]);
    open(one(&c, "phase margin"), "no column in Hz");
}

#[test]
fn a_sweep_that_lost_points_is_not_checked() {
    let ask = "phase margin >= 20 °\nphase margin >= 30 °\nfile loop l.csv phase raw\n";
    let whole = textbook(10., 10., |lag| -lag, "Phase (deg)");
    let without = |from: f64, to: f64| -> String {
        whole.lines().filter(|l| l.split(',').next().and_then(|f| f.parse::<f64>().ok()).is_none_or(|f| f < from || f > to)).fold(String::new(), |a, l| a + l + "\n")
    };
    let words = |file: &str| read(ask, &[("l.csv", file)]).found.iter().map(|f| f.answer.word().to_string()).collect::<Vec<String>>();
    assert_eq!(words(&whole), ["PASS", "FAIL"]);
    // The crossover is at 0.195 Hz. Over a hole around it nothing is known; one behind it can hide another crossover, and the
    // margin that was measured still fails.
    assert_eq!(words(&without(0.18, 0.21)), ["Not checked", "Not checked"]);
    assert_eq!(words(&without(1., 1.5)), ["Not checked", "FAIL"]);
    open(&read(ask, &[("l.csv", &without(1., 1.5))]).found[0], "The sweep has no point from");
}

/// A capture of `n` samples, `dt` apart, with a channel for each function of time.
fn wave(n: usize, dt: f64, cols: &[(&str, &dyn Fn(f64) -> f64)]) -> String {
    let head = cols.iter().fold("Time (s)".to_string(), |a, c| format!("{a},{}", c.0));
    (0..n).fold(head + "\n", |a, i| a + &format!("{:e}", i as f64 * dt) + &cols.iter().map(|c| format!(",{:.6}", (c.1)(i as f64 * dt))).collect::<String>() + "\n")
}

/// A ramp from 1 ms, 4 ms long, to 5 V.
fn ramp(t: f64) -> f64 {
    ((t - 1e-3) / 4e-3).clamp(0., 1.) * 5.
}

#[test]
fn the_start_is_timed_to_90_percent() {
    let amps = |t: f64| if (1e-3..5e-3).contains(&t) { 1. + 2. * (-(t - 1e-3) / 1e-4).exp() } else if t < 1e-3 { 0. } else { 0.1 };
    let en = |t: f64| if t < 0.5e-3 { 0. } else { 3.3 };
    let text = wave(2000, 5e-6, &[("VOUT (V)", &ramp), ("I(VIN) (A)", &amps), ("EN (V)", &en)]);
    let ask = "inrush <= 2.5 A\nsoft-start 2..3.4 ms\nstart overshoot <= 1 %\n";
    // A ramp of 4 ms comes to 90 % after 3.6 ms, and to 1 % after 0.04 ms: 3.56 ms between them.
    let c = read(&format!("{ask}file start s.csv output VOUT\n"), &[("s.csv", &text)]);
    near(one(&c, "soft-start"), 3.56e-3, 5e-6);
    assert_eq!(one(&c, "soft-start").answer, Answer::Crossed);
    near(one(&c, "inrush"), 3., 1e-6);
    assert_eq!(one(&c, "inrush").answer, Answer::Crossed);
    near(one(&c, "start overshoot"), 0., 1e-6);
    // From EN at 0.5 ms it is 0.5 ms more than 3.6 ms, less the half sample at the edge.
    let c = read(&format!("{ask}file start s.csv output VOUT from EN\n"), &[("s.csv", &text)]);
    near(one(&c, "soft-start"), 4.1e-3, 6e-6);
}

#[test]
fn a_start_that_is_not_all_there_is_not_checked() {
    let ask = "soft-start <= 9 ms\nstart overshoot <= 1 %\ninrush <= 9 A\nfile start s.csv output VOUT\n";
    let late = |t: f64| ramp(t + 2e-3);
    let c = read(ask, &[("s.csv", &wave(2000, 5e-6, &[("VOUT (V)", &late), ("IIN (A)", &|_| 1.)]))]);
    open(one(&c, "soft-start"), "at the start of the capture and not at 0");
    open(one(&c, "inrush"), "");
    // It ends on the ramp.
    let c = read(ask, &[("s.csv", &wave(700, 5e-6, &[("VOUT (V)", &ramp)]))]);
    open(one(&c, "soft-start"), "still moving");
    open(one(&c, "inrush"), "No channel of the file is in A");
    // The probe setting is off by ten.
    let c = read(ask, &[("s.csv", &wave(2000, 5e-6, &[("VOUT (V)", &|t| ramp(t) / 10.)]))]);
    open(one(&c, "soft-start"), "more than 10 % from the 5.00 V");
    // No unit for the time.
    let c = read(ask, &[("s.csv", &wave(2000, 5e-6, &[("VOUT (V)", &ramp)]).replace("Time (s)", "Time"))]);
    open(one(&c, "soft-start"), "no unit for its time");
}

#[test]
fn a_ripple_needs_its_bandwidth() {
    // 500 kHz, 40 mV from peak to peak, one sample every 10 ns.
    let y = |t: f64| 0.02 * (TAU * 5e5 * t).sin();
    let text = wave(1000, 1e-8, &[("VOUT (V)", &y)]);
    let ask = |b: &str, most: &str| format!("ripple <= {most}\nfile ripple r.csv{b}\n");
    let c = read(&ask(" bandwidth 20 MHz", "50 mV"), &[("r.csv", &text)]);
    near(one(&c, "ripple"), 0.04, 1e-6);
    assert!(one(&c, "ripple").answer == Answer::Held && one(&c, "ripple").found.contains("20.0 MHz bandwidth limit"), "{:?}", one(&c, "ripple"));
    assert_eq!(one(&read(&ask(" bandwidth 20 MHz", "30 mV"), &[("r.csv", &text)]), "ripple").answer, Answer::Crossed);
    // Not said: neither a pass nor a fail.
    for most in ["50 mV", "30 mV"] {
        open(one(&read(&ask("", most), &[("r.csv", &text)]), "ripple"), "with which bandwidth");
    }
    // One sample every 100 ns does not hold 20 MHz: it takes 25 ns.
    let slow = wave(1000, 1e-7, &[("VOUT (V)", &y)]);
    open(one(&read(&ask(" bandwidth 20 MHz", "50 mV"), &[("r.csv", &slow)]), "ripple"), "too few for 20.0 MHz");
    // Cut off in its last row.
    open(one(&read(&ask(" bandwidth 20 MHz", "50 mV"), &[("r.csv", text.trim_end())]), "ripple"), "cut off");
    // Without the samples of a fifth of a period: a peak may have been there. What was seen over the limit still is.
    let holed: String = text.lines().enumerate().filter(|(i, _)| !(400..440).contains(i)).map(|(_, l)| format!("{l}\n")).collect();
    open(one(&read(&ask(" bandwidth 20 MHz", "50 mV"), &[("r.csv", &holed)]), "ripple"), "There is no sample from");
    assert_eq!(one(&read(&ask(" bandwidth 20 MHz", "30 mV"), &[("r.csv", &holed)]), "ripple").answer, Answer::Crossed);
}

/// A switch node: at 0 V, 40 ns on the diode at -0.7 V, up to 12 V in 4 ns, and a ringing of `hz` that starts with `volts`
/// and dies away in `tau`.
fn sw(hz: f64, volts: f64, tau: f64) -> impl Fn(f64) -> f64 {
    move |t| match t * 1e9 {
        n if n < 200. => 0.,
        n if n < 240. => -0.7,
        n if n < 244. => -0.7 + 12.7 * (n - 240.) / 4.,
        n if n < 800. => { let u = t - 244e-9; 12. + volts * (-u / tau).exp() * (TAU * hz * u).sin() }
        n if n < 804. => 12. - 12. * (n - 800.) / 4.,
        _ => 0.,
    }
}

#[test]
fn a_switch_node_is_held_against_its_rating() {
    let ask = "switch rating 20 V\ndead time 10..60 ns\nfile switch s.csv node SW probe x10\n";
    let y = sw(100e6, 6., 30e-9);
    let text = wave(4800, 0.25e-9, &[("SW (V)", &y)]);
    let c = read(ask, &[("s.csv", &text)]);
    // The peak of e^(-u/tau) sin(wu) is where tan(wu) = w tau = 18.85: wu = 1.51779, u = 2.41563 ns, so
    // 6 x e^(-0.080521) x 0.998595 = 5.52808 V over 12 V. One sample is at most 0.125 ns away from it.
    let (w, tau) = (TAU * 100e6, 30e-9);
    let at = (w * tau).atan() / w;
    let peak = 12. + 6. * (-at / tau).exp() * (w * at).sin();
    assert!((peak - 17.52808).abs() < 2e-3, "{peak}");
    let f = one(&c, "switch rating");
    near(f, peak, 0.02);
    assert!(f.answer == Answer::Held && f.found.contains("rings at 100 MHz"), "{f:?}");
    // 40 samples in a period: what a peak can hide between two of them is 5.528 x (1 / cos(180° / 40) - 1) = 17.1 mV.
    assert!(f.doubt >= 0.017 && f.doubt < 0.05, "{}", f.doubt);
    // On the diode from 200 to 240 ns, and the edges at the level between: 40 ns.
    // From the node alone the dead time is an estimate, and its limit is not judged.
    near(one(&c, "dead time"), 40e-9, 0.5e-9);
    open(one(&c, "dead time"), "add the gate channels");
    let c = read(&ask.replace("20 V", "15 V"), &[("s.csv", &text)]);
    assert_eq!(one(&c, "switch rating").answer, Answer::Crossed);
}

/// Three periods of the same node, in a capture that begins on the way down of a ringing: five samples of 29 V, and of 40 V, where
/// the ringing of 17.5 V stays under the middle. How high it was before them is not in the file, and the ringing of the other
/// edges says nothing of it. A capture that begins in a quiet stretch at 12 V says all there is.
#[test]
fn a_node_whose_capture_begins_in_a_peak_does_not_pass() {
    let ask = |v: &str| format!("switch rating {v}\nfile switch s.csv node SW probe x10\n");
    let node = |t: f64| sw(100e6, 6., 30e-9)(t % 1200e-9);
    let text = |junk: f64| wave(7200, 0.5e-9, &[("SW (V)", &|t: f64| if t < 2.4e-9 { junk } else { node(t) })]);
    assert_eq!(one(&read(&ask("60 V"), &[("s.csv", &text(0.))]), "switch rating").answer, Answer::Held);
    let quiet = wave(7200, 0.5e-9, &[("SW (V)", &|t: f64| node(t + 700e-9))]);
    assert_eq!(one(&read(&ask("60 V"), &[("s.csv", &quiet)]), "switch rating").answer, Answer::Held);
    for (volts, why) in [(29., "SW is at 29.0 V where the capture begins"), (40., "The first 5 samples of SW are far from the rest")] {
        let f = read(&ask("60 V"), &[("s.csv", &text(volts))]);
        open(one(&f, "switch rating"), why);
        near(one(&f, "switch rating"), volts, 0.01);
    }
    assert_eq!(one(&read(&ask("25 V"), &[("s.csv", &text(29.))]), "switch rating").answer, Answer::Crossed);
}

#[test]
fn a_ringing_sampled_too_slowly_is_not_checked() {
    let ask = |v: &str| format!("switch rating {v}\ndead time 10..60 ns\nfile switch s.csv node SW probe x10\n");
    // 100 MHz with a sample every 2.5 ns: 4 in a period.
    let y = sw(100e6, 6., 60e-9);
    let text = wave(480, 2.5e-9, &[("SW (V)", &y)]);
    open(one(&read(&ask("30 V"), &[("s.csv", &text)]), "switch rating"), "samples in a period");
    // What was seen is over 13 V already, and that is a fail however slow the scope was.
    assert_eq!(one(&read(&ask("13 V"), &[("s.csv", &text)]), "switch rating").answer, Answer::Crossed);
    // An edge between two samples and no ringing to see.
    let flat = wave(240, 5e-9, &[("SW (V)", &sw(100e6, 0., 60e-9))]);
    open(one(&read(&ask("30 V"), &[("s.csv", &flat)]), "switch rating"), "between two samples");
    // No diode drop below the low level.
    let no = |t: f64| sw(100e6, 6., 60e-9)(t).max(0.);
    open(one(&read(&ask("30 V"), &[("s.csv", &wave(4800, 0.25e-9, &[("SW (V)", &no)]))]), "dead time"), "No stretch of a diode drop");
}

#[test]
fn a_simulated_value_that_is_missing_is_said_and_leaves_the_report_open() {
    let asc = std::fs::read_to_string(example().join("output-filter.asc")).unwrap();
    let y = |t: f64| 0.02 * (TAU * 5e5 * t).sin();
    let text = wave(1000, 1e-8, &[("VOUT (V)", &y)]);
    let ask = |sim: &str, file: &str| format!("ripple <= 50 mV sim {sim}\nfile ripple r.csv bandwidth 20 MHz\n{file}");
    let of = |sim: &str, file: &str, asc: &str| {
        let c = read(&ask(sim, file), &[("r.csv", &text), ("b.asc", asc)]);
        assert_eq!(one(&c, "ripple").answer, Answer::Held, "the measurement stands by itself");
        (c.simulated[0].clone().unwrap(), out::report(&c, "").exit_code())
    };
    let with = "file simulation b.asc\n";
    assert!(matches!(of("VPP", with, &asc), (Ok(_), 0)));
    for (got, why) in [
        (of("other", with, &asc), "no .meas called other"),
        (of("vpp", "", &asc), "names no drawing"),
        (of("vpp", with, ""), "not read"),
        (of("vpp", with, &asc.replace("PP V(out) FROM=160u TO=200u", "WHEN V(out)=1000")), "gave no number"),
        (of("vpp", with, &asc.replace("PP V(out)", "PP I(L1)")), "is in A"),
    ] {
        assert!(got.0.as_ref().is_err_and(|e| e.contains(why)) && got.1 == 5, "{why}: {got:?}");
    }
}

#[test]
fn a_switch_node_from_a_turned_or_ac_coupled_probe_is_never_a_pass() {
    let y = sw(100e6, 6., 30e-9);
    // The real peak is 17.5 V, over a rating of 15 V. Turned round, the highest sample is 0.7 V. Without its mean, which is
    // about 5.5 V over this capture, it is 12 V.
    for (what, off, sign) in [("turned", 0., -1.), ("AC coupled", -5.5, 1.)] {
        let text = wave(4800, 0.25e-9, &[("SW (V)", &|t| sign * y(t) + off)]);
        let c = read("switch rating 15 V\ndead time 1..900 ns\nfile switch s.csv node SW\n", &[("s.csv", &text)]);
        open(one(&c, "switch rating"), "turned round or AC coupled");
        open(one(&c, "dead time"), "turned round or AC coupled");
        assert!(!out::words(&c).contains("[PASS]"), "{what}");
    }
}

#[test]
fn a_table_a_sweep_or_a_drawing_that_was_cut_off_does_not_pass() {
    // The row was `12,1.893939,5,4`: 88 %. Cut inside its last number, it is another load.
    let table = "Vin (V),Iin (A),Vout (V),Iout (A)\n12,0.3,5,0.4\n12,0.925926,5,2\n12,1.893939,5,4";
    let ask = "efficiency >= 50 % at 2 A\nefficiency >= 50 % at 4 A\nload regulation <= 9 %\nfile table t.csv\n";
    let c = read(ask, &[("t.csv", table)]);
    assert!(c.found.iter().all(|f| matches!(f.answer, Answer::NotChecked(_))), "{}", out::words(&c));
    open(one(&c, "efficiency >= 50 % at 2 A"), "add an empty line at its end");
    assert_eq!(one(&read(ask, &[("t.csv", &format!("{table}\n"))]), "efficiency >= 50 % at 4 A").answer, Answer::Held);
    // What the whole rows say can still fail.
    assert_eq!(one(&read("efficiency >= 95 % at 2 A\nfile table t.csv\n", &[("t.csv", table)]), "efficiency").answer, Answer::Crossed);
    // The last phase was -125 (a margin of 55), and `-12` would be one of 168.
    let sweep = "Frequency (Hz),Gain (dB),Phase (deg)\n1,20,-90\n10,5,-100\n100,-5,-12";
    let c = read("phase margin >= 45 °\nfile loop l.csv phase raw\n", &[("l.csv", sweep)]);
    open(one(&c, "phase margin"), "");
    // The crossover lies in the whole rows, and the file was still cut.
    let c = read("phase margin >= 45 °\nfile loop l.csv phase raw\n", &[("l.csv", &format!("{sweep}5\n1000,-25,-15"))]);
    open(one(&c, "phase margin"), "add an empty line at its end");
    // A drawing: `10n` cut to `1` is another run.
    let asc = std::fs::read_to_string(example().join("output-filter.asc")).unwrap();
    let c = read("ripple <= 50 mV sim vpp\nfile simulation b.asc\n", &[("b.asc", asc.trim_end())]);
    assert!(c.simulated[0].as_ref().unwrap().as_ref().is_err_and(|e| e.contains("cut off")), "{:?}", c.simulated);
}

#[test]
fn a_file_that_is_missing_or_broken_is_never_a_pass() {
    let ask = "efficiency >= 1 % at 2 A\nphase margin >= 1 °\ninrush <= 99 A\nripple <= 99 V\nswitch rating 99 V\ngain margin >= 1 dB\n";
    let c = read(ask, &[]);
    assert!(c.found.iter().all(|f| matches!(f.answer, Answer::NotChecked(_))));
    open(one(&c, "ripple"), "names no file");
    let files = "file table t.csv\nfile loop l.csv phase raw\nfile start s.csv\nfile ripple r.csv bandwidth full\nfile switch w.csv\n";
    let junk: [&str; 8] = ["", "\n\n\n", "\u{0}\u{1}\u{2}", "Time (s),A (V)\n0,1\n", "a,b,c,d\nnan,nan,nan,nan\ninf,-inf,inf,inf\n", "Time (s),VOUT (V)\n1e308,1e308\n-1e308,1e308\n", "\"\"\"\"\",,,,\n", "Frequency (Hz),Gain (dB),Phase (deg)\n1e308,1e308,1e308\n1e-308,-1e308,1\n"];
    for j in junk {
        let c = read(&format!("{ask}{files}"), &["t.csv", "l.csv", "s.csv", "r.csv", "w.csv"].map(|n| (n, j)));
        assert!(c.found.iter().all(|f| f.answer != Answer::Held), "{j:?}: {}", out::words(&c));
        assert_ne!(out::report(&c, "").exit_code(), 0);
        quarter_report::page::page(&out::report(&c, ""));
        out::json(&c);
    }
    // Flat, constant and extreme captures of a proper length.
    for y in [|_: f64| 0., |_: f64| 1e300, |t: f64| if t > 5e-6 { 1e300 } else { -1e300 }] {
        let text = wave(1000, 1e-8, &[("VOUT (V)", &y), ("I (A)", &y)]);
        let c = read(&format!("{ask}soft-start <= 1 s\ndead time <= 1 s\n{files}"), &["t.csv", "l.csv", "s.csv", "r.csv", "w.csv"].map(|n| (n, text.as_str())));
        assert!(c.found.iter().all(|f| f.answer != Answer::Held), "{}", out::words(&c));
        quarter_report::page::page(&out::report(&c, ""));
    }
    // Every part of a good file, cut at many places.
    let good: Vec<(String, Vec<u8>)> = ["converter.txt", "efficiency.csv", "loop.csv", "start.csv", "ripple.csv", "switch.csv"].iter().map(|n| (n.to_string(), std::fs::read(example().join(n)).unwrap())).collect();
    for part in 1..7 {
        let f = Folder::new(&[]);
        good.iter().for_each(|(n, b)| std::fs::write(f.0.join(n), &b[..if n == "converter.txt" { b.len() } else { b.len() * part / 7 }]).unwrap());
        let c = converter(&f.0).unwrap();
        assert_ne!(out::report(&c, "").exit_code(), 0, "{part}");
    }
}

#[test]
fn the_exit_codes_are_those_of_every_command() {
    use voltage::converter::cli;
    let run = |a: &[&str]| cli(a.iter().map(|s| s.to_string()));
    let f = Folder::new(&[("converter.txt", &format!("{HEAD}efficiency >= 85 % at 2 A\nfile table t.csv\n")), ("t.csv", "Vin (V),Iin (A),Vout (V),Iout (A)\n10,1.111111,5,2\n10,2.222222,5,4\n12,0.925926,5,2\n12,1.893939,5,4\n14,0.793651,5,2\n14,1.6,5,4\n")]);
    let (dir, page) = (f.0.display().to_string(), f.0.join("page.html").display().to_string());
    assert_eq!(run(&[&dir, "--to", &page]), 0);
    // The page is not written over without --force.
    assert_eq!((run(&[&dir, "--to", &page]), run(&[&dir, "--to", &page, "--force"])), (2, 0));
    assert_eq!((run(&[]), run(&["/no/such/folder"]), run(&[&dir, "--to", "x.pdf"]), run(&[&dir, "--what"])), (2, 2, 2, 2));
    assert_eq!(run(&[&example().display().to_string(), "--json"]), 3);
    let empty = Folder::new(&[]);
    assert_eq!(run(&[&empty.0.display().to_string()]), 2);
    std::fs::write(f.0.join("converter.txt"), format!("{HEAD}ripple <= 1 V\n")).unwrap();
    assert_eq!(run(&[&dir]), 5);
}
