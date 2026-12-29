//! Through the real program. By hand, at 100 MHz (10 ns): setup 10 + 0 - 0.1 - (3 + 4 + 2) = 0.9 ns, hold 1 + 0.5 - 0.5 -
//! 0.3 = 0.7 ns, and the fastest clock is 1000 / 9.1 = 109.890 MHz. Two flip-flops leave 10 - 0.5 - 0.5 - 1 = 8 ns to settle: with
//! tau 0.2 ns and a window of 0.1 ns, exp(40) / (1e-10 x 1e8 x 1e6) = 2.354e13 s, which is 10^5.87 years.

use std::process::Command;

const HEAD: &str = "Path,Clock MHz,Out min ns,Out max ns,Delay min ns,Delay max ns,Setup ns,Hold ns,Skew min ns,Skew max ns,Jitter ns,Cycles\n";
const SYNC: &str = "Name,Clock MHz,Data MHz,Flops,Tau ns,Window ns,Out max ns,Delay max ns,Setup ns,Years\n";

#[test]
fn row_155_setup_hold_metastability_and_glitches() {
    let dir = std::env::temp_dir().join(format!("voltage-timing-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |paths: &str, sync: &str, logic: &str| {
        std::fs::write(dir.join("p.csv"), format!("{HEAD}{paths}\n")).unwrap();
        std::fs::write(dir.join("s.csv"), format!("{SYNC}{sync}\n")).unwrap();
        std::fs::write(dir.join("l.csv"), format!("Name,Function,Drives\n{logic}\n")).unwrap();
        let mut args = vec!["timing", "p.csv"];
        if !sync.is_empty() {
            args.extend(["--sync", "s.csv"]);
        }
        if !logic.is_empty() {
            args.extend(["--logic", "l.csv"]);
        }
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let good = "A to B,100,1,3,0.5,4,2,0.5,0,0.3,0.1,";
    let sync = "S1,100,1,2,0.2,0.1,0.5,0.5,1,1000";
    let (code, said) = say(good, sync, "EN,!A,clock");
    assert!(code == 0 && said.contains("setup, 1 x 10.000 ns: 0.900 ns left") && said.contains("hold: 0.700 ns left") && said.contains("8.000 ns to settle, one failure in 10^5.87 years"), "{code} {said}");
    // A receiver whose clock comes 1.5 ns early misses setup, and one whose clock comes 1.5 ns late misses hold.
    let (code, said) = say("A to B,100,1,3,0.5,4,2,0.5,-1.5,0.3,0.1,", "", "");
    assert!(code == 3 && said.contains("-0.600 ns left") && said.contains("[PASS]        A to B hold"), "{code} {said}");
    let (code, said) = say("A to B,100,1,3,0.5,4,2,0.5,0,1.5,0.1,", "", "");
    assert!(code == 3 && said.contains("hold: -0.500 ns left") && said.contains("[PASS]        A to B setup"), "{code} {said}");
    // A slower path may take two cycles. Hold stays at the same edge.
    assert_eq!(say("A to B,100,1,3,0.5,12,2,0.5,0,0.3,0.1,", "", "").0, 3);
    assert_eq!(say("A to B,100,1,3,0.5,12,2,0.5,0,0.3,0.1,2", "", "").0, 0);
    // An empty jitter is not 0.
    let (code, said) = say("A to B,100,1,3,0.5,4,2,0.5,0,0.3,,", "", "");
    assert!(code == 5 && said.contains("The table has no Jitter ns."), "{code} {said}");
    // A synchronizer that fails too often, one that is one flip-flop, one without time, and one with a number missing.
    for (sync, want) in [("S1,100,1,2,0.2,0.1,0.5,0.5,1,1000000", 3), ("S1,100,1,1,0.2,0.1,0.5,0.5,1,1000", 3), ("S1,100,1,2,0.2,0.1,5,4,1,1000", 3), ("S1,100,1,2,,0.1,0.5,0.5,1,1000", 5)] {
        assert_eq!(say(good, sync, "").0, want, "{sync}");
    }
    // Logic that glitches may drive data, and no clock.
    let (code, said) = say(good, "", "EN,A&B|!A&C,clock");
    assert!(code == 3 && said.contains("it can drop for a moment when A changes"), "{code} {said}");
    assert_eq!(say(good, "", "EN,A&B|!A&C,data").0, 0);
    // A clock gate without a latch, and a cover without a gap: no single change makes a glitch, and that is not enough to pass.
    for logic in ["G,CLK&EN,clock", "R,A&B|!A&C|B&C,reset"] {
        let (code, said) = say(good, "", logic);
        assert!(code == 5 && said.contains("cuts it short"), "{code} {said}");
    }
    // What makes no sense is refused.
    for bad in ["A to B,0,1,3,0.5,4,2,0.5,0,0.3,0.1,", "A to B,100,4,3,0.5,4,2,0.5,0,0.3,0.1,", "A to B,100,1,3,0.5,4,-2,0.5,0,0.3,0.1,", "A to B,100,1,3,0.5,4,2,0.5,0,0.3,0.1,0.5"] {
        assert_eq!(say(bad, "", "").0, 2, "{bad}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
