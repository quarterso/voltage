//! What was not read, not measured or not compared, and passed without a word: QA of 25 December, faults V2, V3, V4, V6 and
//! V8. Each goes through the command, to what a person reads and to the exit code. Every file is made up here, and the
//! expected numbers are worked out by hand beside each test.

use std::path::{Path, PathBuf};
use std::process::Command;

use quarter_schematic::{Item, Placed, Sheet};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        // Tests run side by side: a name of its own for each folder, or one test would clear another's.
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-unsaid-{name}-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn file(&self, name: &str, text: &str) -> &Dir {
        std::fs::create_dir_all(self.0.join(name).parent().unwrap()).unwrap();
        std::fs::write(self.0.join(name), text).unwrap();
        self
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Ran {
    fn said(&self) -> String {
        format!("{} {}{}", self.code, self.out, self.err)
    }
}

fn voltage(args: &[&str], at: &Path) -> Ran {
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(at).output().unwrap();
    Ran { code: o.status.code().unwrap_or(-1), out: String::from_utf8_lossy(&o.stdout).into_owned(), err: String::from_utf8_lossy(&o.stderr).into_owned() }
}

/// A drawing: its parts by symbol, name, value and the nets of their pins, and its texts as LTspice writes them, with "!" before
/// a directive and ";" before a comment.
fn asc(parts: &[(&str, &str, &str, &[&str])], texts: &[&str]) -> String {
    let mut s = Sheet::default();
    for (k, (sym, name, value, nets)) in parts.iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(*nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    for (k, t) in texts.iter().enumerate() {
        s.items.push(Item::Text { at: (0, 400 + 48 * k as i32), text: t[1..].into(), command: t.starts_with('!'), look: "Left 2".into() });
    }
    s.write()
}

// ---------------------------------------------------------------------------------------------------------------------
// V2: a row with more cells than the heading.

/// 1000 samples, 10 µs apart: 3300, 3305 ... 3320 mV, and 3900 mV in ten of them. Those ten are written with a comma for the
/// thousands, "3,900". Read by its columns such a row has 3 mV. The highest is 3900 mV, which is over 3600 mV, so a PASS
/// is wrong. Which column a number belongs to is not known, so it is Not checked. The first such sample is number 500 from
/// 0; the heading is row 1, so it is row 502.
#[test]
fn a_comma_inside_a_number_does_not_pass_a_limit() {
    let d = Dir::new("thousands");
    let capture = (0..1000).fold("Time (s),3V3 (mV)\n".to_string(), |s, i| s + &format!("{:.5},{}\n", f64::from(i) * 1e-5, if (500..510).contains(&i) { "3,900".to_string() } else { (3300 + i % 5 * 5).to_string() }));
    d.file("b/a.csv", &capture).file("b/limits.txt", "3V3 max <= 3600 mV\n");
    let r = voltage(&["bench", "b"], &d.0);
    assert!(r.code == 5 && !r.out.contains("[PASS]") && r.out.contains("row 502"), "{}", r.said());
}

/// A is 3.3 V and 3.9 V in ten samples, written "3,9". B is 1.2 V all the time. In those ten rows the 9 stands under B: B
/// had a highest of 9 V and failed, and A had one of 3.3 V and passed.
#[test]
fn a_decimal_comma_does_not_move_the_next_channel() {
    let d = Dir::new("shifted");
    let capture = (0..1000).fold("Time (s),A (V),B (V)\n".to_string(), |s, i| s + &format!("{:.5},{},1.2\n", f64::from(i) * 1e-5, if (500..510).contains(&i) { "3,9" } else { "3.3" }));
    d.file("b/a.csv", &capture).file("b/limits.txt", "A max <= 3.6 V\nB max <= 2 V\n");
    let r = voltage(&["bench", "b"], &d.0);
    assert!(r.code == 5 && !r.out.contains("[PASS]") && !r.out.contains("[FAIL]"), "{}", r.said());
}

/// 3.90 V, typed "3,90" in a table of two columns, is read as 3 V. OUT is 3.333 V, and 15 % of it is 0.5 V: 3 V is inside and
/// 3.90 V is not.
#[test]
fn a_comma_in_the_table_of_the_bench_does_not_pass_a_net() {
    let d = Dir::new("rest-comma");
    rest(&d, "20k");
    d.file("t.csv", "Net,Measured (V)\n+5V,5.0\nOUT,3,90\n");
    let r = voltage(&["bring", "a.kicad_sch", "--measured", "t.csv", "--tol", "15 %"], &d.0);
    assert!(r.code == 5 && !r.out.contains("[PASS]        OUT") && r.out.contains("OUT, 3, 90"), "{}", r.said());
}

/// 10 V over 1 kΩ and 1 kΩ: V(out) = 5 V. The meter showed 5.90 V, typed "5,90 V": the reading was "5", and the row had no
/// more to say than that its error is missing.
#[test]
fn a_comma_in_the_lab_table_is_named() {
    let d = Dir::new("lab-comma");
    d.file("a.asc", &asc(&[("voltage", "V1", "10", &["a", "0"]), ("res", "R1", "1k", &["a", "out"]), ("res", "R2", "1k", &["out", "0"])], &["!.op"]));
    d.file("a.lab.csv", "Quantity,By hand,Measured\nV(out),5 V,5,90 V\n");
    let r = voltage(&["lab", "a.asc"], &d.0);
    assert!(r.code == 5 && r.out.contains("V(out), 5 V, 5, 90 V"), "{}", r.said());
}

/// I = V / 4.7 kΩ. One reading, 1.065 mA at 5 V, is typed "1,065" and was fitted as 1 mA.
#[test]
fn a_comma_in_a_table_to_fit_is_a_doubt() {
    let d = Dir::new("fit-comma");
    d.file("t.csv", "V (V),I (mA)\n1,0.213\n2,0.425\n3,0.639\n4,0.850\n5,1,065\n6,1.276\n7,1.489\n8,1.703\n9,1.914\n10,2.129\n");
    let r = voltage(&["fit", "t.csv", "--x", "V (V)", "--y", "I (mA)", "--expect", "slope=0.2128 mA/V ± 10 %"], &d.0);
    assert!(r.code == 5 && r.out.contains("5, 1, 065"), "{}", r.said());
}

/// Good files: many instruments write a separator behind the last column, and spreadsheets add empty cells. With semicolons
/// between the columns a decimal comma is a number: 3,300 to 3,320 V and 3,33 V are inside their limits.
#[test]
fn separators_and_empty_cells_behind_the_last_column_change_nothing() {
    let d = Dir::new("trailing");
    let rows = |sep: &str, end: &str, v: &dyn Fn(i32) -> String| (0..1000).fold(format!("Time (s){sep}3V3 (V)\n"), |s, i| s + &format!("{}{sep}{}{end}\n", format!("{:.5}", f64::from(i) * 1e-5).replace('.', if sep == ";" { "," } else { "." }), v(i)));
    let point = |i: i32| format!("3.{}", 300 + i % 5 * 5);
    for (k, text) in [rows(",", ",", &point), rows(",", ",, ,", &point), rows(";", ";", &|i: i32| point(i).replace('.', ","))].iter().enumerate() {
        d.file(&format!("b{k}/a.csv"), text).file(&format!("b{k}/limits.txt"), "3V3 max <= 3.6 V\n");
        let r = voltage(&["bench", &format!("b{k}")], &d.0);
        assert!(r.code == 0 && r.out.contains("[PASS]"), "{k}: {}", r.said());
    }
    rest(&d, "20k");
    d.file("t.csv", "Net,Measured (V),Meter ±\n+5V,5.00,10 mV,\nOUT,3.33,10 mV,,\n");
    let r = voltage(&["bring", "a.kicad_sch", "--measured", "t.csv", "--tol", "5 %"], &d.0);
    assert!(r.code == 0 && r.out.contains("[PASS]        OUT"), "{}", r.said());
}

/// Good files: a remark in words behind the last column is no part of a number. The capture is 3.300 to 3.320 V and at most 3.6 V
/// are allowed. OUT is 5 × 20 / 30 = 3.333 V, and 3.33 V is inside 5 % of it. 10 V over 1 kΩ and 1 kΩ is 5 V, as measured.
#[test]
fn a_remark_behind_the_last_column_holds_no_row_back() {
    let d = Dir::new("remark");
    for (k, words) in ["power on", "2026-12-24", "14:05:33", "x10 probe, on TP3"].iter().enumerate() {
        let capture = (0..1000).fold("Time (s),3V3 (V)\n".to_string(), |s, i| s + &format!("{:.5},3.{}{}\n", f64::from(i) * 1e-5, 300 + i % 5 * 5, if i == 400 { format!(",{words}") } else { String::new() }));
        d.file(&format!("b{k}/a.csv"), &capture).file(&format!("b{k}/limits.txt"), "3V3 max <= 3.6 V\n");
        let r = voltage(&["bench", &format!("b{k}")], &d.0);
        assert!(r.code == 0 && r.out.contains("[PASS]"), "{words}: {}", r.said());
    }
    rest(&d, "20k");
    for table in ["Net,Measured (V),Meter ±\n+5V,5.00,10 mV\nOUT,3.33,10 mV,measured by Ana\n", "Net,Measured (V),Note\n+5V,5.00,\nOUT,3.33,ok,probe on TP3\n"] {
        d.file("t.csv", table);
        let r = voltage(&["bring", "a.kicad_sch", "--measured", "t.csv", "--tol", "5 %"], &d.0);
        assert!(r.code == 0 && r.out.contains("[PASS]        OUT"), "{table}: {}", r.said());
    }
    d.file("a.asc", &asc(&[("voltage", "V1", "10", &["a", "0"]), ("res", "R1", "1k", &["a", "out"]), ("res", "R2", "1k", &["out", "0"])], &["!.op"]));
    d.file("a.lab.csv", "Quantity,By hand,Measured,Meter ±\nV(out),5 V,5.00 V,0.1 V,checked by Ana\n");
    let r = voltage(&["lab", "a.asc"], &d.0);
    assert_eq!(r.code, 0, "{}", r.said());
}

/// 3.90 V typed "3,90" beside a note: the 90 stands under Note and the note behind the last column. OUT is 3.333 V, so 3 V would
/// be inside 15 % (2.833 to 3.833 V) and 3.90 V is not.
#[test]
fn a_comma_that_moves_a_note_is_no_remark() {
    let d = Dir::new("moved-note");
    rest(&d, "20k");
    d.file("t.csv", "Net,Measured (V),Note\n+5V,5.0,\nOUT,3,90,ok\n");
    let r = voltage(&["bring", "a.kicad_sch", "--measured", "t.csv", "--tol", "15 %"], &d.0);
    assert!(r.code == 5 && !r.out.contains("[PASS]        OUT") && r.out.contains("OUT, 3, 90, ok"), "{}", r.said());
}

/// 1000 samples from 3.300 to 3.320 V, and 3.900 V in ten of them, in millivolts under a last column of units, words or times. With
/// a comma for the thousands "3,900,mV" has the 900 under Unit and the unit behind it, and 3V3 was read as 3 mV: under 3600 mV, and
/// the highest is 3900 mV. In `all` every row is written so, and in the others only those ten.
#[test]
fn a_comma_that_moves_a_unit_or_a_time_is_no_remark() {
    let d = Dir::new("moved-unit");
    let time = |i: i32| format!("14:05:{:02}", i % 60);
    let cases: [(&str, &dyn Fn(i32) -> String, bool); 7] = [
        ("Unit", &|_| "mV".into(), true),
        ("Unit", &|_| "mV".into(), false),
        ("Einheit", &|_| "mV".into(), false),
        ("Probe", &|_| "TP3".into(), false),
        ("Timestamp", &time, true),
        ("Timestamp", &time, false),
        ("Uhrzeit", &time, false),
    ];
    for (k, (name, last, all)) in cases.into_iter().enumerate() {
        let capture = (0..1000).fold(format!("Time (s),3V3 (mV),{name}\n"), |s, i| {
            let high = (500..510).contains(&i);
            let v = if high { 3900 } else { 3300 + i % 5 * 5 };
            s + &format!("{:.5},{},{}\n", f64::from(i) * 1e-5, if high || all { format!("{},{:03}", v / 1000, v % 1000) } else { v.to_string() }, last(i))
        });
        d.file(&format!("b{k}/a.csv"), &capture).file(&format!("b{k}/limits.txt"), "3V3 max <= 3600 mV\n");
        let r = voltage(&["bench", &format!("b{k}")], &d.0);
        assert!(r.code == 5 && !r.out.contains("[PASS]") && r.out.contains("has 4 cells, and the heading names 3"), "{name} {all}: {}", r.said());
    }
    // OUT is 3.333 V: 3 V is inside 15 % (2.833 to 3.833 V), and the 3.90 V that was typed is not.
    rest(&d, "20k");
    for (table, row) in [
        ("Net,Measured (V),Date\n+5V,5.0,2026-12-24\nOUT,3,90,2026-12-24\n", "OUT, 3, 90, 2026-12-24"),
        ("Net,Measured (V),Date\nOUT,3,90,2026-12-24\n", "OUT, 3, 90, 2026-12-24"),
        ("Net,Measured (V),Unit\n+5V,5.0,V\nOUT,3,90,V\n", "OUT, 3, 90, V"),
        ("Net,Measured (V),Tester\n+5V,5.0,Ana\nOUT,3,90,Ana\n", "OUT, 3, 90, Ana"),
    ] {
        d.file("t.csv", table);
        let r = voltage(&["bring", "a.kicad_sch", "--measured", "t.csv", "--tol", "15 %"], &d.0);
        assert!(r.code == 5 && !r.out.contains("[PASS]        OUT") && r.out.contains(row), "{table}: {}", r.said());
    }
}

/// Good files: the same columns with nothing moved. The highest is 3.320 V and at most 3.6 V are allowed, with a remark behind the
/// last column in one row. The third has seconds since 1970 under Timestamp, which are numbers in every row. 3.33 V is inside 5 %
/// of 3.333 V (3.167 to 3.5 V), and 20 V is the range of the meter and no part of the reading.
#[test]
fn a_last_column_of_units_or_times_holds_no_good_row_back() {
    let d = Dir::new("last-column");
    let cases: [(&str, &dyn Fn(i32) -> String); 4] = [("Unit", &|_| "V".into()), ("Timestamp", &|i| format!("14:05:{:02}", i % 60)), ("Timestamp", &|i| (1_766_577_900 + i).to_string()), ("Date", &|_| "2026-12-24".into())];
    for (k, (name, last)) in cases.into_iter().enumerate() {
        let capture = (0..1000).fold(format!("Time (s),3V3 (V),{name}\n"), |s, i| s + &format!("{:.5},3.{},{}{}\n", f64::from(i) * 1e-5, 300 + i % 5 * 5, last(i), if i == 400 { ",power on" } else { "" }));
        d.file(&format!("b{k}/a.csv"), &capture).file(&format!("b{k}/limits.txt"), "3V3 max <= 3.6 V\n");
        let r = voltage(&["bench", &format!("b{k}")], &d.0);
        assert!(r.code == 0 && r.out.contains("[PASS]"), "{k} {name}: {}", r.said());
    }
    rest(&d, "20k");
    for table in ["Net,Measured (V),Date\n+5V,5.00,2026-12-24\nOUT,3.33,2026-12-24,probe on TP3\n", "Net,Measured (V),Range\n+5V,5.00,auto\nOUT,3.33,20 V,probe on TP3\n"] {
        d.file("t.csv", table);
        let r = voltage(&["bring", "a.kicad_sch", "--measured", "t.csv", "--tol", "5 %"], &d.0);
        assert!(r.code == 0 && r.out.contains("[PASS]        OUT"), "{table}: {}", r.said());
    }
}

/// Good files: a line above the data that names one column is a label and no heading, as "Waveform Data," in the files of some
/// scopes. The unit is in the head, the highest is 3.320 V, and at most 3.6 V are allowed.
#[test]
fn a_label_above_the_data_is_no_heading() {
    let d = Dir::new("label");
    let capture = |label: &str, torn: bool| (0..500).fold(format!("Vertical Units,V\nSampling Period,1.000E-05\n{label}\n"), |s, i| s + &format!("{:.5},{}\n", f64::from(i) * 1e-5, if torn && (200..210).contains(&i) { "3,900".to_string() } else { format!("3.{}", 300 + i % 5 * 5) }));
    for (k, label) in ["Waveform Data,", "My capture,", "My capture"].iter().enumerate() {
        d.file(&format!("g{k}/c.csv"), &capture(label, false)).file(&format!("g{k}/limits.txt"), "col2 max <= 3.6 V\n");
        let r = voltage(&["bench", &format!("g{k}")], &d.0);
        assert!(r.code == 0 && r.out.contains("[PASS]"), "{label}: {}", r.said());
    }
    // 3.900 V in ten samples, written "3,900", is one cell more than the first row of data has.
    d.file("t/c.csv", &capture("Waveform Data,", true)).file("t/limits.txt", "col2 max <= 3.6 V\n");
    let r = voltage(&["bench", "t"], &d.0);
    assert!(r.code == 5 && !r.out.contains("[PASS]"), "{}", r.said());
}

/// Under a label too, with a separator at the end of each row: "3,900," for 3.900 V has four cells where the first row has three, and
/// col2 was read as 3 V, under 3.6 V. Good files are the same one without the comma, and one whose third column is blank in its first
/// ten rows and has 1.200 V after them. Their highest is 3.320 V.
#[test]
fn a_separator_at_the_end_of_each_row_hides_no_moved_number() {
    let d = Dir::new("label-end");
    let capture = |row: &dyn Fn(i32) -> String| (0..500).fold("Vertical Units,V\nSampling Period,1.000E-05\nWaveform Data,\n".to_string(), |s, i| s + &format!("{:.5},{}\n", f64::from(i) * 1e-5, row(i)));
    let point = |i: i32| format!("3.{}", 300 + i % 5 * 5);
    d.file("t/c.csv", &capture(&|i| if (200..210).contains(&i) { "3,900,".into() } else { point(i) + "," })).file("t/limits.txt", "col2 max <= 3.6 V\n");
    let r = voltage(&["bench", "t"], &d.0);
    assert!(r.code == 5 && !r.out.contains("[PASS]") && r.out.contains("0.00200, 3, 900"), "{}", r.said());
    d.file("g0/c.csv", &capture(&|i| point(i) + ",")).file("g1/c.csv", &capture(&|i| point(i) + if i < 10 { "," } else { ",1.200" }));
    for g in ["g0", "g1"] {
        d.file(&format!("{g}/limits.txt"), "col2 max <= 3.6 V\n");
        let r = voltage(&["bench", g], &d.0);
        assert!(r.code == 0 && r.out.contains("[PASS]"), "{g}: {}", r.said());
    }
}

/// 4.7 kΩ in one list and 4.2 kΩ in the other, typed "4,7k" and "4,2k" without quotes: both were read as 4, and nothing differed.
/// R2 is the same in both.
#[test]
fn a_comma_in_a_parts_list_is_not_compared() {
    let d = Dir::new("bom");
    let list = |r1: &str| format!("Refs,Qty,Value\n{r1}\nR2,1,10k\n");
    let compare = |a: &str, b: &str| { d.file("a.csv", a).file("b.csv", b); voltage(&["compare", "a.csv", "b.csv"], &d.0) };
    let r = compare(&list("R1,1,4,7k"), &list("R1,1,4,2k"));
    assert!(r.code == 5 && r.out.contains("row 2 (R1, 1, 4, 7k) has 4 cells, and the heading names 3"), "{}", r.said());
    // The other list has its quotes, and R1 is no difference either: nobody knows.
    let r = compare(&list("R1,1,4,7k"), &list("R1,1,\"4,7k\""));
    assert_eq!(r.code, 5, "{}", r.said());
    // Two references without quotes move the rest. 0402 and 0603 stand behind the last column.
    let r = compare("Refs,Value,Footprint\nR1,R2,10k,R_0402\n", "Refs,Value,Footprint\nR1,R2,10k,R_0603\n");
    assert!(r.code == 5 && r.out.contains("R1"), "{}", r.said());
    // Good lists: a remark behind the last column.
    let r = compare(&list("R1,1,10k,checked"), &list("R1,1,10k"));
    assert_eq!(r.code, 0, "{}", r.said());
}

/// "The rail is 3,3 V" was shown as "The rail is 3", and passed. CH1 is 3.3 V all the way, inside 3.2 to 3.4 V.
#[test]
fn a_comma_in_a_requirement_is_not_cut_off() {
    let d = Dir::new("conform");
    let capture = (0..100).fold("Time (s),CH1 (V)\n".to_string(), |s, i| s + &format!("{:.6},3.3000\n", f64::from(i) * 1e-6));
    d.file("u/rail.csv", &capture).file("u/limits.txt", "accuracy 0.1 %\nCH1 mean 3.2..3.4 V [PWR-001]\n");
    d.file("req.csv", "ID,Requirement\nPWR-001,The rail is 3,3 V\n");
    let r = voltage(&["conform", "req.csv", "u"], &d.0);
    assert!(r.code == 5 && r.out.contains("PWR-001, The rail is 3, 3 V"), "{}", r.said());
    // Words behind a comma are the rest of the sentence, and it is shown whole.
    d.file("req.csv", "ID,Requirement\nPWR-001,The rail is 3.3 V, under load\n");
    let r = voltage(&["conform", "req.csv", "u"], &d.0);
    assert!(r.code == 0 && r.out.contains("The rail is 3.3 V, under load"), "{}", r.said());
}

/// The same with columns behind Requirement: "The rail is 3,3 V" was shown as "The rail is 3", and passed. Good lists have the point,
/// and a priority of 1 with a remark behind it is no part of 3.3 V.
#[test]
fn a_comma_in_a_requirement_with_columns_behind_it_does_not_pass() {
    let d = Dir::new("conform-more");
    let capture = (0..100).fold("Time (s),CH1 (V)\n".to_string(), |s, i| s + &format!("{:.6},3.3000\n", f64::from(i) * 1e-6));
    d.file("u/rail.csv", &capture).file("u/limits.txt", "accuracy 0.1 %\nCH1 mean 3.2..3.4 V [PWR-001]\n");
    for (list, row) in [("ID,Requirement,Notes\nPWR-001,The rail is 3,3 V,bench\n", "PWR-001, The rail is 3, 3 V, bench"), ("ID,Requirement,Verification,Owner\nPWR-001,The rail is 3,3 V,Test,Ana\n", "PWR-001, The rail is 3, 3 V, Test, Ana")] {
        d.file("req.csv", list);
        let r = voltage(&["conform", "req.csv", "u"], &d.0);
        assert!(r.code == 5 && r.out.contains(row), "{list}: {}", r.said());
    }
    for list in ["ID,Requirement,Notes\nPWR-001,The rail is 3.3 V,bench\n", "ID,Requirement,Priority\nPWR-001,The rail is 3.3 V,1,checked by Ana\n"] {
        d.file("req.csv", list);
        let r = voltage(&["conform", "req.csv", "u"], &d.0);
        assert!(r.code == 0 && r.out.contains("The rail is 3.3 V"), "{list}: {}", r.said());
    }
}

/// R2 goes from 10 kΩ to 20 kΩ, and it lies on OUT and GND. "Ripple" names +5V and OUT without quotes, so it is to be done again.
/// "Boot" names +5V alone and is not touched. Of "Level" it is not known where its cells belong.
#[test]
fn a_comma_in_a_list_of_tests_loses_no_net() {
    let d = Dir::new("tests");
    rest(&d, "10k");
    std::fs::rename(d.0.join("a.kicad_sch"), d.0.join("old.kicad_sch")).unwrap();
    let new = std::fs::read_to_string(d.0.join("old.kicad_sch")).unwrap();
    // R1 is 10 kΩ too: only the value of R2, the second of the two, is changed.
    let (at, _) = new.match_indices("\"10k\"").last().unwrap();
    d.file("new.kicad_sch", &format!("{}\"20k\"{}", &new[..at], &new[at + 5..])).file("t.csv", "Test,On\nRipple,+5V,OUT\nBoot,+5V\nLevel,+5V,5 V\n");
    let r = voltage(&["change", "old.kicad_sch", "new.kicad_sch", "--tests", "t.csv"], &d.0);
    assert!(r.code == 5 && r.out.contains("Ripple (touched: OUT)") && r.out.contains("Level, +5V, 5 V") && !r.out.contains("Boot ("), "{}", r.said());
}

/// A list of tests with a column Notes: under it "Level" has a 5 and its note stands behind the last column, so nobody knows where
/// its cells belong. "Boot" names +5V alone, which the change of R2 on OUT does not touch, and its note is where it belongs.
#[test]
fn a_comma_in_a_list_of_tests_with_notes_is_said() {
    let d = Dir::new("tests-notes");
    rest(&d, "10k");
    std::fs::rename(d.0.join("a.kicad_sch"), d.0.join("old.kicad_sch")).unwrap();
    let new = std::fs::read_to_string(d.0.join("old.kicad_sch")).unwrap();
    let (at, _) = new.match_indices("\"10k\"").last().unwrap();
    d.file("new.kicad_sch", &format!("{}\"20k\"{}", &new[..at], &new[at + 5..])).file("t.csv", "Test,On,Notes\nBoot,+5V,cold start\nLevel,+5V,5,bench\n");
    let r = voltage(&["change", "old.kicad_sch", "new.kicad_sch", "--tests", "t.csv"], &d.0);
    assert!(r.code == 5 && r.out.contains("Level, +5V, 5, bench") && !r.out.contains("Boot ("), "{}", r.said());
}

// ---------------------------------------------------------------------------------------------------------------------
// V3: a comment that looks like a limit.

/// A step of 1 V through 10 kΩ into 100 nF, so R × C = 1 ms: V(out) is 0.632 V after 1 ms, and 1 - e^-4 = 0.982 V after 4 ms.
fn rc(texts: &[&str]) -> String {
    let own = ["!.tran 0 5m 0 5u", "!.meas tran vend find V(out) at=4m", "!.meas tran t63 when V(out)=0.632"];
    asc(&[("voltage", "V1", "PULSE(0 1 0 1u 1u 10m 20m)", &["in", "0"]), ("res", "R1", "10k", &["in", "out"]), ("cap", "C1", "100n", &["out", "0"])], &[&own[..], texts].concat())
}

/// t63 is 1 ms and its limit is 0.5 ms, so "1 check passed" was wrong each time: the limit stood in a comment and not in a
/// SPICE directive, or was spelled with one letter more or one less.
#[test]
fn a_comment_that_looks_like_a_limit_is_said_and_not_dropped() {
    let d = Dir::new("looks-like");
    for line in [";* limit t63 value <= 0.5 ms", "!* limits t63 value <= 0.5 ms", "!* limt t63 value <= 0.5 ms"] {
        d.file("rc.asc", &rc(&["!* limit vend value 0.9..1.1 V", line]));
        let r = voltage(&["check", "rc.asc"], &d.0);
        assert!(r.code == 5 && r.out.contains("Not checked") && r.out.contains("t63 value <= 0.5 ms"), "{line}: {}", r.said());
        // It is not the only one that is said: alone it was "There are no limits".
        d.file("rc.asc", &rc(&[line]));
        let r = voltage(&["check", "rc.asc"], &d.0);
        assert!(r.code == 5 && r.out.contains("t63 value <= 0.5 ms"), "alone, {line}: {}", r.said());
    }
}

/// The same limit in other words: "at most", "under", a bare number, and behind a directive. t63 and tx are 1 ms.
#[test]
fn a_limit_in_other_words_is_said_and_not_dropped() {
    let d = Dir::new("other-words");
    for line in [";* limit t63 at most 0.5 ms", ";* limit t63 0.5 ms", ";* limit t63 under 0.5 ms", ";* limit t63 value: 0.5 ms", "!* limits t63 at most 0.5 ms", ";limit t63 at most 0.5 ms", "!.meas tran tx when V(out)=0.632 ; limit tx value <= 0.5 ms", "!.meas tran tx when V(out)=0.632 ;* limit tx at most 0.5 ms"] {
        d.file("rc.asc", &rc(&["!* limit vend value 0.9..1.1 V", line]));
        let r = voltage(&["check", "rc.asc"], &d.0);
        assert!(r.code == 5 && r.out.contains(&line[1..]), "{line}: {}", r.said());
    }
}

/// `* limit` with a colon or another sign behind it, and the limit in words. The output comes to 0.982 V, over 0.5 V, and "1 check
/// passed" was all that was said. Good files: the same word with no number behind it, and the heading "limits" with a page.
#[test]
fn a_limit_behind_a_colon_is_said_and_not_dropped() {
    let d = Dir::new("colon");
    for line in [";* limit: output under 0.5 V", "!* limit: output under 0.5 V", ";* limit = output at most 0.5 V", ";* Limit, output under 0.5 V"] {
        d.file("rc.asc", &rc(&["!* limit vend value 0.9..1.1 V", line]));
        let r = voltage(&["check", "rc.asc"], &d.0);
        assert!(r.code == 5 && r.out.contains(&line[1..]), "{line}: {}", r.said());
    }
    d.file("rc.asc", &rc(&["!* limit vend value 0.9..1.1 V", ";* limit: see the specification", ";* limits: see page 3"]));
    let r = voltage(&["check", "rc.asc"], &d.0);
    assert!(r.code == 0 && !r.out.contains("Not checked"), "{}", r.said());
}

/// Good files: a warning to whoever builds it, a remark behind a directive, and a heading over nothing while the limits are in the
/// file beside the drawing. vend = 0.982 V is inside 0.9 to 1.1 V.
#[test]
fn a_warning_and_a_heading_beside_the_limits_file_change_nothing() {
    let d = Dir::new("warning");
    d.file("rc.asc", &rc(&["!* limit vend value 0.9..1.1 V", ";Limit the input to < 30 V", "!.meas tran tx when V(out)=0.632 ; R1 and C1 give 1 ms"]));
    let r = voltage(&["check", "rc.asc"], &d.0);
    assert!(r.code == 0 && !r.out.contains("Not checked"), "{}", r.said());
    d.file("rc.asc", &rc(&[";* Limits"])).file("rc.limits.txt", "vend value 0.9..1.1 V\n");
    let r = voltage(&["check", "rc.asc"], &d.0);
    assert!(r.code == 0 && !r.out.contains("Not checked"), "{}", r.said());
}

/// Good files: comments that speak of limits and are none. vend = 0.982 V is inside 0.9 to 1.1 V.
#[test]
fn a_comment_that_speaks_of_limits_changes_nothing() {
    let d = Dir::new("prose");
    d.file("rc.asc", &rc(&["!* limits of the filter", "!* limit vend value 0.9..1.1 V", ";Limited by the fuse F1, 2 A", ";Limit switch S1, 24 V", ";Vin is 9..15 V"]));
    let r = voltage(&["check", "rc.asc"], &d.0);
    assert!(r.code == 0 && !r.out.contains("Not checked"), "{}", r.said());
}

// ---------------------------------------------------------------------------------------------------------------------
// V4: a net that nobody measured.

/// 5 V over R1 = 10 kΩ and R2: OUT = 5 × R2 / (R1 + R2), 3.333 V with 20 kΩ and 2.5 V with 10 kΩ.
fn rest(d: &Dir, r2: &str) {
    let mut s = quarter_board::Doc::new();
    for l in ["place R at 50.8,50.8 value 10k", &format!("place R at 76.2,50.8 value {r2}"), "power +5V at R1.1", "label OUT at R1.2", "label OUT at R2.1", "power GND at R2.2"] {
        s.say(l).unwrap_or_else(|e| panic!("{l}: {e}"));
    }
    d.file("a.kicad_sch", s.text());
}

/// OUT was worked out as 2.5 V and has no row in the table. Every net "passed", and the page said that nothing was left
/// unchecked.
#[test]
fn a_net_without_a_measured_row_is_not_checked() {
    let d = Dir::new("no-row");
    rest(&d, "10k");
    d.file("t.csv", "Net,Worked out (V),Measured (V)\n+5V,5,5.02\n");
    let r = voltage(&["bring", "a.kicad_sch", "--measured", "t.csv", "--tol", "5 %", "--report", "p.html"], &d.0);
    assert!(r.code == 5 && r.out.lines().any(|l| l.contains("OUT") && l.contains("not measured")), "{}", r.said());
    let page = std::fs::read_to_string(d.0.join("p.html")).unwrap();
    assert!(!page.contains("Nothing was left unchecked"), "{page}");
}

/// MID lies between two capacitors, so no steady current reaches it and it has no voltage that can be worked out. VCC gives no
/// voltage by its name. Neither has a row, and everything "passed". OUT is 2.5 V.
#[test]
fn a_net_that_could_not_be_worked_out_is_not_checked() {
    let d = Dir::new("no-voltage");
    let divider = ["place R at 50.8,50.8 value 10k", "place R at 76.2,50.8 value 10k", "power +5V at R1.1", "label OUT at R1.2", "label OUT at R2.1", "power GND at R2.2"];
    let between = ["place C at 101.6,50.8 value 100n", "place C at 127,50.8 value 100n", "label OUT at C1.1", "label MID at C1.2", "label MID at C2.1", "power GND at C2.2"];
    let unnamed = ["place R at 101.6,50.8 value 1k", "power VCC at R3.1", "power GND at R3.2"];
    for (more, net) in [(&between[..], "MID"), (&unnamed[..], "VCC")] {
        let mut s = quarter_board::Doc::new();
        for l in divider.iter().chain(more) {
            s.say(l).unwrap_or_else(|e| panic!("{l}: {e}"));
        }
        d.file("a.kicad_sch", s.text()).file("t.csv", "Net,Measured (V)\n+5V,5.00\nOUT,2.50\n");
        let r = voltage(&["bring", "a.kicad_sch", "--measured", "t.csv", "--tol", "5 %"], &d.0);
        assert!(r.code == 5 && r.out.contains("[PASS]        OUT") && r.out.lines().any(|l| l.starts_with("[not checked]") && l.contains(net)), "{net}: {}", r.said());
    }
}

/// A supply without a row is a note and no fault, since its voltage is given and not worked out: 2.50 V agrees with 2.5 V, exit 0.
/// The page may not say then that nothing was left unchecked, because nobody measured +5V.
#[test]
fn a_page_names_the_supply_that_nobody_measured() {
    let d = Dir::new("supply");
    rest(&d, "10k");
    d.file("t.csv", "Net,Measured (V)\nOUT,2.50\n");
    let r = voltage(&["bring", "a.kicad_sch", "--measured", "t.csv", "--tol", "5 %", "--report", "p.html"], &d.0);
    let page = std::fs::read_to_string(d.0.join("p.html")).unwrap();
    assert!(r.code == 0 && !page.contains("Nothing was left unchecked") && page.contains("Not compared: +5V"), "{} {page}", r.said());
}

/// For a script: a net without a row is in the list of nets too, and not only in the exit code. OUT is 2.5 V.
#[test]
fn a_net_without_a_row_is_in_the_json() {
    let d = Dir::new("no-row-json");
    rest(&d, "10k");
    d.file("t.csv", "Net,Measured (V)\n+5V,5.02\n");
    let r = voltage(&["bring", "a.kicad_sch", "--measured", "t.csv", "--tol", "5 %", "--json"], &d.0);
    let j: serde_json::Value = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("{e} {}", r.said()));
    let out = j["nets"].as_array().unwrap().iter().find(|n| n["net"] == "OUT").unwrap_or_else(|| panic!("{j}"));
    assert!(r.code == 5 && out["verdict"] == "Not checked" && (out["worked_out"].as_f64().unwrap() - 2.5).abs() < 1e-6 && out["measured"].is_null(), "{j}");
}

// ---------------------------------------------------------------------------------------------------------------------
// V6: the values and the nets of the board against those of the schematic.

/// Five resistors: R1 and R3 from +5V to OUT, R2, R4 and R5 from OUT to GND. The board has each pad on the net that `net` says
/// for it, and each value that `value` says.
fn project(d: &Dir, value: impl Fn(&str, &str) -> String, net: impl Fn(&str, &str) -> String) {
    let parts = [("R1", "10k", "+5V", "/OUT"), ("R2", "20k", "/OUT", "GND"), ("R3", "10k", "+5V", "/OUT"), ("R4", "20k", "/OUT", "GND"), ("R5", "20k", "/OUT", "GND")];
    let mut s = quarter_board::Doc::new();
    let mut say = |l: String| { s.say(&l).unwrap_or_else(|e| panic!("{l}: {e}")); };
    let mut board = String::from("(kicad_pcb (version 20221018) (net 0 \"\")\n");
    for (k, (name, v, one, two)) in parts.into_iter().enumerate() {
        say(format!("place R at {:.1},50.8 value {v} footprint Res:R_0402", 50.8 + 25.4 * k as f64));
        for (pin, n) in [("1", one), ("2", two)] {
            say(if n == "/OUT" { format!("label OUT at {name}.{pin}") } else { format!("power {n} at {name}.{pin}") });
        }
        board += &format!("(footprint \"Res:R_0402\" (layer \"F.Cu\") (property \"Reference\" \"{name}\" (at 0 0)) (property \"Value\" \"{}\" (at 0 0)) (pad \"1\" smd rect (net 1 \"{}\")) (pad \"2\" smd rect (net 2 \"{}\")))\n", value(name, v), net(&format!("{name}.1"), one), net(&format!("{name}.2"), two));
    }
    d.file("p/p.kicad_pro", "{}").file("p/p.kicad_sch", s.text()).file("p/p.kicad_pcb", &(board + ")")).file("p/limits.txt", "rail +5V 5 V\n");
}

#[test]
fn a_board_with_other_values_than_its_schematic_does_not_pass() {
    let d = Dir::new("values");
    project(&d, |_, v| v.into(), |_, n| n.into());
    let r = voltage(&["check", "p"], &d.0);
    assert_eq!(r.code, 0, "the board as it was drawn: {}", r.said());
    project(&d, |_, _| "999R".into(), |_, n| n.into());
    let r = voltage(&["check", "p"], &d.0);
    assert!(r.code == 3 && r.out.contains("R1 (10k in the schematic, 999R on the board)"), "{}", r.said());
}

/// R2 has its second pin on GND in the schematic and on +5V on the board: OUT is 5 V there, and not 2.5 V. GND still has two pads,
/// so no check of the board alone sees it.
#[test]
fn a_board_with_a_pad_on_another_net_does_not_pass() {
    let d = Dir::new("nets");
    project(&d, |_, v| v.into(), |pad, n| if pad == "R2.2" { "+5V".into() } else { n.into() });
    let r = voltage(&["check", "p"], &d.0);
    assert!(r.code == 3 && r.out.contains("R2.2 (GND in the schematic, +5V on the board)"), "{}", r.said());
}

/// The board has R1 in 0603, and the schematic in 0402.
#[test]
fn a_board_with_another_footprint_than_its_schematic_does_not_pass() {
    let d = Dir::new("form");
    project(&d, |_, v| v.into(), |_, n| n.into());
    let board = std::fs::read_to_string(d.0.join("p/p.kicad_pcb")).unwrap();
    d.file("p/p.kicad_pcb", &board.replacen("Res:R_0402", "Res:R_0603", 1));
    let r = voltage(&["check", "p"], &d.0);
    assert!(r.code == 3 && r.out.contains("R1 (footprint R_0402 in the schematic, R_0603 on the board)"), "{}", r.said());
}

/// Good boards: 10 kΩ written "10K", and the net OUT called MID on the board. It joins the same five pads.
#[test]
fn a_value_and_a_net_that_are_only_written_in_another_way_pass() {
    let d = Dir::new("same");
    project(&d, |_, v| v.to_uppercase(), |_, n| if n == "/OUT" { "/MID".into() } else { n.into() });
    let r = voltage(&["check", "p"], &d.0);
    assert_eq!(r.code, 0, "{}", r.said());
}

/// KiCad can keep a stroke in a name as "{slash}". The value is the same text in both files. 5 % is another one than 1 %.
#[test]
fn a_value_with_a_stroke_is_the_same_in_both_files() {
    let d = Dir::new("stroke");
    for (board, code) in [("10k{slash}1%", 0), ("10k/1%", 0), ("10k{slash}5%", 3)] {
        project(&d, |_, v| if v == "10k" { board.into() } else { v.into() }, |_, n| n.into());
        let drawn = std::fs::read_to_string(d.0.join("p/p.kicad_sch")).unwrap();
        d.file("p/p.kicad_sch", &drawn.replace("\"10k\"", "\"10k{slash}1%\""));
        let r = voltage(&["check", "p"], &d.0);
        assert!(r.code == code && (code == 0 || r.out.contains("R1 (10k/1% in the schematic, 10k/5% on the board)")), "{board}: {}", r.said());
    }
}

/// U1 has two units with two pins each: 1 and 3 on IN, 2 and 4 on OUT, and R1 joins the two nets. On the board pad 4 is on IN.
/// With one value the pad is named. With another value in the second unit nobody knows which of the two is meant, and the pads
/// of U1 were left out without a word.
#[test]
fn a_part_whose_units_differ_is_said_and_not_left_out() {
    let d = Dir::new("units");
    let pin = |n: u32, y: f64, turn: u32| format!("(pin passive line (at 0 {y} {turn}) (length 1.27) (name \"~\") (number \"{n}\"))");
    let pair = |a: u32| pin(a, 3.81, 270) + &pin(a + 1, -3.81, 90);
    let lib = format!("(lib_symbols (symbol \"X:DUAL\" (symbol \"DUAL_1_1\" {}) (symbol \"DUAL_2_1\" {})) (symbol \"X:ONE\" (symbol \"ONE_1_1\" {})))\n", pair(1), pair(3), pair(1));
    let part = |kind: &str, name: &str, value: &str, unit: u32, x: f64| format!("(symbol (lib_id \"X:{kind}\") (at {x} 50.8 0) (unit {unit}) (uuid \"{name}-{unit}\") (property \"Reference\" \"{name}\" (at 0 0 0)) (property \"Value\" \"{value}\" (at 0 0 0)) (property \"Footprint\" \"F:S\" (at 0 0 0)))\n(label \"IN\" (at {x} 46.99 0))\n(label \"OUT\" (at {x} 54.61 0))\n");
    let run = |second: &str, four: &str| {
        let sheet = format!("(kicad_sch (version 20230121) (generator \"eeschema\") (uuid \"r\") {lib}{}{}{})", part("DUAL", "U1", "LM358", 1, 50.8), part("DUAL", "U1", second, 2, 76.2), part("ONE", "R1", "1k", 1, 101.6));
        let foot = |name: &str, value: &str, pads: &[(&str, &str)]| format!("(footprint \"F:S\" (layer \"F.Cu\") (property \"Reference\" \"{name}\" (at 0 0)) (property \"Value\" \"{value}\" (at 0 0)){})\n", pads.iter().map(|(p, n)| format!(" (pad \"{p}\" smd rect (net 1 \"{n}\"))")).collect::<String>());
        let board = format!("(kicad_pcb (version 20221018) (net 0 \"\")\n{}{})", foot("U1", "LM358", &[("1", "/IN"), ("2", "/OUT"), ("3", "/IN"), ("4", four)]), foot("R1", "1k", &[("1", "/IN"), ("2", "/OUT")]));
        d.file("p/p.kicad_pro", "{}").file("p/p.kicad_sch", &sheet).file("p/p.kicad_pcb", &board).file("p/limits.txt", "rail IN 5 V\n");
        voltage(&["check", "p"], &d.0)
    };
    let r = run("LM358", "/OUT");
    assert_eq!(r.code, 0, "the board as it was drawn: {}", r.said());
    let r = run("LM358", "/IN");
    assert!(r.code == 3 && r.out.contains("U1.4 (OUT in the schematic, IN on the board)"), "{}", r.said());
    let r = run("LM358B", "/IN");
    assert!(r.code == 5 && r.out.lines().any(|l| l.starts_with("Not checked") && l.contains("Nets of schematic and board") && l.contains("U1")), "{}", r.said());
}

// ---------------------------------------------------------------------------------------------------------------------
// V8: what a run worked out.

/// The number behind `name = ` in what a run said, in the plain unit.
fn number(out: &str, name: &str) -> f64 {
    let line = out.lines().find_map(|l| l.trim().strip_prefix(name).and_then(|l| l.strip_prefix(" = "))).unwrap_or_else(|| panic!("no {name} in: {out}"));
    let (n, unit) = line.split_once(' ').unwrap();
    n.parse::<f64>().unwrap() * match unit.chars().next().unwrap() { 'm' => 1e-3, 'µ' => 1e-6, _ => 1. }
}

/// t63 = R × C = 1 ms and vend = 1 - e^-4 = 0.982 V. V(out) never comes to 2 V, so `never` has no number and says so. The command
/// printed nothing at all and ended with 0. At rest a divider of 1 kΩ and 3 kΩ under 10 V has 7.5 V, and 10 kΩ into 100 nF has its
/// corner at 1 / (2π · 1 ms) = 159.2 Hz.
#[test]
fn a_run_says_what_it_worked_out() {
    let d = Dir::new("run");
    d.file("rc.asc", &rc(&["!.meas tran never when V(out)=2"]));
    let r = voltage(&["run", "rc.asc"], &d.0);
    assert_eq!(r.code, 0, "{}", r.said());
    assert!((number(&r.out, "t63") - 1e-3).abs() < 1e-5 && (number(&r.out, "vend") - 0.982).abs() < 1e-3, "{}", r.out);
    assert!(r.out.contains("never = not found") && r.out.contains("nothing was checked"), "{}", r.out);
    d.file("op.asc", &asc(&[("voltage", "V1", "10", &["a", "0"]), ("res", "R1", "1k", &["a", "out"]), ("res", "R2", "3k", &["out", "0"])], &["!.op"]));
    let r = voltage(&["run", "op.asc"], &d.0);
    assert!(r.code == 0 && (number(&r.out, "V(out)") - 7.5).abs() < 1e-3 && r.out.contains("nothing was checked"), "{}", r.said());
    d.file("ac.asc", &asc(&[("voltage", "V1", "AC 1", &["a", "0"]), ("res", "R1", "10k", &["a", "out"]), ("cap", "C1", "100n", &["out", "0"])], &["!.ac dec 100 1 100k"]));
    let r = voltage(&["run", "ac.asc"], &d.0);
    assert!(r.code == 0 && r.out.contains("-3 dB at 159.2 Hz"), "{}", r.said());
}

/// The exit code 0 of a run is not a pass, also where the drawing has a limit that it breaks: t63 is 1 ms and at most 0.5 ms are
/// allowed. One limit on the sheet and one in the file beside it.
#[test]
fn a_run_says_that_it_held_no_limit() {
    let d = Dir::new("unheld");
    d.file("rc.asc", &rc(&["!* limit t63 value <= 0.5 ms"]));
    let r = voltage(&["run", "rc.asc"], &d.0);
    assert!(r.code == 0 && r.out.ends_with("The limit in this drawing was not checked here. voltage check rc.asc does that.\n"), "{}", r.said());
    d.file("rc.limits.txt", "vend value >= 0.9 V\n");
    let r = voltage(&["run", "rc.asc"], &d.0);
    assert!(r.code == 0 && r.out.contains("The limit in this drawing and those in rc.limits.txt were not checked here."), "{}", r.said());
}

/// The drawing that is shipped as an example has a `.meas`, and its run was as silent.
#[test]
fn the_example_that_is_shipped_says_its_ripple() {
    let r = voltage(&["run", "examples/converter/output-filter.asc"], Path::new(env!("CARGO_MANIFEST_DIR")));
    assert!(r.code == 0 && number(&r.out, "vpp") > 0., "{}", r.said());
}
