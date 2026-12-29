//! Ratings: what each part takes in a run, held against what it can take. Every number here is worked out by hand.

use std::sync::atomic::AtomicBool;

use quarter_report::limits::Answer;
use quarter_schematic::{Item, Placed, Sheet, Turn};
use voltage::stress::{self, Row, Table, When};
use voltage::work::{Answer as Run, work};

/// A drawing without wires: every pin has the name of its net.
fn sheet(parts: &[(&str, &str, &str, &[&str])], commands: &[&str]) -> Sheet {
    let mut s = Sheet::default();
    for (i, (symbol, name, value, nets)) in parts.iter().enumerate() {
        let p = Placed::new(symbol, (400 * i as i32, 0), Turn::default(), name, value);
        let pins = p.pins();
        assert_eq!(pins.len(), nets.len(), "{name}");
        s.items.push(Item::Part(p));
        s.items.extend(pins.into_iter().zip(*nets).map(|(at, n)| Item::Flag(at, n.to_string())));
    }
    for (i, c) in commands.iter().enumerate() {
        s.items.push(Item::Text { at: (0, 800 + 100 * i as i32), text: c.to_string(), command: true, look: "Left 2".into() });
    }
    s
}

fn at(s: &Sheet, name: &str) -> usize {
    s.parts().find(|(_, p)| p.name() == name).unwrap().0
}

fn rate(s: &mut Sheet, name: &str, key: &str, text: &str) {
    let i = at(s, name);
    let Item::Part(p) = &s.items[i] else { panic!() };
    let r = stress::ratings_of(p).iter().find(|r| r.key == key).unwrap();
    stress::set_rating(s, i, r, text);
    assert_eq!(stress::rating_text(s, i, r), text, "{name} {key}");
}

fn worked(s: &Sheet) -> Run {
    let a = work(s, "t", None, &AtomicBool::new(false));
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    a
}

fn table(s: &Sheet) -> Table {
    stress::table(s, &worked(s))
}

fn row<'a>(t: &'a Table, name: &str, what: &str) -> &'a Row {
    t.rows.iter().find(|r| r.name == name && r.what == what).unwrap_or_else(|| panic!("{name} {what}: {t:#?}"))
}

fn why(r: &Row) -> &str {
    match &r.answer { Answer::NotChecked(w) => w, a => panic!("{a:?}") }
}

/// 10 V over 1 k is 10 mA and 100 mW.
#[test]
fn a_resistor_at_rest_is_held_against_its_power() {
    let mut s = sheet(&[("voltage", "V1", "10", &["a", "0"]), ("res", "R1", "1k", &["a", "0"])], &[]);
    let t = table(&s);
    assert_eq!(t.rows.len(), 1, "a source has no rating: {t:#?}");
    assert_eq!(why(row(&t, "R1", "Power")), "No rated power is given.");
    assert_eq!(t.headline(), "Nothing is checked: no part has a rating yet.");
    rate(&mut s, "R1", "pwr", "0.25");
    let t = table(&s);
    let r = row(&t, "R1", "Power");
    assert!((r.value.unwrap() - 0.1).abs() < 1e-6 && r.when == Some(When::Rest) && r.answer == Answer::Held, "{r:#?}");
    assert_eq!(r.why(t.derate), "about 40 % of 250 mW, and you allow 80 %");
    assert_eq!(t.headline(), "No part is over 80 % of a rating.");
    // 100 mW in a part for 100 mW, of which 80 mW are allowed.
    rate(&mut s, "R1", "pwr", "0.1");
    let t = table(&s);
    assert_eq!((&row(&t, "R1", "Power").answer, t.failed()), (&Answer::Crossed, 1));
    assert_eq!(t.headline(), "R1 is over what you allow.");
    // With all but a hair of it allowed it still fails, and 0.13 W at 80 % are 104 mW.
    stress::set_derate(&mut s, "99 %");
    assert_eq!(stress::derate(&s), Ok(0.99));
    assert_eq!(table(&s).failed(), 1);
    stress::set_derate(&mut s, "80");
    rate(&mut s, "R1", "pwr", "0.13");
    assert_eq!(row(&table(&s), "R1", "Power").answer, Answer::Held);
    // Taken out again, nothing is left of it.
    rate(&mut s, "R1", "pwr", "");
    assert!(!s.write().contains("pwr"));
}

/// 10 V at 1 kHz on 1 nF through 1 k, whose 1 us does not matter there: 10 V at the peak and 0 V at rest. The current is
/// 2 pi 1 kHz 1 nF 10 V = 62.8 uA at its peak, and 44.4 uA RMS.
#[test]
fn a_capacitor_is_held_at_its_peak_in_time_and_its_ripple_as_rms() {
    let mut s = sheet(&[("voltage", "V1", "SINE(0 10 1k)", &["a", "0"]), ("res", "R1", "1k", &["a", "b"]), ("cap", "C1", "1n", &["b", "0"])], &[".tran 0 5m 0 5u"]);
    rate(&mut s, "C1", "V", "16");
    rate(&mut s, "C1", "Irms", "100u");
    let t = table(&s);
    let v = row(&t, "C1", "Voltage");
    assert!((v.value.unwrap() - 10.).abs() < 0.05 && v.answer == Answer::Held && v.at().is_some_and(|x| x > 0.), "{v:#?}");
    let i = row(&t, "C1", "Ripple current, RMS");
    assert!((i.value.unwrap() - 44.4e-6).abs() < 1e-6 && i.when == Some(When::Rms) && i.answer == Answer::Held, "{i:#?}");
    rate(&mut s, "C1", "V", "12");
    rate(&mut s, "C1", "Irms", "50u");
    let t = table(&s);
    assert_eq!((&row(&t, "C1", "Voltage").answer, &row(&t, "C1", "Ripple current, RMS").answer), (&Answer::Crossed, &Answer::Crossed), "83 % and 89 %");
    assert_eq!((t.failed(), t.headline().as_str()), (2, "C1 is over what you allow. 1 part has no rating, so it is not checked."));
    assert_eq!(t.rows.last().unwrap().name, "R1", "failures come first: {t:#?}");
}

/// Half of the time 10 V over 1 k: 100 mW at the peak and 50 mW in the mean. The mean is what the rating is for.
#[test]
fn power_is_a_mean_of_a_run_that_repeats() {
    let mut s = sheet(&[("voltage", "V1", "PULSE(0 10 0 1n 1n 0.5m 1m)", &["a", "0"]), ("res", "R1", "1k", &["a", "0"])], &[".tran 0 6m 0 10u"]);
    rate(&mut s, "R1", "pwr", "0.1");
    let t = table(&s);
    let r = row(&t, "R1", "Power");
    assert!((r.value.unwrap() - 0.05).abs() < 1e-3 && r.when == Some(When::Mean) && r.answer == Answer::Held, "{r:#?}");
    rate(&mut s, "R1", "pwr", "0.06");
    assert_eq!(row(&table(&s), "R1", "Power").answer, Answer::Crossed);
}

/// A step on 1 k and 1 uF: the power of R1 begins at 100 mW and falls with half a millisecond.
#[test]
fn a_run_that_does_not_settle_passes_only_with_its_peak() {
    let at = |tran: &str, rating: &str| {
        let mut s = sheet(&[("voltage", "V1", "PULSE(0 10 0 1u 1u 1 2)", &["a", "0"]), ("res", "R1", "1k", &["a", "b"]), ("cap", "C1", "1u", &["b", "0"])], &[tran]);
        rate(&mut s, "R1", "pwr", rating);
        row(&table(&s), "R1", "Power").clone()
    };
    let r = at(".tran 0 1m 0 5u", "0.1");
    assert!(why(&r).starts_with("The run does not settle into a repeating state, so its mean is not known. Its peak alone is "), "{r:#?}");
    let r = at(".tran 0 1m 0 5u", "0.25");
    assert!(r.answer == Answer::Held && r.value.unwrap() > 0.09, "even the peak is under 200 mW: {r:#?}");
    // After 20 ms it is at rest and takes nothing. Over the whole run it took 50 uJ, which is 2.5 mW.
    let r = at(".tran 0 20m 0 20u", "0.25");
    assert!(r.answer == Answer::Held && r.when == Some(When::Settled) && r.value.unwrap().abs() < 1e-6, "{r:#?}");
    let r = at(".tran 0 20m 0 20u", "2m");
    assert!(why(&r).contains("with its start"), "{r:#?}");
}

/// The half-wave rectifier: C1 is charged to about 9.3 V, and D1 blocks that and the 10 V of the source on top.
#[test]
fn the_rectifier_has_its_capacitor_and_its_diode_the_right_way_round() {
    let mut s = voltage::samples::SAMPLES.iter().find(|s| s.id == "rectifier").unwrap().sheet();
    let t = table(&s);
    assert_eq!(t.headline(), "Nothing is checked: no part has a rating yet.");
    let c = row(&t, "C1", "Voltage");
    assert!((9.0..9.7).contains(&c.value.unwrap()) && c.at().is_some_and(|x| x > 1e-3), "{c:#?}");
    assert_eq!(c.curves[0], "I(C1)");
    rate(&mut s, "C1", "V", "10");
    rate(&mut s, "D1", "Vr", "1000");
    let t = table(&s);
    assert_eq!(row(&t, "C1", "Voltage").answer, Answer::Crossed);
    let d = row(&t, "D1", "Reverse voltage");
    assert!((16.0..19.7).contains(&d.value.unwrap()) && d.answer == Answer::Held, "{d:#?}");
    rate(&mut s, "C1", "V", "25");
    let t = table(&s);
    assert_eq!((&row(&t, "C1", "Voltage").answer, t.failed()), (&Answer::Held, 0));
    assert!(t.headline().contains("not checked") || t.headline().contains("not made"), "R1 has no rating: {}", t.headline());
}

/// 10 V at the drain, 5 V at the gate: all that the source V1 gives is heat in M1.
#[test]
fn a_transistor_has_its_ratings_in_a_line_of_the_sheet() {
    let mut s = sheet(&[("voltage", "V1", "10", &["d", "0"]), ("voltage", "V2", "5", &["g", "0"]), ("nmos", "M1", "", &["d", "g", "0"])], &[]);
    let part = s.items[at(&s, "M1")].clone();
    rate(&mut s, "M1", "Vds", "12");
    rate(&mut s, "M1", "Pd", "1.4");
    assert_eq!(s.items[at(&s, "M1")], part, "nothing goes into the line of the transistor");
    assert!(s.write().contains("!* rating M1 Vds=12 Pd=1.4"), "{}", s.write());
    let a = worked(&s);
    let t = stress::table(&s, &a);
    let id = a.plots[0].get("I(V1)").unwrap().values[0].abs();
    assert!(id > 1e-6);
    let p = row(&t, "M1", "Power");
    assert!((p.value.unwrap() - 10. * id).abs() < 1e-3 * 10. * id && p.answer == Answer::Held, "{p:#?}");
    assert_eq!(row(&t, "M1", "VDS").answer, Answer::Crossed, "10 V of 12 V is 83 %");
    // The rating goes with the part when it gets another name, and out of the sheet when it is emptied.
    stress::renamed(&mut s, "M1", "M7");
    assert!(s.write().contains("!* rating M7 Vds=12 Pd=1.4"));
    stress::renamed(&mut s, "M7", "M1");
    rate(&mut s, "M1", "Pd", "");
    rate(&mut s, "M1", "Vds", "");
    assert!(!s.write().contains("rating"), "{}", s.write());
}

/// A person wrote the lines by hand: a rating that Voltage does not read stays, and two lines for one part become one answer.
#[test]
fn typing_a_rating_keeps_what_stands_beside_it_and_settles_two_lines() {
    let parts: &[(&str, &str, &str, &[&str])] = &[("voltage", "V1", "10", &["d", "0"]), ("voltage", "V2", "5", &["g", "0"]), ("nmos", "M1", "", &["d", "g", "0"])];
    let mut s = sheet(parts, &["* rating M1 Vgs=20 Vds=30", "* derate 80", "* rating M1 Vds=40 Pd=1", "* derate 60"]);
    let vds = |s: &Sheet| {
        let i = at(s, "M1");
        let Item::Part(p) = &s.items[i] else { panic!() };
        stress::rating_text(s, i, &stress::ratings_of(p)[0])
    };
    assert_eq!(vds(&s), "30 and 40");
    rate(&mut s, "M1", "Vds", "25");
    assert!(s.write().contains("!* rating M1 Vgs=20 Vds=25") && s.write().contains("!* rating M1 Pd=1"), "{}", s.write());
    assert!(stress::derate(&s).is_err() && why(row(&table(&s), "M1", "VDS")).contains("80 and 60"), "that leaves open what is allowed");
    stress::set_derate(&mut s, "70");
    assert_eq!(stress::derate(&s), Ok(0.7));
    assert_eq!(row(&table(&s), "M1", "VDS").answer, Answer::Held, "10 V of 25 V");
    // The line that is left empty goes, and the one with a key of somebody else stays.
    rate(&mut s, "M1", "Pd", "");
    rate(&mut s, "M1", "Vds", "");
    assert_eq!(s.write().matches("* rating M1").count(), 1, "{}", s.write());
    assert!(s.write().contains("!* rating M1 Vgs=20"));
}

/// 12 V on 100 ohm and a Zener diode of 5.1 V: about 67 mA, from the cathode to the anode. That is no "0 mA forward".
#[test]
fn the_current_of_a_zener_diode_counts_although_it_goes_backwards() {
    let mut s = sheet(&[("voltage", "V1", "12", &["a", "0"]), ("res", "R1", "100", &["a", "b"]), ("zener", "D1", "Zener5V1", &["0", "b"])], &[]);
    rate(&mut s, "D1", "If", "20m");
    let t = table(&s);
    let d = row(&t, "D1", "Average current");
    assert!((0.06..0.072).contains(&d.value.unwrap()) && d.answer == Answer::Crossed, "{d:#?}");
    rate(&mut s, "D1", "If", "0.2");
    assert_eq!(row(&table(&s), "D1", "Average current").answer, Answer::Held);
}

/// 1 k and 500 ohm at 10 V: 100 mW and 200 mW.
#[test]
fn with_a_step_the_worst_run_is_shown_and_named() {
    let mut s = sheet(&[("voltage", "V1", "10", &["a", "0"]), ("res", "R1", "{R}", &["a", "0"])], &[".step param R list 1k 500"]);
    rate(&mut s, "R1", "pwr", "0.2");
    let t = table(&s);
    let r = row(&t, "R1", "Power");
    assert!((r.value.unwrap() - 0.2).abs() < 1e-6 && r.answer == Answer::Crossed, "{r:#?}");
    assert_eq!(r.step.as_deref(), Some("R=500"));
}

#[test]
fn what_cannot_be_held_is_not_checked_and_the_first_line_says_so() {
    // Over frequency there are no volts in time.
    let mut s = sheet(&[("voltage", "V1", "0 AC 1", &["a", "0"]), ("res", "R1", "1k", &["a", "b"]), ("cap", "C1", "1n", &["b", "0"])], &[".ac dec 5 10 1Meg"]);
    rate(&mut s, "R1", "pwr", "0.25");
    let t = table(&s);
    assert!(why(row(&t, "R1", "Power")).contains("over frequency") && t.headline().starts_with("Not checked. "), "{t:#?}");
    // A rating, or a share, that is no number.
    let mut s = sheet(&[("voltage", "V1", "10", &["a", "0"]), ("res", "R1", "1k", &["a", "0"])], &["* rating M9 Vds=30"]);
    rate(&mut s, "R1", "pwr", "much");
    let t = table(&s);
    assert_eq!(why(row(&t, "R1", "Power")), "Its rating \"much\" is no number over 0.");
    assert!(t.headline().starts_with("Nothing is checked"), "{}", t.headline());
    assert_eq!(t.notes, ["The line \"* rating M9 Vds=30\" names no part of this drawing."]);
    stress::set_derate(&mut s, "a lot");
    assert!(stress::derate(&s).is_err());
    let t = table(&s);
    assert!(why(row(&t, "R1", "Power")).contains("no percentage") && t.failed() == 0, "{t:#?}");
    // Two that differ.
    let mut s = sheet(&[("voltage", "V1", "10", &["a", "0"]), ("res", "R1", "1k", &["a", "0"])], &[]);
    let i = at(&s, "R1");
    if let Item::Part(p) = &mut s.items[i] {
        p.set("SpiceLine", "pwr=0.25 pwr=0.1");
    }
    assert!(why(row(&table(&s), "R1", "Power")).contains("0.25 and 0.1"));
    // A drawing that cannot be worked out.
    let s = sheet(&[("voltage", "V1", "10", &["a", "0"]), ("res", "R1", "", &["a", "0"])], &[]);
    let t = stress::table(&s, &work(&s, "t", None, &AtomicBool::new(false)));
    assert!(t.headline().starts_with("Not checked. The drawing was not worked out"), "{}", t.headline());
}

/// A rating is for the reader. It changes no number of the simulator, blocks no limit, and is in the file.
#[test]
fn ratings_change_no_answer_and_come_back_from_the_file() {
    let plain = voltage::samples::SAMPLES.iter().find(|s| s.id == "rectifier").unwrap().sheet();
    let mut s = plain.clone();
    for (name, key, text) in [("C1", "V", "25"), ("C1", "Irms", "1.2"), ("R1", "pwr", "0.25"), ("D1", "Vr", "1000"), ("D1", "If", "1")] {
        rate(&mut s, name, key, text);
    }
    stress::set_derate(&mut s, "70");
    let (a, b) = (worked(&plain), worked(&s));
    assert_ne!(a.netlist, b.netlist);
    // A rating is a line of the netlist, so the model may stand on another line of it. Nothing else may differ.
    let rest = |r: Run| {
        let models: Vec<String> = r.models.iter().map(|m| m.split(", line ").next().unwrap_or_default().to_string()).collect();
        assert_eq!(models, ["Used from the drawing's own text: model 1N4007 (D"]);
        Run { netlist: String::new(), models, ..r }
    };
    assert_eq!(rest(a), rest(b));
    let back = Sheet::read(&s.bytes()).unwrap();
    assert_eq!(back, s);
    assert_eq!(stress::derate(&back), Ok(0.7));
    assert_eq!(stress::table(&back, &worked(&back)), stress::table(&s, &worked(&s)));
}
