//! voltage/qa-fixes-3: the input of a capture says what the high level of its switch node can be.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use quarter_report::limits::Answer;
use voltage::converter::{converter, Found};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-qa-fixes-3-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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

/// A switch node of 1 us, high at `hi` from 200 to 800 ns, with no diode drop before its rise (a synchronous converter seen
/// with too little dead time to show one), and an input channel at `vin`.
fn capture(hi: f64, vin: f64) -> String {
    let mut s = "Time (s),SW (V),VIN (V)\n".to_string();
    for i in 0..10_000 {
        let n = (i as f64 * 0.5 + 1e-3) % 1000.;
        let y = match n {
            n if n < 200. => 0.,
            n if n < 204. => hi * (n - 200.) / 4.,
            n if n < 800. => hi,
            n if n < 804. => hi - hi / 4. * (n - 800.),
            _ => 0.,
        };
        s += &format!("{:e},{y:.6},{vin:.6}\n", i as f64 * 0.5e-9);
    }
    s
}

fn rating(range: &str, file_line: &str, hi: f64, vin: f64) -> Found {
    let lo = range.split("..").next().unwrap();
    let spec = format!("vin {range} V nominal {lo} V\nvout 3.3 V ±2 %\nrated 4 A\nswitch rating 100 V\n{file_line}\n");
    let c = converter(&Folder::new(&[("converter.txt", &spec), ("s.csv", &capture(hi, vin))]).0).unwrap();
    c.found[c.spec.wants.iter().position(|w| w.text.starts_with("switch rating")).unwrap()].clone()
}

fn reason(f: &Found) -> String {
    match &f.answer {
        Answer::NotChecked(r) => r.to_string(),
        a => panic!("judged: {a:?} {f:?}"),
    }
}

#[test]
fn a_wide_range_without_the_input_of_the_capture_asks_for_it() {
    for hi in [6., 24., 60.] {
        let f = rating("5..60", "file switch s.csv node SW", hi, 24.);
        assert!(reason(&f).contains("Give the input voltage of this capture"), "{f:?}");
    }
}

#[test]
fn the_input_on_the_file_line_judges_a_real_node_and_refuses_a_tenth() {
    let f = rating("5..60", "file switch s.csv node SW probe x10 vin 60 V", 60., 60.);
    assert_eq!(f.answer, Answer::Held, "{f:?}");
    let f = rating("5..60", "file switch s.csv node SW probe x10 vin 60 V", 6., 60.);
    assert!(reason(&f).contains("Probe scale?"), "{f:?}");
    let f = rating("5..60", "file switch s.csv node SW probe x10 vin 6 V", 60., 60.);
    assert!(reason(&f).contains("Probe scale?"), "{f:?}");
}

#[test]
fn the_input_channel_of_the_capture_judges_a_real_node_and_refuses_a_tenth() {
    let f = rating("5..60", "file switch s.csv node SW probe x10 input VIN probe x10", 24., 24.);
    assert_eq!(f.answer, Answer::Held, "{f:?}");
    let f = rating("5..60", "file switch s.csv node SW probe x10 input VIN probe x10", 2.4, 24.);
    assert!(reason(&f).contains("Probe scale?"), "{f:?}");
}
