//! Rows 44, 70, 128 and 166, through the real program. Made-up parts and numbers, worked out by hand:
//! cost: R1 R2 at 0.01, C1 at 0.02, U1 at 0.30: parts 0.34, with a bare board of 1: 1.34. At 100 boards 200 resistors reach the
//! price break of 100 (0.004): parts 0.328, one-time 50 / 100 = 0.5: 1.828.
//! thermal: the curve falls from 3 A at 70 C to 0 A at 125 C. At 80 C it allows 3 - 3 x 10/55 = 2.455 A, so 2 A has 0.455 to
//! spare, the least of the log (first at row 6). U1 rises to 85 C and stays: 20 C under 125 - 20.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-jobs2-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

const BOM: &str = "Reference,Qty,Value,Footprint,MPN\nR1 R2,2,10k,R_0402,RC10K\nC1,1,100n,C_0402,\nU1,1,LM358,SOIC-8,LM358DR\n";
const PRICES: &str = "MPN,Value,Footprint,Min qty,Price\nRC10K,,,0,0.01\nRC10K,,,100,0.004\n,100n,C_0402,,0.02\nLM358DR,,,,0.30\n";

#[test]
fn row_70_a_board_is_costed_and_held_against_its_budget() {
    let d = Dir::new("cost");
    d.put("bom.csv", BOM);
    d.put("prices.csv", PRICES);
    let (code, said) = d.say(&["cost", "bom.csv", "prices.csv", "--board-price", "1", "--budget", "1.34"]);
    assert!(code == 0 && said.contains("1.34 per board for 1 boards: parts 0.34"), "{code} {said}");
    let (code, said) = d.say(&["cost", "bom.csv", "prices.csv", "--board-price", "1", "--boards", "100", "--once", "50", "--budget", "1.8"]);
    assert!(code == 3 && said.contains("1.828 per board for 100 boards: parts 0.328, bare board 1, one-time 0.5"), "{code} {said}");
    // A part without a price is never free.
    d.put("few.csv", "MPN,Price\nRC10K,0.01\n");
    let (code, said) = d.say(&["cost", "bom.csv", "few.csv", "--board-price", "0", "--budget", "5"]);
    assert!(code == 5 && said.contains("At least 0.02 per board") && said.contains("C1 (100n C_0402)"), "{code} {said}");
    assert_eq!(d.say(&["cost", "bom.csv", "prices.csv"]).0, 2);
}

fn log(u1: [f64; 8], load: [f64; 8]) -> String {
    let air = [25, 40, 55, 70, 80, 80, 80, 80];
    (0..8).fold("t,U1 C,I A,Air C\n".to_string(), |s, i| s + &format!("{i},{},{},{}\n", u1[i], load[i], air[i]))
}

const PARTS: &str = "Part,Temperature,Rating,Margin,Load,At,Curve\nU1,U1 C,125,20,,,\nQ1,,,,I A,Air C,-40:3 70:3 125:0\n";
const WARM: [f64; 8] = [40., 60., 75., 82., 84., 85., 85., 85.];
const LOAD: [f64; 8] = [2., 2., 2., 2., 2., 2., 1., 1.];

#[test]
fn rows_128_and_166_temperatures_against_ratings_and_load_against_derating() {
    let d = Dir::new("thermal");
    d.put("parts.csv", PARTS);
    d.put("log.csv", &log(WARM, LOAD));
    let (code, said) = d.say(&["thermal", "log.csv", "parts.csv"]);
    assert!(code == 0 && said.contains("highest 85 C against 105 C") && said.contains("20 C to spare"), "{code} {said}");
    assert!(said.contains("nearest at row 6: load 2 at 80 C, allowed 2.455, spare 0.455; 0 of 8 samples over"), "{said}");
    d.put("hot.csv", &log(WARM, [2., 2., 2., 2., 2., 2.6, 1., 1.]));
    let (code, said) = d.say(&["thermal", "hot.csv", "parts.csv"]);
    assert!(code == 3 && said.contains("1 of 8 samples over"), "{code} {said}");
    d.put("over.csv", &log([40., 60., 90., 100., 104., 106., 106., 106.], LOAD));
    assert_eq!(d.say(&["thermal", "over.csv", "parts.csv"]).0, 3);
    // Still climbing: under the rating, and no pass.
    d.put("rising.csv", &log([30., 40., 50., 60., 70., 80., 90., 100.], LOAD));
    let (code, said) = d.say(&["thermal", "rising.csv", "parts.csv"]);
    assert!(code == 5 && said.contains("still climbing"), "{code} {said}");
    // A blank sample is not 0.
    d.put("blank.csv", &log(WARM, LOAD).replace("3,82,", "3,,"));
    assert_eq!(d.say(&["thermal", "blank.csv", "parts.csv"]).0, 5);
    // Neither is a time that is blank, goes back or cannot be read: what the logger missed there would not be seen.
    for (from, to) in [("\n3,82,", "\n,82,"), ("\n3,82,", "\n1.5,82,"), ("\n3,82,", "\nthree,82,")] {
        d.put("clock.csv", &log(WARM, LOAD).replace(from, to));
        let (code, said) = d.say(&["thermal", "clock.csv", "parts.csv"]);
        assert!(code == 5 && said.contains("The time in row 5 of the log"), "{to:?}: {code} {said}");
    }
    // A clock in whole minutes writes each time twice, and that is no fault of the log.
    let minutes = log(WARM, LOAD).lines().enumerate().fold(String::new(), |s, (i, l)| if i == 0 { s + l + "\n" } else { s + &format!("12:{:02},{}\n", (i - 1) / 2, l.split_once(',').expect("a time").1) });
    d.put("minutes.csv", &minutes);
    let (code, said) = d.say(&["thermal", "minutes.csv", "parts.csv"]);
    assert_eq!(code, 0, "{said}");
}

/// The logger stood still from sample 5 to 25: how hot the part was then is not in the log. A minute a sample as a clock, over
/// midnight, says the same.
#[test]
fn rows_128_and_166_a_log_with_a_hole_in_its_time_is_no_pass() {
    let d = Dir::new("loghole");
    d.put("parts.csv", PARTS);
    d.put("hole.csv", &log(WARM, LOAD).replace("\n6,", "\n26,").replace("\n7,", "\n27,"));
    let (code, said) = d.say(&["thermal", "hole.csv", "parts.csv"]);
    assert!(code == 5 && said.matches("There is no sample from 5 to 26").count() >= 2, "{code} {said}");
    let clock = |last: [&str; 2]| ["23:56:00", "23:57:00", "23:58:00", "23:59:00", "00:00:00", "00:01:00", last[0], last[1]].iter().zip(log(WARM, LOAD).lines().skip(1)).fold("time,U1 C,I A,Air C\n".to_string(), |s, (t, l)| s + *t + &l[1..] + "\n");
    d.put("clock.csv", &clock(["00:02:00", "00:03:00"]));
    let (code, said) = d.say(&["thermal", "clock.csv", "parts.csv"]);
    assert_eq!(code, 0, "{said}");
    d.put("clock.csv", &clock(["00:32:00", "00:33:00"]));
    let (code, said) = d.say(&["thermal", "clock.csv", "parts.csv"]);
    assert!(code == 5 && said.contains("There is no sample from"), "{code} {said}");
}

/// 4.1 mV of a thermocouple is 100 C, and no 4.1 C. A column in F is not one in C either.
#[test]
fn rows_128_and_166_a_column_in_another_unit_is_no_pass() {
    let d = Dir::new("unit");
    let good = log(WARM, LOAD);
    d.put("log.csv", &good.replace("U1 C", "U1 (C)").replace("Air C", "Air (C)"));
    let parts = PARTS.replace("U1 C", "U1 (C)").replace("Air C", "Air (C)");
    d.put("parts.csv", &parts);
    let (code, said) = d.say(&["thermal", "log.csv", "parts.csv"]);
    assert_eq!(code, 0, "{said}");
    d.put("mv.csv", &log([1.6, 2.4, 3.1, 3.4, 3.4, 3.5, 3.5, 3.5], LOAD).replace("U1 C", "U1 (mV)"));
    d.put("mv-parts.csv", "Part,Temperature,Rating,Margin\nU1,U1 (mV),125,20\n");
    let (code, said) = d.say(&["thermal", "mv.csv", "mv-parts.csv"]);
    assert!(code == 5 && said.contains("in mV, and the rating is in C"), "{code} {said}");
    for name in ["U1_mV", "U1 deg F"] {
        d.put("other.csv", &good.replace("U1 C", name));
        d.put("other-parts.csv", &format!("Part,Temperature,Rating,Margin\nU1,{name},125,20\n"));
        let (code, said) = d.say(&["thermal", "other.csv", "other-parts.csv"]);
        assert!(code == 5 && said.contains("and the rating is in C"), "{name}: {code} {said}");
    }
    d.put("f.csv", &good.replace("Air C", "Air (F)"));
    d.put("f-parts.csv", "Part,Load,At,Curve\nQ1,I A,Air (F),-40:3 70:3 125:0\n");
    let (code, said) = d.say(&["thermal", "f.csv", "f-parts.csv"]);
    assert!(code == 5 && said.contains("in F, and the curve is in C"), "{code} {said}");
}

/// The column of time is called "Elapsed (s)", and the logger stood still from 5 to 26 s.
#[test]
fn rows_128_and_166_a_hole_is_seen_under_another_name_of_the_time() {
    let d = Dir::new("elapsed");
    d.put("parts.csv", PARTS);
    let named = log(WARM, LOAD).replacen("t,", "Elapsed (s),", 1);
    d.put("log.csv", &named);
    let (code, said) = d.say(&["thermal", "log.csv", "parts.csv"]);
    assert_eq!(code, 0, "{said}");
    d.put("hole.csv", &named.replace("\n6,", "\n26,").replace("\n7,", "\n27,"));
    let (code, said) = d.say(&["thermal", "hole.csv", "parts.csv"]);
    assert!(code == 5 && said.contains("There is no sample from 5 to 26"), "{code} {said}");
}

/// QA of 23 December: a load column of zeros is under any curve, and passed. Nothing was loaded.
#[test]
fn row_166_a_load_that_is_0_in_every_sample_is_no_pass() {
    let d = Dir::new("noload");
    d.put("derate.csv", "Part,Load,At,Curve\nQ1,I A,Air C,-40:3 70:3 125:0\n");
    d.put("log.csv", &log(WARM, [0.; 8]));
    let (code, said) = d.say(&["thermal", "log.csv", "derate.csv"]);
    assert!(code == 5 && said.contains("no load was measured"), "{code} {said}");
}

#[test]
fn row_44_variants_say_what_is_fitted() {
    let d = Dir::new("variants");
    d.put("bom.csv", BOM);
    d.put("v.csv", "Reference,Basic,Full\nR2,dnf,fit\nU1,dnf,fit\n");
    let (code, said) = d.say(&["variants", "bom.csv", "v.csv"]);
    assert!(code == 0 && said.contains("Basic: 2 fitted, 2 not fitted: R2 U1") && said.contains("Full: 4 fitted, 0 not fitted"), "{code} {said}");
    let (code, said) = d.say(&["variants", "bom.csv", "v.csv", "--variant", "Basic"]);
    assert!(code == 0 && said.contains("R1,1,10k,R_0402,,RC10K,") && said.contains("C1,1,100n") && !said.contains("LM358"), "{code} {said}");
    d.put("bad.csv", "Reference,Basic\nR9,dnf\n");
    assert_eq!(d.say(&["variants", "bom.csv", "bad.csv"]).0, 2);
}

/// The rated voltage of the BOM was left out of the variant, and nothing said so.
#[test]
fn row_44_a_variant_keeps_the_rated_voltage() {
    let d = Dir::new("rated");
    d.put("bom.csv", "Reference,Value,Voltage\nC1,1u,50V\nC2,1u,\nC3,1u,16V\n");
    d.put("v.csv", "Reference,A\nC3,dnf\n");
    let (code, said) = d.say(&["variants", "bom.csv", "v.csv", "--variant", "A"]);
    assert!(code == 0 && said.contains("LCSC,Other part numbers,Rated voltage\nC1,1,1u,,,,,,50V\nC2,1,1u,,,,,,\n") && !said.contains("16V"), "{code} {said}");
}

/// QA of 23 December: a part that the BOM marks DNP came out of a variant as a fitted one.
#[test]
fn row_44_a_part_that_the_bom_marks_dnp_is_fitted_in_no_variant() {
    let d = Dir::new("dnp");
    d.put("bom.csv", "Reference,Value,DNP\nR1,10k,\nR9,0R,DNP\n\"R7,R8\",1k,DNP\n");
    d.put("v.csv", "Reference,A,B\nR8,dnf,fit\n");
    let (code, said) = d.say(&["variants", "bom.csv", "v.csv"]);
    assert!(code == 0 && said.contains("A: 1 fitted, 3 not fitted: R7 R8 R9") && said.contains("B: 2 fitted, 2 not fitted: R7 R9"), "{code} {said}");
    let (code, said) = d.say(&["variants", "bom.csv", "v.csv", "--variant", "A"]);
    assert!(code == 0 && said.contains("R1,1,10k") && !said.contains("R9") && !said.contains("0R"), "{code} {said}");
    let (_, said) = d.say(&["variants", "bom.csv", "v.csv", "--variant", "B"]);
    assert!(said.contains("R8,1,1k") && !said.contains("R7") && !said.contains("R9"), "{said}");
    d.put("odd.csv", "Reference,Value,DNP\nR1,10k,maybe\n");
    d.put("w.csv", "Reference,A\nR1,fit\n");
    assert_eq!(d.say(&["variants", "odd.csv", "w.csv", "--variant", "A"]).0, 2);
}

/// QA of 23 December: `--tol nan` made a line at 3.3 V and one at 0 V the same capture, exit 0.
#[test]
fn a_tolerance_that_is_no_number_of_0_or_more_is_refused() {
    let d = Dir::new("tol");
    d.put("a.csv", "Time (s),CH1 (V)\n0,3.3\n1,3.3\n2,3.3\n");
    d.put("b.csv", "Time (s),CH1 (V)\n0,0\n1,0\n2,0\n");
    for bad in [["--tol", "nan"], ["--tol", "inf"], ["--tol", "-1"], ["--rel", "nan"], ["--channel-tol", "CH1=inf"]] {
        let (code, said) = d.say(&["compare", "a.csv", "b.csv", bad[0], bad[1]]);
        assert!(code == 2 && said.contains("usage"), "{bad:?}: {code} {said}");
    }
    // 3.3 V apart under a tolerance of 4 V is the same, and under 3 V it is not.
    assert_eq!(d.say(&["compare", "a.csv", "b.csv", "--tol", "4"]).0, 0);
    assert_ne!(d.say(&["compare", "a.csv", "b.csv", "--tol", "3"]).0, 0);
}

#[test]
fn row_70_a_decimal_comma_is_not_a_price_of_nothing() {
    let d = Dir::new("comma");
    d.put("bom.csv", BOM);
    d.put("prices.csv", &PRICES.replace("LM358DR,,,,0.30", "LM358DR,,,,0,30"));
    let (code, said) = d.say(&["cost", "bom.csv", "prices.csv", "--board-price", "1", "--budget", "1.2"]);
    assert!(code == 2 && said.contains("decimal comma"), "{code} {said}");
}

#[test]
fn rows_128_and_166_a_short_slow_climbing_or_dead_log_is_no_pass() {
    let d = Dir::new("nopass");
    d.put("parts.csv", PARTS);
    d.put("derate.csv", "Part,Load,At,Curve\nQ1,I A,Air C,-40:3 70:3 125:0\n");
    d.put("one.csv", "t,I A,Air C\n0,1,25\n");
    assert_eq!(d.say(&["thermal", "one.csv", "derate.csv"]).0, 5);
    // 0.9 C a sample up to 104.9 C, under the limit of 105 C.
    d.put("slow.csv", &log([98.6, 99.5, 100.4, 101.3, 102.2, 103.1, 104.0, 104.9], LOAD));
    let (code, said) = d.say(&["thermal", "slow.csv", "parts.csv"]);
    assert!(code == 5 && said.contains("still climbing"), "{code} {said}");
    for flat in [0., -999.] {
        d.put("dead.csv", &log([flat; 8], LOAD));
        let (code, said) = d.say(&["thermal", "dead.csv", "parts.csv"]);
        assert!(code == 5 && said.contains("dead sensor"), "{flat}: {code} {said}");
    }
}

#[test]
fn row_44_the_variant_bom_keeps_other_part_numbers() {
    let d = Dir::new("other");
    d.put("bom.csv", "Reference,Qty,Value,Footprint,Other part numbers\nR1,1,10k,R_0402,ALT-1\n");
    d.put("v.csv", "Reference,A\nR1,fit\n");
    let (code, said) = d.say(&["variants", "bom.csv", "v.csv", "--variant", "A"]);
    assert!(code == 0 && said.contains("Other part numbers") && said.contains("ALT-1"), "{code} {said}");
}

#[test]
fn rows_128_and_166_a_steady_ambient_and_a_noisy_settled_part_still_pass() {
    let d = Dir::new("steady");
    d.put("derate.csv", "Part,Load,At,Curve\nQ1,I A,Air C,-40:3 70:3 125:0\n");
    let rows = |air: &str| (0..8).fold("t,I A,Air C\n".to_string(), |s, i| s + &format!("{i},2,{air}\n"));
    d.put("steady.csv", &rows("25"));
    let (code, said) = d.say(&["thermal", "steady.csv", "derate.csv"]);
    assert!(code == 0, "{code} {said}");
    d.put("zero.csv", &rows("0"));
    assert_eq!(d.say(&["thermal", "zero.csv", "derate.csv"]).0, 5);
    // Noise of 1 C and more on a settled part: the means of the last two quarters are 85 and 86.
    d.put("parts.csv", PARTS);
    d.put("noisy.csv", &log([40., 60., 75., 82., 84., 86., 85.5, 86.5], LOAD));
    let (code, said) = d.say(&["thermal", "noisy.csv", "parts.csv"]);
    assert!(code == 0, "{code} {said}");
}

#[test]
fn rows_128_and_166_what_has_not_settled_does_not_pass_and_a_steady_ambient_does() {
    let d = Dir::new("settle");
    d.put("parts.csv", PARTS);
    // Up, down and up again: the means of the last two quarters are both 70.
    d.put("bounce.csv", &log([40., 50., 60., 70., 90., 50., 60., 80.], LOAD));
    let (code, said) = d.say(&["thermal", "bounce.csv", "parts.csv"]);
    assert!(code == 5 && said.contains("not steady"), "{code} {said}");
    // A curve alone, with its temperature still climbing.
    d.put("derate.csv", "Part,Load,At,Curve\nQ1,I A,Case C,-40:3 70:3 125:0\n");
    d.put("case.csv", &(0..8).fold("t,I A,Case C\n".to_string(), |s, i| s + &format!("{i},1,{}\n", 30 + 10 * i)));
    let (code, said) = d.say(&["thermal", "case.csv", "derate.csv"]);
    assert!(code == 5 && said.contains("still climbing"), "{code} {said}");
    // The air as a rated reading: steady is ordinary, and the output says what cannot be told.
    d.put("air.csv", "Part,Temperature,Rating\nAmbient,Air C,40\n");
    d.put("room.csv", &(0..8).fold("t,Air C\n".to_string(), |s, i| s + &format!("{i},25\n")));
    let (code, said) = d.say(&["thermal", "room.csv", "air.csv"]);
    assert!(code == 0 && said.contains("never changes") && said.contains("froze"), "{code} {said}");
    // A part under load that never moves was not measured.
    d.put("loaded.csv", "Part,Temperature,Rating,Load,At,Curve\nU1,U1 C,125,I A,Air C,-40:3 70:3 125:0\n");
    d.put("stuck.csv", &log([25.; 8], LOAD));
    assert_eq!(d.say(&["thermal", "stuck.csv", "loaded.csv"]).0, 5);
}

#[test]
fn a_column_that_stands_twice_is_refused_and_not_skipped() {
    let d = Dir::new("twice");
    d.put("bom.csv", BOM);
    d.put("prices.csv", "MPN,Price,Price\nRC10K,0.01,9\n");
    let (code, said) = d.say(&["cost", "bom.csv", "prices.csv", "--board-price", "1"]);
    assert!(code == 2 && said.contains("stands twice"), "{code} {said}");
    d.put("log.csv", &log(WARM, LOAD));
    d.put("parts.csv", "Part,Temperature,Rating,Rating\nU1,U1 C,125,50\n");
    let (code, said) = d.say(&["thermal", "log.csv", "parts.csv"]);
    assert!(code == 2 && said.contains("stands twice"), "{code} {said}");
}

#[test]
fn a_bom_with_two_mpn_columns_is_refused() {
    let e = voltage::bom::read(&voltage::csv::read_text("Ref,MPN,MPN\nR1,A1,B2\n")).unwrap_err();
    assert!(e.message.contains("stands twice"), "{}", e.message);
}

/// The same good log without its column of time: the logger may have stood still while the part was hot, and nobody would see it.
#[test]
fn rows_128_and_166_a_log_without_a_time_is_no_pass() {
    let d = Dir::new("notime");
    d.put("parts.csv", PARTS);
    let bare = log(WARM, LOAD).lines().fold(String::new(), |s, l| s + l.split_once(',').expect("a time").1 + "\n");
    assert!(bare.starts_with("U1 C,I A,Air C\n40,2,25\n"), "{bare}");
    d.put("bare.csv", &bare);
    let (code, said) = d.say(&["thermal", "bare.csv", "parts.csv"]);
    assert!(code == 5 && said.matches("The log has no column of time").count() >= 2 && !said.contains("[PASS]"), "{code} {said}");
    // A part over its rating is over it all the same: 106 C against 125 less 20.
    let hot = log([40., 60., 90., 100., 104., 106., 106., 106.], LOAD).lines().fold(String::new(), |s, l| s + l.split_once(',').expect("a time").1 + "\n");
    d.put("hot.csv", &hot);
    assert_eq!(d.say(&["thermal", "hot.csv", "parts.csv"]).0, 3);
    // The time under the heading of many loggers.
    d.put("log.csv", &log(WARM, LOAD).replacen("t,", "Log time (s),", 1));
    let (code, said) = d.say(&["thermal", "log.csv", "parts.csv"]);
    assert_eq!(code, 0, "{said}");
    d.put("hole.csv", &log(WARM, LOAD).replacen("t,", "Log time (s),", 1).replace("\n6,", "\n26,").replace("\n7,", "\n27,"));
    let (code, said) = d.say(&["thermal", "hole.csv", "parts.csv"]);
    assert!(code == 5 && said.contains("There is no sample from 5 to 26"), "{code} {said}");
}
