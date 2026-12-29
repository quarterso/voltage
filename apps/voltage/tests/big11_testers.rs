//! What testers found with files of their own scopes and simulators. The captures are made up here.

use voltage::bench::{bench, keep_company, keep_lines, limits, read, read_company, read_lines, save_setup, typing, Answer, Ask, Bench, Setup, SETUP};

/// A folder of its own with these files in it.
fn folder(tag: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("voltage-big11-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    files.iter().for_each(|(n, t)| std::fs::write(dir.join(n), t).unwrap());
    dir
}

fn held(tag: &str, files: &[(&str, &str)], text: &str) -> Bench {
    let dir = folder(tag, files);
    let b = bench(&dir, limits(text).unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    b
}

/// One sample each microsecond, in steps of `step` volts.
fn curve(head: &str, n: usize, step: f64, y: impl Fn(f64) -> f64) -> String {
    (0..n).fold(format!("{head}\n"), |a, i| a + &format!("{:e},{:.3}\n", i as f64 * 1e-6, (y(i as f64) / step).round() * step))
}

/// 5 V is switched on at 600 us and rings with a period of 40 us: its peak is 7.68 V, 2.68 V over. The steepest fall comes after the
/// peak, at 6.6 V, so 1.6 V was read and a limit of 2 V passed.
#[test]
fn a_power_up_that_rings_is_no_load_step() {
    let ring = |t: f64| if t < 600. { 0. } else { 5. * (1. - (-0.03206 * (t - 600.)).exp() * (0.15708 * (t - 600.)).cos()) };
    let c = curve("Time (s),CH1 (V)", 1200, 0.04, ring);
    let b = held("ring", &[("a.csv", &c)], "CH1 overshoot <= 2 V\nCH1 recover <= 400 us within 5 %\nCH1 max <= 6.5 V");
    for v in b.verdicts.iter().filter(|v| v.limit > 0) {
        assert!(matches!(&v.answer, Answer::NotChecked(w) if w.contains("rises before its largest drop") && w.contains("CH1 max <=")), "{v:?}");
    }
    assert_eq!(b.verdicts.iter().filter(|v| v.limit > 0).count(), 2);
    assert_eq!(b.verdicts[0].answer, Answer::Crossed, "the peak is found by max");
}

/// A load step without a current channel is judged as before: from 3.3 V down to 3.1 V, and back in some 40 us.
#[test]
fn a_load_step_without_a_current_is_still_judged() {
    let c = curve("Time (s),CH1 (V)", 1200, 0.004, |t| if t < 600. { 3.3 } else { 3.3 - 0.2 * (-(t - 600.) / 40.).exp() });
    let b = held("step", &[("a.csv", &c)], "CH1 overshoot <= 80 mV\nCH1 dip <= 300 mV\nCH1 recover <= 400 us");
    assert!(b.verdicts.len() == 3 && b.verdicts.iter().all(|v| v.answer == Answer::Held), "{:?}", b.verdicts);
}

/// A power-up without an overshoot, a long flat stretch, and then a load step: that drop has nothing of the power-up in it, and was Not
/// checked. A rail that stood too high for as long before it came down is still none, and so is a slow ring, which hardly rises within
/// a tenth of the capture before its drop.
#[test]
fn a_load_step_long_after_a_power_up_is_judged() {
    let limits = "3V3 overshoot <= 80 mV\n3V3 recover <= 400 us\n3V3 dip <= 300 mV";
    let up = |t: f64| if t < 100. { 0. } else { 3.3 * (1. - (-(t - 100.) / 50.).exp()) };
    let step = curve("Time (s),3V3 (V)", 3000, 0.004, |t| if t < 1500. { up(t) } else { 3.3 - 0.2 * (-(t - 1500.) / 40.).exp() });
    let b = held("settled", &[("a.csv", &step)], limits);
    assert!(b.verdicts.len() == 3 && b.verdicts.iter().all(|v| v.answer == Answer::Held), "{:?}", b.verdicts);
    let high = curve("Time (s),3V3 (V)", 3000, 0.004, |t| if t < 100. { 0. } else if t < 800. { 3.6 } else { 3.3 - 0.4 * (-(t - 800.) / 40.).exp() });
    let b = held("high", &[("a.csv", &high)], "3V3 overshoot <= 450 mV");
    assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("rises before its largest drop")), "{:?}", b.verdicts);
    // Damped to 0.525, with a period of 30 samples: 476 mV over, and the steepest fall begins 3 samples later, at 376 mV.
    let slow = curve("Time (s),3V3 (V)", 60, 0.004, |t| if t < 2. { 0. } else { let a = 0.20944 * (t - 2.); 3.3 * (1. - (-0.61685 * a).exp() * (a.cos() + 0.61685 * a.sin())) });
    let b = held("slow", &[("a.csv", &slow)], "3V3 overshoot <= 420 mV");
    assert!(b.verdicts.len() == 1 && b.verdicts[0].answer != Answer::Held, "{:?}", b.verdicts);
}

/// The signs in the brackets were dropped, so a limit of +12 V was held against -12 V and passed.
#[test]
fn a_sign_inside_the_brackets_belongs_to_the_name() {
    for (has, asked) in [("V(-12V)", "V(+12V)"), ("V(-12V)", "V(12V)"), ("V(out-)", "V(out+)"), ("V(out-)", "V(out)")] {
        let c = curve(&format!("Time (s),{has} (V)"), 100, 0.01, |t| -12. + 0.01 * (t % 7.));
        let b = held("sign", &[("a.csv", &c)], &format!("{asked} max <= 12.6 V"));
        assert!(b.verdicts.len() == 1 && matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains(&format!("no {asked}"))), "{asked}: {:?}", b.verdicts);
    }
    for (has, asked) in [("V(-12V)", "V(-12V)"), ("V(+12V)", "V(12V)"), ("V(-12V)", "V(*)"), ("V(out+)", "V(out+)"), ("V(-12V)", "V(*12V)")] {
        let c = curve(&format!("Time (s),{has} (V)"), 100, 0.01, |t| -12. + 0.01 * (t % 7.));
        let b = held("same", &[("a.csv", &c)], &format!("{asked} max <= 12.6 V"));
        assert!(b.verdicts.len() == 1 && b.verdicts[0].answer == Answer::Held, "{asked}: {:?}", b.verdicts);
    }
}

/// The first limit was read as a part of the channel name, and the answer spoke of file names.
#[test]
fn two_limits_on_one_line_are_refused_with_their_line() {
    for line in ["CH1 min >= 3.135 V, CH1 max <= 3.465 V", "CH1 min >= 3.135 V and CH1 max <= 3.465 V", "CH1 min ≥ 3 V; max <= 3.4 V", "CH1 min >= 3 V, CH1 max <= 3.4 V from 1 ms to 2 ms"] {
        let e = limits(&format!("CH1 max <= 4 V\n\n{line}")).unwrap_err();
        assert_eq!(e, format!("line 3, \"{line}\": write one limit on each line"));
    }
    // A sign alone may stand in the name of a channel.
    assert_eq!(limits("A>B max <= 3.6 V").unwrap().limits.all[0].of, "A>B");
}

/// `CH1: max <= 3.6 V` was refused without a word on the colon, and took the PASS of every other line.
#[test]
fn a_colon_behind_a_channel_is_named_and_leaves_the_others() {
    let e = limits("CH1: max <= 3.6 V").unwrap_err();
    assert!(e.ends_with("For the channel CH1 leave the colon out: CH1 max <= 3.6 V"), "{e}");
    // Behind a file name it is the channel that is missing.
    for line in ["a.csv: max <= 3.6 V", "a*: max <= 3.6 V"] {
        assert!(limits(line).unwrap_err().contains("write a channel"), "{line}");
    }
    assert_eq!(limits("a.csv: CH1 max <= 3.6 V").unwrap().limits.all[0].file.as_deref(), Some("a.csv"));
    let c = curve("Time (s),CH1 (V)", 500, 0.01, |t| if t % 100. < 50. { 0. } else { 3.3 });
    let dir = folder("colon", &[("a.csv", &c)]);
    let mut b = read(&dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    for (line, doubtful) in [("CH1: max <= 3.6 V", None), ("bw: max <= 20 MHz", Some(2))] {
        let so_far = typing::hold(&mut b, &format!("CH1 max <= 4 V\n{line}"), &mut Some(Ask::default())).unwrap();
        assert_eq!((so_far.doubtful, so_far.unread[0].0, b.verdicts[0].answer == Answer::Held), (doubtful, 2, doubtful.is_none()), "{line}");
    }
}

/// A scope that writes one file for each channel cannot capture both into one.
#[test]
fn two_channels_in_two_files_say_how_to_join_them() {
    let up = |t: f64| if t < 200. { 0. } else { 3.3 };
    let (one, two) = (curve("Time (s),CH1 (V)", 500, 0.01, up), curve("Time (s),CH2 (V)", 500, 0.01, up));
    let b = held("join", &[("F0000CH1.csv", &one), ("F0000CH2.csv", &two)], "*CH2.csv: CH2 after CH1 <= 5 ms");
    assert!(b.verdicts[0].answer.why().contains("one file for each channel") && b.verdicts[0].answer.why().contains("Time (s), CH1 (V), CH2 (V)"), "{:?}", b.verdicts);
}

/// The screenshot that a scope saves beside its .csv.
#[test]
fn a_picture_beside_its_table_says_what_to_do_with_it() {
    let c = curve("Time (s),CH1 (V)", 500, 0.01, |t| if t % 100. < 50. { 0. } else { 3.3 });
    let b = held("picture", &[("F0000CH1.csv", &c), ("F0000TEK.BMP", "BM")], "CH1 max <= 3.6 V");
    let why = b.files.iter().find_map(|f| f.refused.clone()).unwrap();
    assert!(why.contains("a picture of a trace is not data") && why.contains("move the picture out of this folder"), "{why}");
    assert_ne!(b.exit(), 0);
}

/// LTspice takes short steps on an edge and long ones after it. That is still Not checked, and now it says where to go.
#[test]
fn a_hole_in_uneven_steps_names_the_way_for_a_simulator() {
    let table = |steps: &[f64]| {
        let mut t = 0.;
        (0..100).fold("Time (s),CH1 (V)\n".to_string(), |a, i| {
            t += steps[i % steps.len()];
            a + &format!("{t:e},{}\n", if i < 50 { 0. } else { 3.3 })
        })
    };
    let why = |steps: &[f64]| held("uneven", &[("a.csv", &table(steps))], "CH1 max <= 5 V").verdicts[0].answer.clone();
    assert!(matches!(why(&[2e-6, 2e-6, 2e-6, 1e-4, 5e-4]), Answer::NotChecked(w) if w.contains("There is no sample from") && w.contains("voltage check DRAWING.asc")));
    // One hole in a file with an even clock is lost samples.
    let even = table(&[1e-5]).lines().enumerate().filter(|(i, _)| !(40..60).contains(i)).map(|(_, l)| format!("{l}\n")).collect::<String>();
    let b = held("lost", &[("a.csv", &even)], "CH1 max <= 5 V");
    assert!(matches!(&b.verdicts[0].answer, Answer::NotChecked(w) if w.contains("There is no sample from") && !w.contains("DRAWING")), "{:?}", b.verdicts);
}

/// The company name was not kept, and the next report had none.
#[test]
fn the_company_is_kept_beside_the_three_lines() {
    let dir = folder("company", &[]);
    let file = dir.join(SETUP);
    let text = || std::fs::read_to_string(&file).unwrap();
    keep_company(&dir, "", "").unwrap();
    assert!(!file.exists() && read_company(&dir).is_empty(), "nothing to keep");
    keep_company(&dir, " Ada Ltd ", "").unwrap();
    assert_eq!((text().as_str(), read_company(&dir).as_str()), ("Company: Ada Ltd\n", "Ada Ltd"));
    // The other lines come and stay, with their line ends.
    save_setup(&dir, &Setup { operator: "A. Tester".into(), ..Setup::default() }).unwrap();
    assert_eq!(text(), "Company: Ada Ltd\nOperator: A. Tester\n");
    std::fs::write(&file, "# Company: none\r\nUnit: SN-1\r\ncompany: Ada Ltd").unwrap();
    keep_company(&dir, "Bob Ltd", "Ada Ltd").unwrap();
    assert_eq!(text(), "# Company: none\r\nUnit: SN-1\r\nCompany: Bob Ltd\r\n");
    // What another program wrote since is not written over.
    assert!(keep_company(&dir, "Cy Ltd", "Ada Ltd").unwrap_err().contains("Bob Ltd"));
    assert_eq!(read_company(&dir), "Bob Ltd");
    // It counts as the three lines do: nothing is written, and what the file says comes back.
    let boxes = |operator: &str, company: &str| (Setup { operator: operator.into(), unit: "SN-1".into(), ..Setup::default() }, company.to_string());
    let since = keep_lines(&dir, &boxes("B", "Ada Ltd"), &boxes("", "Ada Ltd")).unwrap();
    assert_eq!((since, text().contains("Operator")), (Some(boxes("", "Bob Ltd")), false));
    assert_eq!(keep_lines(&dir, &boxes("B", "Cy Ltd"), &boxes("", "Bob Ltd")).unwrap(), None);
    // The box holds the only copy of a file that is gone.
    std::fs::remove_file(&file).unwrap();
    assert_eq!(keep_lines(&dir, &boxes("B", "Cy Ltd"), &boxes("B", "Cy Ltd")).unwrap(), None);
    keep_company(&dir, "Cy Ltd", "Cy Ltd").unwrap();
    assert_eq!(read_lines(&dir).unwrap(), boxes("B", "Cy Ltd"));
    std::fs::remove_dir_all(&dir).unwrap();
}
