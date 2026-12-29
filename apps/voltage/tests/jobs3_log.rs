//! Through the real program: lines are added for two boards and shown for one.

use std::process::Command;

#[test]
fn row_146_a_rework_log_by_serial_number() {
    let dir = std::env::temp_dir().join(format!("voltage-log-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["log", "log.csv"]).args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    assert_eq!(say(&[]).0, 2);
    let add = |serial: &str, what: &str| say(&["--serial", serial, "--kind", "rework", "--by", "Ada", "--text", what, "--board", "B"]).0;
    assert_eq!((add("SN1", "R4 changed to 4k7, said \"ok\""), add("SN2", "C3 added"), add("SN1", "U2 reflowed")), (0, 0, 0));
    let (code, said) = say(&["--serial", "sn1"]);
    assert!(code == 0 && said.contains("R4 changed to 4k7, said \"ok\" (Ada)") && said.contains("U2 reflowed") && !said.contains("C3") && said.contains("2 lines."), "{code} {said}");
    assert_eq!(say(&["--serial", "SN9"]).0, 5);
    assert_eq!(say(&["--serial", "SN1", "--kind", "rework", "--text", "no name"]).0, 2);
    // A log that was cut is left as it is.
    let whole = std::fs::read_to_string(dir.join("log.csv")).unwrap();
    std::fs::write(dir.join("log.csv"), &whole[..whole.len() - 3]).unwrap();
    assert_eq!(add("SN1", "more"), 2);
    assert_eq!(std::fs::read_to_string(dir.join("log.csv")).unwrap(), &whole[..whole.len() - 3]);
    std::fs::remove_dir_all(&dir).ok();
}

/// Two that added a line at one moment both said "Added", and one line was gone. The other program is this test: it holds the
/// log, and adds its line while `voltage log` waits.
#[test]
fn a_line_that_is_added_at_the_same_moment_is_kept() {
    let dir = std::env::temp_dir().join(format!("voltage-log-two-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let add = |what: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_voltage"));
        c.args(["log", "log.csv", "--serial", "SN1", "--kind", "rework", "--by", "Ada", "--text", what]).current_dir(&dir);
        c
    };
    assert!(add("R4 changed").status().unwrap().success());
    let log = dir.join("log.csv");
    let mine = quarter_board::mine::hold(&log).unwrap();
    let was = std::fs::read_to_string(&log).unwrap();
    let mut other = add("U2 reflowed").spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(700));
    std::fs::write(&log, was.clone() + &was.lines().nth(1).unwrap().replace("R4 changed", "C3 added") + "\n").unwrap();
    drop(mine);
    assert!(other.wait().unwrap().success());
    let now = std::fs::read_to_string(&log).unwrap();
    assert!(now.lines().count() == 4 && ["R4 changed", "C3 added", "U2 reflowed"].iter().all(|w| now.contains(w)), "{now}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A spreadsheet lets others read the log and not replace it, as only Windows has it, and saves while the run waits for it.
#[cfg(windows)]
#[test]
fn what_a_spreadsheet_saves_meanwhile_stays() {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    let dir = std::env::temp_dir().join(format!("voltage-log-held-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let add = |what: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_voltage"));
        c.args(["log", "log.csv", "--serial", "SN1", "--kind", "rework", "--by", "Ada", "--text", what]).current_dir(&dir);
        c
    };
    assert!(add("R4 changed").status().unwrap().success());
    let log = dir.join("log.csv");
    let theirs = std::fs::read_to_string(&log).unwrap().replace("R4 changed", "R4 changed to 4k7");
    let mut other = std::fs::File::options().write(true).share_mode(1).open(&log).unwrap();
    let mut run = add("U2 reflowed").spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    other.set_len(0).unwrap();
    other.write_all(theirs.as_bytes()).unwrap();
    drop(other);
    let code = run.wait().unwrap().code();
    let now = std::fs::read_to_string(&log).unwrap();
    // A run that began late may have read what they saved, and then added its line.
    assert!(now.starts_with(&theirs) && (now.len() > theirs.len()) == (code == Some(0)), "{code:?} {now}");
    std::fs::remove_dir_all(&dir).ok();
}
