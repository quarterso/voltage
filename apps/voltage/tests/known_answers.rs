//! Limits on captures whose answers come from a formula or from a sum by hand, and never from Voltage: the shape of each curve
//! is made here, and what it has to measure is worked out beside it. Then changes that must not matter (another unit, a decimal
//! comma, another order of the columns, a longer record) and changes that must (one bad reading, a missing value, a lost pulse).

use std::f64::consts::{PI, TAU};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use voltage::bench::{bench, limits, Answer, Bench, Verdict, What};
use voltage::odd;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// The files as a folder of captures, held against these limits.
fn held(files: &[(&str, &str)], text: &str) -> Bench {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let f = Folder(std::env::temp_dir().join(format!("voltage-known-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))));
    std::fs::create_dir_all(&f.0).unwrap();
    files.iter().for_each(|(name, text)| std::fs::write(f.0.join(name), text).unwrap());
    bench(&f.0, limits(text).unwrap()).unwrap()
}

/// The answers to one line of the limits, one for each file.
fn of<'a>(b: &'a Bench, line: &str) -> Vec<&'a Verdict> {
    b.verdicts.iter().filter(|v| b.limits.all[v.limit].text == line).collect()
}

/// Holds every line against every file: P is a pass, F is a fail and ? is not checked.
fn check(files: &[(&str, &str)], cases: &[(&str, char)]) -> Bench {
    let b = held(files, &cases.iter().map(|c| c.0).collect::<Vec<_>>().join("\n"));
    for (line, want) in cases {
        let all = of(&b, line);
        assert_eq!(all.len(), files.len(), "{line}");
        for v in all {
            let got = match v.answer {
                Answer::Held => 'P',
                Answer::Crossed => 'F',
                Answer::NotChecked(_) => '?',
            };
            assert_eq!(got, *want, "{line}: {}, {:?}", v.found, v.answer);
        }
    }
    b
}

/// The value that a line found in the first file.
fn value(b: &Bench, line: &str) -> f64 {
    of(b, line)[0].value.unwrap()
}

fn near(got: f64, want: f64, room: f64) {
    assert!((got - want).abs() <= room, "{got}, and the formula says {want}");
}

/// A capture: its heading, and a row for each sample.
fn table(head: &str, n: usize, row: impl Fn(usize) -> String) -> String {
    (0..n).fold(format!("{head}\n"), |a, i| a + &row(i) + "\n")
}

/// A whole number of small parts with its sign for the decimals: 1500 with three places is 1.500 or 1,500.
fn decimal(v: i64, places: u32, sign: char) -> String {
    let one = 10i64.pow(places);
    format!("{}{sign}{:0wide$}", v / one, v % one, wide = places as usize)
}

/// The way of an RC network to its end value, `t` after the step.
fn charge(t: f64, tau: f64) -> f64 {
    if t <= 0. { 0. } else { 1. - (-t / tau).exp() }
}

/// The current of an inductor in a converter: a triangle of `p` from peak to peak on a mean of `i` has the RMS
/// sqrt(i^2 + p^2 / 12) (Erickson and Maksimovic, Fundamentals of Power Electronics, the table of RMS values). Here 3 V and 2 V:
/// sqrt(9 + 4 / 12) = 3.0551 V. The samples are 8 mV apart, so two steps are 16 mV, and the limits lie 25 mV and more away. The
/// capture begins and ends within a period, and a longer one of the same curve has the same answers.
#[test]
fn a_triangle_has_the_mean_and_the_rms_of_its_formula_however_long_the_record() {
    let wave = |n: usize| table("Time (us),CH1 (V)", n, |i| {
        let j = (i + 73) % 500;
        format!("{},{:.3}", 2 * i, 2. + 0.008 * j.min(500 - j) as f64)
    });
    // 2.3 and 7.6 periods of 500 samples.
    for n in [1150, 3800] {
        let b = check(&[("a.csv", &wave(n))], &[
            ("CH1 mean 2.97..3.03 V", 'P'),
            ("CH1 mean >= 3.03 V", 'F'),
            ("CH1 mean <= 2.97 V", 'F'),
            ("CH1 RMS 3.03..3.08 V", 'P'),
            ("CH1 RMS <= 3.03 V", 'F'),
            ("CH1 RMS >= 3.08 V", 'F'),
            ("CH1 peak to peak 1.95..2.05 V", 'P'),
        ]);
        near(value(&b, "CH1 mean 2.97..3.03 V"), 3., 1e-3);
        near(value(&b, "CH1 RMS 3.03..3.08 V"), (9f64 + 4. / 12.).sqrt(), 1e-3);
    }
}

/// A sine after one diode, with a peak of 5 V: the mean is 5 / pi = 1.5915 V and the RMS 5 / 2 = 2.5 V. It is above half of its
/// height from 30 to 150 degrees, a third of the turn: the duty is 33.3 %, and not 50 %. 1000 samples a period leave 0.1 % of the
/// duty open. Between two samples the sine goes 31 mV at most, so two steps are no more than 63 mV.
#[test]
fn a_half_wave_rectified_sine_has_the_mean_rms_and_duty_of_its_formula() {
    let wave = table("Time (us),CH1 (V)", 3700, |i| format!("{i},{:.6}", 5. * (TAU * ((i + 600) % 1000) as f64 / 1000.).sin().max(0.)));
    let b = check(&[("a.csv", &wave)], &[
        ("CH1 mean 1.52..1.66 V", 'P'),
        ("CH1 mean <= 1.52 V", 'F'),
        ("CH1 mean >= 1.66 V", 'F'),
        ("CH1 RMS 2.43..2.57 V", 'P'),
        ("CH1 RMS <= 2.43 V", 'F'),
        ("CH1 RMS >= 2.57 V", 'F'),
        ("CH1 duty 33.1..33.6 %", 'P'),
        ("CH1 duty <= 33.1 %", 'F'),
        ("CH1 duty >= 33.6 %", 'F'),
    ]);
    near(value(&b, "CH1 mean 1.52..1.66 V"), 5. / PI, 2e-3);
    near(value(&b, "CH1 RMS 2.43..2.57 V"), 2.5, 2e-3);
    near(value(&b, "CH1 duty 33.1..33.6 %"), 100. / 3., 0.02);
}

/// An RC network goes from 10 to 90 % in ln 9 time constants, up and down: with 50 us that is 109.86 us. The time of an edge is
/// open by one sample, 1 us. A second pulse of the same kind changes nothing.
#[test]
fn an_rc_network_rises_and_falls_in_ln_9_time_constants() {
    let tau = 50.;
    let wave = |n: usize| table("Time (us),CH1 (V)", n, |i| {
        let j = i.saturating_sub(200) % 2000;
        let v = if j < 1000 { charge(j as f64, tau) } else { 1. - charge((j - 1000) as f64, tau) };
        format!("{i},{:.6}", 5. * v)
    });
    for n in [2200, 4200] {
        let b = check(&[("a.csv", &wave(n))], &[
            ("CH1 rise time 108..112 us", 'P'),
            ("CH1 rise time <= 108 us", 'F'),
            ("CH1 rise time >= 112 us", 'F'),
            ("CH1 fall time 108..112 us", 'P'),
            ("CH1 fall time <= 108 us", 'F'),
            ("CH1 fall time >= 112 us", 'F'),
        ]);
        for line in ["CH1 rise time 108..112 us", "CH1 fall time 108..112 us"] {
            near(value(&b, line), tau * 1e-6 * 9f64.ln(), 0.2e-6);
        }
    }
}

/// The same network, whose capture stops two time constants after the step, at 86 % of the way and still rising. Its rise takes
/// 109.86 us, as the longer capture of the same step shows, so 90 us is too short a limit. Where the curve would settle is not in
/// the short file, so nobody can say from it that the limit is kept. Nor that it is over 100 us, which is true. It is so for a
/// fall, for a part of the long file, and five time constants after the step, where the curve is still 0.7 % under its end and
/// reads 104.2 us. A round pulse that comes back to 0 V stays at no high level either, and was seen whole: with 400 us at its foot
/// it goes from 10 to 90 % in 400 us x (acos(-0.8) - acos(0.8)) / 2 pi = 118.07 us.
#[test]
fn a_rise_that_the_capture_cuts_before_it_settles_does_not_pass() {
    let step = |n: usize| table("Time (us),CH1 (V)", n, |i| format!("{i},{:.6}", 5. * charge(i as f64 - 250., 50.)));
    check(&[("long.csv", &step(1251))], &[("CH1 rise time <= 90 us", 'F')]);
    check(&[("short.csv", &step(351))], &[("CH1 rise time <= 90 us", '?'), ("CH1 rise time mean <= 90 us", '?'), ("CH1 rise time >= 100 us", '?'), ("CH1 rise time <= 60 us", 'F')]);
    check(&[("long.csv", &step(1251))], &[("CH1 rise time <= 90 us from 0 us to 350 us", '?')]);
    check(&[("later.csv", &step(500))], &[("CH1 rise time <= 106 us", '?')]);
    // Six time constants after the step it is 0.25 % under its end, and reads some 3 % less. That is open beside a limit of 108 us
    // and not beside one of 1 ms.
    check(&[("six.csv", &step(551))], &[
        ("CH1 rise time <= 1 ms", 'P'),
        ("CH1 rise time mean <= 1 ms", 'P'),
        ("CH1 rise time >= 1 ms", 'F'),
        ("CH1 rise time <= 60 us", 'F'),
        ("CH1 rise time <= 108.5 us", '?'),
        ("CH1 rise time mean <= 108.5 us", '?'),
        ("CH1 rise time 108.5..130 us", '?'),
    ]);
    let fall = table("Time (us),CH1 (V)", 351, |i| format!("{i},{:.6}", 5. - 5. * charge(i as f64 - 250., 50.)));
    check(&[("fall.csv", &fall)], &[("CH1 fall time <= 90 us", '?')]);
    let round = table("Time (us),CH1 (V)", 1000, |i| format!("{i},{:.6}", if (300..700).contains(&i) { 2.5 - 2.5 * (TAU * (i - 300) as f64 / 400.).cos() } else { 0. }));
    let b = check(&[("round.csv", &round)], &[("CH1 rise time <= 150 us", 'P'), ("CH1 fall time <= 150 us", 'P')]);
    near(value(&b, "CH1 rise time <= 150 us"), 400e-6 * ((-0.8f64).acos() - 0.8f64.acos()) / TAU, 0.2e-6);
}

/// A step of 3.3 V in five samples, seen for only 60 samples after it, where two of the last six are one step of 20 mV higher: noise,
/// and not a curve that still goes. From 10 to 90 % it is 0.8 of five samples, 4 us.
#[test]
fn a_finished_step_with_noise_at_its_end_has_a_rise_time() {
    let wave = table("Time (us),CH1 (V)", 125, |i| format!("{i},{:.2}", if i > 122 { 3.32 } else { 0.66 * i.saturating_sub(60).min(5) as f64 }));
    let b = check(&[("a.csv", &wave)], &[("CH1 rise time <= 1 s", 'P'), ("CH1 rise time <= 10 us", 'P'), ("CH1 rise time <= 2 us", 'F')]);
    near(value(&b, "CH1 rise time <= 10 us"), 4e-6, 0.1e-6);
}

/// Two rails that begin at the same time and charge with 50 and with 150 us, to 3.3 V and to 1.8 V. Each is at a part `p` of its
/// way after -tau ln(1 - p), so the second is later by 100 us x ln 10 = 230.26 us at 90 % and by 100 us x ln 2 = 69.31 us at 50 %.
/// Through 0.9 V they go at -50 ln(1 - 0.9 / 3.3) = 15.92 us and -150 ln(1 - 0.9 / 1.8) = 103.97 us: 88.05 us apart.
#[test]
fn the_delay_between_two_rc_rails_is_that_of_their_formula() {
    let rails = table("Time (us),CH1 (V),CH2 (V)", 3200, |i| {
        let t = i as f64 - 200.;
        format!("{i},{:.6},{:.6}", 3.3 * charge(t, 50.), 1.8 * charge(t, 150.))
    });
    let b = check(&[("a.csv", &rails)], &[
        ("CH2 after CH1 227..233 us", 'P'),
        ("CH2 after CH1 <= 227 us", 'F'),
        ("CH2 after CH1 >= 233 us", 'F'),
        ("CH2 after CH1 67..72 us at 50 %", 'P'),
        ("CH2 after CH1 <= 67 us at 50 %", 'F'),
        ("CH2 after CH1 >= 72 us at 50 %", 'F'),
        ("time from CH1 rising through 0.9 V to CH2 rising through 0.9 V 85..91 us", 'P'),
        ("time from CH1 rising through 0.9 V to CH2 rising through 0.9 V <= 85 us", 'F'),
        ("time from CH1 rising through 0.9 V to CH2 rising through 0.9 V >= 91 us", 'F'),
    ]);
    near(value(&b, "CH2 after CH1 227..233 us"), 100e-6 * 10f64.ln(), 0.5e-6);
    near(value(&b, "CH2 after CH1 67..72 us at 50 %"), 100e-6 * 2f64.ln(), 0.5e-6);
}

/// A recorder that takes half as many samples after the step: 100 of 1 V, one a microsecond, and then 100 of 4 V, one every
/// 2 us. The mean of the samples is 2.5 V. Over the time it is, with trapezoids, (99 x 1 + 2 x 2.5 + 198 x 4) / 299 = 2.9967 V, and
/// the RMS sqrt((99 x 1 + 2 x 8.5 + 198 x 16) / 299) = 3.3141 V. With a straight line on the one step the RMS is 3.3126 V, so it is
/// held to 5 mV. A curve of two levels has no step to read, and 2 % of 4 V, 0.08 V, is left open.
#[test]
fn a_mean_is_over_the_time_and_not_over_the_samples() {
    let two_rates = table("Time (us),CH1 (V)", 200, |i| if i < 100 { format!("{i},1") } else { format!("{},4", 99 + 2 * (i - 99)) });
    let b = check(&[("a.csv", &two_rates)], &[
        ("CH1 mean 2.9..3.1 V", 'P'),
        ("CH1 mean <= 2.8 V", 'F'),
        ("CH1 RMS 3.2..3.45 V", 'P'),
        ("CH1 RMS <= 3.1 V", 'F'),
    ]);
    near(value(&b, "CH1 mean 2.9..3.1 V"), 896. / 299., 1e-9);
    near(value(&b, "CH1 RMS 3.2..3.45 V"), (3284f64 / 299.).sqrt(), 5e-3);
}

/// Four periods of a sine of 1 kHz around 1.5 V and `tall` volts high, and of a cosine of 0.3 V around 0.8 V, in whole
/// microseconds and microvolts: a sample every 5 us.
fn sines(tall: f64) -> Vec<[i64; 3]> {
    (0..=800).map(|k: i64| {
        let turn = TAU * (k % 200) as f64 / 200.;
        [5 * k, ((1.5 + tall * turn.sin()) * 1e6).round() as i64, ((0.8 + 0.3 * turn.cos()) * 1e6).round() as i64]
    }).collect()
}

/// One capture as five scopes and spreadsheets write it. Every digit is the same.
fn five_ways() -> [(&'static str, String); 5] {
    let s = sines(1.2);
    let all = |head: &str, end: &str, row: &dyn Fn(&[i64; 3]) -> String| s.iter().fold(format!("{head}{end}"), |a, r| a + &row(r) + end);
    let volts = |v: i64| decimal(v, 6, '.');
    [
        ("a.csv", all("Time (s),CH1 (V),CH2 (V)", "\r\n", &|r| format!("{},{},{}", volts(r[0]), volts(r[1]), volts(r[2])))),
        ("b.csv", all("Time (ms);CH1 (mV);CH2 (mV)", "\n", &|r| r.map(|v| decimal(v, 3, ',')).join(";"))),
        ("c.csv", all("Time (µs)\tCH1 (V)\tCH2 (V)", "\n", &|r| format!("{}\t{}\t{}", r[0], volts(r[1]), volts(r[2])))),
        ("d.csv", all("CH2 (V),CH1 (mV),Time (s)", "\n", &|r| format!("{},{},{}", volts(r[2]), decimal(r[1], 3, '.'), volts(r[0])))),
        ("e.csv", all("Time,CH1,CH2\ns,V,V", "\n", &|r| format!("{},{},{}", volts(r[0]), volts(r[1]), volts(r[2])))),
    ]
}

/// CH1 goes from 0.3 to 2.7 V and has a mean of 1.5 V, CH2 goes up to 1.1 V. The unit, the sign of the decimals, the line ends,
/// the order of the columns and a row of units say nothing of the curve, so each file has the same answers and the same values.
/// Two steps of CH1 are about 53 mV, and the limits lie 100 mV away.
#[test]
fn one_capture_written_in_five_ways_has_the_same_answers() {
    let files = five_ways();
    let b = check(&files.each_ref().map(|(n, t)| (*n, t.as_str())), &[
        ("CH1 max <= 2.8 V", 'P'),
        ("CH1 max <= 2600 mV", 'F'),
        ("CH1 min >= 200 mV", 'P'),
        ("CH1 min >= 0.4 V", 'F'),
        ("CH1 mean 1.4..1.6 V", 'P'),
        ("CH1 frequency 0.99..1.01 kHz", 'P'),
        ("CH1 frequency <= 990 Hz", 'F'),
        ("CH2 max <= 1.15 V", 'P'),
        ("CH2 max <= 1.05 V", 'F'),
    ]);
    for line in ["CH1 max <= 2.8 V", "CH1 min >= 200 mV", "CH1 mean 1.4..1.6 V", "CH1 frequency 0.99..1.01 kHz", "CH2 max <= 1.15 V"] {
        let first = value(&b, line);
        of(&b, line).iter().for_each(|v| near(v.value.unwrap(), first, 1e-9 * first));
    }
    near(value(&b, "CH1 max <= 2.8 V"), 2.7, 1e-9);
    near(value(&b, "CH1 frequency 0.99..1.01 kHz"), 1000., 0.1);
}

/// The five files are one capture, so none of them is different. A sixth board that swings by 1.4 V and not by 1.2 V has a
/// highest of 2.9 V, 0.2 V above the others: it is the one. Its mean is theirs, so by the mean it is not.
#[test]
fn the_board_that_swings_further_is_the_different_one_in_whatever_way_the_others_are_written() {
    let mut files = five_ways().to_vec();
    let same = odd::table(&held(&files.iter().map(|(n, t)| (*n, t.as_str())).collect::<Vec<_>>(), "CH1 max <= 5 V"), "CH1", What::Highest);
    assert!(same.agree && same.lines.len() == 5 && same.lines.iter().all(|l| !l.different), "{same:?}");
    let tall = sines(1.4);
    files.push(("bb.csv", table("Time (us),CH1 (V)", tall.len(), |i| format!("{},{}", tall[i][0], decimal(tall[i][1], 6, '.')))));
    let b = held(&files.iter().map(|(n, t)| (*n, t.as_str())).collect::<Vec<_>>(), "CH1 max <= 5 V");
    let t = odd::table(&b, "CH1", What::Highest);
    assert_eq!(t.lines.iter().filter(|l| l.different).map(|l| l.name.as_str()).collect::<Vec<_>>(), ["bb.csv"], "{t:?}");
    assert_eq!(t.lines[0].name, "bb.csv");
    near(t.lines[0].off, 0.2, 1e-6);
    let t = odd::table(&b, "CH1", What::Mean);
    assert!(t.agree && t.lines.len() == 6 && t.lines.iter().all(|l| !l.different), "{t:?}");
}

/// A quiet rail of 3.29, 3.30 and 3.31 V, 2000 samples, one a microsecond. CH1 has one reading of 3.71 V at 1000 us, CH2 one of
/// 2.89 V at 1500 us, and CH3 has none. One reading is enough to fail its channel and no other one. A time that a limit names has
/// both of its ends in it: up to 999 us and from 1001 us on CH1 is good, and with 1000 us in it it is not.
#[test]
fn one_bad_reading_fails_its_channel_and_only_the_times_that_hold_it() {
    let rail = table("Time (us),CH1 (V),CH2 (V),CH3 (V)", 2000, |i| {
        let v = ["3.29", "3.30", "3.31"][i % 3];
        format!("{i},{},{},{v}", if i == 1000 { "3.71" } else { v }, if i == 1500 { "2.89" } else { v })
    });
    check(&[("a.csv", &rail)], &[
        ("CH1 max <= 3.6 V", 'F'),
        ("CH2 max <= 3.6 V", 'P'),
        ("CH3 max <= 3.6 V", 'P'),
        ("CH1 min >= 3.2 V", 'P'),
        ("CH2 min >= 3.2 V", 'F'),
        ("CH3 min >= 3.2 V", 'P'),
        ("CH1 peak to peak <= 100 mV", 'F'),
        ("CH2 peak to peak <= 100 mV", 'F'),
        ("CH3 peak to peak <= 100 mV", 'P'),
        ("CH1 max <= 3.6 V from 0 us to 999 us", 'P'),
        ("CH1 max <= 3.6 V from 0 us to 1000 us", 'F'),
        ("CH1 max <= 3.6 V from 1 ms to 1.9 ms", 'F'),
        ("CH1 max <= 3.6 V from 1001 us to 1900 us", 'P'),
        ("CH2 min >= 3.2 V from 1.501 ms to 1.9 ms", 'P'),
        ("CH2 min >= 3.2 V from 1.5 ms to 1.9 ms", 'F'),
    ]);
}

/// The same rail, where one cell of CH2 has no number: it is blank, or says in one of three ways that the input was beyond the
/// screen. What the rail was at that moment is not known, so CH2 passes nothing with that moment in it. What was seen beyond a
/// limit still fails, a time without that moment still passes, and CH1 beside it has lost nothing.
#[test]
fn a_reading_without_a_number_never_passes_and_takes_nothing_from_the_channel_beside_it() {
    for lost in ["", "OL", "9.91E+37", "nan"] {
        let rail = table("Time (us),CH1 (V),CH2 (V)", 600, |i| {
            let v = ["3.29", "3.30", "3.31"][i % 3];
            format!("{i},{v},{}", if i == 300 { lost } else { v })
        });
        check(&[("a.csv", &rail)], &[
            ("CH1 max <= 3.6 V", 'P'),
            ("CH1 min >= 3 V", 'P'),
            ("CH1 mean 3.2..3.4 V", 'P'),
            ("CH2 max <= 3.6 V", '?'),
            ("CH2 min >= 3 V", '?'),
            ("CH2 mean 3.2..3.4 V", '?'),
            ("CH2 max <= 3.6 V from 250 us to 350 us", '?'),
            ("CH2 max <= 3.6 V from 0 us to 250 us", 'P'),
            ("CH2 max <= 3.2 V", 'F'),
            ("CH2 min >= 3.4 V", 'F'),
        ]);
    }
}

/// Ten pulses of 3.3 V, one a millisecond, a sample every 5 us, on two channels. Each goes up in 50 us, is high for 450 us and goes
/// down in 50 us, so it is above its middle for half of the time. CH2 comes 100 us after CH1, and can miss one pulse.
fn pulses(missing: Option<usize>) -> String {
    let pulse = |j: usize| {
        let steps = if j < 100 { j.min(10) } else { 110usize.saturating_sub(j) };
        0.33 * steps as f64
    };
    // The low end of a period comes first: the pulses begin at samples 50 and 70, and are counted from 1.
    table("Time (us),CH1 (V),CH2 (V)", 2000, |i| {
        let one = pulse((i + 150) % 200);
        let two = if missing == Some((i + 130) / 200) { 0. } else { pulse((i + 130) % 200) };
        format!("{},{one:.2},{two:.2}", 5 * i)
    })
}

/// With all of its pulses CH2 is a clock of 1 kHz with a duty of 50 %, 100 us late. With the fifth one gone it has no steady
/// frequency, one of its cycles is 2 ms long, and one edge of CH1 has no answer within 500 us. CH1 is as it was.
#[test]
fn one_lost_pulse_ends_every_pass_that_counts_on_it() {
    check(&[("a.csv", &pulses(None))], &[
        ("CH2 frequency 0.99..1.01 kHz", 'P'),
        ("CH2 period 0.99..1.01 ms", 'P'),
        ("CH2 duty 48..52 %", 'P'),
        ("CH2 period worst cycle <= 1.5 ms", 'P'),
        ("time from CH1 rising through 1.65 V to CH2 rising through 1.65 V <= 500 us", 'P'),
        ("time from CH1 rising through 1.65 V to CH2 rising through 1.65 V <= 140 us", 'P'),
        ("time from CH1 rising through 1.65 V to CH2 rising through 1.65 V <= 60 us", 'F'),
    ]);
    check(&[("a.csv", &pulses(Some(5)))], &[
        ("CH1 frequency 0.99..1.01 kHz", 'P'),
        ("CH1 period worst cycle <= 1.5 ms", 'P'),
        ("CH2 frequency 0.99..1.01 kHz", '?'),
        ("CH2 period 0.99..1.01 ms", '?'),
        ("CH2 duty 48..52 %", '?'),
        ("CH2 period worst cycle <= 1.5 ms", 'F'),
        ("time from CH1 rising through 1.65 V to CH2 rising through 1.65 V <= 500 us", '?'),
    ]);
}

/// The guide says that each first edge goes with the first second edge after it, and that with `<=` an edge that never gets its
/// answer is Not checked. The rise of CH1 whose pulse CH2 missed is followed by a rise of CH2 only 1.1 ms later. That is over
/// 1.05 ms by 50 us, twice what the samples and the slopes leave open. So this is a fail or Not checked, and no pass. Within
/// 1.2 ms there is an answer to every edge, and with all of the pulses the limit holds.
#[test]
fn an_edge_without_its_answer_does_not_pass_a_limit_longer_than_the_period() {
    let b = held(&[("a.csv", &pulses(Some(5)))], "time from CH1 rising through 1.65 V to CH2 rising through 1.65 V <= 1.05 ms");
    let v = &b.verdicts[0];
    assert_ne!(v.answer, Answer::Held, "{}", v.found);
    check(&[("a.csv", &pulses(Some(5)))], &[("time from CH1 rising through 1.65 V to CH2 rising through 1.65 V <= 1.2 ms", 'P')]);
    check(&[("a.csv", &pulses(None))], &[("time from CH1 rising through 1.65 V to CH2 rising through 1.65 V <= 1.05 ms", 'P')]);
}

/// 2000 different values from 0 to 1.999 V, one of 3.456789 V and one of -0.25 V. With so many values a file is not in steps, so
/// nothing is left open: on the limit is inside, and a microvolt beyond it is outside. 3.456789 + 0.25 = 3.706789 V. It is so in a
/// file in volts and in one in millivolts, and with a limit in either.
#[test]
fn a_value_on_its_limit_passes_and_a_microvolt_beyond_it_fails() {
    let uv = |i: usize| match i {
        700 => 3_456_789.,
        900 => -250_000.,
        _ => (i * 7919 % 2000) as f64 * 1000.,
    };
    let volts = table("Time (us),CH1 (V)", 2000, |i| format!("{i},{:.6}", uv(i) / 1e6));
    let millivolts = table("Time (us),CH1 (mV)", 2000, |i| format!("{i},{:.3}", uv(i) / 1e3));
    check(&[("a.csv", &volts), ("b.csv", &millivolts)], &[
        ("CH1 max <= 3.456789 V", 'P'),
        ("CH1 max <= 3456.789 mV", 'P'),
        ("CH1 max <= 3.456788 V", 'F'),
        ("CH1 max <= 3456.788 mV", 'F'),
        ("CH1 min >= -0.25 V", 'P'),
        ("CH1 min >= -250 mV", 'P'),
        ("CH1 min >= -0.249999 V", 'F'),
        ("CH1 peak to peak <= 3.706789 V", 'P'),
        ("CH1 peak to peak <= 3.706788 V", 'F'),
    ]);
}

/// A rail of 3290 to 3310 mV as a German spreadsheet writes it: a comma for the decimals of the time, semicolons between the
/// cells, and in the column of millivolts a point for the thousands, "3.290". Without that point it fails a limit of 3 V. With it
/// the cell can be read as 3.29 mV, although a file with decimal commas has no decimal points: that is no pass.
#[test]
fn a_point_for_the_thousands_beside_decimal_commas_does_not_pass() {
    let rail = |first: i64, point: bool| table("Time (ms);CH1 (mV)", 300, |i| {
        let mv = 3290 + 10 * (i as i64 % 3);
        format!("{};{}", decimal(first + i as i64, 3, ','), if point { decimal(mv, 3, '.') } else { mv.to_string() })
    });
    check(&[("plain.csv", &rail(0, false))], &[("CH1 max <= 3 V", 'F')]);
    let b = held(&[("point.csv", &rail(0, true))], "CH1 max <= 3 V");
    let v = &b.verdicts[0];
    assert_ne!(v.answer, Answer::Held, "{}", v.found);
    assert!(b.files[0].refused.as_ref().is_some_and(|w| w.contains("3290 or 3.290")), "{:?}", b.files[0].refused);
    // From 1,000 ms on no number says what its own sign is for, and the two signs are there all the same.
    let b = held(&[("later.csv", &rail(1000, true))], "CH1 max <= 3 V");
    assert_ne!(b.verdicts[0].answer, Answer::Held, "{}", b.verdicts[0].found);
    assert!(b.files[0].refused.is_some());
}

/// The other way round: points for the decimals, tabs, and "3,290" in the column of millivolts. A file with one sign has nothing to
/// ask, also when each cell has three digits behind it and a number above the data has the other sign. A column with 3.3 beside
/// 3.290 says itself what its point is.
#[test]
fn a_comma_for_the_thousands_does_not_pass_and_a_file_with_one_sign_is_read() {
    let rail = |head: &str, split: char, time: char, volts: char| table(head, 300, |i| format!("{}{split}{}", decimal(i as i64, 3, time), decimal(3290 + 10 * (i as i64 % 3), 3, volts)));
    let b = held(&[("a.csv", &rail("Time (ms)\tCH1 (mV)", '\t', '.', ','))], "CH1 max <= 3 V");
    assert_ne!(b.verdicts[0].answer, Answer::Held, "{}", b.verdicts[0].found);
    let own = table("Time (ms);CH1 (V)", 300, |i| format!("{};{}", decimal(i as i64, 3, ','), ["3.29", "3.300", "3.310"][i % 3]));
    let files = [rail("Time (ms);CH1 (V)", ';', ',', ','), rail("Time (ms)\tCH1 (V)", '\t', '.', '.'), rail("Probe;10.5\nTime (ms);CH1 (V)", ';', ',', ','), own];
    for text in &files {
        check(&[("a.csv", text)], &[("CH1 max <= 3.4 V", 'P'), ("CH1 max <= 3.2 V", 'F')]);
    }
}
