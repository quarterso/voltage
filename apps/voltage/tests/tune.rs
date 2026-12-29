//! Added curves and the line of what changed, held against numbers by hand.

use std::sync::atomic::AtomicBool;

use quarter_schematic::{Item, Placed, Sheet};
use voltage::tune;
use voltage::work::{Answer, work};

fn sample(id: &str) -> Sheet {
    voltage::samples::SAMPLES.iter().find(|s| s.id == id).unwrap().sheet()
}

fn worked(s: &Sheet) -> Answer {
    let a = work(s, "t", None, &AtomicBool::new(false));
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    a
}

fn part<'a>(s: &'a mut Sheet, name: &str) -> &'a mut Placed {
    s.items.iter_mut().find_map(|i| match i { Item::Part(p) if p.name() == name => Some(p), _ => None }).unwrap()
}

/// At every point it is the one less the other, and the power of R1 is its voltage times its current: V² / R.
#[test]
fn a_difference_and_a_power_are_right_at_every_point() {
    let a = worked(&sample("rlc"));
    let p = tune::front(&a).unwrap();
    let (i, o) = (p.get("V(in)").unwrap(), p.get("V(out)").unwrap());
    let d = tune::added(&a, "V(in,out)").unwrap();
    assert_eq!((d.len(), d[0].0.as_str(), d[0].1.title), (1, "V(in,out)", "Transient"));
    assert!(d[0].1.x == p.x);
    let s = &d[0].1.series[0];
    assert_eq!((s.unit, s.values.len()), ("V", p.x.len()));
    assert!(s.values.iter().zip(i.values.iter().zip(&o.values)).all(|(d, (i, o))| *d == i - o));
    let w = &tune::added(&a, "V(in,out)*I(R1)").unwrap()[0].1.series[0];
    let r = p.get("I(R1)").unwrap();
    assert_eq!(w.unit, "W");
    assert!(w.values.iter().zip(s.values.iter().zip(&r.values)).all(|(w, (v, i))| *w == v * i));
}

#[test]
fn a_name_that_is_not_there_gives_words_and_no_curve() {
    let a = worked(&sample("rlc"));
    let why = tune::added(&a, "V(in,out)*I(R9)").unwrap_err();
    assert!(why.starts_with("I(R9) is not in this run. It has ") && why.contains("V(out)") && why.contains("I(R1)"), "{why}");
    let p = tune::front(&a).unwrap();
    assert_eq!(tune::same_as(p, "v(OUT)").as_deref(), Some("V(out)"));
    assert_eq!(tune::same_as(p, "V(in,out)"), None);
    assert_eq!(tune::formula(" V( in, out ) * I(R1) "), "V(in,out)*I(R1)");
}

/// With `.step` there is one for each run, on the points of that run.
#[test]
fn a_step_gives_one_for_each_run_on_its_own_points() {
    let mut s = sample("rlc");
    part(&mut s, "R1").set("Value", "{R}");
    s.items.push(Item::Text { at: (0, 900), text: ".step param R list 100 200 400".into(), command: true, look: "Left 2".into() });
    let a = worked(&s);
    let p = tune::front(&a).unwrap();
    let all = a.curves_of(p);
    let d = tune::added(&a, "V(in,out)").unwrap();
    assert_eq!(d.len(), 3, "{:?}", d.iter().map(|d| &d.0).collect::<Vec<_>>());
    for (name, plot) in &d {
        let step = name.strip_prefix("V(in,out)").unwrap();
        assert!(step.starts_with(" [R=") && step.ends_with(']'), "{name}");
        let of = |n: &str| all.iter().find(|c| c.0 == format!("{n}{step}")).unwrap();
        let (i, o) = (of("V(in)"), of("V(out)"));
        assert!(plot.x == i.1.x && plot.x == o.1.x, "{name} is on the points of its run");
        assert_eq!(plot.series[0].name, *name);
        assert!(plot.series[0].values.iter().zip(i.2.values.iter().zip(&o.2.values)).all(|(d, (i, o))| *d == i - o), "{name}");
    }
}

#[test]
fn a_drawing_at_rest_has_no_added_curve() {
    let a = worked(&sample("divider"));
    assert!(tune::added(&a, "V(in,out)").unwrap_err().contains("at rest"));
}

#[test]
fn the_line_of_what_changed_has_the_values_and_the_commands() {
    let was = sample("rlc");
    let mut now = was.clone();
    assert_eq!(tune::difference(&was, &now), "This run is kept as 'before'. No value is different now.");
    part(&mut now, "R1").set("Value", "150");
    assert_eq!(tune::difference(&was, &now), "Before: R1 100. Now: R1 150.");
    let (i, p) = now.parts().find(|(_, p)| p.name() == "R1").unwrap();
    let power = &voltage::stress::ratings_of(p)[0];
    voltage::stress::set_rating(&mut now, i, power, "1");
    assert_eq!(tune::difference(&was, &now), "Before: R1 100. Now: R1 150.", "a rating changes no curve");
    part(&mut now, "R1").set("SpiceLine", "tol=5");
    assert_eq!(tune::difference(&was, &now), "Before: R1 100. Now: R1 150.", "a tolerance changes no curve");
    // LTspice's fourth line is in the netlist, so a change of it is a change.
    let mut more = was.clone();
    part(&mut more, "C1").set("SpiceLine2", "Rser=5");
    assert_eq!(tune::difference(&was, &more), "Before: C1 10n. Now: C1 10n Rser=5.");
    now.items.push(Item::Text { at: (0, 900), text: ".ic V(out)=0.5\n* a comment".into(), command: true, look: "Left 2".into() });
    assert_eq!(tune::difference(&was, &now), "Before: R1 100. Now: R1 150, .ic V(out)=0.5.");
    now.items.retain(|i| !matches!(i, Item::Part(p) if p.name() == "C1"));
    assert_eq!(tune::difference(&was, &now), "Before: R1 100, C1 10n. Now: R1 150, no C1, .ic V(out)=0.5.");
}

/// The values of E24 around 4.7 are 4.3 and 5.1, and behind 9.1 comes 10. The letter stays while it can.
#[test]
fn a_value_goes_to_the_next_of_its_series() {
    let go = |t: &str, up: bool, n: usize| tune::stepped(t, up, n).unwrap_or_else(|w| panic!("{t}: {w}"));
    for (from, up, to) in [("4.7k", true, "5.1k"), ("4.7k", false, "4.3k"), ("9.1k", true, "10k"), ("10k", false, "9.1k"), ("150n", true, "160n"), ("150n", false, "130n"), ("100", true, "110"), ("5k", true, "5.1k"), ("5k", false, "4.7k"), ("1Meg", true, "1.1Meg"), ("4.7uF", true, "5.1uF"), ("0.1u", true, "0.11u"), ("10000", true, "11000"), ("910", true, "1k"), ("910n", true, "1u"), ("1k", false, "910"), ("1n", false, "910p"), ("1e3", true, "1.1k"), ("4.7m", true, "5.1m")] {
        assert_eq!(go(from, up, 24), to, "{from} {up}");
        // What is written is read as what was meant: one step of the series, and no other size.
        let (a, b) = (quarter_spice::parse_number(from).unwrap(), quarter_spice::parse_number(to).unwrap());
        assert!((b / a - 1.).abs() < 0.16, "{from} to {to}");
    }
    assert_eq!(go("100", true, 96), "102");
    assert_eq!(go("4.7k", true, 96), "4.75k");
    assert_eq!(go("4.7k", false, 96), "4.64k");
    // Up and down again is where it began, for a value of the series.
    for v in ["1k", "2.2k", "4.7k", "8.2k", "150n"] {
        assert_eq!(go(&go(v, true, 24), false, 24), v);
    }
    for (t, word) in [("", "no value"), ("{R}", "a formula"), ("mc(1k,0.05)", "a formula"), ("2N2222", "no plain number"), ("1N4148", "no plain number"), ("4k7", "no plain number"), ("0", "over 0"), ("-5", "over 0")] {
        assert!(tune::stepped(t, true, 24).unwrap_err().contains(word), "{t}: {:?}", tune::stepped(t, true, 24));
    }
}
