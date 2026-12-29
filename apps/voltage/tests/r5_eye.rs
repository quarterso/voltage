//! Through the real program, on a capture that is made here: 80 bits of 10 ns at 100 Mbit/s, sampled every 100 ps, from 0 to
//! 1 V with edges of 1 ns. With every even edge 200 ps late and every odd one early, a second program (numpy, a straight line through
//! the edges) gives 489.7 ps of jitter and 194.3 ps RMS on bits of 10001.4 ps, so an eye 9511.7 ps wide. DQS changes in the
//! middle of each bit: with those edges the data stands still for 4800 ps before it and 4800 ps after it.

use std::fmt::Write as _;
use std::process::Command;

const BITS: &str = "00000110000101000111100100010110011101010011111010000111000100100110110101101111";

/// `shift` in ps; `ones` is the level of the 1 in bit 5, which stands with bit 6 between two zeros.
fn capture(shift: f64, ones: f64, units: &str) -> String {
    let b: Vec<f64> = BITS.bytes().map(|c| f64::from(c - b'0')).collect();
    let ramp = |t: f64, c: f64| ((t - c) / 1000. + 0.5).clamp(0., 1.);
    let mut out = format!("Time,CH1,DQS\n{units}\n");
    for i in 0..8000 {
        let t = f64::from(i) * 100.;
        let mut v = b[0];
        let mut q = 0.;
        for k in 1..80 {
            let at = k as f64 * 10_000.;
            v += (b[k] - b[k - 1]) * ramp(t, at + if k % 2 == 0 { shift } else { -shift });
            let way = if k % 2 == 1 { 1. } else { -1. };
            q += way * ramp(t, at + 5_000.);
        }
        if (50_000. ..70_000.).contains(&t) {
            v *= ones;
        }
        let _ = writeln!(out, "{:e},{v:.6},{q:.6}", t * 1e-12);
    }
    out
}

#[test]
fn row_88_the_eye_its_jitter_and_the_strobe() {
    let dir = std::env::temp_dir().join(format!("voltage-eye-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("clean.csv"), capture(0., 1., "s,V,V")).unwrap();
    std::fs::write(dir.join("late.csv"), capture(200., 1., "s,V,V")).unwrap();
    std::fs::write(dir.join("low.csv"), capture(0., 0.7, "s,V,V")).unwrap();
    let cut: String = capture(0., 1., "s,V,V").lines().take(1500).map(|l| format!("{l}\n")).collect();
    std::fs::write(dir.join("short.csv"), cut).unwrap();
    let say = |file: &str, args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["eye", file, "--channel", "CH1", "--rate", "100", "--level", "0.5"]).args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say("clean.csv", &["--height", "0.99", "--width", "9800", "--jitter", "150", "--svg", "eye.svg"]);
    assert!(code == 0 && said.contains("39 edges") && said.contains("bits of 10000.00 ps") && said.contains("0.0 ps peak to peak"), "{code} {said}");
    let drawn = std::fs::read_to_string(dir.join("eye.svg")).unwrap();
    assert!(drawn.matches("<polyline").count() >= 80 && drawn.trim_end().ends_with("</svg>") && !drawn.contains("NaN"));
    // A picture that is there is not written over.
    assert_eq!(say("clean.csv", &["--height", "0.99", "--svg", "eye.svg"]).0, 2);

    let (code, said) = say("late.csv", &["--jitter", "600", "--width", "9400"]);
    assert!(code == 0 && said.contains("489.7 ps peak to peak, 194.3 ps RMS") && said.contains("9511.7 ps"), "{code} {said}");
    assert_eq!(say("late.csv", &["--jitter", "300"]).0, 3);
    assert_eq!(say("late.csv", &["--width", "9700"]).0, 3);
    let (code, said) = say("late.csv", &["--jitter", "550"]);
    assert!(code == 5 && said.contains("one sample"), "{code} {said}");

    // Two bits that only reach 0.7 V close the eye to 0.7 V.
    let (code, said) = say("low.csv", &["--height", "0.8"]);
    assert!(code == 3 && said.contains("0.7000 V"), "{code} {said}");
    assert_eq!(say("low.csv", &["--height", "0.69"]).0, 0);

    // The strobe: 4800 ps on each side, known to two samples.
    let (code, said) = say("late.csv", &["--strobe", "DQS", "--strobe-level", "0.5", "--setup", "4500", "--hold", "4500"]);
    assert!(code == 0 && said.matches("4800.0 ps").count() == 2, "{code} {said}");
    assert_eq!(say("late.csv", &["--strobe", "DQS", "--strobe-level", "0.5", "--setup", "4700"]).0, 5);
    assert_eq!(say("late.csv", &["--strobe", "DQS", "--strobe-level", "0.5", "--hold", "5100"]).0, 3);

    // The data against itself has a whole bit of hold after each edge, and that says nothing of a strobe.
    let (code, said) = say("clean.csv", &["--strobe", "ch1", "--strobe-level", "0.5", "--hold", "4500"]);
    assert!(code == 2 && said.contains("the data and its strobe are two signals"), "{code} {said}");

    // Half a bit without a sample: an edge may be in it.
    let holed: String = capture(0., 1., "s,V,V").lines().enumerate().filter(|(i, _)| !(4000..4050).contains(i)).map(|(_, l)| format!("{l}\n")).collect();
    std::fs::write(dir.join("holed.csv"), holed).unwrap();
    let (code, said) = say("holed.csv", &["--height", "0.99"]);
    assert!(code == 5 && said.contains("There is no sample from"), "{code} {said}");

    // A channel without a unit: 1.0 may be 1 mV, so its height was a false PASS. Its times are known all the same.
    std::fs::write(dir.join("bare.csv"), capture(0., 1., "s,V,V").replacen("Time,CH1,DQS\ns,V,V\n", "Time (s),CH1,DQS\n", 1)).unwrap();
    let (code, said) = say("bare.csv", &["--height", "0.5"]);
    assert!(code == 5 && said.contains("CH1 has no unit in the file"), "{code} {said}");
    assert_eq!(say("bare.csv", &["--width", "9800"]).0, 0);
    // The last row stops in the middle of a number: the file was cut off, and the bits after it are in no eye.
    std::fs::write(dir.join("torn.csv"), capture(0., 1., "s,V,V").trim_end()).unwrap();
    let (code, said) = say("torn.csv", &["--height", "0.99"]);
    assert!(code == 5 && said.contains("no line break"), "{code} {said}");

    // Few edges, another rate than was said, and what cannot be asked.
    let (code, said) = say("short.csv", &["--height", "0.5"]);
    assert!(code == 5 && said.contains("at least 20 are needed"), "{code} {said}");
    let (code, said) = say("clean.csv", &["--height", "0.5", "--rate", "100"]);
    assert_eq!(code, 2, "{said}");
    let other = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["eye", "clean.csv", "--channel", "CH1", "--rate", "96", "--height", "0.5"]).current_dir(&dir).output().expect("run voltage");
    assert_eq!(other.status.code(), Some(5), "{}", String::from_utf8_lossy(&other.stdout));
    for bad in [&["--setup", "100"][..], &[], &["--height", "0"], &["--strobe", "CH9", "--setup", "1"]] {
        assert_eq!(say("clean.csv", bad).0, 2, "{bad:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// Zones that a person types, on the same capture. By hand: a bit is flat at 0 or 1 V from 4500 ps before its middle to 4500 ps after
/// it, so a box from -4000 to 4000 ps and 0.1 to 0.9 V is free by 0.1 V and 500 ps. A box from -4900 to 4900 ps has the edges in it:
/// 4700 ps from the middle an edge is at 0.8 V or 0.2 V, 200 ps and 0.1 V inside. Of all 80 bits of the capture 59 have an edge at one
/// of their ends, counted with Python in the list of the bits. DQS has an edge in the middle of each bit but the first: 79.
#[test]
fn row_88_a_mask_that_the_person_typed() {
    let dir = std::env::temp_dir().join(format!("voltage-eye-mask-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("clean.csv"), capture(0., 1., "s,V,V")).unwrap();
    std::fs::write(dir.join("low.csv"), capture(0., 0.7, "s,V,V")).unwrap();
    std::fs::write(dir.join("bare.csv"), capture(0., 1., "s,V,V").replacen("Time,CH1,DQS\ns,V,V\n", "Time (s),CH1,DQS\n", 1)).unwrap();
    let say = |file: &str, zones: &str, args: &[&str]| {
        std::fs::write(dir.join("zones.csv"), format!("Zone,Time ps,Level V\n{zones}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["eye", file, "--channel", "CH1", "--rate", "100", "--level", "0.5", "--mask", "zones.csv"]).args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let zone = |from: f64, to: f64, low: f64, high: f64| format!("eye,{from},{low}\neye,{to},{low}\neye,{to},{high}\neye,{from},{high}\n");
    let on = ["--accuracy", "0.02"];
    let (code, said) = say("clean.csv", &zone(-4000., 4000., 0.1, 0.9), &on);
    assert!(code == 0 && said.contains("[PASS]") && said.contains("Mask zones.csv is touched in 0 of 80 bits") && said.contains("1 zone with 4 corners"), "{code} {said}");
    let (code, said) = say("clean.csv", &zone(-4900., 4900., 0.1, 0.9), &on);
    assert!(code == 3 && said.contains("[FAIL]") && said.contains("touched in 59 of 80 bits, first zone eye"), "{code} {said}");
    // Two bits that only reach 0.7 V are in the box, 0.2 V under its top.
    let (code, said) = say("low.csv", &zone(-4000., 4000., 0.1, 0.9), &on);
    assert!(code == 3 && said.contains("touched in 2 of 80 bits"), "{code} {said}");
    // A second zone above the signal, which is at 1 V: 0.5 V away, and 0.01 V away with a scope that may be 0.02 V off.
    let two = |low: f64| zone(-4000., 4000., 0.1, 0.9) + &zone(-9000., 9000., low, 3.).replace("eye", "over");
    assert_eq!(say("clean.csv", &two(1.5), &on).0, 0);
    let (code, said) = say("clean.csv", &two(1.01), &on);
    assert!(code == 5 && said.contains("[not checked]") && said.contains("Too close to call") && said.contains("zone over"), "{code} {said}");
    // Around the edges of the strobe, which are in the middle of the bits. A box that is moved to later has the next edge in it.
    let strobe = ["--accuracy", "0.02", "--strobe", "DQS", "--strobe-level", "0.5"];
    let (code, said) = say("clean.csv", &zone(-4000., 4000., 0.1, 0.9), &strobe);
    assert!(code == 0 && said.contains("touched in 0 of 79 edges of DQS"), "{code} {said}");
    assert_eq!(say("clean.csv", &zone(0., 8000., 0.1, 0.9), &strobe).0, 3);
    // Without its unit a level is not known, and what is no mask is refused.
    let (code, said) = say("bare.csv", &zone(-4000., 4000., 0.1, 0.9), &on);
    assert!(code == 5 && said.contains("CH1 has no unit in the file"), "{code} {said}");
    let good = zone(-4000., 4000., 0.1, 0.9);
    for (zones, args, why) in [
        (good.clone(), &on[..0], "--mask and --accuracy go together"),
        ("eye,-4000,0.1\neye,4000,0.9\n".to_string(), &on[..], "under three corners"),
        ("eye,-4000,0.1\neye,4000,0.9\neye,4000,0.1\neye,-4000,0.9\n".to_string(), &on[..], "its sides cross"),
        (zone(-11000., 4000., 0.1, 0.9), &on[..], "more than one bit away"),
        (good.replace("0.9", "900 mV"), &on[..], "has to be a plain number"),
    ] {
        let (code, said) = say("clean.csv", &zones, args);
        assert!(code == 2 && said.contains(why), "{why}: {code} {said}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// 20 times 0 and 1 and then ten times 0, 10 ns each, sampled every 100 ps with edges of 1 ns, from 0 to 1 V. DQS changes in the
/// middle of each bit but the first. `change` makes the voltage of CH1 of the time in ps, the clean voltage and the number of the row.
fn quiet_end(change: impl Fn(f64, f64, i32) -> f64) -> String {
    let ramp = |t: f64, c: f64| ((t - c) / 1000. + 0.5).clamp(0., 1.);
    let mut out = String::from("Time,CH1,DQS\ns,V,V\n");
    for i in 0..5000 {
        let t = f64::from(i) * 100.;
        let (mut v, mut q) = (0., 0.);
        for k in 1..50 {
            let way = if k % 2 == 1 { 1. } else { -1. };
            if k <= 40 {
                v += way * ramp(t, f64::from(k) * 10_000.);
            }
            q += way * ramp(t, f64::from(k) * 10_000. + 5_000.);
        }
        let _ = writeln!(out, "{:e},{:.6},{q:.6}", t * 1e-12, change(t, v, i));
    }
    out
}

/// By hand: bit 45 runs from 450 to 460 ns, and in it is a bump to 0.55 V from 454 to 456 ns. The level is 0.5 V, and an edge has to
/// get past 0.6 V, so the bump is none, and it is after the last edge at 400 ns. It is 0.15 V and 3 ns inside a zone from 0.3 to 0.7 V
/// and 4 ns to each side of the middle. The first edge is at 10 ns: bit 0 is before it and bits 40 to 49 are after the last, 11 of
/// 50. The strobe has 49 edges, and the 10 in bits 40 to 49 are after the last edge of the data.
#[test]
fn row_88_the_bits_before_the_first_and_after_the_last_edge_are_looked_at() {
    let dir = std::env::temp_dir().join(format!("voltage-eye-quiet-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("clean.csv"), quiet_end(|_, v, _| v)).unwrap();
    std::fs::write(dir.join("bump.csv"), quiet_end(|t, v, _| if (454_000. ..=456_000.).contains(&t) { 0.55 } else { v })).unwrap();
    std::fs::write(dir.join("zones.csv"), "Zone,Time ps,Level V\neye,-4000,0.3\neye,4000,0.3\neye,4000,0.7\neye,-4000,0.7\n").unwrap();
    let say = |file: &str, args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["eye", file, "--channel", "CH1", "--rate", "100", "--level", "0.5"]).args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let mask = ["--mask", "zones.csv", "--accuracy", "0.02"];
    let strobe = ["--mask", "zones.csv", "--accuracy", "0.02", "--strobe", "DQS", "--strobe-level", "0.5"];
    let (code, said) = say("clean.csv", &mask);
    assert!(code == 0 && said.contains("touched in 0 of 50 bits") && said.contains("11 of them before the first or after the last edge of CH1"), "{code} {said}");
    let (code, said) = say("bump.csv", &mask);
    assert!(code == 3 && said.contains("[FAIL]") && said.contains("touched in 1 of 50 bits"), "{code} {said}");
    let (code, said) = say("clean.csv", &strobe);
    assert!(code == 0 && said.contains("touched in 0 of 49 edges of DQS") && said.contains("10 of them before the first or after the last edge of CH1"), "{code} {said}");
    let (code, said) = say("bump.csv", &strobe);
    assert!(code == 3 && said.contains("touched in 1 of 49 edges of DQS"), "{code} {said}");
    // The height is of every bit too: the bump is over the level, so the lowest 1 is at 0.55 V.
    assert_eq!(say("clean.csv", &["--height", "0.8"]).0, 0);
    let (code, said) = say("bump.csv", &["--height", "0.8"]);
    assert!(code == 3 && said.contains("0.5500 V"), "{code} {said}");
    std::fs::remove_dir_all(&dir).ok();
}

/// By hand: an 8-bit scope shows -0.2 V to 1.84 V in 255 steps of 8 mV. The signal goes from -0.2 V to 2.1 V, so every 1 is flat at
/// 1.84 V in the file, 0.06 V under a zone from 1.9 to 2.5 V that the real signal is in. The noise is one step up on every second
/// sample. The highest 0 is then -0.192 V, and 1.84 - -0.192 = 2.032 V is the least that the eye is open.
#[test]
fn row_88_a_clipped_capture_passes_no_zone_beyond_its_end() {
    let dir = std::env::temp_dir().join(format!("voltage-eye-clipped-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let shown = |v: f64, i: i32| -0.2 + 0.008 * ((v / 0.008).round() + f64::from(i % 2)).min(255.);
    std::fs::write(dir.join("clipped.csv"), quiet_end(|_, v, i| shown(2.3 * v, i))).unwrap();
    // The same signal at 80 % does not reach the end: with the noise it goes to 1.648 V, or code 231.
    std::fs::write(dir.join("inside.csv"), quiet_end(|_, v, i| shown(1.84 * v, i))).unwrap();
    let say = |file: &str, zone: Option<(f64, f64)>, args: &[&str]| {
        let mut all = vec!["eye", file, "--channel", "CH1", "--rate", "100", "--level", "0.8"];
        if let Some((low, high)) = zone {
            std::fs::write(dir.join("zones.csv"), format!("Zone,Time ps,Level V\nz,-3500,{low}\nz,3500,{low}\nz,3500,{high}\nz,-3500,{high}\n")).unwrap();
            all.extend(["--mask", "zones.csv", "--accuracy", "0.02"]);
        }
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(all).args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say("clipped.csv", Some((1.9, 2.5)), &[]);
    assert!(code == 5 && said.contains("[not checked]") && said.contains("reaches the ADC full scale") && said.contains("Zone z reaches there"), "{code} {said}");
    // A zone below the other end, one that ends inside of both, and one that is hit as it is.
    assert_eq!(say("clipped.csv", Some((-0.6, -0.3)), &[]).0, 5);
    assert_eq!(say("clipped.csv", Some((0.1, 1.5)), &[]).0, 0);
    assert_eq!(say("clipped.csv", Some((1.6, 2.5)), &[]).0, 3);
    assert_eq!(say("inside.csv", Some((1.9, 2.5)), &[]).0, 0);
    // The real eye is open by 2.3 V, and the file shows 2.032 V of it.
    assert_eq!(say("clipped.csv", None, &["--height", "2"]).0, 0);
    let (code, said) = say("clipped.csv", None, &["--height", "2.1"]);
    assert!(code == 5 && said.contains("reaches the ADC full scale"), "{code} {said}");
    std::fs::remove_dir_all(&dir).ok();
}
