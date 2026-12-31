//! Channels of math over captures: power from voltage and current, on the made-up switch-on.

use voltage::bench::{self, math};

#[test]
fn power_is_a_channel_in_watts_with_its_energy() {
    let dir = std::env::temp_dir().join(format!("voltage-math-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let folder = voltage::captures_sample::put_switch_on(&dir).unwrap();
    let b = bench::read(&folder).unwrap();
    let p = b.rows.iter().find(|r| r.channel == "P").expect("the channel P");
    assert_eq!(p.unit, "W");
    let (v, i) = (&b.rows[0], &b.rows[1]);
    assert!((p.samples[1500] - v.samples[1500] * i.samples[1500]).abs() < 1e-9);
    assert!(b.files[0].notes.iter().any(|n| n.starts_with("Math: Energy of P")), "{:?}", b.files[0].notes);
    // What is wrong in a line is not written.
    for wrong in ["P = CH1", "Q = CH1 *", "Q [mW] = CH1", "Q CH1"] {
        assert!(math::add(&folder, wrong).is_err(), "{wrong}");
    }
    math::add(&folder, "Q = abs(CH1 - 12) / 2").unwrap();
    let b = bench::read(&folder).unwrap();
    assert_eq!(b.rows.iter().find(|r| r.channel == "Q").map(|r| r.unit.as_str()), Some("V"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_line_that_cannot_be_read_names_its_number() {
    let e = math::parse("A = CH1\nB = (CH2\n").unwrap_err();
    assert!(e.contains("line 2"), "{e}");
}
