//! `voltage rf`: Touchstone files, a mask, stability, two files compared, and phase noise.
//!
//! Where the numbers come from, for each test: worked examples that were opened and read on 2026-12-21, or closed forms that
//! were worked out without this code. The spec is the "Touchstone File Format Specification, Version 2.0" of the IBIS Open
//! Forum (ibis.org/touchstone_ver2.0/touchstone_ver2_0.pdf), which was opened. The lecture is chapter 10 of "微波工程講義"
//! (cc.ee.ntu.edu.tw/~thc/course_meng/chap10.pdf), which was opened: its first transistor is the one of Pozar's stability
//! example, and Pozar itself was not opened.

use quarter_report::Answer;
use voltage::rf::judge::{stability, Found};
use voltage::rf::mask::Band;
use voltage::rf::touchstone::{read, Network, C};
use voltage::rf::{noise, out, run, Content, Run};

fn near(a: f64, b: f64, far: f64) {
    assert!((a - b).abs() <= far, "{a} is not {b} within {far}");
}

fn s2p(text: &str) -> Network {
    read("x.s2p", text.as_bytes()).unwrap_or_else(|e| panic!("{e}"))
}

fn refused(name: &str, text: &str, has: &str) {
    let e = read(name, text.as_bytes()).map(|n| n.freq).expect_err(text);
    assert!(e.contains(has), "\"{e}\" does not say \"{has}\"");
}

fn held(name: &str, text: &str, mask: &str) -> Run {
    run((name, text.as_bytes()), None, Some(("rf.txt", mask.as_bytes())), None).unwrap_or_else(|e| panic!("{e}"))
}

fn code(r: &Run) -> i32 {
    out::report(r, "").exit_code()
}

fn word(f: &Found) -> &'static str {
    f.answer.word()
}

/// A sweep of one parameter in dB, the others at -30 dB, from `f` in MHz.
fn sweep(points: impl Iterator<Item = (f64, f64)>) -> String {
    points.fold("# MHz S DB R 50\n".into(), |s, (f, v)| s + &format!("{f:.3} -30.000 0.0 {v:.3} 0.0 -30.000 0.0 -30.000 0.0\n"))
}

// The files of the spec.

#[test]
fn a_two_port_file_has_s21_before_s12() {
    // Example 18 of the spec, with its noise data and its defaults: GHz, S, MA, 50 ohm.
    let n = s2p("!2-port network, S-parameter and noise data\n#\n! NETWORK PARAMETERS\n2 .95 -26 3.57 157 .04 76 .66 -14\n22 .60 -144 1.30 40 .14 40 .56 -85\n! NOISE PARAMETERS\n4 .7 .64 69 .38\n18 2.7 .46 -33 .40\n");
    assert_eq!((n.ports, n.freq.as_slice(), n.reference.as_slice()), (2, &[2e9, 22e9][..], &[50., 50.][..]));
    near(n.at(0, 2, 1).abs(), 3.57, 1e-12);
    near(n.at(0, 2, 1).deg(), 157., 1e-9);
    near(n.at(0, 1, 2).abs(), 0.04, 1e-12);
    near(n.at(1, 2, 2).deg(), -85., 1e-9);
    assert_eq!((n.noise.len(), n.noise[0].freq, n.noise[1].figure), (2, 4e9, 2.7));
    // Example 19 is the same part in version 2, and it says 19 and 20 ohm.
    near(n.noise[0].resistance, 19., 1e-9);
    near(n.noise[1].resistance, 20., 1e-9);
}

#[test]
fn version_2_says_the_order_itself() {
    let file = |order: &str| format!("[Version] 2.0\n#\n[Number of Ports] 2\n{order}\n[Number of Frequencies] 2\n[Number of Noise Frequencies] 2\n[Reference] 50\n25.0\n[Begin Information]\nanything at all\n[End Information]\n[Network Data]\n2 .95 -26 3.57 157 .04 76 .66 -14\n22 .60 -144 1.30 40\n.14 40 .56 -85\n[Noise Data]\n4 .7 .64 69 19\n18 2.7 .46 -33 20\n[End]\n");
    let n = s2p(&file("[Two-Port Data Order] 21_12"));
    near(n.at(0, 2, 1).abs(), 3.57, 1e-12);
    near(n.at(1, 1, 2).abs(), 0.14, 1e-12);
    assert_eq!((n.reference.as_slice(), n.noise[0].resistance), (&[50., 25.][..], 19.));
    near(s2p(&file("[Two-Port Data Order] 12_21")).at(0, 1, 2).abs(), 3.57, 1e-12);
    // The text of the spec requires it, though its examples 19 and 20 leave it away. Nobody can tell the gain then.
    refused("x.s2p", &file(""), "nobody can tell S21 from S12");
}

#[test]
fn a_four_port_file_goes_on_over_several_lines() {
    // Example 14 of the spec, its first frequency, and example 6: the same matrix as its lower half.
    let full = "# GHz S MA R 50\n5.00000 0.60 161.24 0.40 -42.20 0.42 -66.58 0.53 -79.34 !row 1\n 0.40 -42.20 0.60 161.20 0.53 -79.34 0.42 -66.58 !row 2\n 0.42 -66.58 0.53 -79.34 0.60 161.24 0.40 -42.20 !row 3\n 0.53 -79.34 0.42 -66.58 0.40 -42.20 0.60 161.24 !row 4\n";
    let a = read("x.s4p", full.as_bytes()).unwrap();
    let b = read("x.s4p", b"[Version] 2.0\n# GHz S MA R 50\n[Number of Ports] 4\n[Number of Frequencies] 1\n[Reference] 50 75\n0.01 0.01\n[Matrix Format] Lower\n[Network Data]\n5.00000 0.60 161.24\n0.40 -42.20 0.60 161.20\n0.42 -66.58 0.53 -79.34 0.60 161.24\n0.53 -79.34 0.42 -66.58 0.40 -42.20 0.60 161.24\n").unwrap();
    for i in 1..=4 {
        for j in 1..=4 {
            assert_eq!(a.at(0, i, j), b.at(0, i, j), "S{i}{j}");
        }
    }
    near(a.at(0, 4, 1).abs(), 0.53, 1e-12);
    near(a.at(0, 2, 3).deg(), -79.34, 1e-9);
    assert_eq!(b.reference, [50., 75., 0.01, 0.01]);
    // From 3 ports on a row is a row: S12 stands before S21.
    let three = read("x.s3p", b"# GHz S RI R 50\n1 0.11 0 0.12 0 0.13 0\n0.21 0 0.22 0 0.23 0\n0.31 0 0.32 0 0.33 0\n").unwrap();
    assert_eq!((three.at(0, 1, 2).re, three.at(0, 2, 1).re, three.at(0, 3, 1).re), (0.12, 0.21, 0.31));
}

#[test]
fn impedances_become_reflections() {
    // Examples 9 and 10 of the spec are one part: normalized to 75 ohm in version 1, in ohms in version 2.
    let one = read("x.s1p", b"# MHz Z MA R 75\n100 0.99 -4\n200 0.80 -22\n300 0.707 -45\n400 0.40 -62\n500 0.01 -89\n").unwrap();
    let two = read("x.s1p", b"[Version] 2.0\n# MHz Z MA\n[Number of Ports] 1\n[Number of Frequencies] 5\n[Reference] 75\n[Network Data]\n100 74.25 -4\n200 60 -22\n300 53.025 -45\n400 30 -62\n500 0.75 -89\n").unwrap();
    for k in 0..5 {
        near((one.at(k, 1, 1) - two.at(k, 1, 1)).abs(), 0., 1e-12);
    }
    // By hand: 25 ohm on 50 ohm reflects -1/3, 100 ohm +1/3.
    let r = |z: &str| read("x.s1p", format!("# GHz Z RI R 50\n1 {z} 0\n").as_bytes()).unwrap().at(0, 1, 1).re;
    near(r("0.5"), -1. / 3., 1e-15);
    near(r("2"), 1. / 3., 1e-15);
    assert!(one.notes[0].contains("Z-parameters"));
}

#[test]
fn a_series_resistor_is_the_same_in_every_kind() {
    // 50 ohm in series between 50 ohm: S11 = R / (R + 100) = 1/3 and S21 = 100 / (R + 100) = 2/3.
    let v2 = |head: &str, r: &str, data: &str| s2p(&format!("[Version] 2.0\n# GHz {head} RI\n[Number of Ports] 2\n[Two-Port Data Order] 12_21\n[Number of Frequencies] 1\n[Reference] {r}\n[Network Data]\n1 {data}\n"));
    let same = |n: &Network, s: [f64; 4]| {
        for (v, (i, j)) in s.iter().zip([(1, 1), (1, 2), (2, 1), (2, 2)]) {
            near(n.at(0, i, j).re, *v, 1e-12);
            near(n.at(0, i, j).im, 0., 1e-12);
        }
    };
    let third = 1. / 3.;
    // Y = [g, -g; -g, g] with g = 1/50. H: h11 = R, h12 = 1, h21 = -1, h22 = 0. G: g11 = 0, g12 = -1, g21 = 1, g22 = R.
    same(&v2("Y", "50 50", "0.02 0 -0.02 0 -0.02 0 0.02 0"), [third, 2. * third, 2. * third, third]);
    same(&v2("H", "50 50", "50 0 1 0 -1 0 0 0"), [third, 2. * third, 2. * third, third]);
    same(&v2("G", "50 50", "0 0 -1 0 1 0 50 0"), [third, 2. * third, 2. * third, third]);
    // Version 1 has them normalized to R, and S21 before S12.
    same(&s2p("# GHz Y RI R 50\n1 1 0 -1 0 -1 0 1 0\n"), [third, 2. * third, 2. * third, third]);
    same(&s2p("# GHz H RI R 50\n1 1 0 -1 0 1 0 0 0\n"), [third, 2. * third, 2. * third, third]);
    // Between 50 and 100 ohm: S11 = (R + 100 - 50) / 200, S22 = (R + 50 - 100) / 200, S21 = 2 · √(50 · 100) / 200.
    let m = 2. * 5000f64.sqrt() / 200.;
    same(&v2("Y", "50 100", "0.02 0 -0.02 0 -0.02 0 0.02 0"), [0.5, m, m, 0.]);
    same(&v2("H", "50 100", "50 0 1 0 -1 0 0 0"), [0.5, m, m, 0.]);
    same(&v2("G", "50 100", "0 0 -1 0 1 0 50 0"), [0.5, m, m, 0.]);
    // A shunt of 50 ohm to ground: Z = [R, R; R, R], S11 = -25 / 75, S21 = 50 / 75.
    same(&v2("Z", "50 50", "50 0 50 0 50 0 50 0"), [-third, 2. * third, 2. * third, -third]);
    // A plain wire has no Z.
    refused("x.s2p", "# GHz Y RI R 50\n1 -1 0 0 0 0 0 0 0\n", "have no S-parameters");
}

#[test]
fn a_damaged_file_is_refused_with_its_line() {
    let good = "# GHz S RI R 50\n1 0.1 0.0 0.9 0.0 0.9 0.0 0.1 0.0\n2 0.1 0.0 0.9 0.0 0.9 0.0 0.1 0.0\n";
    assert_eq!(s2p(good).freq, [1e9, 2e9]);
    assert_eq!(s2p(&good.replace('\n', "\r\n")).freq, [1e9, 2e9]);
    for (add, has) in [("3 0.1 0.0 0.9", "line 4: 4 of 9"), ("3 0.1 0.0 0.9 0.0", "line 4: 5 of 9"), ("3 0.1 0.0 0.9 0.0 0.9 0.0 0.1", "line 4"), ("2 0.1 0.0 0.9 0.0 0.9 0.0 0.1 0.0", "line 4: the frequency does not rise"), ("1.5 0.1 0.0 0.9 0.0 0.9 0.0 0.1 0.0", "does not rise"), ("3 0.1 nan 0.9 0.0 0.9 0.0 0.1 0.0", "line 4: \"nan\""), ("3 0.1 inf 0.9 0.0 0.9 0.0 0.1 0.0", "not a number"), ("3 1e300 0.0 0.9 0.0 0.9 0.0 0.1 0.0", "too large"), ("3 0.1 0.0 0.9 x 0.9 0.0 0.1 0.0", "line 4: \"x\"")] {
        refused("x.s2p", &format!("{good}{add}"), has);
    }
    // Cut inside its last number: every number has 4 decimals, the last has 2, and no line end follows.
    let fixed = "# GHz S RI R 50\n1.0 0.1000 0.0000 0.9000 0.0000 0.9000 0.0000 0.1000 0.0000\n2.0 0.1000 0.0000 0.9000 0.0000 0.9000 0.0000 0.1000 0.0000";
    assert!(read("x.s2p", fixed.as_bytes()).is_ok());
    refused("x.s2p", &fixed[..fixed.len() - 2], "line 3");
    // Numbers of different lengths prove nothing. A last one that is shorter than others is a doubt, and no plain pass.
    let mixed = "# GHz S MA R 50\n1 0.1 10.25\n2 0.1 -20.5\n3 0.1 6";
    let r = held("a.s1p", mixed, "S11 <= -10 dB all");
    assert_eq!((word(&r.found[0]), code(&r)), ("PASS", 5));
    assert!(out::words(&r, &out::report(&r, "")).starts_with("Not everything was checked"));
    assert_eq!(code(&held("a.s1p", &format!("{mixed}\n"), "S11 <= -10 dB all")), 0);
    assert_eq!(code(&held("a.s1p", &format!("{mixed}1.25"), "S11 <= -10 dB all")), 0);
    refused("x.s1p", "# GHz S RI R 50\n1 1.0e-01 1.25e-05\n2 1.0e-01 1.25e-05\n3 1.0e-01 1.25", "cut off");
    // A line that is missing in the middle, and one at the end.
    let row = "0.1 0 0.2 0 0.3 0\n";
    refused("x.s3p", &format!("# GHz S RI R 50\n1 {row}{row}2 {row}{row}{row}"), "a new frequency begins before the one of line 2 is complete");
    refused("x.s3p", &format!("# GHz S RI R 50\n1 {row}{row}"), "line 2: 13 of 19 numbers are here. The file is cut off");
    refused("x.s2p", "", "no option line");
    refused("x.s2p", "# GHz S RI R 50\n", "no data");
    refused("x.s2p", "1 0 0\n", "before the option line");
    refused("x.s2p", "# GHz S RI R 50 +j3\n1 0 0", "option line");
    refused("x.s2p", "# GHz S RI R -50\n", "above 0");
    refused("x.txt", good, "number of ports is not known");
    refused("x.s0p", good, "0 ports");
    refused("x.s99999999p", good, "99999999 ports");
    refused("x.s2p", "# GHz S MA R 50\n1 -0.1 0 0.9 0 0.9 0 0.1 0\n", "below 0");
    refused("x.s3p", "# GHz H RI R 50\n1 0 0\n", "2 ports only");
    assert!(read("x.s2p", b"\xff\xfe#\0 \0G\0").is_err());
    let v2 = "[Version] 2.0\n# GHz S RI R 50\n[Number of Ports] 1\n[Number of Frequencies] 3\n[Network Data]\n1 0.5 0\n2 0.5 0\n";
    refused("x.s1p", v2, "[Number of Frequencies] says 3");
    refused("x.s2p", v2, "its name says 2");
    refused("x.s1p", &v2.replace("says", "").replace("[Network Data]", "[Mixed-Mode Order] D1,2 C1,2\n[Network Data]"), "mixed-mode");
    refused("x.s1p", &v2.replace("2.0\n#", "2.1\n#"), "version \"2.1\"");
    refused("x.s1p", &format!("{}[End]\n3 0.5 0\n", v2.replace("] 3", "] 2")), "after [End]");
}

#[test]
fn no_text_makes_the_reader_fall_over() {
    let whole = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/rf/low-pass.s2p")).unwrap();
    let v2 = b"[Version] 2.0\n# GHz S RI R 50\n[Number of Ports] 2\n[Two-Port Data Order] 21_12\n[Number of Frequencies] 1\n[Number of Noise Frequencies] 1\n[Matrix Format] Upper\n[Reference] 50 50\n[Network Data]\n1 0.5 0 0.1 0 0.5 0\n[Noise Data]\n1 1 0.5 0 10\n[End]\n";
    assert!(read("x.s2p", v2).is_ok());
    let csv = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/rf/oscillator.csv")).unwrap();
    for text in [&whole[..900], &v2[..], &csv[..]] {
        for i in 0..text.len() {
            for with in [&b""[..], b"-", b"[", b"1e999", b"\xc3"] {
                let bytes: Vec<u8> = [&text[..i], with, &text[(i + 1).min(text.len())..]].concat();
                let _ = (read("x.s2p", &bytes), read("x.s3p", &bytes), noise::read(&bytes));
            }
            let _ = (read("x.s2p", &text[..i]), noise::read(&text[..i]));
        }
    }
}

// The verdicts.

#[test]
fn the_worst_point_is_found_and_how_far_it_is() {
    // A dip in the gain at 2450 MHz, in steps of 10 MHz. Two points are beyond the limit, and the worse one counts.
    let file = sweep((0..=20).map(|k| (2350. + 10. * f64::from(k), match k { 10 => 11.5, 9 => 11.8, _ => 13. })));
    let r = held("a.s2p", &file, "S21 >= 12 dB 2.4..2.5 GHz\nS21 >= 11 dB 2.4..2.5 GHz\nflatness S21 <= 1 dB 2.4..2.5 GHz\nflatness S21 <= 2 dB 2.4..2.5 GHz\nreturn loss S11 >= 20 dB all\ninsertion loss S12 <= 25 dB all\nisolation S12 >= 25 dB all");
    assert_eq!(r.found.iter().map(word).collect::<Vec<_>>(), ["FAIL", "PASS", "FAIL", "PASS", "PASS", "FAIL", "PASS"]);
    let f = &r.found[0];
    near(f.value.unwrap(), 11.5, 1e-9);
    near(f.margin.unwrap(), -0.5, 1e-9);
    near(f.at.unwrap(), 2.45e9, 1.);
    assert_eq!(f.points, 11);
    near(r.found[2].value.unwrap(), 1.5, 1e-9);
    assert_eq!(code(&r), 3);
    let words = out::words(&r, &out::report(&r, ""));
    assert!(words.contains("[FAIL]        S21, 2.4 GHz to 2.5 GHz, limit ≥ 12 dB: 11.50 dB at 2.45 GHz, 0.50 dB beyond the limit."), "{words}");
}

#[test]
fn vswr_of_known_reflections() {
    // |S| = 1/3 is a VSWR of 2, |S| = 0.2 one of 1.5: (1 + |S|) / (1 - |S|).
    let file = |m: f64| (0..5).fold("# GHz S MA R 50\n".to_string(), |s, k| s + &format!("{k}.0 {m:.6} 10.0\n"));
    let r = held("a.s1p", &file(0.2), "VSWR1 <= 1.6 all\nVSWR1 <= 1.4 all");
    near(r.found[0].value.unwrap(), 1.5, 1e-9);
    assert_eq!((word(&r.found[0]), word(&r.found[1])), ("PASS", "FAIL"));
    near(held("a.s1p", &file(1. / 3.), "VSWR1 <= 3 all").found[0].value.unwrap(), 2., 1e-5);
    // More comes back than went in: there is no VSWR, and it is no pass.
    let r = held("a.s1p", &file(1.02), "VSWR1 <= 2 all");
    assert_eq!((word(&r.found[0]), r.found[0].value, code(&r)), ("FAIL", None, 3));
}

#[test]
fn a_band_that_is_not_all_there_never_passes() {
    let file = sweep((0..=20).map(|k| (2000. + 20. * f64::from(k), 13.)));
    let not = |mask: &str, has: &str| {
        let r = held("a.s2p", &file, mask);
        let why = r.found[0].answer.why().to_string();
        assert!(why.contains(has), "{mask}: \"{why}\" and {:?}", r.found[0]);
        assert_eq!(code(&r), 5, "{mask}");
    };
    not("S21 >= 12 dB 2.3..2.5 GHz", "The file goes from 2 GHz to 2.4 GHz");
    not("S21 >= 12 dB 1.9..2.1 GHz", "does not cover");
    not("S21 >= 12 dB 3..4 GHz", "does not cover");
    not("S21 >= 12 dB 2.005..2.015 GHz", "0 measured points");
    not("S21 >= 12 dB 2.1..2.13 GHz", "2 measured points");
    not("points 12\nS21 >= 12 dB 2.1..2.3 GHz", "11 measured points, and 12 are needed");
    not("S21 >= 12 dB at 2.01 GHz", "no measured point at 2.01 GHz");
    not("S31 >= 12 dB all", "2 ports, so it has no S31");
    not("S21 within 1 dB all", "no second file");
    not("jitter <= 1 ps 1..2 MHz", "asked of a phase noise file");
    assert_eq!(code(&held("a.s2p", &file, "S21 >= 12 dB at 2.02 GHz\nS21 >= 12 dB 2.1..2.3 GHz")), 0);
    // What is there and fails still fails.
    let r = held("a.s2p", &file, "S21 >= 14 dB 2.3..2.5 GHz");
    assert_eq!((word(&r.found[0]), code(&r)), ("FAIL", 3));
    assert!(r.found[0].more.contains("the rest was not judged"));
    // A gap in the sweep: three points at the lower end say nothing of the rest.
    let gap = sweep([2000., 2010., 2020., 2400.].into_iter().map(|f| (f, 13.)));
    let r = held("a.s2p", &gap, "S21 >= 12 dB 2..2.4 GHz");
    assert!(r.found[0].answer.why().contains("no measured point from 2.02 GHz to 2.4 GHz"), "{:?}", r.found[0]);
    assert_eq!(code(&r), 5);
}

#[test]
fn the_end_of_a_band_is_on_the_straight_line() {
    // 10 dB at 2.0 GHz to 20 dB at 2.1 GHz and back down to 10 dB: at 2.03 GHz the line is at 13 dB.
    let file = sweep([(2000., 10.), (2100., 20.), (2110., 20.), (2120., 20.), (2200., 10.)].into_iter());
    let r = held("a.s2p", &file, "S21 >= 12.5 dB 2.03..2.12 GHz\nS21 >= 13.5 dB 2.03..2.12 GHz");
    near(r.found[0].value.unwrap(), 13., 1e-9);
    assert!(r.found[0].answer.why().contains("no measured point from 2.03 GHz to 2.1 GHz"), "{:?}", r.found[0]);
    let file = sweep([(2000., 10.), (2050., 15.), (2100., 20.), (2150., 20.), (2200., 10.)].into_iter());
    let r = held("a.s2p", &file, "S21 >= 12.5 dB 2.03..2.15 GHz\nS21 >= 13.5 dB 2.03..2.15 GHz");
    assert_eq!((word(&r.found[0]), word(&r.found[1])), ("PASS", "FAIL"));
    near(r.found[1].value.unwrap(), 13., 1e-9);
    near(r.found[1].at.unwrap(), 2.03e9, 1.);
    assert!(r.found[1].more.contains("on the straight line between two measured points"));
}

#[test]
fn what_the_digits_cannot_tell_is_not_called() {
    let file = |v: &str| (0..5).fold("# GHz S DB R 50\n".to_string(), |s, k| s + &format!("{k}.0 {v} 0.0\n"));
    assert_eq!(word(&held("a.s1p", &file("-10.02"), "S11 <= -10 dB all").found[0]), "PASS");
    assert_eq!(word(&held("a.s1p", &file("-9.98"), "S11 <= -10 dB all").found[0]), "FAIL");
    let r = held("a.s1p", &file("-10.00"), "S11 <= -10 dB all");
    assert!(r.found[0].answer.why().contains("Too close"), "{:?}", r.found[0]);
    // The analyser is good for 0.3 dB, says the person: 0.2 dB inside the limit is not enough to say, and 0.4 dB is.
    assert_eq!(word(&held("a.s1p", &file("-10.20"), "accuracy 0.3 dB\nS11 <= -10 dB all").found[0]), "Not checked");
    assert_eq!(word(&held("a.s1p", &file("-9.80"), "accuracy 0.3 dB\nS11 <= -10 dB all").found[0]), "Not checked");
    assert_eq!(word(&held("a.s1p", &file("-10.40"), "accuracy 0.3 dB\nS11 <= -10 dB all").found[0]), "PASS");
    // Zeros at the end that a program left away do not make a number coarse.
    let short = "# GHz S DB R 50\n1 -10.4 0\n2 -11 0\n3 -10.456 0\n4 -12 0\n";
    assert_eq!(word(&held("a.s1p", short, "S11 <= -10.3 dB all").found[0]), "PASS");
}

#[test]
fn what_the_analyser_did_not_measure_is_not_checked() {
    // A one-path analyser writes S12 and S22 as 0.
    let file = (1..6).fold("# GHz S RI R 50\n".to_string(), |s, k| s + &format!("{k} 0.1 0.01 0.9 0.1 0 0 0 0\n"));
    let r = held("a.s2p", &file, "S22 <= -10 dB all\nVSWR2 <= 2 all\nisolation S12 >= 20 dB all\nmu > 1 all\nS11 <= -10 dB all");
    assert_eq!(r.found.iter().map(word).collect::<Vec<_>>(), ["Not checked", "Not checked", "Not checked", "Not checked", "PASS"]);
    assert!(r.found[0].answer.why().contains("S22 is exactly 0 at every frequency"));
    assert_eq!(code(&r), 5);
}

#[test]
fn a_filter_holds_its_two_bands_together() {
    // Closed form of a third order Butterworth low-pass: |S21|² = 1 / (1 + (f / fc)^6). The file came from the chain
    // matrices of its three parts, worked out in Python, and not from this code.
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/rf/");
    let file = std::fs::read_to_string(format!("{folder}low-pass.s2p")).unwrap();
    let n = s2p(&file);
    for (k, f) in n.freq.iter().enumerate() {
        near(voltage::rf::judge::db(n.at(k, 2, 1).abs()), -10. * (1. + (f / 1e9).powi(6)).log10(), 2e-3);
        // Nothing is lost in it. So mu is 1 at every frequency, and that is no amplifier that can oscillate.
    assert!(voltage::rf::judge::unstable(&n).is_empty() && out::stability_words(&n).contains("120 of 120 frequencies mu is 1"), "{}", out::stability_words(&n));
        near(n.at(k, 1, 1).abs().powi(2) + n.at(k, 2, 1).abs().powi(2), 1., 3e-6);
    }
    let r = held("low-pass.s2p", &file, &std::fs::read_to_string(format!("{folder}low-pass.txt")).unwrap());
    assert_eq!((r.found.iter().map(word).collect::<Vec<_>>(), code(&r)), (vec!["PASS", "PASS"], 0));
    near(r.found[0].value.unwrap(), -0.483_054, 1e-4);
    near(r.found[1].value.unwrap(), -28.633_229, 1e-3);
    let r = held("low-pass.s2p", &file, "pass band S21 >= -0.5 dB 50..700 MHz\nstop band S21 <= -40 dB 3..6 GHz");
    assert_eq!((r.found.iter().map(word).collect::<Vec<_>>(), code(&r)), (vec!["PASS", "FAIL"], 3));
    near(r.found[1].margin.unwrap(), -11.366_771, 1e-3);
}

// Stability.

#[test]
fn stability_of_two_transistors_from_a_lecture() {
    // Its example 10.1 at 2 GHz: |delta| = 0.6964, K = 0.607. The one at 6 GHz: |delta| = 0.3419, K = 1.1296.
    let s = stability([C::polar(0.894, -60.6), C::polar(0.02, 62.4), C::polar(3.122, 123.6), C::polar(0.781, -27.6)]);
    near(s.delta, 0.6964, 5e-5);
    near(s.k, 0.607, 5e-4);
    // mu is not in the lecture: worked out from its definition with complex numbers in Python.
    near(s.mu, 0.862_815_468_9, 1e-9);
    let s = stability([C::polar(0.614, -167.4), C::polar(0.046, 65.), C::polar(2.187, 32.4), C::polar(0.716, -83.)]);
    near(s.delta, 0.3419, 1e-4);
    near(s.k, 1.1296, 5e-5);
    near(s.mu, 1.026_001_179_3, 1e-9);
}

#[test]
fn an_amplifier_is_held_over_the_whole_file() {
    let bad = "0.894 -60.6 3.122 123.6 0.020 62.4 0.781 -27.6";
    let good = "0.614 -167.4 2.187 32.4 0.046 65.0 0.716 -83.0";
    let file = format!("# GHz S MA R 50\n1 {good}\n2 {bad}\n3 {bad}\n4 {good}\n5 {good}\n6 {good}\n");
    let r = held("a.s2p", &file, "mu > 1 all\nK > 1 all\ndelta < 1 all\nmu > 1 4..6 GHz");
    assert_eq!(r.found.iter().map(word).collect::<Vec<_>>(), ["FAIL", "FAIL", "PASS", "PASS"]);
    near(r.found[1].value.unwrap(), 0.6071, 1e-4);
    let Content::Network(n) = &r.content else { panic!() };
    assert_eq!(voltage::rf::judge::unstable(n), [(2e9, 3e9, 2)]);
    assert!(out::stability_words(n).contains("at 2 of 6 frequencies: 2 GHz to 3 GHz"));
    // A pad that is matched and loses 6 dB: S21 = S12 = 1/2 gives K = (1 + 1/16) / (1/2) = 2.125 and mu = 1 / (1/4) = 4.
    let s = stability([C::ZERO, C::new(0.5, 0.), C::new(0.5, 0.), C::ZERO]);
    near(s.k, 2.125, 1e-12);
    near(s.mu, 4., 1e-12);
    // A line that loses nothing stands right on the edge, and nobody calls that stable.
    let line = (1..6).fold("# GHz S MA R 50\n".to_string(), |s, k| s + &format!("{k} 0.0001 0.0 1.0000 -{}.0 1.0000 -{}.0 0.0001 0.0\n", k * 10, k * 10));
    assert_ne!(word(&held("a.s2p", &line, "mu > 1 all").found[0]), "PASS");
    let r = held("a.s1p", "# GHz S MA R 50\n1 0.5 0\n2 0.5 0\n3 0.5 0\n", "mu > 1 all");
    assert!(r.found[0].answer.why().contains("2 ports"));
}

// Two files.

fn both(a: &str, b: &str, mask: &str) -> Run {
    run(("a.s2p", a.as_bytes()), Some(("b.s2p", b.as_bytes())), Some(("rf.txt", mask.as_bytes())), None).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn two_files_are_compared_where_either_has_a_point() {
    // The second one has half the points. Between them its line runs from 10 to 12 dB.
    let a = sweep((0..=10).map(|k| (1000. + 10. * f64::from(k), 10.5)));
    let b = sweep((0..=5).map(|k| (1000. + 20. * f64::from(k), if k == 2 { 12. } else { 10. })));
    let r = both(&a, &b, "S21 within 1 dB 1..1.1 GHz\nS21 within 2 dB 1..1.1 GHz\nS21 phase within 1 deg all\nS21 within 2 dB 1..1.2 GHz");
    assert_eq!(r.found.iter().map(word).collect::<Vec<_>>(), ["FAIL", "PASS", "PASS", "Not checked"]);
    near(r.found[0].value.unwrap(), 1.5, 1e-9);
    near(r.found[0].at.unwrap(), 1.04e9, 1.);
    assert!(r.found[0].more.contains("the first file is below the second"));
    // A peak that only the finer second file has is not missed.
    assert_eq!(word(&both(&b.replace("12.000", "10.000"), &a.replace("1030.000 -30.000 0.0 10.500", "1030.000 -30.000 0.0 15.000"), "S21 within 1 dB all").found[0]), "FAIL");
    // Two sweeps with other ends: all of them is not covered.
    assert_eq!(word(&both(&a, &sweep((0..=5).map(|k| (1000. + 10. * f64::from(k), 10.5))), "S21 within 1 dB all").found[0]), "Not checked");
    let r = both(&a, &a.replace("R 50", "R 75"), "S21 within 1 dB all");
    assert!(r.found[0].answer.why().contains("different reference"), "{:?}", r.found[0]);
    // 179 and -179 degrees are 2 degrees apart.
    let turned = |d: &str| (0..5).fold("# GHz S DB R 50\n".to_string(), |s, k| s + &format!("{} -10.00 {d}\n", k + 1));
    let (p, q) = (turned("179.0"), turned("-179.0"));
    let r = run(("a.s1p", p.as_bytes()), Some(("b.s1p", q.as_bytes())), Some(("m", b"S11 phase within 3 deg all")), None).unwrap();
    near(r.found[0].value.unwrap(), 2., 1e-9);
}

#[test]
fn the_examples_say_what_their_readme_says() {
    let get = |n: &str| std::fs::read(format!("{}/examples/rf/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let (a, b, m) = (get("lna-measured.s2p"), get("lna-simulated.s2p"), get("lna.txt"));
    let r = run(("lna-measured.s2p", &a), Some(("lna-simulated.s2p", &b)), Some(("lna.txt", &m)), None).unwrap();
    assert_eq!(r.found.iter().map(word).collect::<Vec<_>>(), ["PASS", "PASS", "PASS", "PASS", "PASS", "PASS", "FAIL"]);
    // Worked out in Python from the numbers in the file.
    for (f, v, far) in [(&r.found[0], -16.769, 1e-9), (&r.found[1], 1.339_347_577_8, 1e-9), (&r.found[2], 14.083, 1e-9), (&r.found[3], 14.194, 1e-9), (&r.found[4], 0.183, 1e-9), (&r.found[5], 0.12, 1e-9), (&r.found[6], 0.841_792_817_8, 1e-9)] {
        near(f.value.unwrap(), v, far);
    }
    let report = out::report(&r, "");
    let page = quarter_report::page::page(&report);
    assert!(page.contains("2.4 GHz to 2.5 GHz (RF-001)") && page.contains("3.1 GHz") && page.contains("not tried on files of real analysers"));
    assert!(!page.contains("NaN") && page.matches("<svg").count() == 4, "{}", page.matches("<svg").count());
    // Each curve of a picture has a colour of its own: the file, the other file and the mask.
    for svg in page.split("<svg").skip(1).take(3) {
        let inks: Vec<&str> = svg.split("<polyline").skip(1).filter_map(|l| l.split("stroke=\"").nth(1)?.split('"').next()).take(3).collect();
        assert!(inks.len() == 3 && inks[0] != inks[1] && inks[1] != inks[2] && inks[0] != inks[2], "{inks:?}");
    }
    assert!(quarter_report::book::book(&report).unwrap().len() > 5000);
    let j = out::json(&r, &report);
    assert_eq!((j["exit_code"].as_i64(), j["limits"][6]["verdict"].as_str(), j["limits"][0]["requirement"].as_str()), (Some(3), Some("FAIL"), Some("RF-001")));
    let r = run(("oscillator.csv", &get("oscillator.csv")), None, Some(("oscillator.txt", &get("oscillator.txt"))), None).unwrap();
    assert_eq!((r.found.iter().map(word).collect::<Vec<_>>(), code(&r)), (vec!["PASS"; 5], 0));
}

// Phase noise.

fn pn(rows: &[(f64, f64)]) -> String {
    rows.iter().fold("Offset (Hz),Phase noise (dBc/Hz)\n".into(), |s, (f, l)| s + &format!("{f},{l:.4}\n"))
}

#[test]
fn jitter_of_an_application_note() {
    // Skyworks AN279, opened on 2026-12-21: -54.46 dBc on one side of 160 MHz is 0.00268 rad and 2.663 ps rms, and
    // -57.62 dBc is 1.849 ps.
    let s = 10f64.powf(-5.446);
    near(noise::radians(s), 0.00268, 5e-6);
    near(noise::jitter(s, 160e6) * 1e12, 2.663, 2e-3);
    near(noise::jitter(10f64.powf(-5.762), 160e6) * 1e12, 1.849, 2e-3);
    // Analog Devices MT-008: a flat -150 dBc/Hz over 200 MHz is -67 dBc (read in a search result, the page did not open).
    let r = run(("a.csv", pn(&[(1., -150.), (1e4, -150.), (1e6, -150.), (200e6, -150.)]).as_bytes()), None, Some(("m", b"integrated <= -60 dBc all")), None).unwrap();
    near(r.found[0].value.unwrap(), -67., 0.02);
}

#[test]
fn a_sloped_curve_is_summed_in_closed_form() {
    // L = A / f² from 1 kHz to 100 kHz, -100 dBc/Hz at 1 kHz: the sum is A · (1/f1 - 1/f2) = 1e-4 · (1e-3 - 1e-5).
    let r = |csv: &str, mask: &str| run(("a.csv", csv.as_bytes()), None, Some(("m", mask.as_bytes())), Some(1e8)).unwrap();
    let square = pn(&[(1e3, -100.), (1e4, -120.), (1e5, -140.)]);
    let x = r(&square, "integrated <= -60 dBc 1..100 kHz\njitter <= 1 ps 1..100 kHz\njitter <= 0.5 ps 1..100 kHz");
    let sum = 1e-4 * (1e-3 - 1e-5);
    near(x.found[0].value.unwrap(), 10. * f64::log10(sum), 1e-9);
    near(x.found[1].value.unwrap() / ((2. * sum).sqrt() / (2. * std::f64::consts::PI * 1e8)), 1., 1e-9);
    assert_eq!((word(&x.found[1]), word(&x.found[2])), ("PASS", "FAIL"));
    // With 10 dB each decade the sum is A · ln(f2 / f1), where the usual formula divides by 0.
    let x = r(&pn(&[(1e3, -100.), (1e4, -110.), (1e5, -120.)]), "integrated <= -50 dBc 1..100 kHz");
    near(x.found[0].value.unwrap(), 10. * (1e-7 * 100f64.ln()).log10(), 1e-9);
    // A part of the curve, cut between its points: 2 to 50 kHz of the first one.
    let x = r(&pn(&[(1e3, -100.), (4e3, -112.0412), (1e4, -120.), (3e4, -129.5424), (1e5, -140.)]), "integrated <= -60 dBc 2..50 kHz");
    near(x.found[0].value.unwrap(), 10. * f64::log10(1e-4 * (1. / 2e3 - 1. / 5e4)), 1e-3);
}

#[test]
fn spurs_and_the_curve_against_a_mask() {
    let example = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/rf/oscillator.csv")).unwrap();
    let go = |mask: &str| run(("o.csv", &example), None, Some(("m", mask.as_bytes())), None).unwrap();
    let r = go("carrier 100 MHz\nL <= -100 dBc/Hz at 100 Hz\nL <= -105 dBc/Hz at 100 Hz\nspur <= -85 dBc 10 kHz..10 MHz\nspur <= -90 dBc 10 kHz..10 MHz\nspur <= -90 dBc 100 Hz..10 kHz\nintegrated <= -70 dBc 12 kHz..20 MHz\njitter <= 300 fs 12 kHz..20 MHz\njitter <= 1 ps 10 kHz..80 MHz");
    assert_eq!(r.found.iter().map(word).collect::<Vec<_>>(), ["PASS", "FAIL", "PASS", "FAIL", "PASS", "PASS", "PASS", "Not checked"]);
    near(r.found[0].value.unwrap(), -102.2, 1e-9);
    // Summed in Python in 2 million steps, with the spur of -88 dBc at 1 MHz added.
    near(r.found[5].value.unwrap(), -79.884_367_214_7, 1e-6);
    near(r.found[6].value.unwrap() * 1e15, 228.095_526_99, 1e-4);
    assert!(r.found[6].more.contains("with 1 spur in it"));
    let r = go("jitter <= 1 ps 12 kHz..20 MHz");
    assert!(r.found[0].answer.why().contains("needs the carrier"));
    // No list of spurs is not the same as no spurs.
    let r = run(("a.csv", pn(&[(1e3, -100.), (1e4, -110.), (1e5, -120.)]).as_bytes()), None, Some(("m", b"spur <= -80 dBc all")), None).unwrap();
    assert!(r.found[0].answer.why().contains("no column with spurs"));
    assert_eq!(code(&r), 5);
}

#[test]
fn a_phase_noise_file_that_cannot_be_read_says_why() {
    let bad = |t: &str, has: &str| { let e = noise::read(t.as_bytes()).expect_err(t); assert!(e.contains(has), "{e}"); };
    bad("", "dBc/Hz");
    bad("a,b\n1,2\n", "line 2");
    bad("Offset,Phase noise (dBc/Hz)\n1,-2\n", "unit");
    bad("Offset (Hz),L (dBc/Hz)\n10,-80\n5,-90\n", "line 3: the offset does not rise");
    bad("Offset (Hz),L (dBc/Hz)\n10,-80\n100\n", "line 3");
    bad("Offset (Hz),L (dBc/Hz)\n10,-80\n100,-\n", "line 3");
    bad("Offset (Hz),L (dBc/Hz)\n0,-80\n", "above 0");
    bad("Offset (Hz),L (dBc/Hz)\n10,nan\n", "line 2");
    bad("Offset (Hz),L (dBc/Hz)\n", "no data");
    // Semicolons and decimal commas, an offset in kHz, and lines above the header.
    let p = noise::read("Instrument;X\nOffset (kHz);L (dBc/Hz)\n0,1;-80,5\n1;-90,5\n10;-100\n".as_bytes()).unwrap();
    assert_eq!((p.offset.as_slice(), p.level.as_slice()), (&[100., 1000., 10000.][..], &[-80.5, -90.5, -100.][..]));
    // A second curve is named, and the result is not green.
    let two = "Offset (Hz),L1 (dBc/Hz),L2 (dBc/Hz)\n10,-80,-10\n100,-90,-10\n1000,-100,-10\n10000,-110,-10\n";
    let r = run(("a.csv", two.as_bytes()), None, Some(("m", b"L <= -70 dBc/Hz all")), None).unwrap();
    assert_eq!((word(&r.found[0]), code(&r)), ("PASS", 5));
}

#[test]
fn the_answer_is_never_green_by_accident() {
    let r = run(("a.s1p", b"# GHz S MA R 50\n1 0.5 0\n"), None, None, None).unwrap();
    assert_eq!((r.found.len(), code(&r)), (0, 0));
    assert!(out::words(&r, &out::report(&r, "")).starts_with("No limits set."));
    let e = |m: &str| run(("a.s1p", b"# GHz S MA R 50\n1 0.5 0\n"), None, Some(("rf.txt", m.as_bytes())), None).err().unwrap_or_default();
    assert!(e("S11 <= -10 dB\n").contains("nothing was checked") && e("# title only\n").contains("no limit"));
    let l = &held("a.s1p", "# GHz S MA R 50\n1 0.5 0\n2 0.5 0\n3 0.5 0\n", "S11 <= -3 dB all").found[0];
    assert_eq!((l.band, &l.answer), (Band::All, &Answer::Held));
}
