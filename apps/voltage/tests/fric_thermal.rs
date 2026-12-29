//! `voltage thermal` with the export of a logger as it is: title lines above the heading, and the time as a clock. By hand: U1
//! ends at 85 C and may have 125 - 20 = 105, so 20 are left. Samples come every minute, 60 s.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-fric-thermal-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("parts.csv"), "Part,Temperature,Rating,Margin\nU1,U1 C,125,20\n").unwrap();
        Dir(d)
    }
    fn thermal(&self, log: &str) -> (i32, String) {
        std::fs::write(self.0.join("log.csv"), log).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["thermal", "log.csv", "parts.csv"]).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

const TITLES: &str = "Logger LX-16, serial 1182\nOperator,M. Example,Lab 2,Bench 4\nStart,24.12.2026 10:00\nInterval (s),60\n\n";
const TIMES: [&str; 8] = ["10:43:00", "10:44:00", "10:45:00", "10:46:00", "10:47:00", "10:48:00", "10:49:00", "10:50:00"];
const WARM: [f64; 8] = [40., 60., 75., 82., 84., 85., 85., 85.];

fn log(times: [&str; 8], u1: [f64; 8]) -> String {
    times.iter().zip(u1).fold("Time,U1 C,Air C\n".to_string(), |s, (t, u)| s + &format!("{t},{u},25\n"))
}

#[test]
fn the_heading_is_found_below_the_title_lines_of_the_logger() {
    let d = Dir::new("titles");
    let (code, said) = d.thermal(&(TITLES.to_string() + &log(TIMES, WARM)));
    assert!(code == 0 && said.contains("20 C to spare, 8 samples") && said.contains("The heading is in line 6 of the log"), "{code} {said}");
    // 106 C is over 105, with the titles as without them.
    let (code, said) = d.thermal(&(TITLES.to_string() + &log(TIMES, [40., 60., 90., 100., 104., 106., 106., 106.])));
    assert!(code == 3 && said.contains("highest 106 C"), "{code} {said}");
    // A time that cannot be read is named by its line in the file: 5 titles, the heading, and the fourth sample.
    let (code, said) = d.thermal(&(TITLES.to_string() + &log(TIMES, WARM).replace("10:46:00", "later")));
    assert!(code == 5 && said.contains("The time in row 10 of the log"), "{code} {said}");
    // A file without titles says nothing of them.
    let (code, said) = d.thermal(&log(TIMES, WARM));
    assert!(code == 0 && !said.contains("The heading is in line"), "{code} {said}");
}

/// The first of two tables in one file has the hot samples. Read from the second heading on, they would be lost: 110 C passed.
#[test]
fn samples_above_the_heading_are_refused_and_not_dropped() {
    let d = Dir::new("two");
    let first = "Time,U1 case\n10:00:00,110\n10:01:00,110\n";
    let (code, said) = d.thermal(&(first.to_string() + &log(TIMES, WARM)));
    assert!(code == 2 && said.contains("line 2 has numbers like a sample") && said.contains("heading in line 4"), "{code} {said}");
    // The date in a column of its own: the first cell is no time, and the samples were lost all the same.
    for date in ["2026-12-23", "23 Dec 2026"] {
        let first = format!("Date,Time,U1 case\n{date},10:00:00,110\n{date},10:01:00,110\n");
        let (code, said) = d.thermal(&(first + &log(TIMES, WARM)));
        assert!(code == 2 && said.contains("line 2 has numbers like a sample"), "{date}: {code} {said}");
    }
    // No line has the column that the parts name.
    let (code, said) = d.thermal(&(TITLES.to_string() + &log(TIMES, WARM).replace("U1 C", "U7 C")));
    assert!(code == 2 && said.contains("No line of the file has all the columns"), "{code} {said}");
}

/// 10:47:00 to 11:04:30 is 17 minutes and 30 seconds without a sample.
#[test]
fn a_stop_of_the_logger_is_told_as_clock_times() {
    let d = Dir::new("clock");
    let mut times = TIMES;
    (times[5], times[6], times[7]) = ("11:04:30", "11:05:30", "11:06:30");
    let (code, said) = d.thermal(&(TITLES.to_string() + &log(times, WARM)));
    assert!(code == 5 && said.contains("There is no sample from 10:47:00 to 11:04:30, where one comes every 60.0 s"), "{code} {said}");
}

/// The same clock on two days, 24 hours and a minute apart: only the column of the date shows it.
#[test]
fn a_stop_of_a_day_is_seen_in_a_column_of_the_date() {
    let d = Dir::new("day");
    let with = |last: &str| {
        let rows = TIMES.iter().zip(WARM).enumerate();
        rows.fold("Date,Time,U1 C\n".to_string(), |s, (i, (t, u))| s + &format!("{},{t},{u}\n", if i < 5 { "2026-12-23" } else { last }))
    };
    let (code, said) = d.thermal(&with("2026-12-23"));
    assert_eq!(code, 0, "{said}");
    let (code, said) = d.thermal(&with("2026-12-24"));
    assert!(code == 5 && said.contains("from 2026-12-23 10:47:00 to 2026-12-24 10:48:00"), "{code} {said}");
}

/// The clock alone goes on by one minute, 10:47 to 10:48, and passed. A date in words, or one that is written only where it
/// changes, says that a day may lie between them.
#[test]
fn a_date_that_cannot_be_read_is_not_dropped() {
    let d = Dir::new("words");
    let with = |heading: &str, first: [&str; 5], last: &str| {
        let rows = TIMES.iter().zip(WARM).enumerate();
        rows.fold(format!("{heading},Time,U1 C\n"), |s, (i, (t, u))| s + &format!("{},{t},{u}\n", first.get(i).unwrap_or(&last)))
    };
    let words = ["23 Dec 2026"; 5];
    for (heading, first, last) in [("Date", words, "24 Dec 2026"), ("Date (UTC)", words, "24 Dec 2026"), ("Day", ["1"; 5], "2"), ("Date", [""; 5], "2026-12-24"), ("Date", ["2026-12-23", "", "", "", ""], "2026-12-24")] {
        let (code, said) = d.thermal(&with(heading, first, last));
        assert!(code == 5 && said.contains("a stop of a day would not be seen"), "{heading} {last}: {code} {said}");
    }
    let (code, said) = d.thermal(&with("Date (UTC)", ["2026-12-23"; 5], "2026-12-24"));
    assert!(code == 5 && said.contains("from 2026-12-23 10:47:00 to 2026-12-24 10:48:00"), "{code} {said}");
    // One day in every row: there is no stop to miss.
    let (code, said) = d.thermal(&with("Date", words, "23 Dec 2026"));
    assert_eq!(code, 0, "{said}");
}
