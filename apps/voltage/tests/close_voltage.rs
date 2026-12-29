//! The two interim rules of 21 December, until a final rule is chosen: a switch rating is judged only with the probe setting of each
//! channel stated, and a dead time limit only from the two gate drives (from the node alone it is an estimate).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use quarter_report::limits::Answer;
use voltage::converter::{converter, spec, Found};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-close-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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

fn judge(spec: &str, csv: &str, what: &str) -> Found {
    let c = converter(&Folder::new(&[("converter.txt", spec), ("s.csv", csv)]).0).unwrap();
    c.found[c.spec.wants.iter().position(|x| x.text.starts_with(what)).unwrap()].clone()
}

/// A gate edge of 4 ns between 0 and 10 V that begins at `at` ns, up or down.
fn ramp(n: f64, at: f64, up: bool) -> f64 {
    let p = ((n - at) / 4.).clamp(0., 1.);
    10. * if up { p } else { 1. - p }
}

/// A synchronous buck 12 V in, period 2000 ns, 1 ns samples, ten periods. The lower gate falls at 300 ns and the upper one
/// rises `on` ns later (a dead time of `on`, below zero an overlap); the upper one falls at 1300 ns and the lower one rises
/// `off` ns later. Gates are measured gate to source, 0 to 10 V.
fn buck(on: f64, off: f64) -> String {
    let mut s = "Time (s),SW (V),HS (V),LS (V),VIN (V)\n".to_string();
    for i in 0..20_000 {
        let t = f64::from(i);
        let n = t % 2000.;
        let ls = if n < 1000. { ramp(n, 300., false) } else { ramp(n, 1300. + off, true) };
        let hs = if n < 1000. { ramp(n, 300. + on, true) } else { ramp(n, 1300., false) };
        // The node: at 0 V with the lower switch on, a diode below it with both off, 12 V with the upper one on.
        // The node follows the upper gate up and down over its 4 ns, so the edge has samples on it.
        let low = if ls > 5. { -0.02 } else { -0.7 };
        // A few millivolts of noise, as a scope has, so its steps can be told.
        let noise = (((t * 12.9898).sin() * 43758.5453).fract() - 0.5) * 0.01;
        let sw = low + (12. - low) * hs / 10. + noise;
        s += &format!("{:e},{sw:.4},{hs:.4},{ls:.4},12\n", t * 1e-9);
    }
    s
}

const HEAD: &str = "vin 10..14 V nominal 12 V\nvout 3.3 V ±2 %\nrated 4 A\n";

fn dead(limit: &str, file: &str) -> String {
    format!("{HEAD}dead time {limit}\nfile switch s.csv {file}\n")
}

fn near(f: &Found, want: f64) {
    assert!(f.value.is_some_and(|v| (v - want).abs() < 1.5e-9), "{f:?} is not {want}");
}

#[test]
fn gates_judge_a_dead_time() {
    let f = judge(&dead("10..60 ns", "node SW gate HS LS"), &buck(20., 30.), "dead time");
    assert_eq!(f.answer, Answer::Held, "{f:?}");
    assert!(f.found.contains("edges"), "{f:?}");
    // The worse end for a range of 10..60 is the one nearer its limit: the 20 ns one.
    near(&f, 20e-9);
}

#[test]
fn gates_fail_a_short_dead_time_on_either_edge() {
    for (on, off) in [(5., 30.), (30., 5.)] {
        let f = judge(&dead("10..60 ns", "node SW gate HS LS"), &buck(on, off), "dead time");
        assert_eq!(f.answer, Answer::Crossed, "on {on} off {off}: {f:?}");
        near(&f, 5e-9);
    }
    // Too long fails the upper limit.
    let f = judge(&dead("10..60 ns", "node SW gate HS LS"), &buck(20., 90.), "dead time");
    assert_eq!(f.answer, Answer::Crossed, "{f:?}");
    near(&f, 90e-9);
}

/// Both switches on at once fails, also against a limit that only says how long a dead time may be.
#[test]
fn gates_that_overlap_fail_every_dead_time_limit() {
    for limit in ["10..60 ns", "<= 60 ns", ">= 10 ns"] {
        let f = judge(&dead(limit, "node SW gate HS LS"), &buck(-8., 30.), "dead time");
        assert_eq!(f.answer, Answer::Crossed, "{limit}: {f:?}");
        assert!(f.found.contains("overlap"), "{f:?}");
        near(&f, -8e-9);
    }
}

/// From the node alone: an estimate, shown, and Not checked with what to add.
#[test]
fn the_node_alone_gives_an_estimate_and_no_verdict() {
    for (on, off) in [(20., 30.), (5., 30.)] {
        let f = judge(&dead("10..60 ns", "node SW"), &buck(on, off), "dead time");
        match &f.answer {
            Answer::NotChecked(why) => assert!(why.contains("add the gate channels") && why.contains("Estimate"), "{why}"),
            a => panic!("{a:?}: {f:?}"),
        }
        assert!(f.value.is_some() && f.found.contains("estimate"), "{f:?}");
    }
}

#[test]
fn a_gate_that_is_not_in_the_file_is_not_checked() {
    let f = judge(&dead("10..60 ns", "node SW gate HS GL"), &buck(20., 30.), "dead time");
    assert!(matches!(&f.answer, Answer::NotChecked(w) if w.contains("GL")), "{f:?}");
}

#[test]
fn the_file_switch_line_reads_probe_and_gate() {
    let s = spec::parse(&format!("{HEAD}switch rating 30 V\nfile switch s.csv node SW probe x10 input VIN probe 10:1 gate HS LS\n")).unwrap();
    let f = s.file(spec::Kind::Switch).unwrap();
    assert_eq!(f.channel.as_ref().unwrap().probe, Some(10.));
    assert_eq!(f.input.as_ref().unwrap().probe, Some(10.));
    let (h, l) = f.gates.as_ref().unwrap();
    assert_eq!((h.name.as_str(), l.name.as_str()), ("HS", "LS"));
    for bad in ["node SW probe", "node SW probe ten", "node SW probe x0", "node SW gate HS", "node SW gate HS HS", "node SW gate A B gate C D"] {
        assert!(spec::parse(&format!("{HEAD}file switch s.csv {bad}\n")).is_err(), "{bad}");
    }
    assert!(spec::parse(&format!("{HEAD}file start s.csv output VOUT probe x10\n")).is_err());
}

/// A switch node of 12 V against a rating of 30 V: judged only when each channel on the line states its probe.
#[test]
fn a_switch_rating_needs_the_probe_of_each_channel() {
    let csv = buck(20., 30.);
    let rating = |file: &str| judge(&format!("{HEAD}switch rating 30 V\nfile switch s.csv {file}\n"), &csv, "switch rating");
    for file in ["node SW", "node SW input VIN", "node SW probe x10 input VIN", "node SW input VIN probe x10"] {
        match rating(file).answer {
            Answer::NotChecked(why) => assert!(why.contains("state the probe setting of each channel"), "{file}: {why}"),
            a => panic!("{file}: {a:?}"),
        }
    }
    for file in ["node SW probe x10", "node SW probe x1 vin 12 V", "node SW probe x10 input VIN probe x10"] {
        assert_eq!(rating(file).answer, Answer::Held, "{file}");
    }
    // A stated probe does not make a reading a tenth of the topology's believable.
    let f = judge(&format!("{HEAD}switch rating 3 V\nfile switch s.csv node SW probe x10 vin 120 V\n"), &csv, "switch rating");
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}

/// The same gates from 500 ns on, when the upper one is on, with four samples of 25 V on it first, as a scope had them from before
/// its trigger. The gate switches at every level, but nobody knows whether those samples were real, so nothing passes. What the
/// rest shows as too short still fails.
#[test]
fn gates_with_samples_that_belong_to_nothing_do_not_pass() {
    let cut = |on: f64, junk: bool| {
        let text = buck(on, 30.);
        let (head, rest) = text.split_once('\n').unwrap();
        rest.lines().skip(500).enumerate().fold(format!("{head}\n"), |s, (i, l)| {
            let c: Vec<&str> = l.split(',').collect();
            // A few steps of 20 mV of noise, as a converter has.
            let hs = if junk && i < 4 { "25".to_string() } else { format!("{:.2}", c[2].parse::<f64>().unwrap() + 0.02 * (i * 7 % 5) as f64) };
            s + &[c[0], c[1], &hs, c[3], c[4]].join(",") + "\n"
        })
    };
    for limit in ["10..60 ns", "10..60 ns at 2.0 V"] {
        let ask = dead(limit, "node SW gate HS LS");
        assert_eq!(judge(&ask, &cut(20., false), "dead time").answer, Answer::Held, "{limit}");
        let f = judge(&ask, &cut(20., true), "dead time");
        assert!(matches!(&f.answer, Answer::NotChecked(w) if w.contains("The first 4 samples of HS are far from the rest")), "{limit}: {f:?}");
        assert_eq!(judge(&ask, &cut(5., true), "dead time").answer, Answer::Crossed, "{limit}");
    }
}
