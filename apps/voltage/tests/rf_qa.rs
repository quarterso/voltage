//! QA tests for `voltage rf`, written by a tester who did not write the code. Where a number comes from outside, the test
//! says where: a sum in Python 3 that does not use this code, ngspice 46 run on 2026-12-21 (netlists in the comments), or a
//! closed form. Tests that are expected to fail say so in their name or their first comment.

use quarter_report::Answer;
use voltage::calc::{Calc, Out};
use voltage::rf::judge::{extremes, stability, Found};
use voltage::rf::mask;
use voltage::rf::touchstone::{read, C};
use voltage::rf::{noise, out, run, Run};

fn near(a: f64, b: f64, far: f64) {
    assert!((a - b).abs() <= far, "{a} is not {b} within {far}");
}

fn example(name: &str) -> String {
    std::fs::read_to_string(format!("{}/examples/rf/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn held(name: &str, text: &str, mask: &str) -> Run {
    run((name, text.as_bytes()), None, Some(("rf.txt", mask.as_bytes())), None).unwrap_or_else(|e| panic!("{e}"))
}

fn word(f: &Found) -> &'static str {
    f.answer.word()
}

fn code(r: &Run) -> i32 {
    out::report(r, "").exit_code()
}

/// A sweep of S21 in dB at the frequencies in MHz, the other parameters at -30 dB: 3 decimals everywhere.
fn sweep(points: &[(f64, f64)]) -> String {
    points.iter().fold("# MHz S DB R 50\n".into(), |s, (f, v)| s + &format!("{f:.3} -30.000 0.0 {v:.3} 0.0 -30.000 0.0 -30.000 0.0\n"))
}

// 169: the reader.

/// Red on 4c84cc84, repaired since. The reader finds a cut inside the last number only when every other number has as many decimals. A
/// file of an analyser has 3 for the level and 2 for the angle, so a cut in the angle of S22 goes through: 60.00 became 6.
#[test]
fn a_file_cut_inside_its_last_angle_is_refused_when_levels_and_angles_have_other_decimals() {
    let whole = example("lna-measured.s2p");
    assert!(read("x.s2p", whole.as_bytes()).is_ok());
    let body = whole.trim_end();
    assert!(body.ends_with("60.00"));
    let cut = &body[..body.len() - 4];
    assert!(cut.ends_with("-6.154 6"));
    let r = read("x.s2p", cut.as_bytes());
    assert!(r.is_err(), "a file that ends in \"-6.154 6\" was read as whole: the angle of S22 at 4 GHz is {:?}", r.map(|n| n.at(n.freq.len() - 1, 2, 2).deg()));
}

/// Red on 4c84cc84, repaired since for the same reason, in a file that is magnitude and angle with 6 and 3 decimals.
#[test]
fn a_cut_in_the_last_angle_of_a_ma_file() {
    let whole = "# GHz S MA R 50\n1 0.123456 -142.350 0.654321 12.500 0.012345 99.100 0.222222 -45.250\n2 0.123457 -142.351 0.654322 12.501 0.012346 99.101 0.222223 -45.251\n3 0.123458 -142.352 0.654323 12.502 0.012347 99.102 0.222224 -45.252";
    assert!(read("x.s2p", whole.as_bytes()).is_ok());
    for cut in [1, 3, 5] {
        let part = &whole[..whole.len() - cut];
        assert!(read("x.s2p", part.as_bytes()).is_err(), "cut by {cut}: read as whole, ending in {:?}", &part[part.len() - 8..]);
    }
}

#[test]
fn the_order_of_two_ports_is_s11_s21_s12_s22_and_three_ports_go_by_rows() {
    let n = read("x.s2p", b"# GHz S RI R 50\n1 0.1 0 0.2 0 0.3 0 0.4 0\n").unwrap();
    let v = |i, j| n.at(0, i, j).re;
    assert_eq!((v(1, 1), v(2, 1), v(1, 2), v(2, 2)), (0.1, 0.2, 0.3, 0.4));
    // Version 2 with the other order: S11 S12 S21 S22.
    let two = |order: &str, shape: &str, data: &str| format!("[Version] 2.0\n# GHz S RI R 50\n[Number of Ports] 2\n{order}\n[Number of Frequencies] 1\n[Matrix Format] {shape}\n[Network Data]\n1 {data}\n");
    let n = read("x.s2p", two("[Two-Port Data Order] 12_21", "Full", "0.1 0 0.2 0 0.3 0 0.4 0").as_bytes()).unwrap();
    assert_eq!((n.at(0, 1, 2).re, n.at(0, 2, 1).re), (0.2, 0.3));
    // The lower triangle is S11 S21 S22, the upper one S11 S12 S22, and the order of 2 ports does not apply to them.
    let n = read("x.s2p", two("", "Lower", "0.1 0 0.2 0 0.4 0").as_bytes()).unwrap();
    assert_eq!((n.at(0, 2, 1).re, n.at(0, 1, 2).re, n.at(0, 2, 2).re), (0.2, 0.2, 0.4));
    let n = read("x.s2p", two("", "Upper", "0.1 0 0.2 0 0.4 0").as_bytes()).unwrap();
    assert_eq!((n.at(0, 2, 1).re, n.at(0, 1, 2).re), (0.2, 0.2));
    // Three ports: S11 S12 S13 on the first row, and so on. No swap.
    let t = read("x.s3p", b"# GHz S RI R 50\n1 0.11 0 0.12 0 0.13 0\n 0.21 0 0.22 0 0.23 0\n 0.31 0 0.32 0 0.33 0\n").unwrap();
    assert_eq!((t.at(0, 1, 3).re, t.at(0, 3, 1).re, t.at(0, 2, 3).re, t.at(0, 3, 2).re), (0.13, 0.31, 0.23, 0.32));
}

#[test]
fn units_defaults_and_formats_of_the_option_line() {
    let one = |text: &str| read("x.s1p", text.as_bytes()).unwrap_or_else(|e| panic!("{text}: {e}"));
    near(one("# MHz S MA R 75\n100 0.5 90\n").freq[0], 1e8, 1e-3);
    near(one("# kHz S MA\n1 0.5 0\n").freq[0], 1e3, 1e-9);
    near(one("# Hz S MA\n7 0.5 0\n").freq[0], 7., 1e-12);
    near(one("# ghz s db r 50\n1 -20 0\n").at(0, 1, 1).abs(), 0.1, 1e-15);
    // Nothing but the hash is GHz, S, MA and 50 ohm, as the specification says.
    let d = one("#\n2 0.5 90\n");
    assert_eq!((d.freq[0], d.reference[0], d.kind), (2e9, 50., 'S'));
    near(d.at(0, 1, 1).im, 0.5, 1e-15);
    assert_eq!(one("# GHz S RI R75\n1 0.5 0\n").reference[0], 75.);
    near(one("# GHz S DB R 50\n1 6.0206 0\n").at(0, 1, 1).abs(), 2., 1e-4);
}

/// Red on 4c84cc84, repaired since. The lines between [Begin Information] and [End Information] are free text. One that begins with a
/// bracket and has no second one is refused as a keyword.
#[test]
fn a_line_of_information_may_begin_with_a_bracket() {
    let file = "[Version] 2.0\n# GHz S RI R 50\n[Number of Ports] 1\n[Number of Frequencies] 1\n[Begin Information]\n[calibration TRL, 2026\n[End Information]\n[Network Data]\n1 0.5 0\n[End]\n";
    let r = read("x.s1p", file.as_bytes());
    assert!(r.is_ok(), "{:?}", r.map(|n| n.freq));
}

#[test]
fn input_that_cannot_be_judged_is_never_a_pass() {
    let mask = "S21 >= 12 dB 2.4..2.5 GHz\nreturn loss S11 >= 10 dB all\nmu > 1 all";
    let row = |f: &str, s21: &str| format!("{f} -20.000 0.0 {s21} 0.0 -40.000 0.0 -20.000 0.0\n");
    let make = |s21: &str| format!("# GHz S DB R 50\n{}{}{}", row("2.40", s21), row("2.45", s21), row("2.50", s21));
    let ok = make("13.000");
    assert_eq!(code(&held("a.s2p", &ok, mask)), 0);
    let none = |text: &str, why: &str| {
        let r = run(("a.s2p", text.as_bytes()), None, Some(("m", mask.as_bytes())), None);
        match r {
            Err(_) => {}
            Ok(r) => assert!(r.found.iter().all(|f| word(f) != "PASS"), "{why}: {:?}", r.found.iter().map(word).collect::<Vec<_>>()),
        }
    };
    none("", "empty");
    none("# GHz S DB R 50\n", "no data");
    none(&make("nan"), "nan");
    none(&make("inf"), "inf");
    none(&make("1e999"), "overflow");
    none(&make("1e300").replace("DB", "MA"), "huge");
    none(&"[".repeat(100_000), "brackets");
    none(&"#".repeat(100_000), "hashes");
    // Hertz in a file that says GHz: 2.4e9 GHz is nowhere near the band.
    let wrong = format!("# GHz S DB R 50\n{}{}{}", row("2400000000", "13.000"), row("2450000000", "13.000"), row("2500000000", "13.000"));
    let r = held("a.s2p", &wrong, "S21 >= 12 dB 2.4..2.5 GHz");
    assert_eq!((word(&r.found[0]), code(&r)), ("Not checked", 5));
    // The other way: GHz in a file that says MHz.
    let r = held("a.s2p", &ok.replace("# GHz", "# MHz"), "S21 >= 12 dB 2.4..2.5 GHz");
    assert_eq!((word(&r.found[0]), code(&r)), ("Not checked", 5));
}

// The mask.

#[test]
fn a_line_with_something_left_over_is_refused() {
    for bad in ["S11 <= -10 dB 2.4..2.5 GHz foo", "S11 <= -10 dB 2.4..2.5 GHz,", "S21 >= 12 dB all all", "S21 >= 12 dB 2.4..2.5..2.6 GHz", "S11 <= -10 dB >= -20 dB 2.4..2.5 GHz", "S21 >= 12 dB 2.4..2.5 THz", "S21 >= 12 dB 2.4 GHz", "S21 >= 12 dB 2.4 ghz..2.5 ghz", "S21 >= 12 dB -2.4..2.5 GHz"] {
        assert!(mask::read(bad).is_err(), "{bad} was read: {:?}", mask::read(bad).map(|m| m.lines[0].bands.clone()));
    }
}

/// Red on 4c84cc84, repaired since. "2.4 ghz" is refused and "100 mhz" is read as 0.1 hertz: milli. An engineer who types small letters
/// means mega, and a carrier of 0.1 Hz makes the jitter a billion times too large.
#[test]
fn a_lowercase_mhz_is_not_millihertz() {
    assert!(mask::frequency("2.4 ghz").is_err());
    let f = mask::frequency("100 mhz");
    assert!(f.is_err() || f == Ok(1e8), "100 mhz was read as {f:?} Hz");
}

// 170 to 174: the numbers of a real file, held against Python and ngspice.

#[test]
fn the_amplifier_against_a_sum_in_python() {
    // Python 3, complex numbers, the formulas of Rollett and Edwards-Sinsky, on the same file:
    // worst S11 in 2.4..2.5 GHz -16.769 dB at 2.4 GHz, lowest mu 0.8417928177694842 and lowest K 0.720999982158239, both at
    // 3.1 GHz, and the two files 0.12 dB apart at most in S21 over 2..3 GHz (at 2.4 GHz).
    let (m, s) = (example("lna-measured.s2p"), example("lna-simulated.s2p"));
    let r = run(("lna-measured.s2p", m.as_bytes()), Some(("lna-simulated.s2p", s.as_bytes())), Some(("m", b"S11 <= -10 dB 2.4..2.5 GHz\nmu > 1 all\nK > 1 all\nS21 within 0.5 dB 2..3 GHz\nreturn loss S11 >= 10 dB 2.4..2.5 GHz")), None).unwrap();
    assert_eq!(r.found.iter().map(word).collect::<Vec<_>>(), ["PASS", "FAIL", "FAIL", "PASS", "PASS"]);
    near(r.found[0].value.unwrap(), -16.769, 1e-6);
    near(r.found[0].at.unwrap(), 2.4e9, 1.);
    near(r.found[1].value.unwrap(), 0.841_792_817_769_484_2, 1e-9);
    near(r.found[1].at.unwrap(), 3.1e9, 1.);
    near(r.found[2].value.unwrap(), 0.720_999_982_158_239, 1e-9);
    near(r.found[3].value.unwrap(), 0.12, 1e-9);
    near(r.found[3].at.unwrap(), 2.4e9, 1.);
    near(r.found[4].value.unwrap(), 16.769, 1e-6);
    let n = read("x.s2p", m.as_bytes()).unwrap();
    let [k, _, mu] = extremes(&n);
    near(k.0, 0.720_999_982_158_239, 1e-9);
    near(mu.0, 0.841_792_817_769_484_2, 1e-9);
    assert_eq!(code(&r), 3);
}

#[test]
fn the_low_pass_against_ngspice() {
    // ngspice 46, batch, one AC point each. Vs in 0 AC 1; Rs in a 50; C1 a 0 3.1831p; L1 a b 15.915n; C2 b 0 3.1831p; Rl b 0 50.
    // S21 = 2 · V(b) / V(in): vdb(b) is -6.50357 dB at 700 MHz and -34.6535 dB at 3 GHz, so S21 is -0.48297 and -28.6329 dB.
    let file = example("low-pass.s2p");
    let r = held("low-pass.s2p", &file, "S21 >= -1 dB at 700 MHz\nS21 <= -20 dB at 3 GHz");
    near(r.found[0].value.unwrap(), -0.48297, 5e-4);
    near(r.found[1].value.unwrap(), -28.6329, 2e-3);
    assert_eq!(code(&r), 0);
}

#[test]
fn a_value_exactly_on_its_limit_is_never_a_fail_for_the_side_that_holds_it_and_never_a_pass_for_the_other() {
    // |S11| = 0.1 is exactly 20 dB of return loss. Twelve decimals, so that the digits are no excuse.
    let file = (1..=5).fold("# GHz S RI R 50\n".to_string(), |s, k| s + &format!("{k} 0.100000000000 0.000000000000 0.900000000000 0.000000000000 0.900000000000 0.000000000000 0.100000000000 0.000000000000\n"));
    let r = held("a.s2p", &file, "return loss S11 >= 20 dB all\nreturn loss S11 > 20 dB all\nS11 <= -20 dB all\nS11 < -20 dB all\nreturn loss S11 >= 19.999 dB all\nreturn loss S11 >= 20.001 dB all\nVSWR1 <= 1.2222222222222223 all\nVSWR1 < 1.2222222222222223 all");
    let w: Vec<&str> = r.found.iter().map(word).collect();
    assert_ne!(w[0], "FAIL", "{w:?}");
    assert_ne!(w[1], "PASS", "{w:?}");
    assert_ne!(w[2], "FAIL", "{w:?}");
    assert_ne!(w[3], "PASS", "{w:?}");
    assert_eq!((w[4], w[5]), ("PASS", "FAIL"));
    // 1.1/0.9 = 1.2222...: the VSWR of 0.1 is exactly that.
    assert_ne!(w[6], "FAIL", "{w:?}");
    assert_ne!(w[7], "PASS", "{w:?}");
}

#[test]
fn what_the_json_says_is_what_the_words_say() {
    let file = sweep(&[(1000., 13.), (1010., 13.), (1020., 11.), (1030., 13.)]);
    let r = held("a.s2p", &file, "S21 >= 12 dB 1..1.03 GHz\nS21 >= 10 dB 1..1.03 GHz\nS21 >= 10 dB 0.9..1.03 GHz\nisolation S12 >= 20 dB all");
    let report = out::report(&r, "");
    let j = out::json(&r, &report);
    let verdicts: Vec<String> = j["limits"].as_array().unwrap().iter().map(|l| l["verdict"].as_str().unwrap().to_string()).collect();
    assert_eq!(verdicts, r.found.iter().map(|f| f.answer.word().to_string()).collect::<Vec<_>>());
    assert_eq!(verdicts, ["FAIL", "PASS", "Not checked", "PASS"]);
    assert_eq!(j["exit_code"].as_i64(), Some(3));
    let words = out::words(&r, &report);
    assert_eq!(words.matches("[FAIL]").count(), 1);
    assert_eq!(words.matches("[PASS]").count(), 2);
    assert_eq!(words.matches("[not checked]").count(), 1);
}

/// A tiny generator, so that the runs are the same every time.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

/// What a band of a sweep must give, worked out another way: the points of the sweep in the band and the straight line
/// at the two ends, the 3 points, the gap of more than half, the points that an even sweep lost, and the 0.0005 dB of a file
/// with 3 decimals.
fn expected(freq: &[f64], v: &[f64], lo: f64, hi: f64, limit: f64) -> &'static str {
    let doubt = 0.0005;
    let first = freq[0];
    let last = freq[freq.len() - 1];
    let covered = first <= lo && last >= hi;
    let inside: Vec<(f64, f64)> = freq.iter().zip(v).filter(|(f, _)| **f >= lo && **f <= hi).map(|(f, v)| (*f, *v)).collect();
    let line = |x: f64| {
        let k = freq.iter().position(|f| *f >= x).unwrap();
        v[k - 1] + (v[k] - v[k - 1]) * (x - freq[k - 1]) / (freq[k] - freq[k - 1])
    };
    let beyond = |v: f64| limit - v >= doubt;
    let close = |v: f64| (limit - v).abs() < doubt;
    if inside.iter().any(|p| beyond(p.1)) {
        return "FAIL";
    }
    let mut ends: Vec<f64> = vec![lo];
    ends.extend(inside.iter().map(|p| p.0));
    ends.push(hi);
    let gap = ends.windows(2).any(|w| w[1] - w[0] > (hi - lo) * 0.5 * (1. + 1e-9));
    // Three in four steps are alike, over the frequency or over its logarithm, and one that is over three times as long and is
    // not one of three alike in a row lies in the band.
    let lost = |x: &[f64], lo: f64, hi: f64| {
        let steps: Vec<f64> = x.windows(2).map(|w| w[1] - w[0]).collect();
        let mut sorted = steps.clone();
        sorted.sort_by(f64::total_cmp);
        let usual = sorted[sorted.len() / 2];
        let alike = |a: f64, b: f64| (a / b - 1.).abs() < 0.1;
        let three = |k: usize| (0..steps.len().saturating_sub(2)).any(|s| (s..s + 3).contains(&k) && steps[s..s + 3].iter().all(|v| alike(*v, steps[k])));
        let even = steps.iter().filter(|s| alike(**s, usual)).count() * 4 >= steps.len() * 3;
        even && (0..steps.len()).any(|k| steps[k] > 3.000_003 * usual && !three(k) && x[k] + usual / 1000. < hi && x[k + 1] - usual / 1000. > lo)
    };
    let logs: Vec<f64> = freq.iter().map(|f| f.ln()).collect();
    let why = !covered || inside.len() < 3 || gap || lost(freq, lo, hi) || lost(&logs, lo.ln(), hi.ln());
    let mut all: Vec<f64> = inside.iter().map(|p| p.1).collect();
    if covered && !why {
        if !inside.iter().any(|p| p.0 == lo) {
            all.push(line(lo));
        }
        if !inside.iter().any(|p| p.0 == hi) {
            all.push(line(hi));
        }
        if all.iter().any(|v| beyond(*v)) {
            return "FAIL";
        }
    }
    if why || all.iter().any(|v| close(*v)) {
        return "Not checked";
    }
    "PASS"
}

#[test]
fn bands_of_random_sweeps_against_another_way_of_working_them_out() {
    let mut g = Lcg(20261221);
    let mut seen = std::collections::BTreeMap::<&str, usize>::new();
    let mut wrong = vec![];
    for trial in 0..3000 {
        let n = 3 + g.below(12) as usize;
        let mut f = 100. + g.below(50) as f64;
        let mut freq = vec![];
        for _ in 0..n {
            freq.push(f);
            f += 1. + g.below(40) as f64;
        }
        let limit = 10. + g.below(5) as f64;
        let v: Vec<f64> = (0..n)
            .map(|_| {
                let d = match g.below(100) {
                    0..=79 => 1. + g.below(2000) as f64 / 1000.,
                    80..=87 => 0.,
                    88..=93 => 0.001,
                    94..=97 => -0.001,
                    _ => -1.,
                };
                limit + d
            })
            .collect();
        let lo = freq[0] - 20. + g.below(freq[n - 1] as u64 - freq[0] as u64 + 40) as f64;
        let hi = lo + 1. + g.below(120) as f64;
        let points: Vec<(f64, f64)> = freq.iter().copied().zip(v.iter().copied()).collect();
        let r = held("a.s2p", &sweep(&points), &format!("S21 >= {limit} dB {lo}..{hi} MHz"));
        let got = word(&r.found[0]);
        let want = expected(&freq, &v, lo, hi, limit);
        *seen.entry(want).or_default() += 1;
        if got != want && wrong.len() < 6 {
            wrong.push(format!("trial {trial}: {got} and not {want}. limit {limit}, band {lo}..{hi}, freq {freq:?}, v {v:?}, said {:?}", r.found[0]));
        }
    }
    assert!(wrong.is_empty(), "{} of them, seen {seen:?}:\n{}", wrong.len(), wrong.join("\n"));
    assert!(seen.len() == 3 && seen.values().all(|n| *n > 100), "{seen:?}");
}

#[test]
fn a_sweep_that_lost_points_does_not_pass_and_still_fails() {
    // A point every 10 MHz from 1 to 3 GHz, and none between 2.40 and 2.48 GHz, where the notch of a bad board may stand.
    let whole: Vec<(f64, f64)> = (100..=300).map(|k| (f64::from(k) * 10., 13.)).collect();
    let holed: Vec<(f64, f64)> = whole.iter().copied().filter(|p| p.0 <= 2400. || p.0 >= 2480.).collect();
    let mask = "S21 >= 12 dB 2.3..2.6 GHz\nS21 >= 12 dB all\nS21 >= 12 dB 1..2.4 GHz\nS21 >= 14 dB all";
    let words = |points: &[(f64, f64)]| held("a.s2p", &sweep(points), mask).found.iter().map(|f| f.answer.word().to_string()).collect::<Vec<String>>();
    assert_eq!(words(&whole), ["PASS", "PASS", "PASS", "FAIL"]);
    assert_eq!(words(&holed), ["Not checked", "Not checked", "PASS", "FAIL"]);
    // Phase noise with 10 points in each decade, and none from 10 to 100 kHz.
    let curve = |hole: bool| pn_file(&(20..=60).filter(|k| !hole || !(41..50).contains(k)).map(|k| (10_f64.powf(f64::from(k) / 10.).round(), -100.)).collect::<Vec<(f64, f64)>>());
    let mask = "L <= -90 dBc/Hz all\nL <= -90 dBc/Hz at 30 kHz\nL <= -90 dBc/Hz at 1 kHz\nintegrated <= -30 dBc 12 kHz..1 MHz";
    let words = |hole: bool| held("a.csv", &curve(hole), mask).found.iter().map(|f| f.answer.word().to_string()).collect::<Vec<String>>();
    assert_eq!(words(false), ["PASS", "PASS", "PASS", "PASS"]);
    assert_eq!(words(true), ["Not checked", "Not checked", "PASS", "Not checked"]);
}

// 175: stability.

#[test]
fn mu_above_1_is_the_same_as_k_above_1_with_delta_below_1_and_as_mu_of_the_other_port() {
    let mut g = Lcg(7);
    let mut c = || C::polar(g.below(1000) as f64 / 1000. * 1.2, g.below(3600) as f64 / 10. - 180.);
    let (mut stable, mut not) = (0, 0);
    for _ in 0..4000 {
        let s = [c(), c(), c(), c()];
        let [s11, s12, s21, s22] = s;
        if (s12 * s21).abs() < 1e-3 {
            continue;
        }
        let x = stability(s);
        // Rollett, worked out here again, and mu of the other port by Edwards and Sinsky.
        let d = s11 * s22 - s12 * s21;
        let sq = |c: C| c.re * c.re + c.im * c.im;
        let k = (1. - sq(s11) - sq(s22) + sq(d)) / (2. * (s12 * s21).abs());
        let mu2 = (1. - sq(s22)) / ((s11 - d * s22.conj()).abs() + (s12 * s21).abs());
        near(x.k, k, 1e-9 * k.abs().max(1.));
        near(x.delta, d.abs(), 1e-12);
        let by_k = k > 1. && d.abs() < 1.;
        if (x.mu - 1.).abs() < 1e-9 || (mu2 - 1.).abs() < 1e-9 || (k - 1.).abs() < 1e-9 || (d.abs() - 1.).abs() < 1e-9 {
            continue;
        }
        assert_eq!(x.mu > 1., by_k, "{s:?}: mu {} K {k} delta {}", x.mu, d.abs());
        assert_eq!(x.mu > 1., mu2 > 1., "{s:?}: mu {} mu2 {mu2}", x.mu);
        if by_k { stable += 1 } else { not += 1 }
    }
    assert!(stable > 20 && not > 20, "{stable} {not}");
}

// 176 and 177: phase noise and jitter.

fn pn_file(rows: &[(f64, f64)]) -> String {
    rows.iter().fold("Offset (Hz),Phase noise (dBc/Hz)\n".into(), |s, (f, l)| s + &format!("{f},{l:.4}\n"))
}

#[test]
fn a_flat_curve_and_a_spur_in_closed_form() {
    // L = -100 dBc/Hz flat from 1 kHz to 1 MHz: the sum is 1e-10 · (1e6 - 1e3), as a flat curve says. Python 3 gives
    // -40.00434511774018 dBc and, at 100 MHz, sqrt(2 · sum) / (2π · 1e8) = 22.4966511 ps. A spur of -80 dBc at 100 kHz adds
    // 1e-8 to the sum: -40.003910410285826 dBc and 22.497777065 ps.
    let flat = pn_file(&[(1e3, -100.), (1e4, -100.), (1e5, -100.), (1e6, -100.)]);
    let mask = "integrated <= -30 dBc 1..1000 kHz\njitter <= 30 ps 1..1000 kHz\njitter <= 22 ps 1..1000 kHz\ncarrier 100 MHz";
    let r = held("a.csv", &flat, mask);
    near(r.found[0].value.unwrap(), -40.004_345_117_740_18, 1e-9);
    near(r.found[1].value.unwrap() / 2.249_665_113_507_957_8e-11, 1., 1e-9);
    assert_eq!(r.found.iter().map(word).collect::<Vec<_>>(), ["PASS", "PASS", "FAIL"]);
    let with = "Offset (Hz),Phase noise (dBc/Hz),Spur offset (Hz),Spur (dBc)\n1000,-100,100000,-80\n10000,-100,,\n100000,-100,,\n1000000,-100,,\n";
    let r = held("a.csv", with, mask);
    near(r.found[0].value.unwrap(), -40.003_910_410_285_826, 1e-9);
    near(r.found[1].value.unwrap() / 2.249_777_706_541_9e-11, 1., 1e-9);
    // The same file with the offsets in kHz and the decimals as commas, as a European analyser writes it.
    let kilo = "Offset (kHz);Phase noise (dBc/Hz)\n1;-100,0\n10;-100,0\n100;-100,0\n1000;-100,0\n";
    let r = held("a.csv", kilo, mask);
    near(r.found[0].value.unwrap(), -40.004_345_117_740_18, 1e-9);
}

#[test]
fn a_band_that_the_curve_does_not_cover_does_not_pass() {
    let flat = pn_file(&[(1e3, -100.), (1e4, -100.), (1e5, -100.), (1e6, -100.)]);
    // The curve ends at 1 MHz. Up to there the band is fine and above it nobody knows.
    let r = held("a.csv", &flat, "L <= -90 dBc/Hz 1..40 MHz\nL <= -110 dBc/Hz 1..40 MHz\nintegrated <= -30 dBc 12 kHz..20 MHz\nintegrated <= -50 dBc 12 kHz..20 MHz\njitter <= 1 ns 12 kHz..20 MHz\nL <= -90 dBc/Hz at 100 Hz\nL <= -90 dBc/Hz at 2 MHz\ncarrier 100 MHz");
    let w: Vec<&str> = r.found.iter().map(word).collect();
    assert_eq!(w, ["Not checked", "FAIL", "Not checked", "FAIL", "Not checked", "Not checked", "Not checked"], "{:?}", r.found);
    // No carrier, no jitter.
    let r = held("a.csv", &flat, "jitter <= 1 ns 1..1000 kHz");
    assert_eq!((word(&r.found[0]), code(&r)), ("Not checked", 5));
}

/// Red on 4c84cc84, repaired since (minor). A file with spurs and no curve cannot pass its spur limit, with the reason "There are no
/// points", though every spur is 8 dB below the limit: the list is what the limit is held against.
#[test]
fn a_list_of_spurs_alone_can_be_judged() {
    let spurs = "Spur offset (Hz),Spur (dBc)\n1000000,-88\n50,-92\n";
    let r = held("a.csv", spurs, "spur <= -80 dBc all\nspur <= -90 dBc all");
    assert_eq!((word(&r.found[0]), word(&r.found[1])), ("PASS", "FAIL"), "{:?}", r.found);
}

#[test]
fn a_phase_noise_file_that_is_damaged_is_refused_or_not_a_pass() {
    let mask = "L <= -90 dBc/Hz all";
    let good = pn_file(&[(1e3, -100.), (1e4, -100.), (1e5, -100.)]);
    assert_eq!(code(&held("a.csv", &good, mask)), 0);
    for (bad, why) in [
        (good.replace("10000,-100.0000", "10000,nan"), "nan"),
        (good.replace("10000,-100.0000", "10000,"), "no level"),
        (good.replace("10000,", "1000,"), "offset does not rise"),
        (good.replace("1000,", "0,"), "offset 0"),
        (good.replace("1000,", "-1000,"), "negative offset"),
        (good.replace("-100.0000", "-1e9"), "level of 1e9 dB"),
        (good.replace("Offset (Hz)", "Offset"), "no unit"),
        (good.replace("(dBc/Hz)", ""), "no dBc"),
        (String::new(), "empty"),
        ("Offset (Hz),Phase noise (dBc/Hz)\n".into(), "header only"),
    ] {
        let r = run(("a.csv", bad.as_bytes()), None, Some(("m", mask.as_bytes())), None);
        if let Ok(r) = r {
            assert!(r.found.iter().all(|f| word(f) != "PASS"), "{why}: passed");
        }
    }
    assert!(noise::read(&[0xff, 0xfe, 0, 0]).is_err());
}

/// The curve and the spurs have an offset each. A spur at 1 MHz without its level was left out, and "spur <= -85 dBc" passed over the
/// others; so was a point of the curve. Rows that are blank in both cells of a list are its end. With one column of offsets for both,
/// a row belongs to one of them.
#[test]
fn an_offset_without_its_level_is_not_left_out_beside_another_list() {
    let mask = "spur <= -85 dBc all\nL <= -90 dBc/Hz all";
    let good = "Offset (Hz),L (dBc/Hz),Spur offset (Hz),Spur (dBc)\n1000,-100.0,2000,-92.0\n10000,-100.0,50000,-88.0\n100000,-100.0,,\n";
    let r = held("a.csv", good, mask);
    assert_eq!((word(&r.found[0]), word(&r.found[1]), code(&r)), ("PASS", "PASS", 0), "{:?}", r.found);
    for bad in [good.replace("50000,-88.0", "50000,"), good.replace("10000,-100.0,50000", "10000,,50000")] {
        let e = noise::read(bad.as_bytes()).err().unwrap_or_default();
        assert!(e.contains("line 3") && e.contains("an offset and no level"), "{bad}: {e}");
    }
    let one = "Offset (Hz),L (dBc/Hz),Spur (dBc)\n1000,-100.0,\n10000,-100.0,\n50000,,-88.0\n100000,-100.0,\n";
    let r = held("a.csv", one, mask);
    assert_eq!((word(&r.found[0]), word(&r.found[1])), ("PASS", "PASS"), "{:?}", r.found);
}

// 178: two files.

#[test]
fn two_files_in_other_steps_are_as_far_apart_as_python_says() {
    // Python 3: the first has S21 = 12 + sin(f / 40 MHz) dB every 25 MHz, the second 12 + 0.5 · sin(f / 70 MHz) every 35 MHz,
    // both from 1000 to 1400 MHz or near it. Each is read on the straight line between the points of the other, and the
    // largest |difference| over the points of both in 1050..1350 MHz is looked for.
    let sin_a = |f: f64| 12. + (f / 40.).sin();
    let sin_b = |f: f64| 12. + 0.5 * (f / 70.).sin();
    let a: Vec<(f64, f64)> = (0..=16).map(|k| (1000. + 25. * k as f64, (sin_a(1000. + 25. * k as f64) * 1000.).round() / 1000.)).collect();
    let b: Vec<(f64, f64)> = (0..=12).map(|k| (990. + 35. * k as f64, (sin_b(990. + 35. * k as f64) * 1000.).round() / 1000.)).collect();
    let at = |t: &[(f64, f64)], f: f64| {
        let k = t.iter().position(|p| p.0 >= f).unwrap();
        if t[k].0 == f { t[k].1 } else { t[k - 1].1 + (t[k].1 - t[k - 1].1) * (f - t[k - 1].0) / (t[k].0 - t[k - 1].0) }
    };
    let mut fs: Vec<f64> = a.iter().chain(&b).map(|p| p.0).filter(|f| (1050. ..=1350.).contains(f)).collect();
    fs.extend([1050., 1350.]);
    let worst = fs.iter().map(|f| ((at(&a, *f) - at(&b, *f)).abs(), *f)).fold((0., 0.), |m, x| if x.0 > m.0 { x } else { m });
    let r = run(("a.s2p", sweep(&a).as_bytes()), Some(("b.s2p", sweep(&b).as_bytes())), Some(("m", b"S21 within 5 dB 1050..1350 MHz\nS21 within 0.001 dB 1050..1350 MHz")), None).unwrap();
    near(r.found[0].value.unwrap(), worst.0, 1e-9);
    near(r.found[0].at.unwrap(), worst.1 * 1e6, 1.);
    assert_eq!((word(&r.found[0]), word(&r.found[1])), ("PASS", "FAIL"));
}

#[test]
fn two_files_that_cannot_be_laid_over_each_other_are_not_checked() {
    let a = sweep(&[(1000., 12.), (1010., 12.), (1020., 12.), (1030., 12.)]);
    let b = sweep(&[(1010., 12.), (1020., 12.), (1030., 12.), (1040., 12.)]);
    let w = |a: &str, b: &str, mask: &str| {
        let r = run(("a.s2p", a.as_bytes()), Some(("b.s2p", b.as_bytes())), Some(("m", mask.as_bytes())), None).unwrap();
        (word(&r.found[0]), code(&r))
    };
    // 1000 MHz is not in the second file, and it is not all of them.
    assert_eq!(w(&a, &b, "S21 within 1 dB all"), ("Not checked", 5));
    assert_eq!(w(&a, &b, "S21 within 1 dB 1000..1030 MHz"), ("Not checked", 5));
    assert_eq!(w(&a, &b, "S21 within 1 dB 1010..1030 MHz"), ("PASS", 0));
    // A one-port file has no S21, a file with another reference does not compare, and a mask without a second file is open.
    let r = run(("a.s2p", a.as_bytes()), Some(("b.s1p", b"# MHz S MA R 50\n1000 0.1 0\n1010 0.1 0\n1020 0.1 0\n1030 0.1 0\n")), Some(("m", b"S21 within 1 dB all")), None).unwrap();
    assert_eq!(word(&r.found[0]), "Not checked");
    assert_eq!(w(&a, &b.replace("R 50", "R 75"), "S21 within 1 dB 1010..1030 MHz").0, "Not checked");
    let r = held("a.s2p", &a, "S21 within 1 dB all");
    assert_eq!((word(&r.found[0]), code(&r)), ("Not checked", 5));
    // A name that is no Touchstone file is refused.
    assert!(run(("a.s2p", a.as_bytes()), Some(("b.csv", b.as_bytes())), None, None).is_err());
    assert!(run(("a.csv", b"x"), Some(("b.s2p", b.as_bytes())), None, None).is_err());
}

// 179: the calculators.

fn go(id: &str, v: &[f64]) -> Vec<Out> {
    Calc::find(id).unwrap().run(v).unwrap_or_else(|e| panic!("{id} {v:?}: {e}"))
}

fn series_x(o: &[Out], way: &str, w: f64) -> Option<f64> {
    let find = |kind: &str| o.iter().find(|x| x.name == format!("{way}: {kind}"));
    find("series coil").map(|p| w * p.value).or_else(|| find("series capacitor").map(|p| -1. / (w * p.value)))
}

fn parallel_b(o: &[Out], way: &str, w: f64) -> Option<f64> {
    let find = |kind: &str| o.iter().find(|x| x.name == format!("{way}: {kind}"));
    find("parallel capacitor").map(|p| w * p.value).or_else(|| find("parallel coil").map(|p| -1. / (w * p.value)))
}

#[test]
fn every_way_of_a_match_gives_the_conjugate_when_the_parts_are_put_together_by_hand() {
    // Zin is worked out here with complex numbers from the values that are given, and not with the code of the calculator.
    // The same sum for 200 - j100 ohm, 38.98 nH in series and 0.9228 pF across the load, at 500 MHz, was put into ngspice
    // 46 (Iin 0 a AC 1; L1 a b 38.98n; C1 b 0 0.9228p; Rl b c 200; Cl c 0 3.1831p) and gave 99.998 - j0.0148 ohm at a.
    let f = 1e9;
    let w = 2. * std::f64::consts::PI * f;
    let mut tried = 0;
    for (rs, xs) in [(50., 0.), (10., 25.), (75., -40.)] {
        for (rl, xl) in [(5., 0.), (20., -30.), (50., 60.), (75., 300.), (400., -20.), (50., 0.)] {
            let o = go("lmatch", &[f, rs, xs, rl, xl]);
            if o[0].name == "Parts it needs" {
                continue;
            }
            let (zs, zl) = (C::new(rs, xs), C::new(rl, xl));
            for way in ["First way", "Second way"] {
                let (x, b) = (series_x(&o, way, w), parallel_b(&o, way, w));
                if x.is_none() && b.is_none() {
                    continue;
                }
                let par = |z: C| C::ONE / (C::ONE / z + C::new(0., b.unwrap_or(0.)));
                let (z, want) = if rl >= rs { (C::new(0., x.unwrap_or(0.)) + par(zl), zs.conj()) } else { (C::new(0., x.unwrap_or(0.)) + par(zs), zl.conj()) };
                assert!((z - want).abs() <= 1e-6 * want.abs(), "{way} of {rs}{xs:+}j to {rl}{xl:+}j: {z:?} and not {want:?}");
                tried += 1;
            }
        }
    }
    assert!(tried >= 25, "{tried}");
    // Already matched, with a reactive source and load that are conjugates.
    let o = go("lmatch", &[f, 50., -30., 50., 30.]);
    assert_eq!((o[0].name, o[0].value), ("Parts it needs", 0.));
}

#[test]
fn a_coplanar_line_behaves_as_a_coplanar_line_does() {
    let z = |w: f64, s: f64, h: f64, er: f64| {
        let o = go("cpwg", &[w, s, h, er, 1e9, 90.]);
        let get = |n: &str| o.iter().find(|x| x.name == n).unwrap().value;
        (get("Impedance"), get("Effective dielectric constant"), get("Length for this phase"))
    };
    for er in [1., 2.2, 4.3, 10.] {
        for h in [0.1e-3, 0.2e-3, 0.8e-3, 1.6e-3] {
            for s in [0.1e-3, 0.2e-3, 0.5e-3] {
                let mut last = f64::INFINITY;
                for w in [0.1e-3, 0.2e-3, 0.4e-3, 0.8e-3, 1.6e-3] {
                    let (zi, e, len) = z(w, s, h, er);
                    assert!(zi.is_finite() && zi > 0. && e >= 1. - 1e-9 && e <= er + 1e-9, "{w} {s} {h} {er}: {zi} {e}");
                    // A wider trace is a lower impedance, and a wider gap a higher one.
                    assert!(zi < last, "{w} {s} {h} {er}: {zi} {last}");
                    last = zi;
                    assert!(z(w, s * 1.5, h, er).0 > zi, "{w} {s} {h} {er}");
                    // A quarter of a wavelength on the line: c / f / sqrt(e) / 4.
                    near(len / (299_792_458. / 1e9 / e.sqrt() / 4.), 1., 1e-12);
                }
            }
        }
    }
    // More dielectric, more eps_eff, and the same line in air has 1.
    assert!(z(0.35e-3, 0.2e-3, 0.2e-3, 4.3).1 > z(0.35e-3, 0.2e-3, 0.2e-3, 2.2).1);
    near(z(0.35e-3, 0.2e-3, 0.2e-3, 1.).1, 1., 1e-12);
    // Nothing that cannot be a line is answered with a number.
    for bad in [[0., 0.2e-3, 0.2e-3, 4.3, 1e9, 90.], [0.35e-3, 0., 0.2e-3, 4.3, 1e9, 90.], [0.35e-3, 0.2e-3, 0.2e-3, 0.5, 1e9, 90.], [f64::NAN, 0.2e-3, 0.2e-3, 4.3, 1e9, 90.], [0.35e-3, 0.2e-3, 1e-12, 4.3, 1e9, 90.], [1e300, 1e300, 1e-300, 4.3, 1e9, 90.]] {
        if let Ok(o) = Calc::find("cpwg").unwrap().run(&bad) {
            assert!(o.iter().all(|x| x.value.is_finite()), "{bad:?}: {o:?}");
        }
    }
}

#[test]
fn a_link_with_noise_by_the_free_space_law() {
    // Free space: 6 dB more loss for twice the distance, and 20 dB for ten times. Noise floor of kT at 290 K is
    // -173.976 dBm in 1 Hz (k = 1.380649e-23 J/K).
    let c = 299_792_458.;
    let fspl = |d: f64, f: f64| 20. * (4. * std::f64::consts::PI * d * f / c).log10();
    let run_one = |d: f64| go("budget", &[2.4e9, d, 20., 3., 2., 6., 1e6, 10.]);
    let get = |o: &[Out], n: &str| o.iter().find(|x| x.name == n).unwrap().value;
    let o = run_one(1e3);
    near(get(&o, "Lost on the way"), fspl(1e3, 2.4e9), 1e-9);
    near(get(&o, "Noise in the receiver"), -173.976 + 60. + 6., 2e-3);
    near(get(&o, "Sensitivity"), -173.976 + 60. + 6. + 10., 2e-3);
    near(get(&o, "What arrives"), 20. + 3. - 2. - fspl(1e3, 2.4e9), 1e-9);
    near(get(&run_one(2e3), "Lost on the way") - get(&o, "Lost on the way"), 6.0206, 1e-4);
    near(get(&run_one(1e4), "Lost on the way") - get(&o, "Lost on the way"), 20., 1e-9);
    // The distance with nothing to spare has exactly the loss that was spare.
    let far = get(&o, "Reaches, with nothing to spare");
    near(fspl(far, 2.4e9) - fspl(1e3, 2.4e9), get(&o, "To spare"), 1e-9);
    // A negative loss, noise figure or a nothing is refused.
    for bad in [[2.4e9, 1e3, 20., 0., -1., 6., 1e6, 10.], [2.4e9, 1e3, 20., 0., 0., -1., 1e6, 10.], [2.4e9, 0., 20., 0., 0., 6., 1e6, 10.], [2.4e9, 1e3, 20., 0., 0., 6., 0., 10.], [f64::NAN, 1e3, 20., 0., 0., 6., 1e6, 10.]] {
        assert!(Calc::find("budget").unwrap().run(&bad).is_err(), "{bad:?}");
    }
}

// The command line.

#[test]
fn the_command_gives_the_exit_codes_it_promises() {
    let dir = std::env::temp_dir().join(format!("rf-qa-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let put = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        p.to_string_lossy().into_owned()
    };
    let file = put("a.s2p", &sweep(&[(1000., 13.), (1010., 13.), (1020., 13.), (1030., 13.)]));
    let (pass, fail, open) = (put("pass.txt", "S21 >= 12 dB all"), put("fail.txt", "S21 >= 14 dB all"), put("open.txt", "S21 >= 12 dB 0.9..1.03 GHz"));
    let both = put("both.txt", "S21 >= 14 dB all\nS21 >= 12 dB 0.9..1.03 GHz");
    let nan = put("nan.s2p", "# GHz S DB R 50\n1 nan 0 13 0 -30 0 -30 0\n");
    macro_rules! go {
        ($($a:expr),*) => { voltage::rf::cli([$(AsRef::<str>::as_ref(&$a).to_string()),*].into_iter()) };
    }
    assert_eq!(go!(&file, "--mask", &pass), 0);
    assert_eq!(go!(&file, "--mask", &fail), 3);
    assert_eq!(go!(&file, "--mask", &open), 5);
    assert_eq!(go!(&file, "--mask", &both, "--json"), 3);
    assert_eq!(go!(&nan, "--mask", &pass), 2);
    assert_eq!(go!(&file, "--mask", &dir.join("missing.txt").to_string_lossy()), 2);
    assert_eq!(go!(&file, "--mask", &pass, "--carrier", "100 MHz"), 2);
    assert_eq!(go!(&file, "--mask", &pass, "--against", &put("b.csv", "x")), 2);
    assert_eq!(go!(&file, "--mask", &pass, "--to", &dir.join("x.pdf").to_string_lossy()), 2);
    assert_eq!(voltage::rf::cli(std::iter::empty()), 2);
    // A page that is there already is not written over, and the verdict still counts as not run.
    let page = put("p.html", "handed in");
    assert_eq!(go!(file, "--mask", pass, "--to", page), 2);
    assert_eq!(std::fs::read_to_string(&page).unwrap(), "handed in");
    assert_eq!(go!(file, "--mask", pass, "--to", page, "--force"), 0);
    let _ = std::fs::remove_dir_all(&dir);
    let _: Option<Answer> = None;
}

/// Isolation between two outputs of a splitter, through the command: held, crossed, and a band that the file does not cover.
#[test]
fn isolation_of_a_three_port_through_the_command() {
    let dir = std::env::temp_dir().join(format!("rf-iso-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let put = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        p.to_string_lossy().into_owned()
    };
    // Rows of a 3-port are rows of the matrix. S31 is -30, -28, -27 dB, and S32 is -24, -19, -21 dB: worst 27 and 19 dB of isolation.
    let rows = |f: u32, a: i32, b: i32| format!("{f} -20 0 -4 0 {a} 0\n-4 0 -20 0 {b} 0\n{a} 0 {b} 0 -20 0\n");
    let file = put("split.s3p", &format!("# GHz S DB R 50\n{}{}{}", rows(1, -30, -24), rows(2, -28, -19), rows(3, -27, -21)));
    let end = |mask: &str| {
        let o = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).args(["rf", &file, "--mask", &put("m.txt", mask)]).output().unwrap();
        (o.status.code(), String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let (code, out) = end("isolation S31 >= 25 dB all");
    assert!(code == Some(0) && out.contains("[PASS]") && out.contains("27.00 dB at 3 GHz, 2.00 dB to spare"), "{out}");
    let (code, out) = end("isolation S32 >= 20 dB all");
    assert!(code == Some(3) && out.contains("[FAIL]") && out.contains("19.00 dB at 2 GHz, 1.00 dB beyond the limit"), "{out}");
    let (code, out) = end("isolation S31 >= 25 dB 1..4 GHz");
    assert!(code == Some(5) && out.contains("[not checked]"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same export under two names is 0 dB from itself everywhere, whatever the part does.
#[test]
fn a_file_against_itself_is_not_checked() {
    let a = sweep(&[(1000., 12.), (1010., 12.), (1020., 12.), (1030., 12.)]);
    let b = sweep(&[(1000., 12.1), (1010., 12.1), (1020., 12.1), (1030., 12.1)]);
    let go = |b: &str| run(("a.s2p", a.as_bytes()), Some(("b.s2p", b.as_bytes())), Some(("m", b"S21 within 0.5 dB all\nS21 >= 10 dB all")), None).unwrap();
    let same = go(&a);
    assert_eq!((word(&same.found[0]), word(&same.found[1]), code(&same)), ("Not checked", "PASS", 5));
    assert!(same.found[0].answer.why().contains("compared with itself"));
    let other = go(&b);
    assert_eq!((word(&other.found[0]), word(&other.found[1]), code(&other)), ("PASS", "PASS", 0));
}
