//! Friction of 24 December: the dead time of a motor bridge. A folder with gate drives only, a named level, each phase of the
//! bridge, and the edge that is short.
//!
//! The made-up gates go from 0 to 10 V and back in 100 ns, in a straight line. By hand: a fall that begins at 300 ns is at
//! 5 V at 350 ns and at 2 V at 380 ns. A rise that begins `gap` ns after that fall began is at 5 V 50 ns and at 2 V 20 ns
//! after its own begin. So from middle to middle it is `gap`, and from 2 V to 2 V it is gap + 20 - 80 = gap - 60.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use quarter_report::limits::Answer;
use voltage::converter::{converter, out, spec, Converter};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn read(spec: &str, files: &[(&str, &str)]) -> Converter {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = Folder(std::env::temp_dir().join(format!("voltage-gates-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))));
    std::fs::create_dir_all(&dir.0).unwrap();
    std::fs::write(dir.0.join("converter.txt"), spec).unwrap();
    files.iter().for_each(|(n, t)| std::fs::write(dir.0.join(n), t).unwrap());
    converter(&dir.0).unwrap()
}

fn ramp(n: f64, at: f64, up: bool) -> f64 {
    let p = ((n - at) / 100.).clamp(0., 1.);
    10. * if up { p } else { 1. - p }
}

/// Ten periods of 2000 ns, one sample each ns. The lower gate begins to fall at 300 ns and the upper one to rise `on` ns
/// later; the upper one begins to fall at 1300 ns and the lower one to rise `off` ns later. While the upper gate is off it
/// goes up to `bump` volts at 1720 ns and back, 20 ns each way.
fn half(on: f64, off: f64, bump: f64) -> String {
    let mut s = "Time (s),HS (V),LS (V)\n".to_string();
    for i in 0..20_000 {
        let t = f64::from(i);
        let n = t % 2000.;
        let ls = if n < 1000. { ramp(n, 300., false) } else { ramp(n, 1300. + off, true) };
        let hs = if n < 1000. { ramp(n, 300. + on, true) } else { ramp(n, 1300., false) + bump * (1. - (n - 1720.).abs() / 20.).max(0.) };
        s += &format!("{:e},{hs:.4},{ls:.4}\n", t * 1e-9);
    }
    s
}

const BRIDGE: &str = "file switch u.csv gate HS LS phase U\nfile switch v.csv gate HS LS phase V\n";

/// Phase U has 260 and 200 ns from begin to begin: 200 and 140 ns at 2 V. Phase V has 260 both ways: 200 ns. Under 170 ns only
/// the upper gate of U off to the lower one on is short. From middle to middle U has 200 ns, and nothing is short.
#[test]
fn a_bridge_is_judged_at_a_named_level_and_the_short_edge_has_a_name() {
    let (u, v) = (half(260., 200., 0.), half(260., 260., 0.));
    let files = [("u.csv", u.as_str()), ("v.csv", v.as_str())];
    let c = read(&format!("dead time >= 170 ns at 2.0 V\n{BRIDGE}"), &files);
    assert_eq!(c.found.len(), 2, "one answer for each phase");
    assert_eq!((&c.found[0].answer, &c.found[1].answer), (&Answer::Crossed, &Answer::Held), "{:?}", c.found);
    assert!(c.found[0].value.is_some_and(|x| (x - 140e-9).abs() < 1.5e-9), "{:?}", c.found[0]);
    assert!(c.found[1].value.is_some_and(|x| (x - 200e-9).abs() < 1.5e-9), "{:?}", c.found[1]);
    assert!(c.found[0].found.contains("HS off to LS on at ") && c.found[0].found.contains("LS off to HS on is at least 200 ns"), "{:?}", c.found[0]);
    let words = out::words(&c);
    let fail: Vec<&str> = words.lines().filter(|l| l.starts_with("[FAIL]")).collect();
    assert!(fail.len() == 1 && fail[0].contains("Dead time of phase U at 2"), "{words}");
    assert!(words.contains("Gate drives of the phases U, V. 2 of 2 captures read."), "{words}");
    assert_eq!(out::json(&c)["exit_code"], 3);
    // The same files at the middle of the swing.
    let c = read(&format!("dead time >= 170 ns\n{BRIDGE}"), &files);
    assert!(c.found.iter().all(|f| f.answer == Answer::Held), "{:?}", c.found);
    assert!(c.found[0].value.is_some_and(|x| (x - 200e-9).abs() < 1.5e-9), "{:?}", c.found[0]);
}

/// The upper gate is pushed up while the lower one is on. To 4 V: it is over 2 V from 1710 to 1730 ns, and both are on for
/// 20 ns. To 2 V: it comes to the level and nobody can say whether it was on.
#[test]
fn a_gate_that_is_pushed_up_to_the_level_never_passes() {
    let run = |bump: f64| read("dead time >= 170 ns at 2.0 V\nfile switch u.csv gate HS LS\n", &[("u.csv", &half(260., 260., bump))]).found.remove(0);
    assert_eq!(run(0.).answer, Answer::Held);
    let on = run(4.);
    assert_eq!(on.answer, Answer::Crossed, "{on:?}");
    assert!(on.value.is_some_and(|x| (x + 20e-9).abs() < 1.5e-9) && on.found.contains("the gates overlap by"), "{on:?}");
    let near = run(2.);
    assert!(matches!(&near.answer, Answer::NotChecked(w) if w.contains("does not clearly go through")), "{near:?}");
}

#[test]
fn a_level_outside_the_swing_and_a_copy_of_a_phase_are_not_checked() {
    let u = half(260., 260., 0.);
    let c = read("dead time >= 170 ns at 12 V\nfile switch u.csv gate HS LS\n", &[("u.csv", &u)]);
    assert!(matches!(&c.found[0].answer, Answer::NotChecked(w) if w.contains("is not clearly between")), "{:?}", c.found);
    // The capture of phase U saved again as phase V says nothing of phase V.
    let c = read(&format!("dead time >= 170 ns at 2.0 V\n{BRIDGE}"), &[("u.csv", &u), ("v.csv", &u)]);
    assert_eq!(c.found[0].answer, Answer::Held, "{:?}", c.found);
    assert!(matches!(&c.found[1].answer, Answer::NotChecked(w) if w.contains("copy of u.csv")), "{:?}", c.found);
    assert_eq!(out::json(&c)["exit_code"], 5);
    // So does the same capture with other line ends: a different file with the same samples.
    let c = read(&format!("dead time >= 170 ns at 2.0 V\n{BRIDGE}"), &[("u.csv", &u), ("v.csv", &u.replace('\n', "\r\n"))]);
    assert!(matches!(&c.found[1].answer, Answer::NotChecked(w) if w.contains("copy of u.csv")), "{:?}", c.found);
}

/// The first 1200 ns have the lower gate off (2 V at 380 ns) and the upper one on (2 V at 580 ns), 200 ns apart, and not the way
/// back. That edge may be short, so a limit for both of them does not pass. One edge that is too short fails.
#[test]
fn a_capture_of_one_edge_does_not_pass_for_both() {
    let one: String = half(260., 0., 0.).lines().take(1201).map(|l| format!("{l}\n")).collect();
    let run = |limit: &str| read(&format!("dead time >= {limit} at 2.0 V\nfile switch u.csv gate HS LS\n"), &[("u.csv", &one)]).found.remove(0);
    let f = run("170 ns");
    assert!(matches!(&f.answer, Answer::NotChecked(w) if w.contains("no whole edge of HS off to LS on")), "{f:?}");
    assert!(f.value.is_some_and(|x| (x - 200e-9).abs() < 1.5e-9), "{f:?}");
    assert_eq!(run("230 ns").answer, Answer::Crossed);
}

/// The first period of `first` from `from` ns on, and the nine others of `rest`.
fn begin(first: &str, rest: &str, from: usize) -> String {
    first.lines().take(1).chain(first.lines().skip(1 + from).take(2000 - from)).chain(rest.lines().skip(2001)).map(|l| format!("{l}\n")).collect()
}

/// Every whole edge has 260 ns from middle to middle. The first one is cut: the upper gate is at 5 V at 150 ns and the lower one
/// at 350 ns, so from 250 ns on both are on for 100 ns. Or the capture begins at 350 ns with the lower gate at 5 V, and the upper
/// one is there 40 ns later: too short, and the file does not show where the lower one began.
#[test]
fn a_capture_that_begins_with_both_gates_on_or_in_an_edge_never_passes() {
    let good = half(260., 260., 0.);
    let run = |text: &str| read("dead time >= 170 ns\nfile switch u.csv gate HS LS\n", &[("u.csv", text)]).found.remove(0);
    let on = run(&begin(&half(-200., 260., 0.), &good, 250));
    assert_eq!(on.answer, Answer::Crossed, "{on:?}");
    assert!(on.value.is_some_and(|x| (x + 100e-9).abs() < 1.5e-9) && on.found.contains("the gates overlap by"), "{on:?}");
    let edge = run(&begin(&half(40., 260., 0.), &good, 350));
    assert!(matches!(&edge.answer, Answer::NotChecked(w) if w.contains("begins in the middle of an edge of the gate LS")), "{edge:?}");
    // One that begins between two edges is a good one.
    assert_eq!(run(&begin(&good, &good, 250)).answer, Answer::Held);
    assert_eq!(run(&begin(&good, &good, 450)).answer, Answer::Held);
}

/// What a line leaves out is said with what to write.
#[test]
fn the_lines_of_a_bridge_say_what_is_missing() {
    for (lines, why) in [
        ("file switch u.csv gate HS LS\nfile switch v.csv gate HS LS\n", "name the phase on each line"),
        ("file switch u.csv gate HS LS phase U\nfile switch v.csv gate HS LS phase u\n", "phase u is written twice"),
        ("file switch u.csv gate HS LS phase U\nfile switch u.csv gate HS LS phase V\n", "the same channels of the same file"),
        // The two gates turned round, and one gate of two phases: the numbers of phase U would pass for phase V.
        ("file switch u.csv gate HS LS phase U\nfile switch u.csv gate LS HS phase V\n", "the same channels of the same file"),
        ("file switch u.csv gate CH1 CH2 phase U\nfile switch U.csv gate CH3 ch2 phase V\n", "or one of them"),
        ("file switch u.csv node gate HS LS\n", "node takes one channel"),
        ("file switch u.csv node SW\n", "holds only gate drives needs none of these lines"),
    ] {
        let e = spec::parse(&format!("dead time >= 200 ns at 2.0 V\n{lines}")).unwrap_err();
        assert!(e.contains(why), "{lines}: {e}");
    }
    // Anything else that is asked still needs the input, the output and the load.
    assert!(spec::parse("dead time >= 200 ns\nswitch rating 30 V\nfile switch u.csv gate HS LS\n").unwrap_err().contains("no vin line"));
    // Two phases in one file, each with its own channels.
    assert_eq!(spec::parse("dead time >= 200 ns\nfile switch all.csv gate CH1 CH2 phase U\nfile switch all.csv gate CH3 CH4 phase V\n").unwrap().wants.len(), 2);
}
