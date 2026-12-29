//! Independent re-check of the two interim rules (gate dead time, stated probe).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use quarter_report::limits::Answer;
use voltage::converter::{converter, out, Found};

struct Folder(PathBuf);
impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-rcv-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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

fn ramp(n: f64, at: f64, up: bool, swing: f64) -> f64 {
    let p = ((n - at) / 4.).clamp(0., 1.);
    swing * if up { p } else { 1. - p }
}

/// Buck, period 2000 ns, 1 ns samples. `periods` periods. HS swing `hv`, LS swing `lv`. `on` = dead time before HS rise,
/// `off` = before LS rise. `last_on` overrides `on` for the last period only.
fn buck(periods: usize, hv: f64, lv: f64, on: f64, off: f64, last_on: Option<f64>) -> String {
    let mut s = "Time (s),SW (V),HS (V),LS (V),VIN (V)\n".to_string();
    for i in 0..periods * 2000 {
        let t = f64::from(i as u32);
        let n = t % 2000.;
        let on = if i / 2000 == periods - 1 { last_on.unwrap_or(on) } else { on };
        let ls = if n < 1000. { ramp(n, 300., false, lv) } else { ramp(n, 1300. + off, true, lv) };
        let hs = if n < 1000. { ramp(n, 300. + on, true, hv) } else { ramp(n, 1300., false, hv) };
        let low = if ls > lv / 2. { -0.02 } else { -0.7 };
        let noise = (((t * 12.9898).sin() * 43758.5453).fract() - 0.5) * 0.01;
        let sw = low + (12. - low) * hs / hv + noise;
        s += &format!("{:e},{sw:.4},{hs:.4},{ls:.4},12\n", t * 1e-9);
    }
    s
}

const HEAD: &str = "vin 10..14 V nominal 12 V\nvout 3.3 V ±2 %\nrated 4 A\n";

fn conv(spec: &str, csv: &str) -> voltage::converter::Converter {
    converter(&Folder::new(&[("converter.txt", spec), ("s.csv", csv)]).0).unwrap()
}
fn judge(spec: &str, csv: &str, what: &str) -> Found {
    let c = conv(spec, csv);
    c.found[c.spec.wants.iter().position(|x| x.text.starts_with(what)).unwrap()].clone()
}
fn dead(limit: &str, file: &str) -> String {
    format!("{HEAD}dead time {limit}\nfile switch s.csv {file}\n")
}

/// Gates named the other way round must give the same verdict.
#[test]
fn swapped_gates_give_the_same_verdict() {
    for (on, off, want) in [(20., 30., Answer::Held), (-8., 30., Answer::Crossed), (30., -8., Answer::Crossed), (5., 30., Answer::Crossed)] {
        let csv = buck(10, 10., 10., on, off, None);
        let a = judge(&dead("10..60 ns", "node SW gate HS LS"), &csv, "dead time");
        let b = judge(&dead("10..60 ns", "node SW gate LS HS"), &csv, "dead time");
        assert_eq!(a.answer, want, "{on} {off}: {a:?}");
        assert_eq!(b.answer, want, "swapped {on} {off}: {b:?}");
    }
}

/// A 3.3 V lower gate beside a 12 V upper gate: each is judged at the middle of its own swing.
#[test]
fn gates_of_different_swing_are_judged_alike() {
    for (hv, lv) in [(12., 3.3), (3.3, 12.), (5., 12.)] {
        for (on, off, want) in [(20., 30., Answer::Held), (-8., 30., Answer::Crossed), (30., -8., Answer::Crossed)] {
            let f = judge(&dead("10..60 ns", "node SW gate HS LS"), &buck(10, hv, lv, on, off, None), "dead time");
            assert_eq!(f.answer, want, "hs {hv} ls {lv} on {on} off {off}: {f:?}");
        }
    }
}

/// An overlap in the last whole period only: it must not vanish into Held.
#[test]
fn an_overlap_in_one_period_is_not_held() {
    let f = judge(&dead("10..60 ns", "node SW gate HS LS"), &buck(10, 10., 10., 20., 30., Some(-8.)), "dead time");
    assert_eq!(f.answer, Answer::Crossed, "{f:?}");
}

/// A capture that stops while the two gates are still on together (the lower gate never falls inside it).
#[test]
fn a_capture_cut_inside_an_overlap_is_not_held() {
    // Last period: HS rises at 300 ns while LS is still high (falls at 300 + 40 ns); the capture is cut at 320 ns of it.
    let full = buck(10, 10., 10., 20., 30., Some(-40.));
    let cut: String = full.lines().take(1 + 9 * 2000 + 320).map(|l| format!("{l}\n")).collect();
    let f = judge(&dead("10..60 ns", "node SW gate HS LS"), &cut, "dead time");
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}

/// The node-alone estimate never reads as a verdict: text, JSON, exit code.
#[test]
fn the_estimate_is_no_verdict_anywhere() {
    for on in [20., 5., 90.] {
        let c = conv(&dead("10..60 ns", "node SW"), &buck(10, 10., 10., on, on, None));
        let w = out::words(&c);
        let line = w.lines().find(|l| l.contains("Dead time")).unwrap();
        assert!(line.starts_with("[not checked]"), "{line}");
        assert!(!line.contains("PASS") && !line.contains("FAIL") && !line.contains("Margin"), "{line}");
        let j = out::json(&c);
        let chk = j["checks"].as_array().unwrap().iter().find(|k| k["what"].as_str().unwrap().contains("Dead time")).unwrap();
        assert_eq!(chk["verdict"], "Not checked", "{chk}");
        assert!(chk["margin"].is_null(), "{chk}");
        assert_eq!(j["exit_code"], 5, "{j}");
    }
}

/// Estimate with a limit of one side only, and a limit sim: still no verdict.
#[test]
fn the_estimate_with_one_sided_limits_is_no_verdict() {
    for limit in ["<= 60 ns", ">= 10 ns", "<= 1 ns", ">= 900 ns"] {
        let f = judge(&dead(limit, "node SW"), &buck(10, 10., 10., 20., 30., None), "dead time");
        assert!(matches!(f.answer, Answer::NotChecked(_)), "{limit}: {f:?}");
    }
}

/// Gate channels on the line, but the capture has them in the node file under other names, one given twice with
/// different case: refused at parse.
#[test]
fn gate_names_equal_up_to_case_are_refused() {
    assert!(voltage::converter::spec::parse(&format!("{HEAD}file switch s.csv node SW gate HS hs\n")).is_err());
}

/// A stated probe on a node whose reading is a tenth of the topology's is still not judged.
#[test]
fn a_stated_probe_does_not_hide_a_tenth_read() {
    let tenth: String = {
        let mut s = "Time (s),SW (V),VIN (V)\n".to_string();
        for i in 0..4000 {
            let t = f64::from(i);
            let sw = if (t % 400.) < 200. { 1.2 } else { -0.07 };
            s += &format!("{:e},{sw},1.2\n", t * 1e-9);
        }
        s
    };
    for file in ["node SW probe x10", "node SW probe x10 input VIN probe x10", "node SW probe x10 vin 12 V"] {
        let f = judge(&format!("{HEAD}switch rating 30 V\nfile switch s.csv {file}\n"), &tenth, "switch rating");
        assert!(!matches!(f.answer, Answer::Held), "{file}: {f:?}");
    }
}
