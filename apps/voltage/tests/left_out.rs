//! A few samples at an end of a capture that belong to nothing, as a Rigol DS1102D wrote four of 8.40 V before a square wave of
//! 3.2 V. The levels and the periods are of the rest. A real pulse or step there is never hidden: no answer turns into a PASS
//! because of it. And the whole periods of a mean stand beside its number.

use std::path::PathBuf;

use voltage::bench::{bench, limits, Answer, Bench};
use voltage::bench_out;
use voltage::measure::{capture, measure, Measured};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn held(file: &str, text: &str) -> Bench {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let f = Folder(std::env::temp_dir().join(format!("voltage-left-out-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed))));
    std::fs::create_dir_all(&f.0).unwrap();
    std::fs::write(f.0.join("a.csv"), file).unwrap();
    bench(&f.0, limits(text).unwrap()).unwrap()
}

/// `n` samples, 10 µs apart, of channels in V or A.
fn file(head: &str, n: usize, all: &[&dyn Fn(usize) -> f64]) -> String {
    (0..n).fold(format!("Time (s),{head}\n"), |t, i| t + &format!("{:.5}", i as f64 * 1e-5) + &all.iter().map(|f| format!(",{:.4}", f(i))).collect::<String>() + "\n")
}

/// 1 kHz as the Rigol had it: 0.08 and 0.16 V, 3.12 and 3.20 V, high for the first 16 samples and then 50 low and 50 high.
fn square(i: usize) -> f64 {
    let high = (i + 84) % 100 >= 50;
    (if high { 3.12 } else { 0.08 }) + 0.08 * (i % 2) as f64
}

/// The same with four samples of 8.40 V in front of it, of 1024.
fn junk(i: usize) -> f64 {
    if i < 4 { 8.4 } else { square(i) }
}

fn of(n: usize, f: &dyn Fn(usize) -> f64) -> Measured {
    let (x, y): (Vec<f64>, Vec<f64>) = (0..n).map(|i| (i as f64 * 1e-5, f(i))).unzip();
    capture(&x, &y).unwrap()
}

fn answer(b: &Bench, k: usize) -> (&Answer, &str) {
    (&b.verdicts[k].answer, &b.verdicts[k].found)
}

/// By hand: a period is 1 ms, half of it at 3.16 V in the mean and half at 0.12 V, so 1.64 V.
#[test]
fn four_samples_before_a_square_wave_are_left_out_and_said() {
    let m = of(1024, &junk);
    let out = m.left_out.unwrap();
    assert_eq!((out.samples, out.at_start, m.max), (4, true, 8.4));
    assert!((m.frequency.unwrap() - 1000.).abs() < 0.01 && (m.mean - 1.64).abs() < 1e-3 && (m.duty.unwrap() - 0.5).abs() < 1e-3, "{m:?}");
    assert!((m.settled.1.unwrap() - 3.16).abs() < 0.05 && (m.settled.0.unwrap() - 0.12).abs() < 0.05, "{m:?}");
    // The rest measures as the same curve without them, but for its highest.
    let clean = of(1024, &square);
    let near = |a: f64, b: f64| (a / b - 1.).abs() < 1e-3;
    assert!(clean.left_out.is_none() && near(clean.frequency.unwrap(), m.frequency.unwrap()) && near(clean.mean, m.mean) && near(clean.rms, m.rms), "{clean:?} {m:?}");

    let t = file("CH2 (V)", 1024, &[&junk]);
    let b = held(&t, "CH2 frequency 980..1020 Hz\nCH2 max <= 5 V\nCH2 peak to peak <= 5 V\nCH2 high level 2.9..3.4 V\nCH2 mean <= 1.81 V\nCH2 mean <= 2 V\nCH2 rise time <= 1 ms\nCH2 overshoot <= 20 %\nCH2 period worst cycle <= 2 ms\nCH2 min >= -1 V");
    assert_eq!(answer(&b, 0), (&Answer::Held, "1.00 kHz, without the first 4 samples"));
    // A real glitch would be seen: the highest is of all samples.
    assert!(b.verdicts[1].value == Some(8.4) && *answer(&b, 1).0 == Answer::Crossed && *answer(&b, 2).0 == Answer::Crossed);
    // It was FAIL with 8.40 V as the high level, and does not pass now.
    assert!(b.verdicts[3].value.is_some_and(|v| (v - 3.16).abs() < 0.05) && answer(&b, 3).0.why().contains("With them the value is 8.40 V"), "{:?}", b.verdicts[3]);
    // 1.64 V and two steps of 80 mV are under 1.81 V. With the four samples it is more than 1.67 V, and that is too close.
    assert!(b.verdicts[4].value.is_some_and(|v| (v - 1.64).abs() < 1e-3) && answer(&b, 4).0.why().contains("The first 4 samples of CH2"), "{:?}", b.verdicts[4]);
    assert_eq!(*answer(&b, 5).0, Answer::Held);
    for k in 6..9 {
        assert!(matches!(answer(&b, k).0, Answer::NotChecked(_)), "{:?}", b.verdicts[k]);
    }
    assert_eq!(*answer(&b, 9).0, Answer::Held);
    let said = bench_out::words(&b);
    assert!(said.contains("[note]        a.csv: CH2: the first 4 samples are far from the rest of the waveform.") && said.contains("Max and min include them."), "{said}");
    let j = &bench_out::json(&b)["channels"][0];
    assert_eq!(j["left_out"], serde_json::json!({"samples": 4, "at": "start"}));
    // A person can name the time of the rest, and then there is nothing to leave out.
    let b = held(&t, "CH2 high level 2.9..3.4 V from 0.04 ms to 10.2 ms\nCH2 rise time <= 1 ms from 0.04 ms to 10.2 ms");
    assert!(*answer(&b, 0).0 == Answer::Held && *answer(&b, 1).0 == Answer::Held, "{:?}", b.verdicts);
}

/// The same at the end, and the other way up.
#[test]
fn it_is_the_same_at_the_end_and_below() {
    let end = |i: usize| if i >= 1020 { -5. } else { square(i) };
    let m = of(1024, &end);
    let out = m.left_out.unwrap();
    assert!(out.samples == 4 && !out.at_start && m.min == -5. && (m.frequency.unwrap() - 1000.).abs() < 0.01, "{m:?}");
    let b = held(&file("CH2 (V)", 1024, &[&end]), "CH2 low level >= -0.5 V\nCH2 min >= -1 V");
    assert!(matches!(answer(&b, 0).0, Answer::NotChecked(w) if w.contains("The last 4 samples")) && *answer(&b, 1).0 == Answer::Crossed, "{:?}", b.verdicts);
}

/// What an engineer looks for at the start of a capture. None of it is left out, so every number is as it was before.
#[test]
fn a_pulse_a_step_and_a_burst_are_not_left_out() {
    // 40 mV of ripple in steps of 10 mV, every 100 samples.
    let ripple = |i: usize| 0.01 * ((i % 100) as f64 / 10. - 5.).abs().round();
    let noise = |i: usize| 0.02 * (i * 7 % 3) as f64;
    let shapes: Vec<(&str, Box<dyn Fn(usize) -> f64>)> = vec![
        ("a pulse", Box::new(move |i| if i < 8 { 5. } else { noise(i) })),
        ("a pulse on a rail with ripple", Box::new(move |i| if i < 8 { 8. } else { 3.3 + ripple(i) })),
        ("a rail that is switched on", Box::new(move |i| if i < 5 { 0. } else { 3.3 + ripple(i) })),
        ("a rail that comes up slowly", Box::new(move |i| (0.5 * i as f64).min(3.3) + if i > 7 { ripple(i) } else { 0. })),
        ("a load step", Box::new(move |i| if i < 6 { 2. } else { 3.3 + ripple(i) })),
        ("a burst", Box::new(move |i| if i < 16 && i % 4 < 2 { 5. } else { noise(i) })),
        ("a clock with a runt first", Box::new(|i| if i % 100 < 50 { 0.04 * (i % 2) as f64 } else if i < 100 { 1.9 } else { 3.3 })),
        ("a clock that starts after a pulse", Box::new(|i| if i < 8 { 8. } else if i > 400 && i % 100 >= 50 { 3.3 } else { 0. })),
        // Its first 60 samples are 6 periods in which there was no clock.
        ("a fast clock that hangs first", Box::new(|i| if i < 9 { 8. } else if i % 4 < 2 { 0. } else { 3.3 })),
        ("something at both ends", Box::new(|i| if !(4..1020).contains(&i) { 8.4 } else { square(i) })),
        ("more than 1 %", Box::new(|i| if i < 11 { 8.4 } else { square(i) })),
    ];
    for (name, f) in &shapes {
        let m = of(1024, f);
        assert!(m.left_out.is_none(), "{name}: {m:?}");
        let b = held(&file("CH2 (V)", 1024, &[f]), "* frequency >= 1 mHz");
        assert!(matches!(answer(&b, 0).0, Answer::NotChecked(_)), "{name}: {:?}", b.verdicts);
    }
    // What failed on them fails.
    for (k, text) in [(2, "CH2 low level >= 3 V"), (2, "CH2 min >= 3 V"), (4, "CH2 min >= 3 V"), (0, "CH2 max <= 4 V"), (0, "CH2 high level <= 1 V"), (6, "CH2 max <= 3 V")] {
        let b = held(&file("CH2 (V)", 1024, &[&shapes[k].1]), text);
        assert_eq!(*answer(&b, 0).0, Answer::Crossed, "{} {text}: {:?}", shapes[k].0, b.verdicts);
    }
    for text in ["CH2 period worst cycle <= 1 s", "CH2 positive width <= 1 s", "CH2 rise time <= 1 s"] {
        assert_ne!(*answer(&held(&file("CH2 (V)", 1024, &[&shapes[6].1]), text), 0).0, Answer::Held, "a runt passes {text}");
    }
}

/// A supply that draws 10 A when it is switched on, and then between 0 and 4 A, high for 20 of 100 samples. From the file nobody
/// can tell that the first five samples were real, so they are left out for the levels. What they broke does not pass.
#[test]
fn a_real_peak_that_is_left_out_never_becomes_a_pass() {
    let amps = |i: usize| if i < 5 { 10. } else if i % 100 >= 80 { 4. - 0.0004 * (i % 2) as f64 } else { 0.0004 * (i % 2) as f64 };
    let m = of(1000, &amps);
    let whole = m.left_out.unwrap();
    assert!(m.mean < whole.mean && m.rms < whole.rms && whole.settled.1 == Some(10.), "{m:?}");
    let (mean, rms) = ((m.mean + whole.mean) / 2., (m.rms + whole.rms) / 2.);
    let t = file("IN (A),OUT (V)", 1000, &[&amps, &|i| if (i + 10) % 100 >= 50 { 3.3 } else { 0. }]);
    // The accuracy is small, so that each limit lies clearly between the value with them and the one without.
    let text = format!("accuracy 0.001 %\nIN max <= 5 A\nIN high level <= 5 A\nIN mean <= {mean} A\nIN rms <= {rms} A\nIN rise time <= 1 s\nIN fall time <= 1 s\nIN overshoot <= 50 %\nIN undershoot <= 50 %\nIN positive width <= 1 s\nIN period std dev <= 1 s\nIN duty worst cycle <= 99 %\nphase from OUT to IN 0..359 deg\ntime from OUT falling through 50 % to IN falling through 50 % <= 1 s");
    let b = held(&t, &text);
    assert_eq!(*answer(&b, 0).0, Answer::Crossed);
    for (k, v) in b.verdicts.iter().enumerate().skip(1) {
        assert!(matches!(v.answer, Answer::NotChecked(_)), "{k} {:?} of {}", v, b.limits.all[v.limit].text);
    }
    for (k, said) in [(1, "With them the value is 10.0 A."), (2, "With them the value over the whole capture is "), (3, "With them the value over the whole capture is ")] {
        assert!(b.verdicts[k].answer.why().contains(said), "{:?}", b.verdicts[k]);
    }
    // A limit that holds with them passes.
    assert_eq!(*answer(&held(&t, "IN mean <= 3 A"), 0).0, Answer::Held);
}

/// A run of a simulator starts with what the circuit does, and every point of it is a part of that.
#[test]
fn a_simulated_run_leaves_nothing_out() {
    let (x, y): (Vec<f64>, Vec<f64>) = (0..1024).map(|i| (i as f64 * 1e-5, junk(i))).unzip();
    let m = measure(&x, &y, 0., 1.).unwrap();
    assert!(m.left_out.is_none() && m.frequency.is_none() && m.settled.1 == Some(8.4), "{m:?}");
}

/// 1 kHz, low for 0.5 ms and then high for 0.5 ms, for 2.75 ms: it rises at 0.495 and 1.495 and 2.495 ms, half of the way between
/// two samples. Over these two periods the mean is 1.65 V, and over all of it 3.3 V x 125 / 275 = 1.5 V.
#[test]
fn the_periods_of_a_mean_are_beside_its_number() {
    let y = |i: usize| if i % 100 < 50 { 0. } else { 3.3 };
    let b = held(&file("CH1 (V)", 275, &[&y]), "accuracy 1 %\nCH1 mean <= 1.6 V\nCH1 rms <= 3 V\nCH1 max <= 4 V");
    let want = "over 2 whole periods from 495 µs";
    assert_eq!(answer(&b, 0), (&Answer::Crossed, format!("1.65 V, {want}").as_str()));
    assert!(b.verdicts[1].found.ends_with(want) && b.verdicts[2].found == "3.30 V", "{:?}", b.verdicts);
    let said = bench_out::words(&b);
    assert!(said.contains(&format!("CH1 mean is 1.65 V, {want}, limit")), "{said}");
    let facts = bench_out::facts(&b, 0);
    let fact = |n: &str| facts.iter().find(|f| f.0 == n).unwrap().1.clone();
    assert!(fact("Mean") == format!("1.65 V, {want}") && fact("RMS").ends_with(want) && fact("Max") == "3.30 V", "{facts:?}");
    assert!(quarter_report::page::page(&bench_out::report(&b, "")).contains(&format!("1.65 V, {want}")));
    let csv = quarter_report::book::csv(&bench_out::measurements(&b));
    assert!(csv.contains(&format!("Mean is {want}. RMS is {want}.")), "{csv}");
    let j = bench_out::json(&b);
    assert_eq!(j["limits"][0]["found"], format!("1.65 V, {want}"));
    let periods = &j["channels"][0]["whole_periods"];
    assert!(periods["count"] == 2 && periods["from_s"].as_f64().is_some_and(|t| (t - 495e-6).abs() < 1e-9), "{periods}");
    // Without a unit of its time the file gives no place, and of a curve that does not repeat the mean is of all of it.
    let b = held(&file("CH1 (V)", 275, &[&y]).replace("Time (s)", "Time"), "CH1 mean <= 1 V");
    assert_eq!(b.verdicts[0].found, "1.65 V, over 2 whole periods");
    let b = held(&file("CH1 (V)", 275, &[&|i| 0.01 * (i % 7) as f64 + if i < 100 { 0. } else { 3.3 }]), "CH1 mean <= 1 V");
    assert!(!b.verdicts[0].found.contains("period") && bench_out::json(&b)["channels"][0]["whole_periods"].is_null(), "{:?}", b.verdicts);
}

/// Why a file that covers all 256 codes stays in doubt, also when only one sample is at the top: here one sample of a peak was
/// cut there, over a top that lies one code lower for 700 samples. A rail with noise that happens to go over 255 steps looks the
/// same, and nothing in the file tells the two apart.
#[test]
fn one_clipped_sample_beside_a_long_top_is_still_found() {
    let y = |i: usize| 0.02 * match i { 0..=20 => 0., 21..=299 => ((i - 21) as f64 * 0.9).floor(), 640 => 255., _ => 254. };
    let b = held(&file("CH1 (V)", 1000, &[&y]), "CH1 max <= 5.5 V\nCH1 rise time <= 1 s");
    assert!(b.verdicts.iter().all(|v| v.answer.why().contains("ADC full scale")), "{:?}", b.verdicts);
}
