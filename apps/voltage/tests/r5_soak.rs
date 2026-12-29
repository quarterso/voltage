//! Through the real program, against a stand-in for a supply with a meter on this computer. No real instrument was tried.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::{Arc, Mutex};

/// How the stand-in behaves in the given cycle: the reading while the output is on, or no answer at all.
#[derive(Clone, Copy)]
enum Fault {
    None,
    Low(usize),
    Overload(usize),
    Silent(usize),
    Refuses,
}

/// Serves one connection and keeps what it was told.
fn supply(fault: Fault) -> (String, Arc<Mutex<Vec<String>>>, std::thread::JoinHandle<()>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap().to_string();
    let told = Arc::new(Mutex::new(vec![]));
    let keep = told.clone();
    let served = std::thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        let mut back = s.try_clone().unwrap();
        // An error from before the run, which is not of it.
        let (mut on, mut cycle, mut errors) = (false, 0, vec!["-113,\"Undefined header\"".to_string()]);
        for line in BufReader::new(s).lines() {
            let Ok(line) = line else { return };
            keep.lock().unwrap().push(line.clone());
            let answer = match line.as_str() {
                "*IDN?" => "Stand-in,PSU,1,1.0".to_string(),
                // Nothing wrong is said in two ways: as Keysight writes it, and as a Siglent supply does.
                "SYST:ERR?" => errors.pop().unwrap_or(if matches!(fault, Fault::None) { "0  No Error" } else { "+0,\"No error\"" }.into()),
                "OUTP ON" => {
                    (on, cycle) = (true, cycle + 1);
                    if matches!(fault, Fault::Refuses) {
                        errors.push("-221,\"Settings conflict\"".into());
                    }
                    continue;
                }
                "CURR 99" => {
                    errors.push("-222,\"Data out of range\"".into());
                    continue;
                }
                "OUTP OFF" => {
                    on = false;
                    continue;
                }
                "MEAS:VOLT?" => match fault {
                    Fault::Silent(n) if n == cycle => continue,
                    Fault::Low(n) if n == cycle => "2.900E+00".into(),
                    Fault::Overload(n) if n == cycle => "9.90000000E+37".into(),
                    _ if on => "3.301E+00".into(),
                    _ => "0.001E+00".into(),
                },
                _ => continue,
            };
            if back.write_all(format!("{answer}\n").as_bytes()).is_err() {
                return;
            }
        }
    });
    (at, told, served)
}

#[test]
fn row_119_instruments_are_driven_and_every_reading_is_logged_and_held() {
    let dir = std::env::temp_dir().join(format!("voltage-soak-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let go = |fault: Fault, log: &str| {
        let (at, told, served) = supply(fault);
        std::fs::write(dir.join("s.csv"), format!("Step,At,Send,When,Wait ms,Least,Most,Unit\nVolts,{at},VOLT 3.3,start,,,,\nOn,{at},OUTP ON,cycle,5,,,\nRail,{at},MEAS:VOLT?,cycle,,3.2,3.4,V\nOff,{at},OUTP OFF,cycle,,,,\nGone,{at},MEAS:VOLT?,cycle,,,0.1,V\nSafe,{at},OUTP OFF,end,,,,\nLast,{at},MEAS:VOLT?,end,,,0.1,V\n")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["soak", "s.csv", "--cycles", "4", "--timeout", "2", "--log", log]).current_dir(&dir).output().expect("run voltage");
        let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        // The connection is closed now, and what was sent last is read to its end.
        served.join().unwrap();
        let told = told.lock().unwrap().clone();
        (o.status.code().expect("exit code"), said, told)
    };
    let (code, said, told) = go(Fault::None, "good.csv");
    assert!(code == 0 && said.contains("4 of 4 cycles, 1 instruments") && said.contains("Stand-in,PSU,1,1.0") && said.contains("4 readings"), "{code} {said}");
    assert_eq!(told.iter().filter(|t| *t == "OUTP ON").count(), 4);
    let log = std::fs::read_to_string(dir.join("good.csv")).unwrap();
    // A start, four steps in each of four cycles, two at the end, and the heading.
    assert_eq!(log.lines().count(), 1 + 1 + 16 + 2, "{log}");
    assert!(log.starts_with("Seconds,Cycle,Step,Reading\n") && log.contains(",4,Rail,3.301E+00\n"), "{log}");
    // One low reading in the third cycle fails the run, and the run goes to its end.
    let (code, said, _) = go(Fault::Low(3), "low.csv");
    assert!(code == 3 && said.contains("Rail in every cycle is 2.90 V, in cycle 3") && said.contains("4 of 4 cycles"), "{code} {said}");
    // An overload is no number.
    let (code, said, _) = go(Fault::Overload(2), "over.csv");
    assert!(code == 5 && said.contains("1 readings were no number, the first in cycle 2"), "{code} {said}");
    // No answer ends the run, and the output is switched off all the same. Nothing is asked after it: a late answer would be
    // taken for the voltage at the end.
    let (code, said, told) = go(Fault::Silent(2), "silent.csv");
    assert!(code == 5 && said.contains("1 of 4 cycles") && said.contains("no answer to \"MEAS:VOLT?\""), "{code} {said}");
    assert_eq!(told.last().map(String::as_str), Some("OUTP OFF"), "{told:?}");
    assert!(said.contains("was not asked: an answer before it did not come"), "{said}");
    // Rail was read in one of its four cycles: that is no pass for every cycle.
    assert!(!said.contains("[PASS]        Rail") && said.contains("It was read 1 times, and it was to be read 4 times."), "{said}");
    // An instrument that refuses a command says so in its list of errors.
    let (code, said, _) = go(Fault::Refuses, "refused.csv");
    assert!(code == 5 && said.contains("Settings conflict"), "{code} {said}");
    // A log that is there is kept, and nothing is switched on.
    let (code, _, told) = go(Fault::None, "good.csv");
    assert!(code == 2 && !told.iter().any(|t| t == "OUTP ON"), "{told:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A current limit that the supply refuses, and then its output: the errors were only asked for when it was on.
#[test]
fn an_output_is_not_switched_on_after_a_limit_that_was_refused() {
    let dir = std::env::temp_dir().join(format!("voltage-soak-limit-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let (at, told, served) = supply(Fault::None);
    std::fs::write(dir.join("s.csv"), format!("Step,At,Send,When\nLimit,{at},CURR 99,start\nOn,{at},OUTP ON,start\nRail,{at},MEAS:VOLT?,cycle\nSafe,{at},OUTP OFF,end\n")).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["soak", "s.csv", "--cycles", "1", "--timeout", "2", "--log", "l.csv"]).current_dir(&dir).output().expect("run voltage");
    let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    served.join().unwrap();
    let told = told.lock().unwrap().clone();
    assert!(o.status.code() == Some(5) && said.contains("Data out of range") && said.contains("0 of 1 cycles"), "{said}");
    assert!(!told.iter().any(|t| t == "OUTP ON") && told.iter().any(|t| t == "OUTP OFF"), "{told:?}");
    std::fs::remove_dir_all(&dir).ok();
}
