//! Through the real program. By hand: in a.csv EN passes 1.65 V between 2 and 3 ms, at 2.5 ms; 3V3 passes it at
//! 5.5 ms, so 3 ms after EN. In b.csv EN passes at 10.0045 s and 1V8 passes 0.9 V at 10.0065 s, 2 ms after. a covers -2.5 to
//! 6.5 ms and b -4.5 to 4.5 ms: both cover -2.5 to 4.5 ms, 8 samples.

use std::process::Command;

fn capture(first: f64, rail: &str, volts: f64, en_at: usize, rail_at: usize) -> String {
    let mut out = format!("Time (s),EN (V),{rail} (V)\n");
    for i in 0..10 {
        out += &format!("{:.3},{},{}\n", first + i as f64 * 0.001, if i >= en_at { 3.3 } else { 0. }, if i >= rail_at { volts } else { 0. });
    }
    out
}

#[test]
fn row_104_two_captures_on_one_trigger() {
    let dir = std::env::temp_dir().join(format!("voltage-align-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    // The same captures upside down, as a power-down: the marks fall with the trigger.
    let down = |text: String| text.replace(",0,", ",H,").replace(",3.3,", ",0,").replace(",H,", ",3.3,").replace(",0\n", ",H\n").replace(",3.3\n", ",0\n").replace(",1.8\n", ",0\n").replace(",H\n", ",3.3\n");
    std::fs::write(dir.join("c.csv"), down(capture(0., "3V3", 3.3, 3, 6))).unwrap();
    std::fs::write(dir.join("d.csv"), down(capture(10., "1V8", 1.8, 5, 7))).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["align", "c.csv", "d.csv", "--on", "EN", "--level", "1.65", "--fall", "--mark", "3V3=1.65", "--to", "down.csv"]).current_dir(&dir).output().expect("run voltage");
    assert!(String::from_utf8_lossy(&o.stdout).contains("3V3 falls through 1.65 V at 0.003000000 s."), "{o:?}");
    std::fs::write(dir.join("a.csv"), capture(0., "3V3", 3.3, 3, 6)).unwrap();
    std::fs::write(dir.join("b.csv"), capture(10., "1V8", 1.8, 5, 7)).unwrap();
    let say = |more: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["align", "a.csv", "b.csv", "--on", "EN"]).args(more).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(&["--level", "1.65", "--mark", "3V3=1.65", "--mark", "1V8=0.9", "--to", "out.csv"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("8 rows") && said.contains("1V8 rises through 0.9 V at 0.002000000 s.") && said.contains("3V3 rises through 1.65 V at 0.003000000 s."), "{said}");
    assert!(said.find("1V8 rises") < said.find("3V3 rises"), "{said}");
    let out = std::fs::read_to_string(dir.join("out.csv")).unwrap();
    assert_eq!(out.lines().next(), Some("Time (s),EN a (V),3V3 (V),EN b (V),1V8 (V)"));
    assert_eq!(out.lines().count(), 9);
    assert_eq!(say(&["--level", "1.65", "--to", "out.csv"]).0, 2);
    assert_eq!(say(&["--level", "1.65", "--to", "a.csv", "--force"]).0, 2);
    assert_eq!(say(&["--level", "5", "--to", "none.csv"]).0, 2);
    // b without its samples from 10.001 to 10.003 s, 3.5 to 1.5 ms before the trigger: the cells there are blank and no
    // straight line, so a later check sees that nothing was measured. Of a trigger in a hole no time is told.
    let holed = |lost: std::ops::Range<usize>| capture(10., "1V8", 1.8, 5, 7).lines().enumerate().filter(|(i, _)| !lost.contains(i)).map(|(_, l)| format!("{l}\n")).collect::<String>();
    std::fs::write(dir.join("b.csv"), holed(2..5)).unwrap();
    let (code, said) = say(&["--level", "1.65", "--to", "holed.csv"]);
    assert_eq!(code, 0, "{said}");
    let out = std::fs::read_to_string(dir.join("holed.csv")).unwrap();
    for l in out.lines().skip(1) {
        let t: f64 = l.split(',').next().unwrap().parse().unwrap();
        assert!(!(-4.4e-3..-0.6e-3).contains(&t) || l.ends_with(",,"), "{l}: {out}");
    }
    assert!(out.lines().any(|l| l.ends_with(",3.3,1.8")), "{out}");
    std::fs::write(dir.join("b.csv"), holed(4..7)).unwrap();
    let (code, said) = say(&["--level", "1.65", "--to", "none.csv"]);
    assert!(code == 2 && said.contains("samples are missing where it passes"), "{said}");
    std::fs::remove_dir_all(&dir).ok();
}
