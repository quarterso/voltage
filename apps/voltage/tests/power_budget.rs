//! The power budget of a board, from `rails.txt` beside the captures: each rail at its planned voltage, drawing its planned
//! current, and the total within the supply. The captures are made up here: 40 samples of 1 ms, each channel alternating
//! 0.2 % above and below its mean, so that the mean is exactly the number written. What cannot be judged is Not checked,
//! with the reason, and is never a pass.

use std::path::PathBuf;

use voltage::bench::{bench, limits, read_limits, Answer, Bench};
use voltage::bench_out;

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-power-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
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

/// Columns as (header with unit, mean). Every other sample is 0.2 % above the mean and every other 0.2 % below it.
fn csv(cols: &[(&str, f64)]) -> String {
    let head = cols.iter().fold("Time (s)".to_string(), |a, (n, _)| format!("{a},{n}"));
    (0..40).fold(head + "\n", |a, i| {
        let sign = if i % 2 == 0 { 1.002 } else { 0.998 };
        a + &format!("{:e}", f64::from(i) * 1e-3) + &cols.iter().map(|(_, m)| format!(",{}", m * sign)).collect::<String>() + "\n"
    })
}

const PLAN: &str = "rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0  efficiency 90 %\nrail 1V2  1.2 V ±2 %  max 300 mA  from 3V3  efficiency 85 %\nsupply 5V0  5.0 V  max 1.5 A\n";

/// 3V3 at 3.28 V drawing 0.200 A, 1V2 at 1.21 V drawing 0.250 A.
fn good() -> String {
    csv(&[("3V3 (V)", 3.28), ("I(3V3) (A)", 0.2), ("1V2 (V)", 1.21), ("1V2 current (A)", 0.25)])
}

fn held(files: &[(&str, &str)]) -> Bench {
    let f = Folder::new(files);
    let ask = limits(&read_limits(&f.0).unwrap()).unwrap();
    bench(&f.0, ask).unwrap()
}

/// The answer for one thing of one rail or supply.
fn one(b: &Bench, what: &str, of: &str) -> quarter_report::limits::Verdict {
    let all: Vec<_> = bench_out::verdicts(b).into_iter().map(|v| v.1).filter(|v| v.what == what && v.place[1] == of).collect();
    assert_eq!(all.len(), 1, "{what} {of}: {all:?}");
    all.into_iter().next().unwrap()
}

fn near(v: Option<f64>, want: f64) {
    assert!(v.is_some_and(|v| (v - want).abs() < 1e-6), "{v:?} is not {want}");
}

fn margin(v: &quarter_report::limits::Verdict) -> f64 {
    v.margin().expect("a margin").amount
}

fn not_checked(v: &quarter_report::limits::Verdict, word: &str) {
    assert!(matches!(&v.answer, Answer::NotChecked(w) if w.contains(word)), "{v:?} should be Not checked and say {word:?}");
}

#[test]
fn all_within_passes_with_its_margins_and_stands_after_the_other_limits() {
    // 3V3: 3.3 V ±3 % is 3.201 to 3.399 V. 3.28 V is 0.079 V above the low end (0.119 V below the high end), so +79 mV.
    // 1V2: ±2 % is 1.176 to 1.224 V. 1.21 V is 0.014 V below the high end, +14 mV.
    // Currents: 1V2 has no rail fed from it, so its 0.25 A under 0.3 A is +0.05 A. 3V3 draws 0.2 A itself and, downstream,
    // the input current of 1V2: 0.355882 W / 3.28 V = 0.108501 A. Together 0.308501 A under 0.45 A is +0.141499 A.
    // 1V2 takes in (1.21 x 0.25) / 0.85 = 0.3025 / 0.85 = 0.355882 W. 3V3 takes in (3.28 x 0.2 + 0.355882) / 0.9 =
    // (0.656 + 0.355882) / 0.9 = 1.124314 W. The supply allows 5.0 V x 1.5 A = 7.5 W: +6.375686 W.
    let b = held(&[("a.csv", &good()), ("rails.txt", PLAN), ("limits.txt", "3V3 max <= 3.6 V\n")]);
    assert_eq!(b.power_from, Some(1), "the limits of limits.txt stand first");
    assert_eq!(bench_out::verdicts(&b)[0].1.what, "Max");
    for (what, of, want) in [("Rail voltage", "3V3", 0.079), ("Rail voltage", "1V2", 0.014), ("Rail current", "3V3", 0.1414993), ("Rail current", "1V2", 0.05), ("Supply load", "5V0", 6.375686)] {
        let v = one(&b, what, of);
        assert_eq!(v.answer, Answer::Held, "{what} {of}: {v:?}");
        assert!((margin(&v) - want).abs() < 1e-6, "{what} {of}: margin {} is not {want}", margin(&v));
    }
    near(one(&b, "Rail voltage", "3V3").value, 3.28);
    near(one(&b, "Supply load", "5V0").value, 1.124314);
    assert!(one(&b, "Rail voltage", "3V3").found.contains("mean of 3V3 in a.csv"), "the source is said: {}", one(&b, "Rail voltage", "3V3").found);
    assert!(one(&b, "Rail current", "1V2").found.contains("1V2 current"), "{}", one(&b, "Rail current", "1V2").found);
    assert_eq!(b.exit(), 0);
    assert_eq!(b.files.len(), 1, "rails.txt is no capture, and is not named as one that was not read: {:?}", b.others);
    assert!(b.unnamed().is_empty(), "{:?}", b.unnamed());
}

/// The list of the person is called limits.txt.txt, as Notepad saves it, and 3V3 crosses its 3 V. The budget beside it passes,
/// and with that the folder ended with 0, all passed.
#[test]
fn a_budget_that_passes_does_not_hide_a_list_with_a_wrong_name() {
    let f = Folder::new(&[("a.csv", &good()), ("rails.txt", PLAN)]);
    let run = |args: &[&str]| {
        let o = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).args(["bench", "."]).args(args).current_dir(&f.0).output().unwrap();
        (o.status.code().unwrap(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, words) = run(&[]);
    assert_eq!(code, 0, "without a list the budget is all that is asked: {words}");
    std::fs::create_dir(f.0.join("limits")).unwrap();
    let (code, words) = run(&[]);
    assert_eq!(code, 0, "a folder with that name is no list: {words}");
    for name in ["limits.txt.txt", "limits.csv"] {
        std::fs::write(f.0.join(name), "3V3 max <= 3 V\n").unwrap();
        let (code, words) = run(&[]);
        assert!(code == 5 && words.contains(&format!("{name}: no limit in it was checked")), "{name}: {code} {words}");
        // Named, it is the list, and no capture that was not read, whatever its ending is.
        assert_eq!(run(&["--limits", name]).0, 3, "{name}");
        std::fs::write(f.0.join(name), "3V3 max <= 3.6 V\n").unwrap();
        let (code, words) = run(&["--limits", name]);
        assert_eq!(code, 0, "{name}: {words}");
        std::fs::remove_file(f.0.join(name)).unwrap();
    }
}

#[test]
fn a_rail_below_its_tolerance_fails_by_how_much() {
    // 3.10 V against 3.201 V (3.3 V - 3 %): 0.101 V below.
    let csv = csv(&[("3V3 (V)", 3.10), ("I(3V3) (A)", 0.2), ("1V2 (V)", 1.21), ("1V2 current (A)", 0.25)]);
    let b = held(&[("a.csv", &csv), ("rails.txt", PLAN)]);
    let v = one(&b, "Rail voltage", "3V3");
    assert_eq!(v.answer, Answer::Crossed);
    assert!((margin(&v) + 0.101).abs() < 1e-6, "{}", margin(&v));
    assert_eq!(b.exit(), 3);
}

#[test]
fn a_current_over_its_max_fails_by_how_much() {
    // 0.5 A of its own, and 0.108501 A downstream (0.355882 W / 3.28 V), is 0.608501 A against 450 mA: 0.158501 A over.
    let csv = csv(&[("3V3 (V)", 3.28), ("I(3V3) (A)", 0.5), ("1V2 (V)", 1.21), ("1V2 current (A)", 0.25)]);
    let b = held(&[("a.csv", &csv), ("rails.txt", PLAN)]);
    let v = one(&b, "Rail current", "3V3");
    assert_eq!(v.answer, Answer::Crossed);
    assert!((margin(&v) + 0.1585007).abs() < 1e-6, "{}", margin(&v));
    assert_eq!(b.exit(), 3);
}

#[test]
fn a_supply_over_through_two_levels_of_from_fails() {
    // The same loads as above, a supply of 5.0 V and 0.2 A, so 1.0 W. 5V0 feeds 3V3, 3V3 feeds 1V2: the total is
    // (3.28 x 0.2 + (1.21 x 0.25) / 0.85) / 0.9 = (0.656 + 0.355882) / 0.9 = 1.124314 W, 0.124314 W over.
    // Multiplying by the efficiency would give (0.656 + 0.3025 x 0.85) x 0.9 = 0.8, which is under, and dividing is right.
    let plan = PLAN.replace("max 1.5 A", "max 0.2 A");
    let b = held(&[("a.csv", &good()), ("rails.txt", &plan)]);
    let v = one(&b, "Supply load", "5V0");
    assert_eq!(v.answer, Answer::Crossed);
    near(v.value, 1.124314);
    assert!((margin(&v) + 0.124314).abs() < 1e-6, "{}", margin(&v));
    assert_eq!(b.exit(), 3);
}

#[test]
fn a_missing_efficiency_is_not_checked_and_never_a_pass() {
    // Take out the efficiency of 3V3: its input power is not known, and 100 % is not assumed, however far under 7.5 W it is.
    let plan = PLAN.replace("  efficiency 90 %", "");
    let b = held(&[("a.csv", &good()), ("rails.txt", &plan)]);
    let v = one(&b, "Supply load", "5V0");
    not_checked(&v, "3V3 has no efficiency");
    assert_eq!(v.value, None);
    assert_eq!(one(&b, "Rail voltage", "3V3").answer, Answer::Held, "what does not need the efficiency is still checked");
    assert_eq!(b.exit(), 5);
    // The same for a rail further down.
    let plan = PLAN.replace("  efficiency 85 %", "");
    not_checked(&one(&held(&[("a.csv", &good()), ("rails.txt", &plan)]), "Supply load", "5V0"), "1V2 has no efficiency");
}

#[test]
fn a_from_that_names_nothing_is_not_checked() {
    let plan = PLAN.replace("from 3V3", "from 3V9");
    let b = held(&[("a.csv", &good()), ("rails.txt", &plan)]);
    not_checked(&one(&b, "Rail input", "1V2"), "3V9");
    not_checked(&one(&b, "Supply load", "5V0"), "3V9");
    assert_eq!(b.exit(), 5);
}

#[test]
fn a_loop_in_from_is_refused_with_its_line_and_never_hangs() {
    // Within 2 s, or the test fails: a loop must not be followed round for ever.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let plan = "rail 3V3  3.3 V ±3 %  max 450 mA  from 1V2  efficiency 90 %\nrail 1V2  1.2 V ±2 %  max 300 mA  from 3V3  efficiency 85 %\nsupply 5V0  5.0 V  max 1.5 A\n";
        let f = Folder::new(&[("a.csv", &good()), ("rails.txt", plan)]);
        let e = bench(&f.0, limits("").unwrap()).unwrap_err();
        let own = voltage::power::parse("rail X 1 V ±1 % max 1 A from X\n").unwrap_err();
        tx.send((e, own)).ok();
    });
    let (e, own) = rx.recv_timeout(std::time::Duration::from_secs(2)).expect("the loop was followed for ever");
    assert!(e.contains("rails.txt line ") && e.contains("circle") && e.contains("rail "), "{e}");
    assert!(e.contains("line 2") || e.contains("line 1"), "{e}");
    assert!(own.contains("line 1") && own.contains("circle"), "{own}");
}

#[test]
fn a_rail_counts_the_input_current_of_the_rails_fed_from_it_through_a_chain() {
    // 12V supply (24 W at 2 A) > 5V0 > 3V3 > 1V2. Measured: 1V2 1.20 V and 0.25 A, 3V3 3.30 V and 0.10 A, 5V0 5.00 V and 0.05 A
    // of their own. Efficiencies: 1V2 80 %, 3V3 85 %, 5V0 90 %.
    // 1V2 takes in 1.2 x 0.25 / 0.8 = 0.375 W.
    // 3V3: downstream 0.375 / 3.3 = 0.113636 A, so 0.10 + 0.113636 = 0.213636 A. It takes in (3.3 x 0.1 + 0.375) / 0.85 =
    // 0.705 / 0.85 = 0.829412 W.
    // 5V0: downstream 0.829412 / 5.0 = 0.165882 A, so 0.05 + 0.165882 = 0.215882 A, +0.784118 A under 1.0 A. It takes in
    // (5.0 x 0.05 + 0.829412) / 0.9 = 1.079412 / 0.9 = 1.199346 W, which is what the supply gives: 24 - 1.199346 = +22.800654 W.
    let plan = "rail 5V0  5.0 V ±5 %  max 1 A  from 12V  efficiency 90 %\nrail 3V3  3.3 V ±3 %  max 600 mA  from 5V0  efficiency 85 %\nrail 1V2  1.2 V ±2 %  max 400 mA  from 3V3  efficiency 80 %\nsupply 12V  12 V  max 2 A\n";
    let csv = csv(&[("5V0 (V)", 5.0), ("I(5V0) (A)", 0.05), ("3V3 (V)", 3.3), ("I(3V3) (A)", 0.1), ("1V2 (V)", 1.2), ("I(1V2) (A)", 0.25)]);
    let b = held(&[("a.csv", &csv), ("rails.txt", plan)]);
    for (of, total, want) in [("1V2", 0.25, 0.15), ("3V3", 0.213636, 0.386364), ("5V0", 0.215882, 0.784118)] {
        let v = one(&b, "Rail current", of);
        assert_eq!(v.answer, Answer::Held, "{of}: {v:?}");
        near(v.value, total);
        assert!((margin(&v) - want).abs() < 1e-5, "{of}: {}", margin(&v));
    }
    let s = one(&b, "Supply load", "12V");
    near(s.value, 1.199346);
    assert!((margin(&s) - 22.800654).abs() < 1e-5, "{}", margin(&s));
    // The two columns of the table, and the page, the workbook and the JSON that carry them.
    let row = b.power_current.iter().find(|r| r.rail == "3V3").unwrap();
    near(row.own, 0.1);
    near(row.downstream, 0.113636);
    near(row.total, 0.213636);
    let page = quarter_report::page::page(&bench_out::report(&b, ""));
    assert!(page.contains("Downstream") && page.contains("Own"), "{page}");
    let json = bench_out::json(&b);
    let j = json["power"].as_array().unwrap().iter().find(|r| r["rail"] == "3V3").unwrap();
    assert!((j["own_current"].as_f64().unwrap() - 0.1).abs() < 1e-6 && (j["downstream_current"].as_f64().unwrap() - 0.113636).abs() < 1e-5);
    // What is downstream makes a rail fail that its own parts alone would not: 0.2 A is over 0.213636 A the other way.
    let tight = plan.replace("max 600 mA", "max 200 mA");
    let v = one(&held(&[("a.csv", &csv), ("rails.txt", &tight)]), "Rail current", "3V3");
    assert_eq!(v.answer, Answer::Crossed);
    assert!((margin(&v) + 0.013636).abs() < 1e-5, "{}", margin(&v));
}

#[test]
fn a_missing_efficiency_in_the_middle_of_a_chain_makes_the_rail_above_it_not_checked() {
    // 3V3 has no efficiency: what it takes in from 5V0 is not known, so 5V0's current and the supply are Not checked, and
    // say why. 3V3 itself is still checked (1V2 below it has one), and so is each voltage.
    let plan = "rail 5V0  5.0 V ±5 %  max 1 A  from 12V  efficiency 90 %\nrail 3V3  3.3 V ±3 %  max 600 mA  from 5V0\nrail 1V2  1.2 V ±2 %  max 400 mA  from 3V3  efficiency 80 %\nsupply 12V  12 V  max 2 A\n";
    let csv = csv(&[("5V0 (V)", 5.0), ("I(5V0) (A)", 0.05), ("3V3 (V)", 3.3), ("I(3V3) (A)", 0.1), ("1V2 (V)", 1.2), ("I(1V2) (A)", 0.25)]);
    let b = held(&[("a.csv", &csv), ("rails.txt", plan)]);
    not_checked(&one(&b, "Rail current", "5V0"), "3V3 has no efficiency");
    not_checked(&one(&b, "Supply load", "12V"), "3V3 has no efficiency");
    assert_eq!(one(&b, "Rail current", "3V3").answer, Answer::Held);
    assert_eq!(one(&b, "Rail voltage", "5V0").answer, Answer::Held);
    let row = b.power_current.iter().find(|r| r.rail == "5V0").unwrap();
    assert!(row.total.is_none() && row.downstream.is_none() && row.note.contains("3V3 has no efficiency"), "{row:?}");
    near(row.own, 0.05);
    assert_eq!(b.exit(), 5);
}

#[test]
fn a_rail_without_a_measurement_is_not_checked() {
    let csv = csv(&[("3V3 (V)", 3.28), ("I(3V3) (A)", 0.2)]);
    let b = held(&[("a.csv", &csv), ("rails.txt", PLAN)]);
    not_checked(&one(&b, "Rail voltage", "1V2"), "No voltage of 1V2 was measured");
    not_checked(&one(&b, "Rail current", "1V2"), "No current of 1V2 was measured");
    not_checked(&one(&b, "Supply load", "5V0"), "1V2");
    assert_eq!(b.exit(), 5);
    // A channel with no unit is not known to be volts.
    let bare = csv_without_units();
    not_checked(&one(&held(&[("a.csv", &bare), ("rails.txt", PLAN)]), "Rail voltage", "3V3"), "no unit");
}

fn csv_without_units() -> String {
    csv(&[("3V3", 3.28), ("I(3V3)", 0.2), ("1V2", 1.21), ("1V2 current", 0.25)])
}

#[test]
fn milliamps_and_amps_are_the_same_current() {
    // The capture writes mA, the plan writes mA and A, and the meter writes mA: 200 mA is 0.2 A.
    let mine = csv(&[("3V3 (V)", 3.28), ("I(3V3) (mA)", 200.), ("1V2 (V)", 1.21), ("1V2 current (A)", 0.25)]);
    let plan = PLAN.replace("max 450 mA", "max 0.45 A");
    let b = held(&[("a.csv", &mine), ("rails.txt", &plan)]);
    let v = one(&b, "Rail current", "3V3");
    // 0.2 A of its own and 0.108501 A downstream.
    near(v.value, 0.3085007);
    assert!((margin(&v) - 0.1414993).abs() < 1e-6);
    assert_eq!(v.most, Some(0.45));
    // 1V2 from the meter: 1.21 V and 250 mA in the lab table.
    let only = csv(&[("3V3 (V)", 3.28), ("I(3V3) (A)", 0.2)]);
    let lab = "Quantity,By hand,Measured\n1V2,,1.21 V\nI(1V2),,250 mA\n";
    let b = held(&[("a.csv", &only), ("rails.txt", PLAN), ("board.lab.csv", lab)]);
    assert_eq!(b.files.len(), 1, "the lab table is no capture");
    let v = one(&b, "Rail current", "1V2");
    near(v.value, 0.25);
    assert!(v.found.contains("meter row I(1V2) in board.lab.csv"), "{}", v.found);
    assert_eq!(one(&b, "Supply load", "5V0").answer, Answer::Held);
    // A meter row without a unit is not known to be a current.
    let lab = "Quantity,By hand,Measured\n1V2,,1.21 V\nI(1V2),,250\n";
    not_checked(&one(&held(&[("a.csv", &only), ("rails.txt", PLAN), ("board.lab.csv", lab)]), "Rail current", "1V2"), "no unit");
}

/// 3V3 draws 200 mA itself, from a meter without its error, and feeds 1V2: 1.21 V x 0.25 A / 0.85 / 3.3 V = 107.8 mA. The 10 %
/// of the meter of 1V2 make that uncertain by 10.8 mA, and 307.8 mA is 2.2 mA under 310 mA. The doubt is of 1V2.
#[test]
fn a_doubt_that_comes_from_a_rail_below_is_named_as_that() {
    let volts = csv(&[("3V3 (V)", 3.3), ("1V2 (V)", 1.21)]);
    let lab = "Quantity,By hand,Measured,Simulated,Meter ±\nI(3V3),,200.0 mA,,\nI(1V2),,250.0 mA,,10 %\n";
    let plan = PLAN.replace("450 mA", "310 mA");
    let v = one(&held(&[("a.csv", &volts), ("rails.txt", &plan), ("board.lab.csv", lab)]), "Rail current", "3V3");
    near(v.value.map(|v| (v * 1e4).round() / 1e4), 0.3078);
    not_checked(&v, "What the rails fed from 3V3 draw from it may be off by 1");
    assert!(!v.answer.why().contains("off by 0"), "{v:?}");
}

/// 3.39 V on a meter of 0.5 % + 2 digits is off by up to 0.01695 + 0.02 = 0.03695 V, and 3.3 V +3 % is 3.399 V: 0.009 V away.
#[test]
fn the_error_of_the_meter_counts_against_the_limits_of_a_rail() {
    let only = csv(&[("1V2 (V)", 1.21), ("1V2 current (A)", 0.25)]);
    let row = |meter: &str, volts: &str| {
        let lab = format!("Quantity,By hand,Measured,Simulated,Meter ±\n3V3,,{volts},,{meter}\nI(3V3),,200.0 mA,,1 % + 2\n");
        held(&[("a.csv", &only), ("rails.txt", PLAN), ("board.lab.csv", &lab)])
    };
    not_checked(&one(&row("0.5 % + 2", "3.39 V"), "Rail voltage", "3V3"), "The meter may be off by");
    assert_eq!(one(&row("0.5 % + 2", "3.30 V"), "Rail voltage", "3V3").answer, Answer::Held);
    assert_eq!(one(&row("0.5 % + 2", "3.50 V"), "Rail voltage", "3V3").answer, Answer::Crossed);
    // Nothing in the column: the reading is taken as it is, and the row says so.
    let v = one(&row("", "3.39 V"), "Rail voltage", "3V3");
    assert!(v.answer == Answer::Held && v.found.contains("meter error not given"), "{v:?}");
    // 2 of what? It is not guessed.
    not_checked(&one(&row("2", "3.39 V"), "Rail voltage", "3V3"), "is not understood");
}

#[test]
fn a_line_that_cannot_be_read_names_its_number_and_refuses_all() {
    let plan = "# plan\nrail 3V3  3.3 V ±3 %  max 450  from 5V0\nsupply 5V0  5.0 V  max 1.5 A\n";
    let f = Folder::new(&[("a.csv", &good()), ("rails.txt", plan)]);
    let e = bench(&f.0, limits("").unwrap()).unwrap_err();
    assert!(e.contains("rails.txt line 2") && e.contains("rail 3V3") && e.contains("no unit"), "{e}");
    for (bad, why) in [("rail 3V3 3.3 V max 450 mA from 5V0", "tolerance is missing"), ("rail 3V3 3.3 V ±3 % max 450 mA", "from is missing"), ("rail 3V3 3.3 V ±3 % max 450 mA from 5V0 efficiency 120 %", "efficiency"), ("supply 5V0 5 V max 1.5 A from X", "supply has"), ("pump 3V3", "starts with rail or supply")] {
        let e = voltage::power::parse(&format!("supply 12V 12 V max 1 A\n{bad}\n")).unwrap_err();
        assert!(e.contains("line 2") && e.contains(why), "{bad}: {e}");
    }
    assert!(voltage::power::parse(&format!("{PLAN}rail 1V2 1 V ±1 % max 1 A from 5V0\n")).unwrap_err().contains("1V2 is named twice"));
}

#[test]
fn the_page_the_table_and_the_json_carry_the_budget() {
    let plan = PLAN.replace("max 450 mA", "max 150 mA");
    let b = held(&[("a.csv", &good()), ("rails.txt", &plan)]);
    let r = bench_out::report(&b, "");
    let page = quarter_report::page::page(&r);
    assert!(page.contains("Rail current") && page.contains("Supply load") && page.contains("rails.txt"), "the Limits table has the budget");
    assert!(quarter_report::book::book(&r).is_ok());
    let json = bench_out::json(&b);
    let row = json["limits"].as_array().unwrap().iter().find(|l| l["what"] == "Rail current" && l["channel"] == "3V3").unwrap();
    assert_eq!(row["verdict"], "FAIL");
    assert_eq!(json["exit_code"], 3);
}

#[test]
fn without_rails_txt_nothing_changes() {
    let b = held(&[("a.csv", &good()), ("limits.txt", "3V3 max <= 3.6 V\n")]);
    assert_eq!((b.power_from, b.verdicts.len(), b.limits.all.len()), (None, 1, 1));
}

/// The total of a rail is its own current and its downstream, so its doubt is that of both. 1V2 takes in
/// 1.2 V x 0.818 A / 0.85 = 1.154824 W, which is 0.349947 A at 3.3 V, and with 3V3's own 0.1 A the total is 0.449947 A.
/// At 3 % the doubt is 3 mA of its own current, 0.069289 W / 3.3 V = 21.0 mA of the voltage and current of 1V2, and 3 % of
/// 0.349947 A = 10.5 mA of the voltage of 3V3: 34.5 mA. So 465 mA and 480 mA cannot be told, and 490 mA is held.
#[test]
fn a_rail_current_is_judged_with_the_doubt_of_its_downstream_too() {
    let plan = |max: &str| format!("rail 3V3  3.3 V ±3 %  max {max} mA  from 5V0  efficiency 90 %\nrail 1V2  1.2 V ±3 %  max 1.1 A  from 3V3  efficiency 85 %\nsupply 5V0  5.0 V  max 1.5 A\n");
    let c = csv(&[("3V3 (V)", 3.3), ("I(3V3) (A)", 0.1), ("1V2 (V)", 1.2), ("I(1V2) (A)", 0.818)]);
    let at = |max: &str| one(&held(&[("a.csv", &c), ("rails.txt", &plan(max)), ("limits.txt", "accuracy 3 %\n")]), "Rail current", "3V3");
    for max in ["465", "480"] {
        let v = at(max);
        near(v.value, 0.449947);
        not_checked(&v, "Too close");
    }
    assert_eq!(at("490").answer, Answer::Held);
}

const ONE_RAIL: &str = "rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0  efficiency 90 %\nsupply 5V0  5.0 V  max 1.5 A\n";

/// Two captures of one board, idle and under load: 3.30 V and 0.10 A, 3.05 V and 0.60 A. Under load the voltage is under
/// 3.201 V (3.3 V - 3 %) by 0.151 V and the current over 0.45 A by 0.15 A, whichever file is read first.
#[test]
fn every_capture_of_a_rail_is_held_and_the_worst_is_reported() {
    let idle = csv(&[("3V3 (V)", 3.30), ("I(3V3) (A)", 0.10)]);
    let load = csv(&[("3V3 (V)", 3.05), ("I(3V3) (A)", 0.60)]);
    for (first, second, worst) in [(&idle, &load, "b.csv"), (&load, &idle, "a.csv")] {
        let b = held(&[("a.csv", first), ("b.csv", second), ("rails.txt", ONE_RAIL)]);
        for (what, value, over) in [("Rail voltage", 3.05, 0.151), ("Rail current", 0.60, 0.15)] {
            let v = one(&b, what, "3V3");
            assert_eq!(v.answer, Answer::Crossed, "{what}: {v:?}");
            near(v.value, value);
            assert!((margin(&v) + over).abs() < 1e-6, "{what}: {}", margin(&v));
            assert!(v.found.contains(worst), "{}", v.found);
        }
        // The supply carries the heaviest load: 3.05 V x 0.60 A / 0.9 = 2.033333 W.
        near(one(&b, "Supply load", "5V0").value, 2.033333);
        assert_eq!(b.exit(), 3);
    }
}

/// The text with the last cell of its fifth row of samples blank.
fn holed(text: &str) -> String {
    text.lines().enumerate().map(|(i, l)| if i == 5 { format!("{},\n", l.rsplit_once(',').unwrap().0) } else { format!("{l}\n") }).collect()
}

#[test]
fn a_capture_of_a_rail_that_cannot_be_used_leaves_no_pass() {
    let good = csv(&[("3V3 (V)", 3.30), ("I(3V3) (A)", 0.10)]);
    let b = held(&[("a.csv", &good), ("b.csv", &holed(&good)), ("rails.txt", ONE_RAIL)]);
    not_checked(&one(&b, "Rail current", "3V3"), "b.csv");
    not_checked(&one(&b, "Supply load", "5V0"), "b.csv");
    assert_eq!(one(&b, "Rail voltage", "3V3").answer, Answer::Held);
    // A current that is over its max in another file is still a FAIL.
    let over = csv(&[("3V3 (V)", 3.30), ("I(3V3) (A)", 0.60)]);
    let b = held(&[("a.csv", &over), ("b.csv", &holed(&good)), ("rails.txt", ONE_RAIL)]);
    assert_eq!(one(&b, "Rail current", "3V3").answer, Answer::Crossed);
}

/// The current probe is set too sensitive: 0.08 A in a division, so its 8 bits end at 127 x 0.08 / 25 = 0.4064 A, and the
/// curve is flat there for three samples of four. Its mean, 0.3848 A, says nothing about a current of 0.7 A.
#[test]
fn a_clipped_current_is_not_checked_in_the_budget_as_in_the_limits() {
    let head = "Vertical Scale,I(3V3):0.08\nVertical Offset,I(3V3):0\nTime (s),3V3 (V),I(3V3) (A)\n";
    let csv = (0..40).fold(head.to_string(), |a, i| a + &format!("{:e},{},{}\n", f64::from(i) * 1e-3, 3.28 * if i % 2 == 0 { 1.002 } else { 0.998 }, if i % 4 == 0 { 0.32 } else { 0.4064 }));
    let b = held(&[("a.csv", &csv), ("rails.txt", ONE_RAIL), ("limits.txt", "I(3V3) mean <= 450 mA\n")]);
    let limit = bench_out::verdicts(&b)[0].1.clone();
    not_checked(&limit, "clipped");
    not_checked(&one(&b, "Rail current", "3V3"), "clipped");
    not_checked(&one(&b, "Supply load", "5V0"), "clipped");
}

/// 0.5 V in a division on 3V3: one ADC step is 20 mV. A mean of 3.21 V is 9 mV over the low end of 3.201 V, which is less
/// than two steps.
#[test]
fn a_voltage_within_two_adc_steps_of_its_edge_is_not_checked() {
    let head = "Vertical Scale,3V3:0.5\nVertical Offset,3V3:-3.2\nTime (s),3V3 (V),I(3V3) (A)\n";
    let csv = (0..40).fold(head.to_string(), |a, i| a + &format!("{:e},{},0.2\n", f64::from(i) * 1e-3, if i % 2 == 0 { 3.22 } else { 3.20 }));
    let b = held(&[("a.csv", &csv), ("rails.txt", ONE_RAIL)]);
    let v = one(&b, "Rail voltage", "3V3");
    near(v.value, 3.21);
    not_checked(&v, "two ADC steps");
    assert_eq!(one(&b, "Rail current", "3V3").answer, Answer::Held);
}

/// 40 rows of 3V3 and 5V0 from the functions of the row number.
fn table(head: &str, row: impl Fn(u32) -> String) -> String {
    (0..40).fold(format!("{head}\n"), |a, i| a + &format!("{:e},{}\n", f64::from(i) * 1e-3, row(i)))
}

/// b.csv reads 0.42 A in steps of 0.04 A: 0.42 + 0.08 is over 0.45 A. a.csv at 0.44 A in a fine step does not clear it.
#[test]
fn a_coarse_capture_beside_a_fine_one_is_not_a_pass() {
    let a = csv(&[("3V3 (V)", 3.30), ("I(3V3) (A)", 0.44)]);
    let b = table("Vertical Scale,I(3V3):1\nVertical Offset,I(3V3):0\nTime (s),3V3 (V),I(3V3) (A)", |i| format!("3.3,{}", if i % 2 == 0 { 0.40 } else { 0.44 }));
    let b = held(&[("a.csv", &a), ("b.csv", &b), ("rails.txt", ONE_RAIL)]);
    not_checked(&one(&b, "Rail current", "3V3"), "two ADC steps");
}

const CHAIN: &str = "rail 5V0  5.0 V ±3 %  max 450 mA  from VIN  efficiency 90 %\nrail 3V3  3.3 V ±3 %  max 1 A  from 5V0  efficiency 90 %\nsupply VIN  12 V  max 2 A\n";

/// 5V0 draws 0.1 A itself and 3.3 x 0.6 / 0.9 / 5 = 0.44 A for 3V3: 0.54 A, over 0.45 A. A ripple capture with AC coupling
/// (mean about 0 V) and one of the rail starting say nothing of its level.
#[test]
fn a_ripple_or_start_up_capture_is_no_level_of_a_rail() {
    let dc = csv(&[("5V0 (V)", 5.0), ("I(5V0) (A)", 0.1), ("3V3 (V)", 3.3), ("I(3V3) (A)", 0.6)]);
    let ripple = table("Time (s),3V3 (V)", |i| format!("{}", if i % 2 == 0 { 0.010 } else { -0.011 }));
    let start = table("Time (s),3V3 (V)", |i| format!("{}", if i < 20 { 0.0 } else { 3.3 }));
    let b = held(&[("a.csv", &dc), ("b.csv", &ripple), ("c.csv", &start), ("rails.txt", CHAIN)]);
    not_checked(&one(&b, "Rail voltage", "3V3"), "left out");
    let v = one(&b, "Rail current", "5V0");
    assert_eq!(v.answer, Answer::Crossed, "{v:?}");
    near(v.value, 0.54);
    // With nothing but the ripple there is no level, and no FAIL.
    let b = held(&[("b.csv", &ripple), ("rails.txt", CHAIN)]);
    not_checked(&one(&b, "Rail voltage", "3V3"), "AC coupling");
}

/// Cut at the top of 0.4064 A, the mean is at least 0.385 A: over a max of 300 mA it fails.
#[test]
fn a_current_cut_at_the_top_and_over_its_max_fails() {
    let head = "Vertical Scale,I(3V3):0.08\nVertical Offset,I(3V3):0\nTime (s),3V3 (V),I(3V3) (A)";
    let a = table(head, |i| format!("3.3,{}", if i % 4 == 0 { 0.32 } else { 0.4064 }));
    let b = held(&[("a.csv", &a), ("rails.txt", &ONE_RAIL.replace("450 mA", "300 mA"))]);
    assert_eq!(one(&b, "Rail current", "3V3").answer, Answer::Crossed);
}

/// A dead rail reads as ripple does, and a brownout that comes back reads as a start does: neither may pass, not with a
/// good meter row and not beside a good capture.
#[test]
fn a_capture_that_is_left_out_leaves_no_pass() {
    let dead = table("Time (s),3V3 (V)", |i| format!("{}", if i % 2 == 0 { 0.010 } else { -0.011 }));
    let meter = "Quantity,By hand,Measured\n3V3,,3.3 V\n";
    let b = held(&[("b.csv", &dead), ("m.lab.csv", meter), ("rails.txt", CHAIN)]);
    not_checked(&one(&b, "Rail voltage", "3V3"), "left out");
    let good = csv(&[("3V3 (V)", 3.3)]);
    let brownout = table("Time (s),3V3 (V)", |i| format!("{}", if i < 36 { 1.0 } else { 3.3 }));
    let b = held(&[("a.csv", &good), ("b.csv", &brownout), ("rails.txt", CHAIN)]);
    not_checked(&one(&b, "Rail voltage", "3V3"), "left out");
}

/// 3.30 V, and in a second row of the same rail 3.90 V. Only the first was read, and the rail passed.
#[test]
fn two_meter_rows_of_one_rail_that_differ_are_not_checked() {
    let only = csv(&[("1V2 (V)", 1.21), ("1V2 current (A)", 0.25)]);
    let with = |second: &str| {
        let lab = format!("Quantity,By hand,Measured\n3V3,,3.30 V\nI(3V3),,200 mA\n{second}\n");
        one(&held(&[("a.csv", &only), ("rails.txt", PLAN), ("board.lab.csv", &lab)]), "Rail voltage", "3V3")
    };
    not_checked(&with("V(3V3),,3.90 V"), "more than one meter row");
    assert_eq!(with("V(3V3),,3300 mV").answer, Answer::Held, "the same reading twice");
    assert_eq!(with("V(3V3),,").answer, Answer::Held, "a row that nobody filled in");
}

/// A rail that draws 10 A for five samples when it is switched on, and then 0 or 4 A. The periods alone have a mean of 0.8 A, and
/// the supply gave more: with the five samples it is over 0.83 A (worked out by the sum over all samples).
#[test]
fn a_current_when_a_rail_is_switched_on_counts_in_its_mean() {
    let amps = |i: usize| if i < 5 { 10. } else if i % 100 >= 80 { 4. } else { 0. };
    let all = (0..1000).map(amps).sum::<f64>() / 1000.;
    let t = (0..1000).fold("Time (s),3V3 (V),I(3V3) (A)\n".to_string(), |a, i| a + &format!("{:.5},{},{}\n", i as f64 * 1e-5, if i % 2 == 0 { 3.29 } else { 3.31 }, amps(i)));
    let b = held(&[("rails.txt", "rail 3V3  3.3 V ±3 %  max 0.82 A  from 5V0\nsupply 5V0  5.0 V  max 9 A\n"), ("a.csv", &t)]);
    assert!(b.rows.iter().any(|r| r.measured.is_some_and(|m| m.left_out.is_some() && m.mean < 0.81)), "{:?}", b.rows.iter().map(|r| r.measured).collect::<Vec<_>>());
    let v: Vec<_> = bench_out::verdicts(&b).into_iter().map(|v| v.1).filter(|v| v.unit == "A" && v.place[1].contains("3V3")).collect();
    assert!(all > 0.82 && !v.is_empty() && v.iter().all(|v| v.answer != Answer::Held), "{all} {v:?}");
}

/// A clamp on the wrong way round reads -0.9 A. That is under every max, so a rail at twice its limit passed, and its supply
/// with it: 3.3 V x 0.9 A / 0.9 = 3.3 W, which is 0.66 A of the 0.5 A that the supply has. Which way the current really
/// flowed cannot be told from the file, so it is no FAIL either.
#[test]
fn a_reversed_current_probe_is_never_a_pass_for_the_budget() {
    let plan = "rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0  efficiency 90 %\nsupply 5V0  5.0 V  max 0.5 A\n";
    let turned = csv(&[("3V3 (V)", 3.3), ("I(3V3) (A)", -0.9)]);
    let b = held(&[("a.csv", &turned), ("rails.txt", plan)]);
    not_checked(&one(&b, "Rail current", "3V3"), "the wrong way round");
    not_checked(&one(&b, "Supply load", "5V0"), "the wrong way round");
    assert_eq!(one(&b, "Rail voltage", "3V3").answer, Answer::Held);
    assert_eq!(b.exit(), 5);
    // The right way round, both fail.
    let b = held(&[("a.csv", &csv(&[("3V3 (V)", 3.3), ("I(3V3) (A)", 0.9)])), ("rails.txt", plan)]);
    assert_eq!((one(&b, "Rail current", "3V3").answer, one(&b, "Supply load", "5V0").answer), (Answer::Crossed, Answer::Crossed));
    // From a meter it is the same reading.
    let lab = "Quantity,By hand,Measured\n3V3,,3.30 V\nI(3V3),,-900 mA\n";
    let b = held(&[("a.csv", &csv(&[("other (V)", 1.)])), ("rails.txt", plan), ("m.lab.csv", lab)]);
    not_checked(&one(&b, "Rail current", "3V3"), "the wrong way round");
    not_checked(&one(&b, "Supply load", "5V0"), "the wrong way round");
}

/// Only the probe of the lower rail is reversed. Its power was taken off the rail above and off the supply, so two real
/// overloads passed: 0.4 A + (1.8 V x 0.3 A / 0.9) / 3.3 V = 0.58 A of 450 mA.
#[test]
fn a_reversed_probe_on_a_lower_rail_hides_nothing_above_it() {
    let plan = "rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0  efficiency 90 %\nrail 1V8  1.8 V ±3 %  max 400 mA  from 3V3  efficiency 90 %\nsupply 5V0  5.0 V  max 0.35 A\n";
    let with = |low: f64, own: f64| held(&[("a.csv", &csv(&[("3V3 (V)", 3.3), ("I(3V3) (A)", own), ("1V8 (V)", 1.8), ("I(1V8) (A)", low)])), ("rails.txt", plan)]);
    let right = with(0.3, 0.4);
    assert_eq!((one(&right, "Rail current", "3V3").answer, one(&right, "Supply load", "5V0").answer), (Answer::Crossed, Answer::Crossed));
    let b = with(-0.3, 0.4);
    for (what, of) in [("Rail current", "1V8"), ("Rail current", "3V3"), ("Supply load", "5V0")] {
        not_checked(&one(&b, what, of), "the wrong way round");
    }
    // A FAIL stands: with the lower rail counted the right way it is only further over.
    assert_eq!(one(&with(-0.3, 0.9), "Rail current", "3V3").answer, Answer::Crossed);
}

/// Three captures of one rail, and the clamp was turned round for one of them. The good ones do not speak for it.
#[test]
fn one_reversed_capture_among_good_ones_leaves_no_pass() {
    let plan = "rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0  efficiency 90 %\nsupply 5V0  5.0 V  max 0.5 A\n";
    let at = |i: f64| csv(&[("3V3 (V)", 3.3), ("I(3V3) (A)", i)]);
    let b = held(&[("a.csv", &at(0.2)), ("b.csv", &at(-0.9)), ("c.csv", &at(0.3)), ("rails.txt", plan)]);
    not_checked(&one(&b, "Rail current", "3V3"), "b.csv");
    not_checked(&one(&b, "Supply load", "5V0"), "b.csv");
}

/// An idle rail on a coarse probe reads a little below zero. Inside the doubt that is no reversed probe, but it may be one:
/// the rail then draws what is written with the sign turned, and the limit has to hold for that too.
#[test]
fn a_current_just_below_zero_is_judged_by_its_size_as_well() {
    let ask = |max: &str| {
        let plan = format!("rail 3V3  3.3 V ±3 %  max {max}  from 5V0  efficiency 90 %\nsupply 5V0  5.0 V  max 1 A\n");
        // 2 A in a division of 25 steps is 80 mA a step: the mean of -40 mA is within two steps of zero.
        let t = table("Vertical Scale,I(3V3):2\nVertical Offset,I(3V3):0\nTime (s),3V3 (V),I(3V3) (A)", |i| format!("{},{}", if i % 2 == 0 { 3.29 } else { 3.31 }, if i % 2 == 0 { 0. } else { -0.08 }));
        let b = held(&[("a.csv", &t), ("rails.txt", &plan)]);
        (one(&b, "Rail current", "3V3"), one(&b, "Supply load", "5V0").answer)
    };
    let (rail, supply) = ask("450 mA");
    assert_eq!((rail.answer, supply), (Answer::Held, Answer::Held));
    let (rail, _) = ask("150 mA");
    assert!(matches!(rail.answer, Answer::NotChecked(_)), "{rail:?}");
}

/// The probe is reversed and set too sensitive: 0.08 A in a division, so the curve is cut at -127 x 0.08 / 25 = -0.4064 A. No limit on
/// its max passes: with the sign turned the max is 0.4064 A or more, and nobody knows whether it is under 0.45 A. A meter row of
/// 200 mA stands in for the capture in the budget, and does not speak against what the capture shows.
#[test]
fn a_reversed_capture_that_cannot_be_used_is_not_covered_by_a_meter_row() {
    let plan = "rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0  efficiency 90 %\nsupply 5V0  5.0 V  max 0.5 A\n";
    let meter = |amps: &str| format!("Quantity,By hand,Measured\nI(3V3),,{amps}\n");
    let ask = |capture: &str, amps: &str| held(&[("a.csv", capture), ("m.lab.csv", &meter(amps)), ("rails.txt", plan), ("limits.txt", "I(3V3) max <= 450 mA\n")]);
    let head = |offset: &str| format!("Vertical Scale,I(3V3):0.08\nVertical Offset,I(3V3):{offset}\nTime (s),3V3 (V),I(3V3) (A)");
    let volts = |i: u32| 3.3 * if i % 2 == 0 { 1.002 } else { 0.998 };
    let cut = table(&head("0"), |i| format!("{},{}", volts(i), if i % 4 == 0 { -0.32 } else { -0.4064 }));
    // The other way for a capture to be of no use: a sample of it is missing.
    let gap = holed(&csv(&[("3V3 (V)", 3.3), ("I(3V3) (A)", -0.9)]));
    for (capture, name) in [(&cut, "cut"), (&gap, "gap")] {
        let b = ask(capture, "200 mA");
        assert!(matches!(bench_out::verdicts(&b)[0].1.answer, Answer::NotChecked(_)), "{name}: {:?}", bench_out::verdicts(&b)[0]);
        not_checked(&one(&b, "Rail current", "3V3"), "the wrong way round");
        not_checked(&one(&b, "Supply load", "5V0"), "the wrong way round");
        assert_eq!(b.exit(), 5, "{name}");
        // A meter over the limit is a FAIL as before.
        assert_eq!(one(&ask(capture, "600 mA"), "Rail current", "3V3").answer, Answer::Crossed, "{name}");
    }
    // A capture that reads above zero, or whose zero lies at the lower end of the screen, says nothing of the kind.
    let zero = table(&head("-0.4064"), |i| format!("{},{}", volts(i), if i % 4 == 0 { 0. } else { 0.2 }));
    for capture in [&holed(&csv(&[("3V3 (V)", 3.3), ("I(3V3) (A)", 0.2)])), &zero] {
        let b = ask(capture, "200 mA");
        assert_eq!((one(&b, "Rail current", "3V3").answer, one(&b, "Supply load", "5V0").answer), (Answer::Held, Answer::Held));
    }
}

/// 1V8 reads 0 and -80 mA in steps of 80 mA: -40 mA, within its two steps. It may draw up to 0.04 + 0.16 = 0.20 A, and never less
/// than nothing. 0.20 A x 1.8 V / 0.9 / 3.3 V = 0.121 A is the most that it adds to 3V3. So 3V3 fails when its own current is over
/// 0.45 A, by much or by little, is open at 0.40 A (up to 0.52 A) and holds at 0.30 A (up to 0.42 A).
#[test]
fn a_lower_rail_just_below_zero_takes_no_fail_away() {
    let plan = "rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0  efficiency 90 %\nrail 1V8  1.8 V ±3 %  max 400 mA  from 3V3  efficiency 90 %\nsupply 5V0  5.0 V  max 1 A\n";
    let ask = |own: f64| {
        let t = table("Vertical Scale,I(1V8):2\nVertical Offset,I(1V8):0\nTime (s),3V3 (V),I(3V3) (A),1V8 (V),I(1V8) (A)", |i| {
            let s = if i % 2 == 0 { 1.002 } else { 0.998 };
            format!("{},{},{},{}", 3.3 * s, own * s, 1.8 * s, if i % 2 == 0 { 0. } else { -0.08 })
        });
        held(&[("a.csv", &t), ("rails.txt", plan)])
    };
    for own in [0.6, 0.47] {
        let b = ask(own);
        let v = one(&b, "Rail current", "3V3");
        assert_eq!(v.answer, Answer::Crossed, "{own}: {v:?}");
        // Nothing is taken off its own current, and the row says what was done with the reading of 1V8.
        near(v.value, own);
        assert!(v.found.contains("The current of 1V8 reads below zero"), "{}", v.found);
        assert_eq!(b.exit(), 3);
        let row = b.power_current.iter().find(|r| r.rail == "3V3").unwrap();
        near(row.total, own);
        near(row.downstream, 0.);
        assert!(row.note.contains("The current of 1V8 reads below zero"), "{row:?}");
    }
    assert!(matches!(one(&ask(0.4), "Rail current", "3V3").answer, Answer::NotChecked(_)));
    let b = ask(0.3);
    assert_eq!((one(&b, "Rail current", "3V3").answer, one(&b, "Rail current", "1V8").answer, one(&b, "Supply load", "5V0").answer), (Answer::Held, Answer::Held, Answer::Held));
    // What was read stands in the row of 1V8 itself.
    near(one(&b, "Rail current", "1V8").value, -0.04);
}

/// 3V3 draws 0.4 A itself, and 1V8 below it reads -0.3 A. Taken as it stands, 1.8 V x 0.3 A / 0.9 / 3.3 V = 0.182 A came off, and
/// the table and the JSON gave a total of 0.218 A of 0.45 A and no word on it. The real total is 0.582 A.
#[test]
fn a_total_that_rests_on_a_reversed_probe_is_not_given_and_says_why() {
    let plan = "rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0  efficiency 90 %\nrail 1V8  1.8 V ±3 %  max 400 mA  from 3V3  efficiency 90 %\nsupply 5V0  5.0 V  max 0.35 A\n";
    let with = |own: f64| held(&[("a.csv", &csv(&[("3V3 (V)", 3.3), ("I(3V3) (A)", own), ("1V8 (V)", 1.8), ("I(1V8) (A)", -0.3)])), ("rails.txt", plan)]);
    let b = with(0.4);
    let json = bench_out::json(&b);
    for (rail, own) in [("3V3", 0.4), ("1V8", -0.3)] {
        let j = json["power"].as_array().unwrap().iter().find(|r| r["rail"] == rail).unwrap();
        assert!(j["total_current"].is_null() && j["why_not"].as_str().unwrap().contains("the wrong way round"), "{j}");
        near(j["own_current"].as_f64(), own);
    }
    // The table of the page and the workbook is made of these.
    assert!(b.power_current.iter().all(|r| r.total.is_none() && r.note.contains("the wrong way round")), "{:?}", b.power_current);
    // Nor do the rows of the limits give a sum that is too small.
    for (what, of) in [("Rail current", "3V3"), ("Supply load", "5V0")] {
        assert_eq!(one(&b, what, of).value, None, "{what} {of}");
    }
    // 0.9 A of its own fails whatever 1V8 draws. The total is no less than that, and the reason stands beside it.
    let b = with(0.9);
    near(one(&b, "Rail current", "3V3").value, 0.9);
    let row = b.power_current.iter().find(|r| r.rail == "3V3").unwrap();
    near(row.total, 0.9);
    assert!(row.note.contains("the wrong way round"), "{row:?}");
    // One reversed capture of three: the best of the others is no total either.
    let at = |i: f64| csv(&[("3V3 (V)", 3.3), ("I(3V3) (A)", i)]);
    let b = held(&[("a.csv", &at(0.2)), ("b.csv", &at(-0.9)), ("c.csv", &at(0.3)), ("rails.txt", ONE_RAIL)]);
    assert!(b.power_current[0].total.is_none() && b.power_current[0].note.contains("b.csv"), "{:?}", b.power_current);
}

/// A meter without its error on a rail that draws nothing: its zero is a little off. 1 % of 400 mA is 4 mA, so -0.01 mA and -4 mA
/// are such an offset and -5 mA is not. A meter whose error is written, 1 % of 0.01 mA here, is held to that.
#[test]
fn a_meter_a_hair_below_zero_is_an_offset() {
    let plan = "rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0  efficiency 90 %\nrail 1V8  1.8 V ±3 %  max 400 mA  from 3V3  efficiency 90 %\nsupply 5V0  5.0 V  max 1 A\n";
    let c = csv(&[("3V3 (V)", 3.3), ("I(3V3) (A)", 0.2), ("1V8 (V)", 1.8)]);
    let ask = |amps: &str, meter: &str| {
        let lab = format!("Quantity,By hand,Measured,Simulated,Meter ±\nI(1V8),,{amps},,{meter}\n");
        held(&[("a.csv", &c), ("rails.txt", plan), ("m.lab.csv", &lab)])
    };
    for amps in ["-0.01 mA", "-4 mA"] {
        let b = ask(amps, "");
        for (what, of) in [("Rail current", "1V8"), ("Rail current", "3V3"), ("Supply load", "5V0")] {
            let v = one(&b, what, of);
            assert_eq!(v.answer, Answer::Held, "{amps} {what} {of}: {v:?}");
        }
        near(one(&b, "Rail current", "3V3").value, 0.2);
        assert_eq!(b.exit(), 0);
    }
    for (amps, meter) in [("-5 mA", ""), ("-0.01 mA", "1 %")] {
        let b = ask(amps, meter);
        for (what, of) in [("Rail current", "1V8"), ("Rail current", "3V3"), ("Supply load", "5V0")] {
            not_checked(&one(&b, what, of), "the wrong way round");
        }
    }
}

/// An idle rail with ripple, in 2001 steps of 0.2 mA: too many values to tell a step of the converter, and no accuracy is given. From
/// -201 to 199 mA the mean is -1 mA, and 1 % of the largest sample is 2.01 mA: an offset. It may as well be 1 mA, so a max of 0.5 mA
/// does not pass. From -205 to 195 mA the mean is -5 mA, more than 2.05 mA.
#[test]
fn a_capture_a_hair_below_zero_is_an_offset() {
    let ask = |low: f64, max: &str| {
        let t = (0..2001).fold("Time (s),3V3 (V),I(3V3) (A)\n".to_string(), |a, i| a + &format!("{:.5},{},{:.6}\n", f64::from(i) * 1e-5, if i % 2 == 0 { 3.29 } else { 3.31 }, low + 2e-4 * f64::from(i)));
        held(&[("a.csv", &t), ("rails.txt", &format!("rail 3V3  3.3 V ±3 %  max {max}  from 5V0  efficiency 90 %\nsupply 5V0  5.0 V  max 0.5 A\n"))])
    };
    let b = ask(-0.201, "450 mA");
    let v = one(&b, "Rail current", "3V3");
    assert_eq!((&v.answer, &one(&b, "Supply load", "5V0").answer), (&Answer::Held, &Answer::Held), "{v:?}");
    near(v.value, -0.001);
    assert_eq!(b.exit(), 0);
    assert!(matches!(one(&ask(-0.201, "0.5 mA"), "Rail current", "3V3").answer, Answer::NotChecked(_)));
    let b = ask(-0.205, "450 mA");
    not_checked(&one(&b, "Rail current", "3V3"), "the wrong way round");
    not_checked(&one(&b, "Supply load", "5V0"), "the wrong way round");
}

/// 0.2688 A with an undershoot in 4 samples of 40 that is cut at the lower end of the screen, -127 x 0.08 / 25 = -0.4064 A: the mean is
/// 0.9 x 0.2688 - 0.1 x 0.4064 = 0.201 A, so the probe is the right way round and the meter stands in for the capture. The same with
/// both ends cut: 0.8 x 0.4064 = 0.325 A. When the four samples are the ones above, the mean is -0.339 A.
#[test]
fn a_cut_undershoot_does_not_take_the_meter_row_away() {
    let plan = "rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0  efficiency 90 %\nsupply 5V0  5.0 V  max 0.5 A\n";
    let ask = |rest: f64, short: f64| {
        let t = table("Vertical Scale,I(3V3):0.08\nVertical Offset,I(3V3):0\nTime (s),3V3 (V),I(3V3) (A)", |i| format!("{},{}", 3.3 * if i % 2 == 0 { 1.002 } else { 0.998 }, if i % 10 == 5 { short } else { rest }));
        held(&[("a.csv", &t), ("m.lab.csv", "Quantity,By hand,Measured\nI(3V3),,200 mA\n"), ("rails.txt", plan)])
    };
    for (rest, short, ends) in [(0.2688, -0.4064, (true, false)), (0.4064, -0.4064, (true, true))] {
        let b = ask(rest, short);
        assert!(b.rows.iter().any(|r| r.channel.contains("I(3V3)") && r.ends == ends), "{rest}");
        for (what, of) in [("Rail current", "3V3"), ("Supply load", "5V0")] {
            let v = one(&b, what, of);
            assert_eq!(v.answer, Answer::Held, "{rest} {what}: {v:?}");
        }
        near(one(&b, "Rail current", "3V3").value, 0.2);
    }
    let b = ask(-0.4064, 0.2688);
    not_checked(&one(&b, "Rail current", "3V3"), "the wrong way round");
    not_checked(&one(&b, "Supply load", "5V0"), "the wrong way round");
}

/// A board that starts, with the clamp the wrong way round: 0 A for ten samples and -0.9 A for thirty, and one of the ten is blank. What
/// is there has a mean of -27 / 39 = -0.69 A. A meter row of 200 mA does not speak against that, though nine samples are not below
/// zero. With a ramp from -12 mA in steps of 0.35 mA the mean is (-480 + 0.35 x 780 + 10.6) / 39 = -5.04 mA, over 1 % of 450 mA =
/// 4.5 mA. From -7 mA in steps of 0.2 mA it is (-280 + 0.2 x 780 + 6.2) / 39 = -3.02 mA, an offset, and both ramps end above zero.
#[test]
fn a_reversed_capture_with_a_blank_sample_is_not_covered_by_a_meter_row() {
    let ask = |amps: &dyn Fn(u32) -> f64| {
        let t = holed(&table("Time (s),3V3 (V),I(3V3) (A)", |i| format!("{},{:.6}", 3.3 * if i % 2 == 0 { 1.002 } else { 0.998 }, amps(i))));
        let b = held(&[("a.csv", &t), ("m.lab.csv", "Quantity,By hand,Measured\nI(3V3),,200 mA\n"), ("rails.txt", ONE_RAIL)]);
        assert!(b.rows.iter().any(|r| r.channel.contains("I(3V3)") && r.measured.is_none() && r.samples.iter().any(|v| *v >= 0.)), "{:?}", b.rows);
        (one(&b, "Rail current", "3V3"), one(&b, "Supply load", "5V0"))
    };
    let starts = |i: u32| if i < 10 { 0. } else { -0.9 };
    let ramp = |from: f64, step: f64| move |i: u32| 1e-3 * (from + step * f64::from(i));
    for (rail, supply) in [ask(&starts), ask(&ramp(-12., 0.35))] {
        not_checked(&rail, "the wrong way round");
        not_checked(&supply, "the wrong way round");
    }
    // The meter stands in for a capture near zero, and for one that starts the right way round.
    for (rail, supply) in [ask(&ramp(-7., 0.2)), ask(&|i| if i < 10 { 0. } else { 0.2 })] {
        assert_eq!((&rail.answer, &supply.answer), (&Answer::Held, &Answer::Held), "{rail:?}");
        near(rail.value, 0.2);
    }
}

/// A rail at 0.3 A, and a second capture of it at rest, where the zero of the clamp is 3 mA off: -5 to -1 mA in 2001 steps of 2 µA. 1 %
/// of its largest sample is 0.05 mA, and an accuracy of 1 % is 0.03 mA. But 1 % of the max of 450 mA is 4.5 mA, as for a meter without
/// its error, so -3 mA is an offset and -5 mA, from -7 to -3 mA, is not.
#[test]
fn an_idle_capture_with_an_offset_does_not_block_its_rail() {
    let ask = |low: f64, more: &[(&str, &str)]| {
        let idle = (0..2001).fold("Time (s),3V3 (V),I(3V3) (A)\n".to_string(), |a, i| a + &format!("{:.5},{},{:.6}\n", f64::from(i) * 1e-5, if i % 2 == 0 { 3.29 } else { 3.31 }, low + 2e-6 * f64::from(i)));
        let active = csv(&[("3V3 (V)", 3.3), ("I(3V3) (A)", 0.3)]);
        held(&[&[("a.csv", active.as_str()), ("b.csv", idle.as_str()), ("rails.txt", ONE_RAIL)][..], more].concat())
    };
    for more in [&[][..], &[("limits.txt", "accuracy 1 %\n3V3 mean 3.2..3.4 V\n")][..]] {
        let b = ask(-0.005, more);
        let v = one(&b, "Rail current", "3V3");
        assert_eq!((&v.answer, &one(&b, "Supply load", "5V0").answer), (&Answer::Held, &Answer::Held), "{v:?}");
        near(v.value, 0.3);
        let b = ask(-0.007, more);
        not_checked(&one(&b, "Rail current", "3V3"), "b.csv");
        not_checked(&one(&b, "Supply load", "5V0"), "the wrong way round");
    }
    assert_eq!(ask(-0.005, &[]).exit(), 0);
}
