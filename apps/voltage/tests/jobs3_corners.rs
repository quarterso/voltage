//! Through the real program. By hand: the highest of each capture is its start plus 0.019 V, so against
//! 3.6 V the margins are 581 mV cold, 481 mV room and 181 mV hot.

use std::process::Command;

fn capture(start: f64) -> String {
    (0..20).fold("Time (s),CH1 (V)\n".to_string(), |s, i| s + &format!("{:.3},{:.3}\n", i as f64 * 0.001, start + i as f64 * 0.001))
}

#[test]
fn row_126_margins_over_cold_room_and_hot() {
    let dir = std::env::temp_dir().join(format!("voltage-corners-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    for (name, start) in [("cold", 3.00), ("room", 3.10), ("hot", 3.40), ("over", 3.80)] {
        std::fs::create_dir_all(dir.join(name)).unwrap();
        std::fs::write(dir.join(name).join("run.csv"), capture(start)).unwrap();
    }
    std::fs::write(dir.join("limits.txt"), "CH1 max <= 3.6 V\n").unwrap();
    let say = |corners: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("corners").args(corners).args(["--limits", "limits.txt"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(&["cold=cold", "room=room", "hot=hot"]);
    assert!(code == 0 && said.contains("smallest margin at hot"), "{code} {said}");
    // The page says by which decision rule the corners were held.
    assert_eq!(say(&["cold=cold", "hot=hot", "--to", "corners.html"]).0, 0);
    assert!(std::fs::read_to_string(dir.join("corners.html")).unwrap().contains("Decision rule: strict"));
    let (code, said) = say(&["cold=cold", "hot=over"]);
    assert!(code == 3 && said.contains("smallest margin at hot"), "{code} {said}");
    // One capture that is in two corners was measured once.
    std::fs::write(dir.join("room/run.csv"), capture(3.00)).unwrap();
    let (code, said) = say(&["cold=cold", "room=room"]);
    assert!(code == 5 && said.contains("the same file as one of the corner cold"), "{code} {said}");
    assert_eq!(say(&["cold=cold"]).0, 2);
    assert_eq!(say(&["cold=cold", "hot=cold"]).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}

/// A rail that fails its budget in one corner fails the margins: 1V2 is 1.30 V hot, 8 % above 1.2 V with 2 % allowed.
#[test]
fn row_126_a_failing_power_budget_of_a_corner_is_not_dropped() {
    let dir = std::env::temp_dir().join(format!("voltage-corners-power-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    for (name, volts) in [("cold", 1.2), ("hot", 1.3)] {
        std::fs::create_dir_all(dir.join(name)).unwrap();
        let run = (0..40).fold("Time (s),1V2 (V),I(1V2) (A)\n".to_string(), |s, i| {
            let k = if i % 2 == 0 { 1.002 } else { 0.998 };
            s + &format!("{:.3},{:.5},{:.5}\n", i as f64 * 0.001, volts * k, 0.2 * k)
        });
        std::fs::write(dir.join(name).join("run.csv"), run).unwrap();
        std::fs::write(dir.join(name).join("rails.txt"), "rail 1V2 1.2 V \u{b1}2 % max 300 mA from 5V0\nsupply 5V0 5.0 V max 1.5 A\n").unwrap();
    }
    std::fs::write(dir.join("limits.txt"), "1V2 max <= 3.6 V\n").unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["corners", "cold=cold", "hot=hot", "--limits", "limits.txt"]).current_dir(&dir).output().expect("run voltage");
    assert_eq!(o.status.code(), Some(3), "{o:?}");
    std::fs::remove_dir_all(&dir).ok();
}
