//! Worst case in the window: every part at the ends of its tolerance, against hand formulas.

use std::sync::atomic::{AtomicBool, Ordering};

use quarter_report::limits::{Answer, Limit};
use quarter_schematic::{Item, Placed, Sheet, Turn};
use voltage::sim_check::read_lines;
use voltage::spread::{self, Check, Usual, Worst};

fn sample(id: &str) -> Sheet {
    voltage::samples::SAMPLES.iter().find(|s| s.id == id).unwrap().sheet()
}

fn limits(text: &str) -> Vec<Limit> {
    let (l, bad) = read_lines(text);
    assert!(bad.is_empty(), "{bad:?}");
    l.all
}

fn all_runs(mut c: Check) -> Worst {
    let go = AtomicBool::new(false);
    while c.next(&go) {}
    c.finish()
}

fn worst(s: &Sheet, text: &str, usual: Usual) -> Worst {
    all_runs(Check::new(s.clone(), "t".into(), None, limits(text), 0, usual).unwrap())
}

fn part<'a>(s: &'a mut Sheet, name: &str) -> &'a mut Placed {
    s.items.iter_mut().find_map(|i| match i { Item::Part(p) if p.name() == name => Some(p), _ => None }).unwrap()
}

fn command(text: &str) -> Item {
    Item::Text { at: (0, 900), text: text.into(), command: true, look: "Left 2".into() }
}

/// 1 k and 1 uF with 1 % and 10 %: by hand 1 ms x 0.99 x 0.90 = 0.891 ms, and 1 ms x 1.01 x 1.10 = 1.111 ms.
#[test]
fn the_worked_example_passes_as_drawn_and_fails_in_the_worst_case() {
    let s = sample("rc-limits");
    let before = s.bytes();
    let w = worst(&s, "", Usual::default());
    assert_eq!(s.bytes(), before, "the drawing is not changed");
    assert_eq!((w.runs, w.planned, w.stopped), (1 + 4 + 4 + 32, 41, false));
    let t = w.rows.iter().find(|r| r.place == "t63").unwrap();
    assert_eq!((t.drawn_answer.clone(), &t.answer), (Some(Answer::Held), &Answer::Crossed), "{t:#?}");
    let (low, high) = (t.lowest.clone().unwrap(), t.highest.clone().unwrap());
    assert!((low.0 - 0.891e-3).abs() < 5e-6 && (high.0 - 1.111e-3).abs() < 5e-6, "{} {}", low.0, high.0);
    // R1 is the first part of the two, C1 the second.
    assert_eq!(w.parts.vary.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["R1", "C1"]);
    assert_eq!((low.1, high.1), (vec![-1., -1.], vec![1., 1.]));
    assert_eq!(t.worst_with, "R1 +1 %, C1 +10 %");
    assert_eq!(t.moved_words(&w.parts.vary), "C1 91 %, R1 9 %");
    assert_eq!(w.parts.still.iter().map(|x| (x.name.as_str(), x.why)).collect::<Vec<_>>(), [("V1", "a source")]);
    assert!(w.headline().contains("of 2 checks failed in the worst case"), "{}", w.headline());
    assert!(w.how().contains("at random only: 32 runs from seed 1"), "{}", w.how());
    let v = w.verdicts();
    assert!(v.iter().any(|v| v.place == ["t63, worst case"] && v.found == "1.11 ms, at R1 +1 %, C1 +10 %"), "{v:#?}");
}

#[test]
fn a_tighter_capacitor_holds_in_every_run_and_says_what_was_not_tried() {
    let mut s = sample("rc-limits");
    spread::set_own(part(&mut s, "C1"), "5");
    let w = worst(&s, "", Usual::default());
    let t = w.rows.iter().find(|r| r.place == "t63").unwrap();
    assert_eq!(t.answer, Answer::Held, "{t:#?}");
    assert!(w.parts.vary[1].own && w.parts.vary[1].tol == 0.05);
    // With only the limit that holds, the first line says so.
    s.items.retain(|i| !matches!(i, Item::Text { text, .. } if text.contains("limit vtop")));
    let w = worst(&s, "", Usual::default());
    assert_eq!(w.headline(), "Held in all 41 runs");
}

/// 10 V over 1 k and 2.2 k. The output is highest with R1 low and R2 high: 10 x 2.222 / (0.99 + 2.222).
#[test]
fn a_divider_of_two_one_percent_resistors_is_the_hand_formula_at_both_ends() {
    let w = worst(&sample("divider"), "V(out) value 6.8..7 V", Usual::default());
    let r = &w.rows[0];
    let by_hand = |a: f64, b: f64| 10. * 2.2 * b / (a + 2.2 * b);
    assert!((r.lowest.as_ref().unwrap().0 - by_hand(1.01, 0.99)).abs() < 1e-6, "{r:#?}");
    assert!((r.highest.as_ref().unwrap().0 - by_hand(0.99, 1.01)).abs() < 1e-6, "{r:#?}");
    assert_eq!(r.answer, Answer::Held);
    // The same with a limit that only the corner crosses.
    let w = worst(&sample("divider"), "V(out) value 6.84..7 V", Usual::default());
    assert_eq!((w.rows[0].drawn_answer.clone(), w.rows[0].answer.clone()), (Some(Answer::Held), Answer::Crossed));
    assert_eq!(w.rows[0].worst_with, "R1 +1 %, R2 \u{2212}1 %");
}

#[test]
fn what_gave_no_value_or_was_stopped_is_not_checked_and_never_held() {
    // A curve that reaches 3.1606 V in 1.0 ms with the values as drawn, and never does when the run ends at 1.05 ms and the
    // parts are 11 % slow.
    let mut s = sample("rc-limits");
    s.items.retain(|i| !matches!(i, Item::Text { text, .. } if text.contains("vtop") || text.contains(".tran 20m") || text.contains("* limit")));
    s.items.push(command(".tran 1.05m"));
    let w = worst(&s, "t63 value 0.5..2 ms", Usual::default());
    let r = &w.rows[0];
    assert_eq!(r.drawn_answer, Some(Answer::Held));
    assert!(matches!(&r.answer, Answer::NotChecked(why) if why.contains("not found") && why.contains("C1 +10 %")), "{r:#?}");
    assert!(w.headline().starts_with("Not everything was checked"), "{}", w.headline());
    // Stopped after five runs.
    let go = AtomicBool::new(false);
    let mut c = Check::new(sample("divider"), "t".into(), None, limits("V(out) value 0..10 V"), 0, Usual::default()).unwrap();
    assert_eq!(c.progress(), (0, 41));
    for _ in 0..5 {
        assert!(c.next(&go));
    }
    go.store(true, Ordering::Relaxed);
    assert!(!c.next(&go));
    let w = c.finish();
    assert!(w.stopped && w.runs == 5);
    assert!(w.how().starts_with("The runs were not finished"), "no word of every combination: {}", w.how());
    assert!(matches!(&w.rows[0].answer, Answer::NotChecked(why) if why.contains("Stopped after 5 of 41")), "{:#?}", w.rows);
    // A line of the box that could not be read keeps the first line from saying that all held.
    let c = Check::new(sample("divider"), "t".into(), None, limits("V(out) value 0..10 V"), 1, Usual::default()).unwrap();
    assert!(all_runs(c).headline().contains("1 limit could not be read"));
}

#[test]
fn a_drawing_that_does_not_work_out_gives_no_verdict() {
    let mut s = sample("divider");
    s.items.push(command(".include nowhere.lib"));
    let w = worst(&s, "V(out) value 0..10 V", Usual::default());
    assert_eq!(w.runs, 1);
    assert!(matches!(&w.rows[0].answer, Answer::NotChecked(why) if why.contains("was not worked out")), "{:#?}", w.rows);
    assert!(w.how().starts_with("The runs were not finished"), "{}", w.how());
}

#[test]
fn it_is_refused_where_it_could_give_no_answer() {
    let new = |s: &Sheet, text: &str| Check::new(s.clone(), "t".into(), None, limits(text), 0, Usual::default()).err().unwrap_or_default();
    assert_eq!(new(&sample("divider"), ""), spread::NO_LIMIT);
    let limit = "V(out) value 0..10 V";
    let mut s = sample("divider");
    part(&mut s, "R1").set("Value", "{mc(1k,0.05)}");
    assert!(new(&s, limit).contains("tolerance of its own"), "{}", new(&s, limit));
    let mut s = sample("divider");
    s.items.push(command(".options worst"));
    assert!(new(&s, limit).contains("tolerance of its own"));
    let mut s = sample("divider");
    part(&mut s, "R1").set("SpiceLine", "tol=tight");
    assert!(new(&s, limit).contains("R1 is \"tight\""), "{}", new(&s, limit));
    let mut s = sample("divider");
    part(&mut s, "R1").set("SpiceLine", "tol=0");
    part(&mut s, "R2").set("Value", "{2k+200}");
    assert!(new(&s, limit).contains("No part of this drawing can be varied"));
}

#[test]
fn tolerances_are_read_as_ltspice_writes_them_and_the_others_are_named() {
    let mut s = sample("rectifier");
    part(&mut s, "R1").set("SpiceLine", "tol=5 pwr=0.1");
    part(&mut s, "C1").set("Value", "100 uF 20%");
    let p = spread::parts(&s, Usual::default());
    let got: Vec<(&str, f64, bool)> = p.vary.iter().map(|v| (v.name.as_str(), v.tol, v.own)).collect();
    assert_eq!(got, [("C1", 0.2, true), ("R1", 0.05, true)]);
    assert!((p.vary[0].value / 100e-6 - 1.).abs() < 1e-12, "{}", p.vary[0].value);
    assert_eq!(p.still_words(), "Not varied: V1 (a source), D1 (a diode).");
    let mut s = sample("divider");
    s.items.push(command("R9 out 0 1Meg\n.param x=1"));
    part(&mut s, "R1").set("Value", "{1k*x}");
    let p = spread::parts(&s, Usual::default());
    assert!(p.still_words().contains("R1 (its value is not one plain number)") && p.still_words().contains("R9 (written in a command)"), "{}", p.still_words());
    for (text, want) in [("5", Some(0.05)), ("0.1 %", Some(0.001)), ("5%", Some(0.05)), ("100", None), ("-5", None), ("", None), ("x", None)] {
        assert_eq!(spread::percent(text), want, "{text}");
    }
}

#[test]
fn a_tolerance_is_written_beside_what_the_part_says_already() {
    let mut p = Placed::new("res", (0, 0), Turn::default(), "R1", "1k");
    p.set("SpiceLine", "pwr=0.25");
    spread::set_own(&mut p, "5 %");
    assert_eq!((p.value(), p.get("SpiceLine")), ("1k", "pwr=0.25 tol=5"));
    spread::set_own(&mut p, "1");
    assert_eq!(p.get("SpiceLine"), "pwr=0.25 tol=1");
    spread::set_own(&mut p, "");
    assert_eq!(p.get("SpiceLine"), "pwr=0.25");
    p.set("Value", "1k Tol = 10 temp=5");
    spread::set_own(&mut p, "2");
    assert_eq!((p.value(), spread::own(&p)), ("1k temp=5 tol=2", Some(Ok(0.02))));
    // An empty one, half typed: the rating behind it is not its value, and stays.
    for line in ["tol= pwr=0.1", "tol = pwr = 0.1"] {
        let mut p = Placed::new("res", (0, 0), Turn::default(), "R1", "1k");
        p.set("SpiceLine", line);
        spread::set_own(&mut p, "5");
        assert!(p.get("SpiceLine").ends_with(" tol=5") && p.get("SpiceLine").starts_with("pwr"), "{}", p.get("SpiceLine"));
    }
}

/// Nine resistors in a row over one: not every corner is run, but all of them pushed the same way is.
#[test]
fn with_many_parts_all_of_them_are_pushed_the_same_way() {
    let mut s = Sheet::default();
    let mut put = |sym: &str, name: &str, value: &str, a: &str, b: &str| {
        let p = Placed::new(sym, (s.items.len() as i32 * 192, 0), Turn::default(), name, value);
        let pins = p.pins();
        s.items.extend([Item::Flag(pins[0], a.into()), Item::Flag(pins[1], b.into()), Item::Part(p)]);
    };
    put("voltage", "V1", "10", "a0", "0");
    for i in 0..9 {
        put("res", &format!("R{}", i + 1), "1k", &format!("a{i}"), &format!("a{}", i + 1));
    }
    put("res", "R10", "1k", "a9", "0");
    let w = worst(&s, "V(a9) value 0..2 V", Usual::default());
    let r = &w.rows[0];
    // By hand: 10 V x 1.01 / (1.01 + 9 x 0.99), and the other way round.
    assert!((r.highest.as_ref().unwrap().0 - 10.1 / (1.01 + 8.91)).abs() < 1e-6, "{r:#?}");
    assert!((r.lowest.as_ref().unwrap().0 - 9.9 / (0.99 + 9.09)).abs() < 1e-6, "{r:#?}");
    assert!(w.how().contains("Not every combination of 10 parts was run"), "{}", w.how());
    assert!(r.worst_with.contains("more part"), "{}", r.worst_with);
    assert_eq!(w.runs, w.planned);
}

/// Dividers side by side, each with a limit of its own that other parts raise. Two pushed runs for each of 24 limits are 48,
/// more than are made, and the page then does not say that each limit had its own.
#[test]
fn with_very_many_limits_it_says_that_not_each_was_pushed() {
    let how = |dividers: usize| {
        let mut s = Sheet::default();
        let mut put = |sym: &str, name: &str, value: &str, a: &str, b: &str| {
            let p = Placed::new(sym, (s.items.len() as i32 * 192, 0), Turn::default(), name, value);
            let pins = p.pins();
            s.items.extend([Item::Flag(pins[0], a.into()), Item::Flag(pins[1], b.into()), Item::Part(p)]);
        };
        put("voltage", "V1", "10", "a", "0");
        for i in 0..dividers {
            put("res", &format!("R{}", 2 * i + 1), "1k", "a", &format!("m{i}"));
            put("res", &format!("R{}", 2 * i + 2), "1k", &format!("m{i}"), "0");
        }
        let lines: Vec<String> = (0..dividers).map(|i| format!("V(m{i}) value 4..6 V")).collect();
        let w = worst(&s, &lines.join("\n"), Usual::default());
        assert!(w.finished && w.rows.iter().all(|r| r.answer == Answer::Held), "{}", w.headline());
        w.how()
    };
    assert!(how(8).contains("pushed the same way for each limit"), "{}", how(8));
    assert!(how(24).contains("pushed the same way for some of the limits only"), "{}", how(24));
}

#[test]
fn the_worst_values_are_put_on_the_sheet_as_a_person_writes_them() {
    let s = sample("rc-limits");
    let vary = spread::parts(&s, Usual::default()).vary;
    let mut k = spread::keep(&s, &vary, &[1., 1.]);
    assert_eq!(part(&mut k, "R1").value(), "1.01k");
    assert_eq!(part(&mut k, "C1").value(), "1.1u");
}

#[test]
fn a_limit_knows_the_curves_that_it_is_about() {
    let n = "t\n.meas tran t63 WHEN V(out)=3.1606\n.meas tran p AVG V(in,out)*I(R1)\n.meas ac f WHEN vdb(out)=-3\n";
    assert_eq!(spread::curves_for(n, "t63"), ["V(out)"]);
    assert_eq!(spread::curves_for(n, "p"), ["V(in)", "V(out)", "I(R1)"]);
    assert_eq!(spread::curves_for(n, "f"), ["V(out)"]);
    assert_eq!(spread::curves_for(n, "V(out) [temp=85]"), ["V(out)"]);
    assert!(spread::curves_for(n, "gone").is_empty());
}
