//! A mask test in a folder of captures: `D mask usb.mask >= 30 cycles`. The mask is template 1 of the USB 2.0 specification,
//! section 7.1.2.2, at a bit of 2.0833 ns: 0 V at 7.5 % and 92.5 % of the bit, 300 mV up and down at 37.5 % and 62.5 %, and
//! nothing beyond 525 mV. A sine whose half turn is one bit goes through 37.5 % at sin(67.5 degrees) = 0.9239 of its height, so
//! by hand one of 400 mV is there 369.6 mV high, 69.6 mV clear of the zone, one of 330 mV 4.9 mV, and one of 310 mV is
//! 13.6 mV inside.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use voltage::bench::{bench, limits, Answer, Bench};
use voltage::bench_out;

const BIT: f64 = 2.0833;

const USB: &str = "# USB 2.0, 7.1.2.2, template 1, a bit of 2.0833 ns
on each rise
time ns
level mV
zones 3
zone 0.15625 0, 0.78124 300, 1.30206 300, 1.92705 0, 1.30206 -300, 0.78124 -300
zone 0 525, 2.0833 525, 2.0833 2000, 0 2000
zone 0 -525, 2.0833 -525, 2.0833 -2000, 0 -2000
";

/// The same as parts of a whole period, which is two bits.
const PARTS: &str = "on each period
time %
level V
zones 1
zone 3.75 0, 18.75 0.3, 31.25 0.3, 46.25 0, 31.25 -0.3, 18.75 -0.3
";

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn held(capture: &str, mask: Option<&str>, text: &str) -> Bench {
    static N: AtomicUsize = AtomicUsize::new(0);
    let f = Folder(std::env::temp_dir().join(format!("voltage-mask-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))));
    std::fs::create_dir_all(&f.0).unwrap();
    std::fs::write(f.0.join("a.csv"), capture).unwrap();
    if let Some(m) = mask {
        std::fs::write(f.0.join("usb.mask"), m).unwrap();
    }
    let b = bench(&f.0, limits(text).unwrap()).unwrap();
    assert_eq!(b.verdicts.len(), 1, "{:?}", b.verdicts);
    b
}

fn why(b: &Bench) -> String {
    match &b.verdicts[0].answer { Answer::NotChecked(w) => w.clone(), a => panic!("{a:?} {}", b.verdicts[0].found) }
}

/// 160 ns of a sine with a sample each 20 ps, in steps of `step` volts. It rises through 0 V at 1 ns and then every two bits: 39
/// rises, and after the last of them the capture ends within the bit. `change` gets the time in ns and the value.
fn sine(height: f64, step: f64, change: impl Fn(f64, f64) -> f64) -> String {
    (0..8000).fold("Time (s),D (V)\n".to_string(), |a, i| {
        let t = f64::from(i) * 0.02;
        let y = change(t, height * (std::f64::consts::PI * (t - 1.) / BIT).sin());
        a + &format!("{t:.2}e-9,{:.3}\n", (y / step).round() * step)
    })
}

const LIMIT: &str = "D mask usb.mask >= 30 cycles";

#[test]
fn an_eye_that_is_open_passes_and_says_how_far_and_how_many() {
    for (height, mask) in [(0.4, USB), (0.33, USB), (0.4, PARTS)] {
        let b = held(&sine(height, 0.001, |_, y| y), Some(mask), LIMIT);
        let v = &b.verdicts[0];
        assert!(v.answer == Answer::Held && v.value == Some(0.) && v.found.starts_with("0 hits, of 38 cycles, nearest ") && v.found.ends_with("from zone 1"), "{height}: {v:?}");
        assert_eq!(b.exit(), 0);
    }
    let b = held(&sine(0.4, 0.001, |_, y| y), Some(USB), LIMIT);
    let far: f64 = b.verdicts[0].found.split("nearest ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
    assert!((far - 69.6).abs() < 1.5, "{}", b.verdicts[0].found);
    assert_eq!(bench_out::verdicts(&b)[0].1.what, "Mask usb.mask");
}

#[test]
fn an_eye_that_is_too_small_or_too_high_fails_with_the_place() {
    // By hand: 310 mV of sine meets the side of zone 1 at 0.73 ns after a rise, 480 mV/ns from 0.15625 ns on. The last of the 39
    // rises is at 159.33 ns and the capture ends 0.65 ns after it, so that one has no hit.
    let b = held(&sine(0.31, 0.001, |_, y| y), Some(USB), LIMIT);
    let v = &b.verdicts[0];
    assert!(v.answer == Answer::Crossed && v.value == Some(38.) && v.found.starts_with("38 hits, of 39 cycles, first in zone 1 at 1."), "{v:?}");
    assert_eq!(b.exit(), 3);
    assert_eq!(held(&sine(0.31, 0.001, |_, y| y), Some(PARTS), LIMIT).verdicts[0].answer, Answer::Crossed);
    let b = held(&sine(0.6, 0.001, |_, y| y), Some(USB), LIMIT);
    assert!(b.verdicts[0].answer == Answer::Crossed && b.verdicts[0].found.contains("in zone 2"), "{:?}", b.verdicts[0]);
}

/// One dent of 0.2 ns in the eleventh bit of 39: it begins at 43.6 ns, 0.93 ns after the rise at 42.67 ns.
#[test]
fn one_bad_cycle_among_many_is_found() {
    let b = held(&sine(0.4, 0.001, |t, y| if (43.59..43.81).contains(&t) { 0.1 } else { y }), Some(USB), "D mask usb.mask >= 1 cycles");
    let v = &b.verdicts[0];
    assert!(v.answer == Answer::Crossed && v.found.starts_with("1 hit, of 39 cycles, first in zone 1 at 43.") && v.found.contains("after its rise"), "{v:?}");
}

/// With steps of 4 mV the doubt of the volts is 8 mV, and 4.9 mV of room is no room.
#[test]
fn what_is_closer_to_a_zone_than_its_doubt_is_not_called() {
    let b = held(&sine(0.33, 0.004, |_, y| y), Some(USB), LIMIT);
    assert!(why(&b).contains("closer to a zone than its doubt"), "{}", why(&b));
    assert_eq!(b.exit(), 5);
}

/// 10 MHz of 0 to 3.28 V with a sample each ns, high for 50 ns: 41 rises, and 89 ns after the last of them. `spike` puts 5 V on
/// it for 4 ns, 30 ns after that rise.
fn last_period(spike: bool) -> String {
    (10..4140).fold("Time (s),D (V)\n".to_string(), |a, i| {
        let at = f64::from((i + 50) % 100);
        let edge = |t: f64| ((at - t) / 4. + 0.5).clamp(0., 1.);
        let part = edge(0.) - edge(50.) + edge(100.);
        let codes = (part * 82.).round() + if part == 0. || part == 1. { f64::from(i % 3 - 1) } else { 0. };
        a + &format!("{i}e-9,{:.2}\n", if spike && (4080..4084).contains(&i) { 5. } else { 0.04 * codes })
    })
}

/// After the last rise there is no whole period. What is in a zone there is in it all the same.
#[test]
fn the_part_after_the_last_rise_is_held_too() {
    let mask = "on each period\ntime ns\nlevel V\nzones 1\nzone 0 3.6, 100 3.6, 100 9, 0 9\n";
    let limit = "D mask usb.mask >= 40 cycles";
    let v = held(&last_period(true), Some(mask), limit).verdicts[0].clone();
    assert!(v.answer == Answer::Crossed && v.found.starts_with("1 hit, of 41 cycles"), "{v:?}");
    let v = held(&last_period(false), Some(mask), limit).verdicts[0].clone();
    assert!(v.answer == Answer::Held && v.found.starts_with("0 hits, of 40 cycles"), "{v:?}");
    // In parts of a period nobody knows how long the last one is, so where the spike lies in it is not sure.
    let parts = mask.replace("time ns", "time %");
    assert!(why(&held(&last_period(true), Some(&parts), limit)).contains("last period has no end"));
    let v = held(&last_period(false), Some(&parts), limit).verdicts[0].clone();
    assert!(v.answer == Answer::Held && v.found.starts_with("0 hits, of 40 cycles"), "{v:?}");
    // It counts as no cycle.
    assert!(why(&held(&last_period(false), Some(&parts), "D mask usb.mask >= 41 cycles")).contains("Only 40 cycles"));
}

#[test]
fn too_few_cycles_a_runt_and_a_mask_that_is_not_whole_never_pass() {
    let good = sine(0.4, 0.001, |_, y| y);
    assert!(why(&held(&good, Some(USB), "D mask usb.mask >= 39 cycles")).contains("Only 38 cycles"));
    // The sixth pulse goes to 80 mV only, over the middle and back.
    let runt = sine(0.4, 0.001, |t, y| if (21.8..23.9).contains(&t) { y.max(0.) * 0.2 + y.min(0.) } else { y });
    // A sine stays at no level. Without that cycle it does not repeat, and there is nothing to find its edges with.
    assert!(why(&held(&runt, Some(USB), LIMIT)).contains("a cycle that is missing or too low"));
    // With flat levels the edges are known, and the pulse from 950 ns to 1000 ns goes to 1.8 V of 3.28 V only.
    let square = last_period(false).lines().map(|l| match l.split_once(',') {
        Some((t, v)) if t.strip_suffix("e-9").and_then(|t| t.parse::<i32>().ok()).is_some_and(|t| (940..1010).contains(&t)) => format!("{t},{:.2}\n", v.parse::<f64>().unwrap() * 0.55),
        _ => format!("{l}\n"),
    }).collect::<String>();
    let over = "on each rise\ntime ns\nlevel V\nzones 1\nzone 0 3.6, 80 3.6, 80 9, 0 9\n";
    assert!(why(&held(&square, Some(over), LIMIT)).contains("(a runt)"));
    // The last zone is gone, and then the last line is cut in half: 0 -2000 is read as 0 -2.
    let short = USB.lines().take(7).map(|l| format!("{l}\n")).collect::<String>();
    assert!(why(&held(&good, Some(&short), LIMIT)).contains("says that it has 3 zones, and 2 are in it"));
    assert!(why(&held(&good, Some(USB.trim_end()), LIMIT)).contains("no line break"));
    assert!(why(&held(&good, None, LIMIT)).contains("There is no usb.mask"));
    // Amperes against volts.
    assert!(why(&held(&good, Some(&USB.replace("level mV", "level mA")), LIMIT)).contains("the mask in A"));
    // A sine stays at no level.
    assert!(why(&held(&good, Some(&USB.replace("level mV", "level %")), LIMIT)).contains("Give the mask in volts"));
}

/// A clock of 0 to 3.2 V with ramps of 40 samples, and a mask in parts of its height: 5 samples after the middle of its rise it
/// is at 62.5 %. The zone lies from 70 % up.
#[test]
fn levels_can_be_parts_of_the_height() {
    let clock = |ramp: f64| (0..20_000).fold("Time (s),D (V)\n".to_string(), |a, i| {
        let at = f64::from(i % 1000);
        let part = ((at - 250.) / ramp + 0.5).clamp(0., 1.) - ((at - 750.) / ramp + 0.5).clamp(0., 1.);
        a + &format!("{:.6},{:.2}\n", f64::from(i) * 1e-6, 0.04 * ((part * 80.).round() + if part == 0. || part == 1. { f64::from(i % 3 - 1) } else { 0. }))
    });
    let mask = "on each rise\ntime us\nlevel %\nzones 1\nzone -5 70, 5 70, 5 90, -5 90\n";
    assert_eq!(held(&clock(40.), Some(mask), "D mask usb.mask >= 19 cycles").verdicts[0].answer, Answer::Held);
    // Ramps of 10 samples: after 5 samples it is all the way up.
    assert_eq!(held(&clock(10.), Some(mask), "D mask usb.mask >= 19 cycles").verdicts[0].answer, Answer::Crossed);
}

#[test]
fn a_line_without_the_number_of_cycles_is_refused() {
    let l = limits("scope*.csv: CLK P mask eye 2.mask >= 1000 cycles [SI-4]").unwrap();
    assert_eq!((l.limits.all[0].of.as_str(), l.mask_tests[0].mask.as_str(), l.mask_tests[0].least, l.limits.all[0].requirement.as_deref()), ("CLK P", "eye 2.mask", 1000, Some("SI-4")));
    for bad in ["D mask usb.mask", "D mask usb.mask >= 1000", "D mask usb.mask >= 0 cycles", "D mask usb.csv >= 10 cycles", "D mask ../usb.mask >= 10 cycles", "D mask usb.mask <= 10 cycles"] {
        assert!(limits(bad).is_err(), "{bad}");
    }
}
