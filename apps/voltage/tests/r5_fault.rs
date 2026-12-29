//! Through the real program. A board with an input, a 5 V and a 3.3 V regulator behind each other, a clock on 3.3 V and
//! a reset that needs 3.3 V and the clock.

use std::process::Command;

const HEAD: &str = "Node,Fed by,Least,Most,Unit,Measured\n";

fn nodes(v: [&str; 5]) -> String {
    format!("{HEAD}VIN,,11,13,V,{}\n5V,VIN,4.8,5.2,V,{}\n3V3,5V,3.2,3.4,V,{}\nCLK,3V3,2.4,,V,{}\nRESET,3V3; CLK,2.4,,V,{}\n", v[0], v[1], v[2], v[3], v[4])
}

#[test]
fn row_115_a_fault_is_found_and_kept_in_a_log_until_it_is_proven_fixed() {
    let dir = std::env::temp_dir().join(format!("voltage-fault-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let go = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("fault").args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let say = |v: [&str; 5], more: &[&str]| {
        std::fs::write(dir.join("n.csv"), nodes(v)).unwrap();
        go(&[&["n.csv"][..], more].concat())
    };
    let (code, said) = say(["12", "5.01", "3.3", "3.1", "3.2"], &[]);
    assert!(code == 0 && said.contains("All 5 checks passed") && said.contains("Every node is right"), "{code} {said}");
    // The 3.3 V is low while 5 V is right: the clock and the reset behind it may only follow.
    let (code, said) = say(["12", "5.01", "1.1", "0.4", "0"], &["--log", "log.csv", "--serial", "SN7", "--symptom", "does not boot", "--by", "Ada"]);
    assert!(code == 3 && said.contains("A fault begins at 3V3: 5V is right") && said.contains("may only follow from it: CLK, RESET") && said.contains("Fault 1 was added to log.csv"), "{code} {said}");
    // The reset is low and only the input was measured: what to measure next is the 5 V, the first that is not known.
    let (code, said) = say(["12", "", "", "", "0"], &[]);
    assert!(code == 3 && !said.contains("A fault begins") && said.contains("Measure next: 5V."), "{code} {said}");
    // Two faults that have nothing to do with each other do not hide one another.
    let (_, said) = say(["12", "5", "3.3", "0.2", "0"], &[]);
    assert!(said.contains("begins at CLK: 3V3 is right") && !said.contains("begins at RESET"), "{said}");
    // The input is too high and the 5 V behind it is right: the low 3.3 V is a fault of its own.
    let (_, said) = say(["15", "5.01", "1.1", "0.4", "0"], &[]);
    assert!(said.contains("begins at VIN: it is an input") && said.contains("begins at 3V3: 5V is right") && said.contains("may only follow from it: CLK, RESET"), "{said}");
    assert_eq!(say(["12", "5", "3.3", "3.1", ""], &[]).0, 5);
    // The log: open, closed without its evidence, and closed with everything.
    let log = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    let first = log("log.csv");
    assert!(first.lines().count() == 2 && first.contains(",SN7,does not boot,3V3,Ada,,,,,"), "{first}");
    let (code, said) = go(&["--check", "log.csv"]);
    assert!(code == 3 && said.contains("does not boot: open"), "{code} {said}");
    let today = first.lines().nth(1).unwrap().split(',').nth(1).unwrap().to_string();
    let closed = |cells: &str| first.replace("Ada,,,,,", &format!("Ada,{cells},{today}"));
    std::fs::write(dir.join("half.csv"), closed("U3 cracked,,U3 replaced,3V3 is 3.31 V")).unwrap();
    let (code, said) = go(&["--check", "half.csv"]);
    assert!(code == 5 && said.contains("closed without: evidence"), "{code} {said}");
    std::fs::write(dir.join("whole.csv"), closed("U3 cracked,seen under the microscope,U3 replaced,3V3 is 3.31 V")).unwrap();
    assert_eq!(go(&["--check", "whole.csv"]).0, 0);
    std::fs::write(dir.join("later.csv"), closed("U3 cracked,seen under the microscope,U3 replaced,3V3 is 3.31 V").replace(&format!(",{today}\n"), ",2999-01-01\n")).unwrap();
    assert_eq!(go(&["--check", "later.csv"]).0, 5);
    // A second fault gets the next number, and the line before it stays as it was.
    let (_, said) = say(["12", "0.1", "0", "0", "0"], &["--log", "log.csv", "--serial", "SN8", "--symptom", "dead", "--by", "Ada"]);
    assert!(said.contains("Fault 2 was added") && log("log.csv").starts_with(&first), "{said}");
    // Nodes in a circle, and a feeder that has no row.
    std::fs::write(dir.join("x.csv"), format!("{HEAD}A,B,1,2,V,1\nB,A,1,2,V,1\n")).unwrap();
    assert_eq!(go(&["x.csv"]).0, 2);
    std::fs::write(dir.join("x.csv"), format!("{HEAD}A,C,1,2,V,1\n")).unwrap();
    assert_eq!(go(&["x.csv"]).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}

/// Two faults that were added at one moment had one number, and one of them was gone. The other program is this test, as in
/// the test of `voltage log`.
#[test]
fn a_fault_that_is_added_at_the_same_moment_is_kept() {
    let dir = std::env::temp_dir().join(format!("voltage-fault-two-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("n.csv"), nodes(["12", "5.01", "1.1", "0.4", "0"])).unwrap();
    let add = |serial: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_voltage"));
        c.args(["fault", "n.csv", "--log", "log.csv", "--serial", serial, "--symptom", "dead", "--by", "Ada"]).current_dir(&dir);
        c
    };
    assert_eq!(add("SN7").status().unwrap().code(), Some(3));
    let log = dir.join("log.csv");
    let mine = quarter_board::mine::hold(&log).unwrap();
    let was = std::fs::read_to_string(&log).unwrap();
    let mut other = add("SN8").spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(700));
    let second = was.lines().nth(1).unwrap().replacen('1', "2", 1).replace("SN7", "SN9");
    std::fs::write(&log, was + &second + "\n").unwrap();
    drop(mine);
    assert_eq!(other.wait().unwrap().code(), Some(3));
    let now = std::fs::read_to_string(&log).unwrap();
    assert!(now.lines().count() == 4 && now.contains("SN9") && now.lines().last().is_some_and(|l| l.starts_with("3,") && l.contains("SN8")), "{now}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A spreadsheet lets others read the log and not replace it, as only Windows has it, and saves while the run waits for it.
#[cfg(windows)]
#[test]
fn what_a_spreadsheet_saves_meanwhile_stays() {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    let dir = std::env::temp_dir().join(format!("voltage-fault-held-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("n.csv"), nodes(["12", "5.01", "1.1", "0.4", "0"])).unwrap();
    let add = |serial: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_voltage"));
        c.args(["fault", "n.csv", "--log", "log.csv", "--serial", serial, "--symptom", "dead", "--by", "Ada"]).current_dir(&dir);
        c
    };
    assert_eq!(add("SN7").status().unwrap().code(), Some(3));
    let log = dir.join("log.csv");
    let theirs = std::fs::read_to_string(&log).unwrap().replace("Ada,,,,,", "Ada,U3 cracked,,,,");
    let mut other = std::fs::File::options().write(true).share_mode(1).open(&log).unwrap();
    let mut run = add("SN8").spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    other.set_len(0).unwrap();
    other.write_all(theirs.as_bytes()).unwrap();
    drop(other);
    let code = run.wait().unwrap().code();
    let now = std::fs::read_to_string(&log).unwrap();
    // A run that began late may have read what they saved, and then added its line.
    assert!(now.starts_with(&theirs) && (now.len() > theirs.len()) == (code == Some(3)), "{code:?} {now}");
    std::fs::remove_dir_all(&dir).ok();
}
