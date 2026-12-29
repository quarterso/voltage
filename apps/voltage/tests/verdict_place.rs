//! The place that decided a verdict: when the value was read, and on which second signal, in the time of the file. It is shown to
//! a person and judges nothing. The captures are made up here, 0.1 ms between samples unless a test says otherwise.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use quarter_report::Part;
use voltage::bench::{bench, limits, read_limits, Answer, Bench};
use voltage::bench_out;

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-place-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        files.iter().for_each(|(n, t)| std::fs::write(dir.join(n), t).unwrap());
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// Straight from 0 before `from` ms to `v` volts at `to` ms. With `to` before `from` it falls from `v` to 0.
fn ramp(from: f64, to: f64, v: f64) -> impl Fn(f64) -> f64 {
    move |t| (v * ((t - from) / (to - from)).clamp(0., 1.) * 1e5).round() / 1e5
}

/// The curves as columns, `n` samples that are `step` ms apart.
fn csv(names: &[&str], n: u32, step: f64, curves: &[&dyn Fn(f64) -> f64]) -> String {
    let head = names.iter().fold("Time (s)".to_string(), |a, n| format!("{a},{n} (V)"));
    (0..n).fold(head + "\n", |a, i| {
        let ms = f64::from(i) * step;
        a + &format!("{:.9}", ms * 1e-3) + &curves.iter().map(|c| format!(",{}", c(ms))).collect::<String>() + "\n"
    })
}

/// 3V3 reaches 90 % at 1.9 ms and 1V8 at 4.9 ms, 3.0 ms apart. The rows are 3V3 and 1V8.
fn two() -> String {
    csv(&["3V3", "1V8"], 300, 0.1, &[&ramp(1., 2., 3.3), &ramp(4., 5., 1.8)])
}

/// 3.3 V with a ripple of 10 mV a step, from 3.28 V in the first sample to 3.32 V, and one sample of 3.9 V at 5.000 ms.
fn spike() -> String {
    let y = |ms: f64| {
        let i = (ms * 10.).round() as i64;
        if i == 50 { 3.9 } else { ((3.28 + 0.01 * (i * 7 % 5) as f64) * 100.).round() / 100. }
    };
    csv(&["3V3"], 100, 0.1, &[&y])
}

fn held(files: &[(&str, &str)], text: &str) -> Bench {
    let f = Folder::new(files);
    bench(&f.0, limits(text).unwrap()).unwrap()
}

fn example(name: &str) -> Bench {
    let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join(name);
    bench(&f, limits(&read_limits(&f).unwrap()).unwrap()).unwrap()
}

fn close(at: &[f64], want: &[f64]) {
    assert!(at.len() == want.len() && at.iter().zip(want).all(|(a, w)| (a - w).abs() < 1e-8), "{at:?} is not {want:?}");
}

/// The places that the report names on the curve of this channel.
fn on_the_page(b: &Bench, channel: &str) -> Vec<(String, String)> {
    let parts = bench_out::report(b, "").parts;
    parts.into_iter().filter_map(|p| match p { Part::Curve(c) if c.title == channel => Some(c.facts), _ => None }).flatten().filter(|f| f.0.starts_with("Place, ")).collect()
}

#[test]
fn two_rails_give_both_moments() {
    let b = held(&[("up.csv", &two())], "1V8 after 3V3 1..2 ms");
    let v = &b.verdicts[0];
    assert!(v.answer == Answer::Crossed && v.value.is_some_and(|x| (x - 3e-3).abs() < 1e-8), "{v:?}");
    close(&v.at, &[0.0019, 0.0049]);
    assert_eq!((v.row, v.other), (Some(1), Some(0)));
    assert_eq!((b.rows[0].channel.as_str(), b.rows[1].channel.as_str()), ("3V3", "1V8"));
    assert_eq!(bench_out::place_says(&b, v), "Decided at 1.90 ms on 3V3 and 4.90 ms on 1V8.");
    let l = &bench_out::json(&b)["limits"][0];
    assert_eq!((l["at_s"].as_array().unwrap().len(), l["other"]["file"].as_str(), l["other"]["channel"].as_str()), (2, Some("up.csv"), Some("3V3")));
    let page = on_the_page(&b, "1V8");
    assert!(page.len() == 1 && page[0].1 == "1.90 ms on 3V3 and 4.90 ms on 1V8", "{page:?}");
    assert!(on_the_page(&b, "3V3").is_empty(), "it stands once, with the channel that the limit is of");
}

#[test]
fn a_spike_gives_its_own_time() {
    let b = held(&[("a.csv", &spike())], "3V3 max <= 3.6 V\n3V3 min >= 3 V\n3V3 peak to peak <= 100 mV");
    assert_eq!((b.verdicts[0].answer.clone(), b.verdicts[0].at.clone(), b.verdicts[0].other), (Answer::Crossed, vec![0.005], None));
    // The lowest value is there in the first sample already, and a peak to peak is of two samples.
    assert_eq!((b.verdicts[1].answer.clone(), b.verdicts[1].at.clone()), (Answer::Held, vec![0.]));
    assert_eq!((b.verdicts[2].answer.clone(), b.verdicts[2].at.clone()), (Answer::Crossed, vec![0., 0.005]));
    assert_eq!(bench_out::place(&b, &b.verdicts[2]).as_deref(), Some("0 s and 5.00 ms"));
    let page = on_the_page(&b, "3V3");
    assert_eq!(page.len(), 3);
    assert!(page[0].0.starts_with("Place, Max") && page[0].1 == "5.00 ms", "{page:?}");
    let j = bench_out::json(&b);
    assert_eq!((&j["limits"][0]["at_s"][0], &j["limits"][0]["other"]), (&serde_json::json!(0.005), &serde_json::Value::Null));
}

/// The samples of a part of the time keep the time of the file: 5 ms is not 1 ms after 4 ms.
#[test]
fn the_time_is_the_time_of_the_file_under_a_gate() {
    let b = held(&[("a.csv", &spike())], "3V3 max <= 3.6 V from 4 ms to 6 ms\n3V3 mean 3..3.6 V from 4 ms to 6 ms");
    assert_eq!((b.verdicts[0].answer.clone(), b.verdicts[0].at.clone()), (Answer::Crossed, vec![0.005]));
    assert_eq!(bench_out::place_says(&b, &b.verdicts[1]), "This is over the whole time from 4 ms to 6 ms, so there is no one place.");
}

#[test]
fn a_mean_has_no_place() {
    let b = held(&[("a.csv", &spike())], "3V3 mean 3..3.6 V\n3V3 rms <= 3.6 V\nCH9 max <= 1 V");
    for v in &b.verdicts[..2] {
        assert!(v.answer == Answer::Held && v.at.is_empty() && v.other.is_none(), "{v:?}");
        assert_eq!(bench_out::place_says(&b, v), "This is over the whole capture, so there is no one place.");
    }
    assert!(b.verdicts[2].at.is_empty() && b.verdicts[2].value.is_none());
    assert_eq!(bench_out::place_says(&b, &b.verdicts[2]), "Nothing was measured for this limit. The result says why.");
    assert_eq!(bench_out::json(&b)["limits"][0]["at_s"], serde_json::json!([]));
    assert!(on_the_page(&b, "3V3").is_empty());
}

/// A guess of the unit of the time is no time to tell a person. The cursor can still stand there.
#[test]
fn a_time_without_a_unit_is_not_named() {
    let b = held(&[("a.csv", &spike().replace("Time (s)", "Time"))], "3V3 max <= 3.6 V");
    let v = &b.verdicts[0];
    assert!(v.answer == Answer::Crossed && v.at.len() == 1, "{v:?}");
    assert!(bench_out::place(&b, v).is_none() && bench_out::place_says(&b, v).contains("not certain"), "{}", bench_out::place_says(&b, v));
    assert!(bench_out::json(&b)["limits"][0]["at_s"].is_null());
}

/// 200 samples from a first time on, `step` seconds apart: a ripple from 3.28 to 3.32 V and one sample of 3.9 V at number 50.
fn stamped(first: f64, step: f64, places: usize) -> String {
    (0..200).fold("Time (s),3V3 (V)\n".to_string(), |a, i| a + &format!("{:.places$},{}\n", first + f64::from(i) * step, if i == 50 { 3.9 } else { f64::from(328 + i * 7 % 5) / 100. }))
}

/// Seconds since 1970: 50 samples of 1 ms after 1700000000 s is 1700000000.05 s, and of one minute it is 50 x 60 = 3000 s after it.
/// With nine digits every sample of both files read "1.70000000 Gs" or close to it.
#[test]
fn a_large_time_stamp_keeps_its_place_in_words() {
    for (step, places, want) in [(1e-3, 3, "1700000000.0500 s"), (60., 0, "1700003000 s")] {
        let b = held(&[("a.csv", &stamped(1.7e9, step, places))], "3V3 max <= 3.6 V");
        let v = &b.verdicts[0];
        assert!(v.answer == Answer::Crossed && v.at.len() == 1, "{v:?}");
        assert_eq!(bench_out::place(&b, v).as_deref(), Some(want));
        assert_eq!(on_the_page(&b, "3V3")[0].1, want);
        // The JSON has the number of the file.
        assert!(bench_out::json(&b)["limits"][0]["at_s"][0].as_f64().is_some_and(|t| (t - (1.7e9 + 50. * step)).abs() < 1e-6));
    }
    // From 0 the words are as before: 50 ms.
    let b = held(&[("a.csv", &stamped(0., 1e-3, 3))], "3V3 max <= 3.6 V");
    assert_eq!(bench_out::place(&b, &b.verdicts[0]).as_deref(), Some("50.0 ms"));
}

/// A rail that goes from 3.3 to 3.36 V and back has an overshoot and no dip. The current steps at 1 ms, the highest sample is at 1.1 ms.
#[test]
fn a_dip_of_nothing_says_that_there_was_none() {
    let up = |t: f64| (330. + 6. * ((t - 1.) / 0.1).clamp(0., 1.).min(((1.6 - t) / 0.5).clamp(0., 1.))).round() / 100.;
    let load = |t: f64| ((0.1 + 0.4 * ((t - 1.) / 0.02).clamp(0., 1.)) * 1e5).round() / 1e5;
    let t = csv(&["3V3", "I(3V3)"], 600, 0.01, &[&up, &load]).replace("I(3V3) (V)", "I(3V3) (A)");
    let b = held(&[("a.csv", &t)], "accuracy 0.1 %\n3V3 dip <= 100 mV\n3V3 overshoot <= 200 mV");
    let (dip, over) = (&b.verdicts[0], &b.verdicts[1]);
    assert!(dip.value == Some(0.) && dip.at.is_empty(), "{dip:?}");
    assert_eq!(bench_out::place_says(&b, dip), "No dip was found after the load step, so there is no place to show.");
    assert!(over.value.is_some_and(|v| (v - 0.06).abs() < 1e-9), "{over:?}");
    close(&over.at, &[0.0011]);
    let down = |t: f64| (330. - 6. * ((t - 1.) / 0.1).clamp(0., 1.).min(((1.6 - t) / 0.5).clamp(0., 1.))).round() / 100.;
    let t = csv(&["3V3", "I(3V3)"], 600, 0.01, &[&down, &load]).replace("I(3V3) (V)", "I(3V3) (A)");
    let b = held(&[("a.csv", &t)], "accuracy 0.1 %\n3V3 overshoot <= 100 mV");
    assert!(b.verdicts[0].value == Some(0.) && b.verdicts[0].at.is_empty(), "{:?}", b.verdicts[0]);
    assert_eq!(bench_out::place_says(&b, &b.verdicts[0]), "No overshoot was found after the load step, so there is no place to show.");
}

/// Through a bandwidth limit the filter is measured and not the samples. The highest value is still one sample. A sine of 1 kHz with
/// 1 V, a sample every 10 us for 20 ms, is at its top first at a quarter of a turn: 0.25 ms. Its mean is taken over its whole
/// periods, 19 of them from 0.5 to 19.5 ms, and not over the 19.99 ms of the capture.
#[test]
fn a_bandwidth_limit_is_said_and_not_called_the_whole_capture() {
    let sine = |ms: f64| ((std::f64::consts::TAU * ms).sin() * 1e4).round() / 1e4;
    let t = csv(&["CH1"], 2000, 0.01, &[&sine]);
    let b = held(&[("a.csv", &t)], "bandwidth 1 kHz\nCH1 peak to peak <= 9 V\nCH1 rms <= 9 V\nCH1 max <= 9 V\nCH1 mean <= 1 V");
    for v in &b.verdicts[..2] {
        assert!(v.value.is_some() && v.at.is_empty(), "{v:?}");
        assert_eq!(bench_out::place_says(&b, v), "This was measured through the bandwidth limit, not on single samples of the file, so there is no one place.");
    }
    close(&b.verdicts[2].at, &[0.00025]);
    // A mean does not go through the filter.
    assert_eq!(bench_out::place_says(&b, &b.verdicts[3]), "This is over the whole periods of the waveform, not all of the capture, so there is no one place.");
}

/// The amplitude of a clock is that of the second half of the capture, where it has settled. By the README of the example it is
/// 3.3 V high and 0.4 V low: 2.9 V.
#[test]
fn the_amplitude_of_a_clock_is_not_said_to_be_of_the_whole_capture() {
    let b = example("clock-reset");
    let v = b.verdicts.iter().find(|v| b.limits.all[v.limit].text.starts_with("CLK amplitude")).expect("the example has it");
    assert!(v.value.is_some_and(|x| (x - 2.9).abs() < 1e-6) && v.at.is_empty(), "{v:?}");
    assert_eq!(bench_out::place_says(&b, v), "This is of the settled clock in the second half of the capture, so there is no one place.");
}

/// A curve of one value has no highest sample, and a mask without a hit has no place.
#[test]
fn a_flat_curve_and_a_mask_without_a_hit_say_why_there_is_no_place() {
    let b = held(&[("a.csv", &csv(&["3V3"], 100, 0.1, &[&|_: f64| 3.3]))], "3V3 max <= 9 V\n3V3 min >= 1 V from 4 ms to 6 ms");
    assert!(b.verdicts.iter().all(|v| v.value.is_some() && v.at.is_empty()), "{:?}", b.verdicts);
    assert_eq!(bench_out::place_says(&b, &b.verdicts[0]), "Every value is the same, so there is no one place.");
    assert_eq!(bench_out::place_says(&b, &b.verdicts[1]), "Every value from 4 ms to 6 ms is the same, so there is no one place.");
    let b = example("clock-mask");
    let v = b.verdicts.iter().find(|v| b.limits.all[v.limit].what == voltage::bench::mask_test::NAME).expect("the example has a mask");
    assert!(v.answer == Answer::Held && v.at.is_empty(), "{v:?}");
    assert_eq!(bench_out::place_says(&b, v), "The mask has no hit, so there is no place to show.");
}

/// Two edges of one channel, the width of a pulse, are two places and no second signal: 5 V in 1 ms goes through 1 V 0.2 ms after
/// it begins to rise at 3 ms, and 0.2 ms before the end of its fall at 8 ms. Two gates that are on together from 8.5 ms, where
/// the second is half way up, to 10.5 ms, where the first is half way down, have the begin and the end of that.
#[test]
fn edges_give_the_first_and_the_second() {
    let (rise, fall) = (ramp(3., 4., 5.), ramp(8., 7., 5.));
    let pulse = |t: f64| rise(t).min(fall(t));
    let t = csv(&["P", "GA", "GB"], 3000, 0.01, &[&pulse, &ramp(11., 10., 5.), &ramp(8., 9., 5.)]);
    let b = held(&[("a.csv", &t)], "time from P rising through 1 V to P falling through 1 V <= 1 ms\ndead time from GA falling through 2.5 V to GB rising through 2.5 V >= 1 ms");
    let (width, dead) = (&b.verdicts[0], &b.verdicts[1]);
    assert!(width.answer == Answer::Crossed && width.other.is_none(), "{width:?}");
    close(&width.at, &[0.0032, 0.0078]);
    assert_eq!(bench_out::place(&b, width).as_deref(), Some("3.20 ms and 7.80 ms"));
    assert!(dead.answer == Answer::Crossed && dead.value.is_some_and(|v| (v + 0.002).abs() < 1e-8), "{dead:?}");
    close(&dead.at, &[0.0085, 0.0105]);
    assert_eq!((dead.row, dead.other), (Some(2), Some(1)));
    assert_eq!(bench_out::place(&b, dead).as_deref(), Some("8.50 ms to 10.5 ms, while GA and GB are both on"));
}

/// A sine of 400 mV and 2.0833 ns to half a turn, with one dent from 43.59 to 43.81 ns: the first hit is the place.
#[test]
fn a_mask_gives_its_first_hit() {
    let mask = "on each rise\ntime ns\nlevel mV\nzones 1\nzone 0.15625 0, 0.78124 300, 1.30206 300, 1.92705 0, 1.30206 -300, 0.78124 -300\n";
    let text = (0..8000).fold("Time (s),D (V)\n".to_string(), |a, i| {
        let t = f64::from(i) * 0.02;
        let y = if (43.59..43.81).contains(&t) { 0.1 } else { 0.4 * (std::f64::consts::PI * (t - 1.) / 2.0833).sin() };
        a + &format!("{t:.2}e-9,{y:.3}\n")
    });
    let b = held(&[("a.csv", &text), ("usb.mask", mask)], "D mask usb.mask >= 1 cycles");
    let v = &b.verdicts[0];
    assert!(v.answer == Answer::Crossed && v.at.len() == 1 && (43.5e-9..43.9e-9).contains(&v.at[0]), "{v:?}");
}

/// A rail of the power budget has no row of its own. The capture that its mean was read in is the other one, and the place is the
/// sample that is furthest from the planned voltage.
#[test]
fn a_rail_of_the_budget_gives_the_sample_that_is_furthest_out() {
    let y = |ms: f64| match ms.round() as i64 { 5 => 3.2, i if i % 2 == 0 => 3.3066, _ => 3.2934 };
    let t = csv(&["3V3"], 40, 1., &[&y]);
    let b = held(&[("a.csv", &t), ("rails.txt", "rail 3V3  3.3 V ±5 %  max 450 mA  from 5V0\nsupply 5V0  5.0 V  max 1.5 A\n")], "");
    let v = b.verdicts.iter().find(|v| b.limits.all[v.limit].what == "Rail voltage").expect("the rail is checked");
    assert_eq!((v.row, v.other, v.at.clone()), (None, Some(0), vec![0.005]), "{v:?}");
    assert_eq!(bench_out::place(&b, v).as_deref(), Some("5.00 ms on 3V3 in a.csv"));
    // The mean is held, so no words may say that this sample decided the answer.
    assert_eq!(bench_out::place_says(&b, v), "The value is a mean. The sample furthest from the planned voltage is at 5.00 ms on 3V3 in a.csv.");
    let page = on_the_page(&b, "3V3");
    assert!(page.len() == 1 && page[0].1 == "5.00 ms on 3V3 in a.csv, the sample furthest from the planned voltage", "{page:?}");
}

/// The same rail from a file whose time has no unit: the cursor is still on that sample, and the words still say that the value is
/// a mean.
#[test]
fn a_rail_of_the_budget_without_a_certain_time_still_says_mean() {
    let y = |ms: f64| match ms.round() as i64 { 5 => 3.2, i if i % 2 == 0 => 3.3066, _ => 3.2934 };
    let t = csv(&["3V3"], 40, 1., &[&y]).replace("Time (s)", "Time");
    let b = held(&[("a.csv", &t), ("rails.txt", "rail 3V3  3.3 V ±5 %  max 450 mA  from 5V0\nsupply 5V0  5.0 V  max 1.5 A\n")], "");
    let v = b.verdicts.iter().find(|v| b.limits.all[v.limit].what == "Rail voltage").expect("the rail is checked");
    assert_eq!((v.row, v.at.len()), (None, 1), "{v:?}");
    assert_eq!(bench_out::place_says(&b, v), "The value is a mean. The cursor is on the sample furthest from the planned voltage. The time of this file is not certain, so it is not given here.");
}

/// The current of a rail is a mean, the load of a supply a sum, and the voltage was read from a meter: none of them is of a whole
/// capture.
#[test]
fn a_mean_a_sum_and_a_meter_of_the_budget_have_no_place() {
    let amps = |ms: f64| if ms.round() as i64 % 2 == 0 { 0.2004 } else { 0.1996 };
    let t = csv(&["I(3V3)"], 40, 1., &[&amps]).replace("(V)", "(A)");
    let plan = "rail 3V3  3.3 V ±5 %  max 450 mA  from 5V0  efficiency 90 %\nsupply 5V0  5.0 V  max 1.5 A\n";
    let b = held(&[("a.csv", &t), ("rails.txt", plan), ("board.lab.csv", "Quantity,By hand,Measured\n3V3,,3.3 V\n")], "");
    for what in ["Rail voltage", "Rail current", "Supply load"] {
        let v = b.verdicts.iter().find(|v| b.limits.all[v.limit].what == what).expect(what);
        assert!(v.value.is_some() && v.at.is_empty(), "{what}: {v:?}");
        assert_eq!(bench_out::place_says(&b, v), "This is a value of the power budget: a mean, a sum or a meter reading, so there is no one place.");
    }
}

/// The examples say what they said before places were kept: the same answers, the same values and the same exit codes. The numbers
/// are those of the README of each.
#[test]
fn every_verdict_is_what_it_was() {
    type Said = (&'static str, Option<f64>, f64);
    let all: [(&str, &[Said]); 3] = [
        ("clock-reset", &[("PASS", Some(1.05e-3), 1e-8), ("PASS", Some(2.9), 1e-6), ("FAIL", Some(0.6e-3), 1e-8), ("Not checked", None, 0.)]),
        ("load-step", &[("PASS", Some(0.08), 1e-6), ("FAIL", Some(383.75e-6), 1e-8), ("Not checked", Some(383.75e-6), 1e-8)]),
        ("clock-mask", &[("PASS", None, 0.), ("PASS", Some(0.57e-9), 0.01e-9), ("PASS", Some(50e-9), 0.5e-9), ("PASS", Some(5.), 1.), ("FAIL", Some(17.), 1.), ("PASS", Some(88.), 2.), ("PASS", Some(0.), 0.)]),
    ];
    for (name, want) in all {
        let b = example(name);
        assert_eq!((b.exit(), b.verdicts.len()), (3, want.len()), "{name}");
        for (v, (answer, value, off)) in b.verdicts.iter().zip(want) {
            assert_eq!(v.answer.word(), *answer, "{name}: {v:?}");
            if let Some(x) = value {
                assert!(v.value.is_some_and(|v| (v - x).abs() <= *off), "{name}: {v:?} is not {x}");
            }
        }
    }
}

/// And where the examples were decided, by hand from the captures.
#[test]
fn the_examples_give_their_places() {
    // 3V3 is at 90 % at 1.9 ms, the clock is stable from 2.95 ms, and NRST is at 50 % at 2.5 ms.
    let b = example("clock-reset");
    close(&b.verdicts[0].at, &[0.0019, 0.00295]);
    assert!(b.verdicts[1].at.is_empty(), "an amplitude has no one place");
    close(&b.verdicts[2].at, &[0.0019, 0.0025]);
    assert!([0, 2].iter().all(|k| b.verdicts[*k].other.is_some_and(|r| b.rows[r].channel == "3V3")));
    // The step is at 1.01 ms, the lowest sample at 1.10 ms, and 3V3 is back in its band at 1.39375 ms.
    let b = example("load-step");
    close(&b.verdicts[0].at, &[0.0011]);
    close(&b.verdicts[1].at, &[0.00101, 0.00139375]);
    close(&b.verdicts[2].at, &[0.00101, 0.00139375]);
    assert!(bench_out::place_says(&b, &b.verdicts[2]).starts_with("Read at 1.01 ms and "), "Not checked decided nothing");
    // The worst cycle has a begin and an end, a deviation has none, an overshoot is one sample, here one of the highest: 3.86 V.
    let b = example("clock-mask");
    let period = &b.verdicts[0];
    assert!(period.at.len() == 2 && period.value.is_some_and(|v| (period.at[1] - period.at[0] - v).abs() < 1e-14), "{period:?}");
    assert!(b.verdicts[1].at.is_empty() && b.verdicts[6].at.is_empty());
    let (peak, r) = (&b.verdicts[4], &b.rows[b.verdicts[4].row.unwrap()]);
    let sample = b.files[r.file].time.iter().position(|t| *t == peak.at[0]).expect("a sample of the file");
    assert!(peak.at.len() == 1 && r.samples[sample] == 3.86, "{peak:?}");
    let phase = &b.verdicts[5];
    assert!(phase.at.len() == 2 && phase.other.is_some_and(|k| b.rows[k].channel == "CLK"), "{phase:?}");
}
