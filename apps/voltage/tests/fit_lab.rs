//! A number with its error from measured data, held against theory. Every data set is written here, at test time, from a
//! seeded generator, so nothing is a file of somebody's: the answers are the ones the data were made from.

use std::process::Command;

use quarter_report::Answer;
use voltage::fit_lab::{expect, report, run, verdict, Ask, Done, Kind};

/// A small, fixed generator: splitmix64 and Box and Muller. Nothing about it changes between machines.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn normal(&mut self) -> f64 {
        let (a, b) = (self.next().max(1e-300), self.next());
        (-2. * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
    }
}

fn ask(x: &str, y: &str, kind: Kind) -> Ask {
    Ask { x: x.into(), y: y.into(), kind, from: None, to: None, y_power: None, expect: None, derive: None, x_unit: None, y_unit: None, y_is: None }
}

/// R = 4.700 kΩ, V = 1 to 10 V, I = V / R with 0.3 % noise, rounded to 1 µA.
fn ohm(seed: u64) -> String {
    let mut n = Noise(seed);
    (1..=10).fold(String::from("V (V),I (mA)\n"), |s, v| {
        let i = f64::from(v) / 4.7 * (1. + 0.003 * n.normal());
        s + &format!("{v},{:.3}\n", i)
    })
}

/// A step of 5 V through R and C (or L and R), read by a scope with 8-bit steps of 20 mV and 10 mV of noise, starting `lead`
/// before the step. A charge when `charge`, else a discharge.
fn step(tau: f64, every: f64, lead: f64, charge: bool, seed: u64) -> String {
    let mut n = Noise(seed);
    (0..2000).fold(String::from("Time (s),V (V)\n"), |s, i| {
        let t = -lead + f64::from(i) * every;
        let v = if t < 0. { if charge { 0. } else { 0. } } else if charge { 5. * (1. - (-t / tau).exp()) } else { 5. * (-t / tau).exp() };
        // A discharge starts from 5 V: before the step the capacitor is full.
        let v = if !charge && t < 0. { 5. } else { v };
        let v = ((v + 0.010 * n.normal()) / 0.020).round() * 0.020;
        s + &format!("{t:e},{v}\n")
    })
}

fn number<'a>(d: &'a Done, name: &str) -> &'a voltage::fit_lab::Number {
    d.numbers.iter().find(|n| n.name == name).unwrap_or_else(|| panic!("no {name} in {:?}", d.numbers))
}

#[test]
fn the_slope_of_an_ohms_law_table_gives_r_with_its_error() {
    let d = run(&ohm(7), &ask("V (V)", "I (mA)", Kind::Line)).unwrap();
    let s = number(&d, "slope");
    assert_eq!(s.unit, "mA/V");
    // 1 / 4.7 kΩ = 0.212766 mA/V, within two standard errors.
    assert!((s.value - 1. / 4.7).abs() <= 2. * s.error, "{s:?}");
    // And the resistance it says is 4.7 kΩ within 2 %.
    assert!((1. / s.value - 4.7).abs() < 0.1, "R = {}", 1. / s.value);
    // The intercept may be zero: that is a note, not a doubt.
    assert!(d.doubts.is_empty(), "{:?}", d.doubts);
    // Over many tables the 95 % interval holds about 95 times in 100: at least 16 of 20 within it.
    let inside = (1..=20).filter(|seed| { let d = run(&ohm(*seed * 101), &ask("V (V)", "I (mA)", Kind::Line)).unwrap(); let s = number(&d, "slope"); (s.value - 1. / 4.7).abs() <= s.within }).count();
    assert!(inside >= 16, "{inside} of 20");
}

#[test]
fn an_expectation_is_held_or_crossed_by_the_interval_and_the_tolerance() {
    let mut a = ask("V (V)", "I (mA)", Kind::Line);
    let d = run(&ohm(7), &a).unwrap();
    for (text, want) in [("slope=0.2128 mA/V ± 5 %", Answer::Held), ("slope=0.2128 mA/V", Answer::Held), ("slope=0.30 mA/V ± 5 %", Answer::Crossed), ("slope=0.2128 mA/V ± 0.005 mA/V", Answer::Held)] {
        let (e, at) = expect(text, &d.numbers).unwrap();
        assert_eq!(verdict(&d, &d.numbers[at], &e), want, "{text}");
    }
    // The same expected slope written in other units is the same.
    let (e, _) = expect("slope=212.8 uA/V ± 5 %", &d.numbers).unwrap();
    assert!((e.value - 0.2128).abs() < 1e-12, "{e:?}");
    assert!(expect("slope=1 kg", &d.numbers).unwrap_err().contains("does not fit"));
    assert!(expect("speed=1", &d.numbers).unwrap_err().contains("no number called"));
    a.expect = Some("slope=0.2128 mA/V ± 5 %".into());
    let r = report(&d, &a, "ohm.csv", ohm(7).as_bytes()).unwrap();
    assert_eq!((r.verdicts.len(), r.exit_code()), (1, 0));
}

#[test]
fn an_rc_step_gives_tau_with_its_error_and_a_verdict() {
    let data = step(1e-3, 4e-6, 1e-3, true, 3);
    let mut a = ask("Time (s)", "V (V)", Kind::Exp);
    a.from = Some("0".into());
    let d = run(&data, &a).unwrap();
    let tau = number(&d, "tau");
    assert_eq!(tau.unit, "s");
    assert!((tau.value - 1e-3).abs() <= 2. * tau.error, "{tau:?}");
    for (text, want) in [("tau=1 ms ± 5 %", Answer::Held), ("tau=0.47 ms ± 5 %", Answer::Crossed)] {
        let (e, at) = expect(text, &d.numbers).unwrap();
        assert_eq!(verdict(&d, &d.numbers[at], &e), want, "{text}");
    }
    // A capacitor of 47 nF is a tau of 0.47 ms, and the expectation of 1 ms is crossed.
    let other = step(0.47e-3, 4e-6, 1e-3, true, 3);
    let d = run(&other, &a).unwrap();
    let (e, at) = expect("tau=1 ms ± 5 %", &d.numbers).unwrap();
    assert_eq!(verdict(&d, &d.numbers[at], &e), Answer::Crossed);
    // Over many seeds the tau lies within two standard errors at least 16 times in 20.
    let inside = (1..=20).filter(|k| { let d = run(&step(1e-3, 4e-6, 1e-3, true, *k * 17), &a).unwrap(); let t = number(&d, "tau"); (t.value - 1e-3).abs() <= 2. * t.error }).count();
    assert!(inside >= 16, "{inside} of 20");
}

#[test]
fn a_discharge_and_a_coil_give_their_time_constants_too() {
    let mut a = ask("Time (s)", "V (V)", Kind::Exp);
    a.from = Some("0".into());
    let d = run(&step(1e-3, 4e-6, 1e-3, false, 5), &a).unwrap();
    let t = number(&d, "tau");
    assert!((t.value - 1e-3).abs() <= 2. * t.error, "{t:?}");
    // 10 mH behind 100 Ω: 100 µs. The voltage across the coil falls with it.
    let d = run(&step(100e-6, 2e-6, 100e-6, false, 9), &a).unwrap();
    let t = number(&d, "tau");
    assert!((t.value - 100e-6).abs() <= 2. * t.error, "{t:?}");
    let (e, at) = expect("tau=100 us ± 5 %", &d.numbers).unwrap();
    assert_eq!(verdict(&d, &d.numbers[at], &e), Answer::Held);
    // The charge of the shape a (1 − e^(−b x)) finds the same.
    let mut s = ask("Time (s)", "V (V)", Kind::Saturation);
    s.from = Some("0".into());
    let d = run(&step(1e-3, 4e-6, 1e-3, true, 3), &s).unwrap();
    let t = number(&d, "tau");
    assert!((t.value - 1e-3).abs() < 0.03e-3, "{t:?}");
}

#[test]
fn three_points_for_three_numbers_are_refused() {
    let few = "t (s),v (V)\n0,0\n1,3\n2,4\n";
    let e = run(few, &ask("t (s)", "v (V)", Kind::Exp)).unwrap_err();
    assert!(e.contains("more points than numbers"), "{e}");
    let e = run(few, &ask("t (s)", "nothing", Kind::Line)).unwrap_err();
    assert!(e.contains("no header line with both columns in the first 20 lines"), "{e}");
}

#[test]
fn a_bend_in_the_data_is_a_doubt_and_the_verdict_is_not_checked() {
    // A lamp: I about V^0.6, with a hair of noise, held to a straight line.
    let mut n = Noise(11);
    let data = (1..=24).fold(String::from("V (V),I (A)\n"), |s, k| { let v = f64::from(k) * 0.5; s + &format!("{v},{}\n", 0.1 * v.powf(0.6) * (1. + 0.003 * n.normal())) });
    let mut a = ask("V (V)", "I (A)", Kind::Line);
    a.expect = Some("slope=0.05 A/V ± 90 %".into());
    let d = run(&data, &a).unwrap();
    assert!(d.doubts.iter().any(|x| x.contains("The residuals keep one sign over long stretches")), "{:?}", d.doubts);
    let r = report(&d, &a, "lamp.csv", data.as_bytes()).unwrap();
    assert!(matches!(r.verdicts[0].answer, Answer::NotChecked(_)), "{:?}", r.verdicts[0].answer);
    assert_eq!(r.exit_code(), 5);
    // A power law is the right kind, and then there is no doubt.
    let p = run(&data, &ask("V (V)", "I (A)", Kind::Power)).unwrap();
    assert!(p.doubts.is_empty(), "{:?}", p.doubts);
    assert!((number(&p, "exponent").value - 0.6).abs() < 0.02);
}

#[test]
fn the_command_writes_the_page_and_says_the_exit_code() {
    let dir = std::env::temp_dir().join(format!("voltage-fit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (csv, html) = (dir.join("ohm.csv"), dir.join("ohm.html"));
    std::fs::write(&csv, ohm(7)).unwrap();
    let run = |expect: &str, extra: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["fit", csv.to_str().unwrap(), "--x", "V (V)", "--y", "I (mA)", "--model", "line", "--expect", expect]).args(extra).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    };
    let (code, out, err) = run("slope=0.2128 mA/V ± 5 %", &["--to", html.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    let page = std::fs::read_to_string(&html).unwrap();
    assert!(page.contains("Student") && page.contains(&quarter_report::sha256(ohm(7).as_bytes())), "t factor and source sum");
    // 8 degrees of freedom: t = 2.306.
    assert!(page.contains("2.306"), "the t factor stands on the page");
    assert_eq!(run("slope=0.2128 mA/V ± 5 %", &["--to", html.to_str().unwrap()]).0, 2, "never written over");
    assert_eq!(run("slope=0.30 mA/V ± 5 %", &[]).0, 3);
    assert_eq!(run("slope=0.2128 kg", &[]).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}

/// Four accelerating voltages, and the radius of the orbit in a Helmholtz pair of N = 130 turns, R = 0.1475 m, I = 1.50 A:
/// B = (4/5)^1.5 μ0 N I / R = 1.18874 mT, r = sqrt(2 V / ((e/m) B²)) with e/m = 1.75882e11 C/kg. 0.5 mm of noise on r.
fn orbits(extra: Option<(f64, f64)>, seed: u64) -> String {
    let mut n = Noise(seed);
    let b = 0.8f64.powf(1.5) * 1.256_637_062_12e-6 * 130. * 1.5 / 0.1475;
    let r = |v: f64| (2. * v / (1.75882e11 * b * b)).sqrt();
    let mut rows: Vec<(f64, f64)> = [150., 200., 250., 300.].iter().map(|v| (*v, r(*v) + 0.5e-3 * n.normal())).collect();
    rows.extend(extra.map(|(v, off)| (v, r(v) * off)));
    rows.iter().fold(String::from("V (V),r (m)\n"), |s, (v, r)| s + &format!("{v},{r}\n"))
}

#[test]
fn the_slope_of_r_squared_against_v_gives_e_over_m_with_its_error() {
    let mut a = ask("V (V)", "r (m)", Kind::Line);
    a.y_power = Some(2.);
    a.derive = Some("emratio N=130 R=0.1475±0.0005 m I=1.50±0.01 A".into());
    a.expect = Some("emratio=1.7588e11 C/kg ± 30 %".into());
    let data = orbits(None, 21);
    let d = run(&data, &a).unwrap();
    let em = number(&d, "emratio");
    assert!((em.value - 1.75882e11).abs() <= 2. * em.error, "{em:?}");
    assert_eq!(d.free, 2);
    assert!((d.t - 4.303).abs() < 1e-3, "{}", d.t);
    let r = report(&d, &a, "orbits.csv", data.as_bytes()).unwrap();
    assert_eq!(r.verdicts[0].answer, Answer::Held, "{:?} {em:?}", r.verdicts[0].answer);
    let page = quarter_report::page::page(&r);
    assert!(page.contains("4.303"), "the page says its t factor");
    assert!(page.contains("uniform field"), "and what it assumes");
    // Four points with 0.5 mm of noise give e/m to about 40 % at 95 %: that is what the page says. A value three times too
    // large still crosses.
    a.expect = Some("emratio=5e11 C/kg ± 5 %".into());
    assert_eq!(report(&d, &a, "orbits.csv", data.as_bytes()).unwrap().verdicts[0].answer, Answer::Crossed);
}

#[test]
fn one_point_ten_percent_off_makes_the_verdict_not_checked() {
    let mut a = ask("V (V)", "r (m)", Kind::Line);
    a.y_power = Some(2.);
    a.derive = Some("emratio N=130 R=0.1475±0.0005 m I=1.50±0.01 A".into());
    a.expect = Some("emratio=1.7588e11 C/kg ± 5 %".into());
    let data = orbits(Some((175., 1.10)), 21);
    let d = run(&data, &a).unwrap();
    let r = report(&d, &a, "orbits.csv", data.as_bytes()).unwrap();
    assert!(matches!(&r.verdicts[0].answer, Answer::NotChecked(w) if w.contains("too loose")), "{:?}", r.verdicts[0].answer);
    assert_eq!(r.exit_code(), 5);
}

#[test]
fn a_table_of_v_and_i_is_not_read_as_a_capture_in_seconds() {
    let dir = std::env::temp_dir().join(format!("voltage-table-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ohm.csv"), "V,I\n1,0.21\n2,0.43\n3,0.64\n4,0.85\n5,1.07\n6,1.27\n").unwrap();
    let b = voltage::bench::read(&dir).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let f = &b.files[0];
    assert!(f.notes.iter().any(|n| n.contains("looks like a table, not a capture")), "{:?}", f.notes);
    assert!(!f.timed, "its first column is not seconds");
    assert!(voltage::bench::value(voltage::bench::What::Frequency, &b.rows[0], f).is_err(), "no frequency of a table");
}

#[test]
fn no_tolerance_does_not_hold_everything_inside_a_wide_interval() {
    // Four points give e/m to about 40 %. Without a tolerance, "agree" anywhere inside that says nothing.
    let mut a = ask("V (V)", "r (m)", Kind::Line);
    a.y_power = Some(2.);
    a.derive = Some("emratio N=130 R=0.1475±0.0005 m I=1.50±0.01 A".into());
    a.expect = Some("emratio=1.7588e11 C/kg".into());
    let data = orbits(None, 21);
    let d = run(&data, &a).unwrap();
    let r = report(&d, &a, "orbits.csv", data.as_bytes()).unwrap();
    assert!(matches!(&r.verdicts[0].answer, Answer::NotChecked(w) if w.contains("No tolerance")), "{:?}", r.verdicts[0].answer);
    assert_eq!(r.exit_code(), 5);
    // A narrow interval, as an Ohm's law table has, is still held with none.
    let d = run(&ohm(7), &ask("V (V)", "I (mA)", Kind::Line)).unwrap();
    let (e, at) = expect("slope=0.2128 mA/V", &d.numbers).unwrap();
    assert_eq!(verdict(&d, &d.numbers[at], &e), Answer::Held);
}

#[test]
fn the_range_on_the_page_is_the_range_in_which_a_value_is_called_agreeing() {
    let mut a = ask("V (V)", "I (mA)", Kind::Line);
    a.expect = Some("slope=0.2128 mA/V ± 5 %".into());
    let mut d = run(&ohm(7), &a).unwrap();
    let at = d.numbers.iter().position(|n| n.name == "slope").unwrap();
    // The range is the expected value plus or minus the tolerance: 0.2128 ± 0.01064, and the page prints exactly that.
    d.numbers[at].within = 0.002;
    for (value, want) in [(0.2128, Answer::Held), (0.2128 + 0.010, Answer::Held), (0.2128 - 0.010, Answer::Held)] {
        d.numbers[at].value = value;
        let r = report(&d, &a, "ohm.csv", ohm(7).as_bytes()).unwrap();
        let v = &r.verdicts[0];
        assert_eq!(v.answer, want, "{value}");
        assert!(v.least.unwrap() <= value && value <= v.most.unwrap(), "held at {value}, but the page says {:?} to {:?}", v.least, v.most);
        assert!((v.most.unwrap() - 0.2128 - 0.01064).abs() < 1e-9 && (0.2128 - 0.01064 - v.least.unwrap()).abs() < 1e-9, "{:?} {:?}", v.least, v.most);
    }
    // A value outside the printed range is never held, whatever its interval.
    for (value, within) in [(0.24, 0.02), (0.30, 0.02), (0.2128 + 0.0108, 0.0005), (0.2128 + 0.012, 0.01)] {
        d.numbers[at].value = value;
        d.numbers[at].within = within;
        let r = report(&d, &a, "ohm.csv", ohm(7).as_bytes()).unwrap();
        let v = &r.verdicts[0];
        assert!(v.answer != Answer::Held, "{value} ± {within} was held, outside {:?} to {:?}", v.least, v.most);
    }
}

#[test]
fn an_agree_is_never_outside_the_stated_tolerance() {
    // Expected 0.2128 ± 5 % is ± 0.01064. A fit of 0.2400 ± 0.0200 (95 %) is 0.0272 from it: outside the tolerance, with an
    // interval that still reaches it. That is neither agreeing nor disagreeing: it is not decided.
    let a = ask("V (V)", "I (mA)", Kind::Line);
    let mut d = run(&ohm(7), &a).unwrap();
    let at = d.numbers.iter().position(|n| n.name == "slope").unwrap();
    let (e, _) = expect("slope=0.2128 mA/V ± 5 %", &d.numbers).unwrap();
    d.numbers[at].value = 0.24;
    d.numbers[at].within = 0.02;
    match verdict(&d, &d.numbers[at], &e) {
        Answer::NotChecked(why) => assert!(why.contains("outside the tolerance"), "{why}"),
        other => panic!("{other:?}"),
    }
    // Inside the tolerance and a narrow interval: agree. Beyond the tolerance and the interval together: disagree.
    d.numbers[at].value = 0.2128 + 0.005;
    d.numbers[at].within = 0.002;
    assert_eq!(verdict(&d, &d.numbers[at], &e), Answer::Held);
    d.numbers[at].value = 0.2128 + 0.0135;
    assert_eq!(verdict(&d, &d.numbers[at], &e), Answer::Crossed);
}

#[test]
fn plus_minus_spellings_of_the_tolerance_are_read() {
    let d = run(&ohm(7), &ask("V (V)", "I (mA)", Kind::Line)).unwrap();
    for text in ["slope=0.2128 mA/V +- 5 %", "slope=0.2128 mA/V +/- 5 %", "slope=0.2128 mA/V ± 5 %"] {
        let (e, _) = expect(text, &d.numbers).unwrap_or_else(|w| panic!("{text}: {w}"));
        assert!((e.tolerance - 0.2128 * 0.05).abs() < 1e-9, "{text}: {e:?}");
    }
}

#[test]
fn a_loose_interval_says_how_many_points_would_do() {
    let mut a = ask("V (V)", "r (m)", Kind::Line);
    a.y_power = Some(2.);
    a.derive = Some("emratio N=130 R=0.1475±0.0005 m I=1.50±0.01 A".into());
    a.expect = Some("emratio=1.7588e11 C/kg ± 10 %".into());
    let data = orbits(None, 21);
    let d = run(&data, &a).unwrap();
    let r = report(&d, &a, "orbits.csv", data.as_bytes()).unwrap();
    assert!(matches!(&r.verdicts[0].answer, Answer::NotChecked(w) if w.contains("points would be enough")), "{:?}", r.verdicts[0].answer);
    // The plain number, with its error, is on the page all the same.
    assert!(quarter_report::page::page(&r).contains("emratio"));
}

#[test]
fn a_diameter_column_gives_the_same_e_over_m_as_a_radius_column() {
    let radius = orbits(None, 21);
    let diameter = radius.lines().enumerate().map(|(i, l)| match (i, l.split_once(',')) { (0, _) => "V (V),d (m)".to_string(), (_, Some((v, r))) => format!("{v},{}", r.parse::<f64>().unwrap() * 2.), _ => l.into() }).collect::<Vec<_>>().join("\n") + "\n";
    let mut a = ask("V (V)", "r (m)", Kind::Line);
    a.y_power = Some(2.);
    a.derive = Some("emratio N=130 R=0.1475±0.0005 m I=1.50±0.01 A".into());
    let want = number(&run(&radius, &a).unwrap(), "emratio").value;
    a.y = "d (m)".into();
    // As it stands, the diameter gives an e/m four times too small.
    let plain = number(&run(&diameter, &a).unwrap(), "emratio").value;
    assert!((plain / want - 0.25).abs() < 1e-6, "{plain} {want}");
    a.y_is = Some("diameter".into());
    let got = number(&run(&diameter, &a).unwrap(), "emratio").value;
    assert!((got / want - 1.).abs() < 1e-9, "{got} {want}");
    a.y_is = Some("soon".into());
    assert!(run(&diameter, &a).is_err());
}

#[test]
fn a_table_from_excel_and_a_handout_is_read() {
    // Semicolons and decimal commas.
    let excel = ohm(7).lines().map(|l| l.replace(',', ";")).enumerate().map(|(i, l)| if i == 0 { l } else { l.replacen(';', ";", 1) }).collect::<Vec<_>>();
    let body = excel.iter().enumerate().map(|(i, l)| if i == 0 { l.clone() } else { let (v, a) = l.split_once(';').unwrap(); format!("{v};{}", a.replace('.', ",")) }).collect::<Vec<_>>().join("\n") + "\n";
    let d = run(&body, &ask("V (V)", "I (mA)", Kind::Line)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(number(&d, "slope").unit, "mA/V");
    assert_eq!(d.skipped, 0);
    // A header of a handout names its unit in brackets or after a slash.
    for (head, unit) in [("I [mA]", "mA"), ("I/mA", "mA"), ("U/V", "V"), ("I (mA)", "mA"), ("Peak to peak", ""), ("Voltage / current", "")] {
        assert_eq!(voltage::fit_lab::unit_of(head), unit, "{head}");
    }
    let bracket = ohm(7).replace("V (V),I (mA)", "U/V,I [mA]");
    let d = run(&bracket, &ask("U/V", "I [mA]", Kind::Line)).unwrap();
    let (e, at) = expect("slope=0.2128 mA/V ± 5 %", &d.numbers).unwrap();
    assert_eq!(verdict(&d, &d.numbers[at], &e), Answer::Held);
    // When a column has no unit at all, the words say what to do.
    let bare = ohm(7).replace("V (V),I (mA)", "V,I");
    let d = run(&bare, &ask("V", "I", Kind::Line)).unwrap();
    let e = expect("slope=0.2128 mA/V ± 5 %", &d.numbers).unwrap_err();
    assert!(e.contains("--y-unit"), "{e}");
    // A file in which nothing is a number says why.
    let e = run("V (V),I (mA)\na,b\nc,d\ne,f\ng,h\n", &ask("V (V)", "I (mA)", Kind::Line)).unwrap_err();
    assert!(e.contains("not a number") && e.contains("comma"), "{e}");
}

#[test]
fn a_crop_is_not_the_output_file_and_a_verdict_is_never_hidden_by_a_file() {
    let dir = std::env::temp_dir().join(format!("voltage-fit-again-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (csv, html) = (dir.join("ohm.csv"), dir.join("ohm.html"));
    std::fs::write(&csv, ohm(7)).unwrap();
    let run = |extra: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["fit", csv.to_str().unwrap(), "--x", "V (V)", "--y", "I (mA)", "--expect", "slope=0.2128 mA/V ± 5 %"]).args(extra).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    };
    // --to is the file. A crop has its own words, and the mistake is found before the work.
    let (code, out, err) = run(&["--from", "0", "--to", "5ms"]);
    assert_eq!(code, 2);
    assert!(out.is_empty() && err.contains("--x-to"), "{out} / {err}");
    let (code, out, err) = run(&["--x-from", "2", "--x-to", "9"]);
    assert_eq!(code, 0, "{out}{err}");
    // The same name again: the verdict is on the screen, and --force replaces.
    assert_eq!(run(&["--to", html.to_str().unwrap()]).0, 0);
    let (code, out, err) = run(&["--to", html.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert!(out.contains("[agree]") && err.contains("--force"), "{out} / {err}");
    assert_eq!(run(&["--to", html.to_str().unwrap(), "--force"]).0, 0);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_file_of_excel_in_a_country_of_decimal_commas_is_read_even_when_every_cell_has_one() {
    // Excel with a decimal comma writes semicolons between cells. Three columns, and every cell a decimal: the file has more
    // commas than semicolons, which is what a count of the characters would take for a comma separated file.
    let rows: Vec<(f64, f64, f64)> = (1..=12).map(|k| (f64::from(k) * 0.5, f64::from(k) * 0.5 / 4.7, f64::from(k) * 0.25)).collect();
    let semi = rows.iter().fold(String::from("V (V);I (mA);P (mW)\n"), |s, (v, i, p)| s + &format!("{v:.2};{i:.3};{p:.2}\n").replace('.', ","));
    let tab = semi.replace(';', "\t");
    for (name, text) in [("semicolons", &semi), ("tabs", &tab)] {
        let d = run(text, &ask("V (V)", "I (mA)", Kind::Line)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((d.skipped, d.fit.points), (0, 12), "{name}");
        let s = number(&d, "slope");
        assert!((s.value - 1. / 4.7).abs() < 1e-3, "{name}: {s:?}");
    }
    // A comma file with decimal points is still a comma file.
    let comma = semi.replace(',', ".").replace(';', ",");
    assert_eq!(run(&comma, &ask("V (V)", "I (mA)", Kind::Line)).unwrap().fit.points, 12);
}

#[test]
fn a_crop_is_in_the_unit_of_the_column() {
    // A capture in microseconds, cropped at "1 ms": 1000 of its own unit, and not 0.001.
    let us: String = step(1e-3, 4e-6, 1e-3, true, 3).lines().enumerate().map(|(i, l)| match (i, l.split_once(',')) {
        (0, _) => "Time (us),V (V)".to_string(),
        (_, Some((t, v))) => format!("{},{v}", t.parse::<f64>().unwrap() * 1e6),
        _ => l.to_string(),
    }).collect::<Vec<_>>().join("\n") + "\n";
    let mut a = ask("Time (us)", "V (V)", Kind::Exp);
    a.from = Some("1 ms".into());
    let d = run(&us, &a).unwrap();
    assert!(d.x.iter().all(|x| *x >= 1000.), "first x is {}", d.x[0]);
    a.from = Some("1000".into());
    assert_eq!(run(&us, &a).unwrap().x.len(), d.x.len(), "a bare number is in the unit of the column");
    a.from = Some("1 V".into());
    assert!(run(&us, &a).unwrap_err().contains("does not fit"));
}

#[test]
fn a_fit_that_may_start_before_the_step_is_never_agree() {
    // A few flat samples before the step, and no --x-from: the curve is taken to start at the first point, and tau is biased by more
    // than the interval says. Nothing says that the start is the step, so the verdict cannot be agree.
    for lead in [5, 10] {
        let data = step(1e-3, 4e-6, f64::from(lead) * 4e-6, true, 3);
        let mut a = ask("Time (s)", "V (V)", Kind::Exp);
        a.expect = Some("tau=1 ms ± 5 %".into());
        let d = run(&data, &a).unwrap();
        let t = number(&d, "tau");
        eprintln!("lead {lead}: tau {:e} ± {:e}, {:+.2} %", t.value, t.within, (t.value / 1e-3 - 1.) * 100.);
        assert!(d.doubts.iter().any(|x| x.contains("--x-from")), "lead {lead}: {:?}", d.doubts);
        let r = report(&d, &a, "lead.csv", data.as_bytes()).unwrap();
        assert!(matches!(r.verdicts[0].answer, Answer::NotChecked(_)), "lead {lead}: {:?}", r.verdicts[0].answer);
        assert_eq!(r.exit_code(), 5);
        // Cut at the step, as the person says, the same data are held.
        a.from = Some("0".into());
        let d = run(&data, &a).unwrap();
        assert!(d.doubts.is_empty(), "{:?}", d.doubts);
        assert_eq!(report(&d, &a, "lead.csv", data.as_bytes()).unwrap().verdicts[0].answer, Answer::Held, "lead {lead}");
    }
}

#[test]
fn the_page_says_when_the_data_are_made_up() {
    let a = ask("V (V)", "I (mA)", Kind::Line);
    let made = format!("Made up by Quarter as an example. No scope measured this.\n{}", ohm(7));
    let d = run(&made, &a).unwrap();
    let page = quarter_report::page::page(&report(&d, &a, "ohm.csv", made.as_bytes()).unwrap());
    let (at, table) = (page.find("Made up by Quarter").expect("the page says it"), page.find("What the data give").unwrap());
    assert!(at < table, "near the top: {at} {table}");
    let d = run(&ohm(7), &a).unwrap();
    assert!(!quarter_report::page::page(&report(&d, &a, "ohm.csv", ohm(7).as_bytes()).unwrap()).contains("Made up by Quarter"));
}

#[test]
fn a_tolerance_can_be_higher_on_one_side_and_the_page_shows_both() {
    // Outside the tolerance by less than the interval: not decided. Beyond both: crossed.
    let data = step(1e-3, 4e-6, 1e-3, true, 3);
    let mut a = ask("Time (s)", "V (V)", Kind::Exp);
    a.from = Some("0".into());
    a.expect = Some("tau=1 ms up 6.05 % down 5.95 %".into());
    let mut d = run(&data, &a).unwrap();
    let at = d.numbers.iter().position(|n| n.name == "tau").unwrap();
    d.numbers[at].within = 1e-7;
    for (value, want) in [(1.0600e-3, Answer::Held), (1.06052e-3, Answer::NotChecked(String::new())), (0.9410e-3, Answer::Held), (0.94045e-3, Answer::NotChecked(String::new()))] {
        d.numbers[at].value = value;
        let r = report(&d, &a, "rc.csv", data.as_bytes()).unwrap();
        assert_eq!(std::mem::discriminant(&r.verdicts[0].answer), std::mem::discriminant(&want), "{value}: {:?}", r.verdicts[0].answer);
        let v = &r.verdicts[0];
        assert!((v.least.unwrap() - 0.9405e-3).abs() < 1e-9 && (v.most.unwrap() - 1.0605e-3).abs() < 1e-9, "{:?} {:?}", v.least, v.most);
    }
}

#[test]
fn a_missing_header_names_what_was_looked_for_and_not_the_title_line() {
    let e = run("My scope,Rigol\nt (s),V (V)\n0,1\n1,2\n2,3\n3,4\n", &ask("t (s)", "nothing", Kind::Line)).unwrap_err();
    assert!(e.contains("no header line with both columns in the first 20 lines") && e.contains("'t (s)'") && !e.contains("Rigol"), "{e}");
}

#[test]
fn the_printed_range_is_the_range_the_verdict_uses_to_the_last_digit() {
    // 1.2345 ± 0.1 % is 1.23327 to 1.23573. A value of 1.2335 is held, and it must lie inside what the page prints: rounded to
    // four digits the range would read 1.234 to 1.235 and leave it outside.
    let a = ask("V (V)", "I (mA)", Kind::Line);
    let mut d = run(&ohm(7), &a).unwrap();
    let at = d.numbers.iter().position(|n| n.name == "slope").unwrap();
    d.numbers[at].within = 1e-6;
    let mut a = a;
    a.expect = Some("slope=1.2345 mA/V ± 0.1 %".into());
    for value in [1.2335, 1.2332800, 1.2357200, 1.2356] {
        d.numbers[at].value = value;
        let r = report(&d, &a, "ohm.csv", ohm(7).as_bytes()).unwrap();
        let v = &r.verdicts[0];
        assert_eq!(v.answer, Answer::Held, "{value}");
        let shown = v.range();
        let (lo, hi) = shown.split_once(" to ").unwrap_or_else(|| panic!("{shown}"));
        let (lo, hi) = (lo.parse::<f64>().unwrap(), hi.split_whitespace().next().unwrap().parse::<f64>().unwrap());
        assert!(lo <= value && value <= hi, "{value} is held, but the page prints {shown}");
        assert!((v.least.unwrap() - 1.2345 * 0.999).abs() < 1e-9 && (v.most.unwrap() - 1.2345 * 1.001).abs() < 1e-9, "{:?} {:?}", v.least, v.most);
    }
}


/// 1 V to 10 V on 4.7 kOhm: 0.2128 mA/V. The meter said OL at 11 V and 12 V, so what the part does there is not known, and the
/// line over the other ten agreed as if nothing had been left out.
#[test]
fn a_reading_of_ol_or_an_empty_cell_is_no_agreement() {
    let word = |csv: &str, to: Option<&str>| {
        let mut a = ask("V (V)", "I (mA)", Kind::Line);
        a.to = to.map(String::from);
        let d = run(csv, &a).unwrap();
        let (e, at) = expect("slope=0.2128 mA/V ± 5 %", &d.numbers).unwrap();
        (d.skipped, verdict(&d, &d.numbers[at], &e))
    };
    assert_eq!(word(&ohm(7), None), (0, Answer::Held));
    for bad in ["11,OL\n12,OL\n", "11,\n12,\n", ",2.340\n,2.553\n"] {
        let (left, answer) = word(&(ohm(7) + bad), None);
        assert_eq!(left, 2, "{bad}");
        assert!(matches!(&answer, Answer::NotChecked(w) if w.contains("2 of the rows have a number in one column")), "{bad}: {answer:?}");
    }
    // A row where both meters said OL, in the middle of the data. The same row before the data or behind it may be words.
    let ends = ohm(7).lines().last().unwrap().to_string();
    let (left, answer) = word(&(ohm(7) + "OL,OL\n" + &ends + "\n"), None);
    assert!(left == 1 && matches!(&answer, Answer::NotChecked(w) if w.contains("1 of the rows")), "{answer:?}");
    assert_eq!(word(&(ohm(7) + "Checked by,Ana\n"), None), (1, Answer::Held));
    // Cut on purpose at 10 V, or with the units in a line of their own, it is a whole table.
    assert_eq!(word(&(ohm(7) + "11,OL\n12,OL\n"), Some("10")), (2, Answer::Held));
    assert_eq!(word(&ohm(7).replacen('\n', "\nVolt,mA\n", 1), None), (1, Answer::Held));
}

/// A discharge with a tau of 1.0 s, written with its time in seconds, in microseconds and in nanoseconds. In nanoseconds the fit gave
/// 0.507 s with an interval of 0.0005 s, so 500 ms agreed and 1000 ms did not.
#[test]
fn a_time_constant_is_the_same_with_its_time_in_nanoseconds() {
    let volts = ["5.004", "4.092", "3.354", "2.738", "2.249", "1.837", "1.51", "1.231", "1.011", "0.82"];
    // 0.2 s from point to point.
    for (unit, every) in [("s", 0), ("us", 200_000), ("ns", 200_000_000)] {
        let time = |i: usize| if unit == "s" { format!("{:.1}", i as f64 * 0.2) } else { format!("{}", i as u64 * every) };
        let data = volts.iter().enumerate().fold(format!("t ({unit}),v (V)\n"), |s, (i, v)| s + &format!("{},{v}\n", time(i)));
        let mut a = ask(&format!("t ({unit})"), "v (V)", Kind::Exp);
        a.from = Some("0".into());
        let d = run(&data, &a).unwrap();
        for (text, want) in [("tau=1000 ms ± 5 %", Answer::Held), ("tau=500 ms ± 5 %", Answer::Crossed)] {
            let (e, at) = expect(text, &d.numbers).unwrap();
            assert_eq!(verdict(&d, &d.numbers[at], &e), want, "{unit}, {text}: {d:?}");
        }
    }
}
