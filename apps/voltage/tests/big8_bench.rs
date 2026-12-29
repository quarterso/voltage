//! Damaged captures on the bench. Each file here is made up from a formula, so its true answer is worked out by hand and not
//! by the product, and it is clearly over its limit. Then it is damaged in many small ways: an end or a start is cut, rows are
//! left out, values are rounded, a cell is empty. No damaged copy may give PASS. A copy that says the same in another way, such
//! as in millivolts or with decimal commas, keeps its answer.
//!
//! What is not asked of a damaged copy, since a PASS would be right: the highest and lowest value and the peak to peak of a cut
//! or thinned file that no longer has a sample over the limit, and the mean of a part that is not a whole period. They are true
//! of that file. A time, a period, a level that it settles at or an overshoot is not.

use std::f64::consts::TAU;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use quarter_report::limits::Answer;
use voltage::bench::{bench, limits, Bench};

struct Folder(PathBuf);

impl Folder {
    fn new(texts: &[String]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-big8-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        // One of an earlier run that was stopped has files of its own.
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        texts.iter().enumerate().for_each(|(i, t)| std::fs::write(dir.join(format!("{i:03}.csv")), t).unwrap());
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// A capture in numbers. The titles have their units, such as "CH1 (V)".
#[derive(Clone)]
struct Shot {
    time: Vec<f64>,
    unit: &'static str,
    cols: Vec<(String, Vec<f64>)>,
}

/// A copy and what was done to it.
type Copies = Vec<(String, Shot)>;

/// `n` samples, one every `dt` seconds.
fn shot(n: usize, dt: f64, cols: &[(&str, &dyn Fn(f64) -> f64)]) -> Shot {
    let time: Vec<f64> = (0..n).map(|i| i as f64 * dt).collect();
    let cols = cols.iter().map(|c| (format!("{} (V)", c.0), time.iter().map(|t| (c.1)(*t)).collect())).collect();
    Shot { time, unit: "s", cols }
}

fn span(v: &[f64]) -> f64 {
    v.iter().copied().fold(f64::NEG_INFINITY, f64::max) - v.iter().copied().fold(f64::INFINITY, f64::min)
}

fn percent(thousandths: usize) -> f64 {
    thousandths as f64 / 10.
}

impl Shot {
    fn text(&self) -> String {
        let head = self.cols.iter().fold(format!("Time ({})", self.unit), |a, c| format!("{a},{}", c.0));
        let cell = |v: f64| if v.is_nan() { ",".to_string() } else if v.is_infinite() { ",OL".to_string() } else { format!(",{v:.6}") };
        self.time.iter().enumerate().fold(head + "\n", |a, (i, t)| a + &format!("{t:.9}") + &self.cols.iter().map(|c| cell(c.1[i])).collect::<String>() + "\n")
    }

    fn rows(&self, keep: impl Fn(usize) -> bool) -> Shot {
        let some = |v: &[f64]| v.iter().enumerate().filter(|(i, _)| keep(*i)).map(|(_, v)| *v).collect::<Vec<f64>>();
        Shot { time: some(&self.time), unit: self.unit, cols: self.cols.iter().map(|c| (c.0.clone(), some(&c.1))).collect() }
    }

    /// Every value changed, by the span of its column.
    fn values(&self, mut change: impl FnMut(f64, f64) -> f64) -> Shot {
        let mut to = self.clone();
        for (_, v) in &mut to.cols {
            let s = span(v);
            v.iter_mut().for_each(|x| *x = change(*x, s));
        }
        to
    }

    /// The end cut after so many thousandths of the rows.
    fn ends(&self, at: impl IntoIterator<Item = usize>) -> Copies {
        let n = self.time.len();
        at.into_iter().map(|p| (format!("the end cut at {} %", percent(p)), self.rows(|i| i < n * p / 1000))).collect()
    }

    fn starts(&self, at: impl IntoIterator<Item = usize>) -> Copies {
        let n = self.time.len();
        at.into_iter().map(|p| (format!("the first {} % cut", percent(p)), self.rows(|i| i >= n * p / 1000))).collect()
    }

    fn thinned(&self) -> Copies {
        [2, 10].map(|k| (format!("one row in {k}"), self.rows(|i| i % k == 0))).into()
    }

    /// 255 steps would be a whole screen of an 8 bit scope, which is Not checked as clipped. These are less than a screen.
    fn stepped(&self, steps: &[usize]) -> Copies {
        steps.iter().map(|k| (format!("{k} steps"), self.values(|v, s| (v * *k as f64 / s).round() * s / *k as f64))).collect()
    }

    /// The same noise every time, up to 0.2 % and 0.5 % of the span to each side.
    fn noisy(&self) -> Copies {
        let with = |part: f64| {
            let mut seed = 1u64;
            self.values(|v, s| {
                seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648;
                v + part * s * (seed as f64 / 1_073_741_824. - 1.)
            })
        };
        [0.002, 0.005].map(|p| (format!("noise of {} %", 100. * p), with(p))).into()
    }

    /// One cell of each column changed, at some places, to what `new` makes of the largest value of the column.
    fn cells(&self, what: &str, at: &[usize], new: impl Fn(f64) -> f64) -> Copies {
        let mut all = vec![];
        for k in 0..self.cols.len() {
            for p in at {
                let mut to = self.clone();
                let largest = to.cols[k].1.iter().fold(0f64, |a, v| a.max(v.abs()));
                to.cols[k].1[self.time.len() * p / 1000] = new(largest);
                all.push((format!("{what} in {} at {} %", self.cols[k].0, percent(*p)), to));
            }
        }
        all
    }

    fn bad_numbers(&self) -> Copies {
        let at = [100, 300, 600, 900];
        [self.cells("a value ten times too high", &at, |v| 10. * v), self.cells("a value ten times too high and negative", &at, |v| -10. * v)].concat()
    }

    /// One in twenty rows gone.
    fn gaps(&self) -> Copies {
        let n = self.time.len();
        [100, 400, 700].map(|p| (format!("no rows from {} % to {} %", percent(p), percent(p + 50)), self.rows(|i| i < n * p / 1000 || i >= n * (p + 50) / 1000))).into()
    }

    /// Everything that leaves both ends of the file.
    fn inside(&self) -> Copies {
        [self.thinned(), self.stepped(&[200, 128, 100, 64, 50]), self.noisy(), self.cells("an empty cell", &[100, 600], |_| f64::NAN), self.cells("no number", &[350], |_| f64::INFINITY), self.gaps()].concat()
    }

    fn all_damages(&self) -> Copies {
        [self.ends((50..1000).step_by(50)), self.starts((50..=750).step_by(50)), self.inside()].concat()
    }
}

/// The limit, the number of the file, the answer and the value of every verdict.
fn answers(b: &Bench) -> Vec<(&str, Option<usize>, &Answer, &str)> {
    let number = |f: usize| -> usize { b.files[f].name[..3].parse().unwrap() };
    b.verdicts.iter().map(|v| (b.limits.all[v.limit].text.as_str(), v.file.map(number), &v.answer, v.found.as_str())).collect()
}

/// Every PASS that a damaged copy gets under the limits `ask`. The whole file fails every one of them, or this ends here.
fn wrong(whole: &Shot, ask: &str, copies: &[(String, Shot)]) -> Vec<String> {
    let texts: Vec<String> = std::iter::once(whole).chain(copies.iter().map(|c| &c.1)).map(Shot::text).collect();
    let folder = Folder::new(&texts);
    let b = bench(&folder.0, limits(ask).unwrap()).unwrap();
    let all = answers(&b);
    let first: Vec<_> = all.iter().filter(|a| a.1 == Some(0)).collect();
    assert_eq!(first.len(), ask.lines().count(), "the whole file does not have an answer to every limit: {first:?}");
    assert!(first.iter().all(|a| *a.2 == Answer::Crossed), "the whole file has to give FAIL: {first:?}");
    all.iter().filter(|a| *a.2 == Answer::Held).filter_map(|a| Some(format!("{}: the copy with {} gives PASS, {}", a.0, copies[a.1? - 1].0, a.3))).collect()
}

fn none(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "{} wrong PASS:\n{}", wrong.len(), wrong.join("\n"));
}

/// From 0 to 1 around `t` = 0. From 10 % to 90 % it takes ln 9 = 2.197 times `w`.
fn step(t: f64, w: f64) -> f64 {
    0.5 * (1. + (t / w).tanh())
}

/// 3.2 V and 10 kHz from 30.4 us on, `high` long, with edges of ln 9 x 3 us = 6.6 us.
fn clock(t: f64, high: f64) -> f64 {
    (-1i32..10).map(|k| t - 30.4e-6 - f64::from(k) * 100e-6).map(|t| 3.2 * (step(t, 3e-6) - step(t - high, 3e-6))).sum()
}

/// The supply is switched on at 0.99 ms. The output goes to 5 V from 1 ms on with a time constant of 1 ms: its rise takes
/// ln 9 = 2.197 ms, and it is at 90 % after ln 10 = 2.303 ms, at 3.303 ms. The reset lets go at 3.5 ms, 0.197 ms later.
fn power_up() -> Shot {
    shot(600, 20e-6, &[
        ("EN", &|t| 3.3 * step(t - 0.99e-3, 4e-6)),
        ("VOUT", &|t| if t < 1e-3 { 0. } else { 5. * (1. - (-(t - 1e-3) / 1e-3).exp()) }),
        ("NRST", &|t| 3.3 * step(t - 3.5e-3, 30e-6)),
    ])
}

/// 0 to 3 V at 0.2 ms, with a damping of 0.4 and 20 kHz. It goes exp(-pi 0.4 / sqrt(1 - 0.4^2)) = 25.4 % over 3 V.
/// It is switched on at 195 us, and it is at 90 % after 19.1 us. Its rise takes 11.7 us.
fn ringing() -> Shot {
    let (z, w) = (0.4f64, TAU * 20e3);
    let q = (1. - z * z).sqrt();
    shot(800, 1e-6, &[("EN", &|t| 3.3 * step(t - 195e-6, 0.5e-6)), ("VOUT", &|t| {
        let a = w * (t - 200.4e-6);
        if a < 0. { 0. } else { 3. * (1. - (-z * a).exp() * ((q * a).cos() + z / q * (q * a).sin())) }
    })])
}

/// 3.3 V that drops by 180 mV at 0.2 ms and comes back with a time constant of 150 us. It is within 1 %, 33 mV, after
/// 150 us x ln(180 / 33) = 254 us.
fn load_step() -> Shot {
    shot(1200, 1e-6, &[("3V3", &|t| if t < 200.4e-6 { 3.3 } else { 3.3 - 0.18 * (-(t - 200.4e-6) / 150e-6).exp() })])
}

/// The rail is there at 0.05 ms. The clock of 7 kHz starts at 0.1 ms and grows to 3 V from peak to peak with a time constant of
/// 1 ms. It has 80 % of its swing, both ends within 10 %, after 1 ms x ln 5 = 1.61 ms, which is 1.66 ms after the rail.
fn growing_clock(n: usize) -> Shot {
    let grown = |t: f64| 1. - (-(t - 1e-4) / 1e-3).exp();
    shot(n, 4e-6, &[("3V3", &|t| 3.3 * step(t - 50e-6, 4e-6)), ("CLK", &|t| if t < 1e-4 { 1.65 } else { 1.65 + 1.5 * grown(t) * (TAU * 7e3 * (t - 1e-4)).sin() })])
}

/// 100 us, 62 us high, 38 us low, edges of 6.6 us, and a second clock 9 us later, which is 32.4 degrees.
#[test]
fn a_damaged_clock_never_passes() {
    let s = shot(800, 1e-6, &[("CLK", &|t| clock(t, 62e-6)), ("B", &|t| clock(t - 9e-6, 62e-6))]);
    let ask = "CLK frequency <= 9.5 kHz\nCLK frequency >= 10.5 kHz\nCLK period <= 95 us\nCLK period mean <= 95 us\nCLK period >= 105 us\nCLK duty cycle <= 58 %\nCLK duty cycle mean <= 58 %\nCLK duty cycle >= 66 %\n\
        CLK positive width <= 58 us\nCLK positive width >= 66 us\nCLK negative width <= 34 us\nCLK negative width >= 42 us\nCLK rise time <= 5 us\nCLK rise time >= 9 us\nCLK fall time <= 5 us\n\
        CLK high level <= 3 V\nCLK high level >= 3.4 V\nCLK low level >= 0.2 V\nphase from CLK to B 45..60 deg\n\
        time from CLK rising through 1.6 V to B rising through 1.6 V >= 12 us\ntime from CLK rising through 1.6 V to B rising through 1.6 V <= 6 us\ntime from CLK rising through 50 % to B rising through 50 % <= 6 us";
    none(wrong(&s, ask, &s.all_damages()));
}

/// The high side is on for 40 us and the low side begins 6 us after it: too little dead time for 8 us. One bad number is one
/// more edge there, or none, and does not hide the others.
#[test]
fn a_damaged_half_bridge_never_passes() {
    let s = shot(800, 1e-6, &[("HS", &|t| clock(t, 40e-6)), ("LS", &|t| clock(t - 46e-6, 44e-6))]);
    let ask = "dead time from HS falling through 1.6 V to LS rising through 1.6 V >= 8 us\nHS frequency <= 9.5 kHz\nHS period >= 105 us\nHS duty cycle <= 36 %\nphase from HS to LS 180..200 deg";
    none(wrong(&s, ask, &[s.all_damages(), s.bad_numbers()].concat()));
}

/// Limits that are well away from the 2.197 ms, 2.303 ms and 0.197 ms of the file. A high level under 4.8 V is asked only of the
/// copies that go over 4.8 V: of a file that ends before that it is true.
#[test]
fn a_damaged_power_up_never_passes() {
    let s = power_up();
    let high: Copies = s.all_damages().into_iter().filter(|c| c.1.cols[1].1.iter().any(|v| v.is_finite() && *v > 4.8)).collect();
    let mut all = wrong(&s, "VOUT high level <= 4.8 V", &high);
    let ask = "VOUT rise time <= 2 ms\nVOUT high level >= 5.2 V\nVOUT low level >= 0.2 V\nVOUT after EN <= 2 ms\nNRST release after VOUT >= 0.4 ms\ntime from EN rising through 50 % to VOUT rising through 90 % <= 2 ms";
    all.extend(wrong(&s, ask, &s.all_damages()));
    none(all);
}

/// 25.4 % is over 20 % and under 30 %. An end inside the first turn of the ring is in the test of cut ends below. A start inside
/// the ring is left out: without its step it is another curve.
#[test]
fn a_damaged_overshoot_never_passes() {
    let s = ringing();
    let copies = [s.ends((50..=250).step_by(50).chain((350..1000).step_by(50))), s.starts((50..=200).step_by(50)), s.inside(), s.bad_numbers()].concat();
    none(wrong(&s, "VOUT overshoot <= 20 %\nVOUT overshoot >= 30 %", &copies));
}

/// 3.3 V with a sine of 50 mV and 10 kHz: 100 mV from peak to peak, 3.25 to 3.35 V, mean 3.3 V, and an RMS of
/// sqrt(3.3^2 + 0.05^2 / 2) = 3.3002 V. Every copy has at least one whole period: less of it has another peak and mean.
#[test]
fn a_damaged_ripple_never_passes() {
    let s = shot(800, 1e-6, &[("CH1", &|t| 3.3 + 0.05 * (TAU * 10e3 * t).sin())]);
    let ask = "CH1 peak to peak <= 80 mV\nCH1 max <= 3.34 V\nCH1 min >= 3.26 V\nCH1 mean >= 3.32 V\nCH1 mean <= 3.28 V\nCH1 RMS >= 3.32 V";
    none(wrong(&s, ask, &[s.ends((150..1000).step_by(50)), s.starts((50..=750).step_by(50)), s.inside()].concat()));
}

/// A dip of 180 mV, a recovery of 254 us, a start after 1.66 ms and a swing of 3 V. The cut ends are in a test below.
#[test]
fn a_damaged_load_step_or_clock_start_never_passes() {
    let (load, clk) = (load_step(), growing_clock(1200));
    let copies = |s: &Shot| [s.starts((50..=600).step_by(100)), s.inside()].concat();
    let mut all = wrong(&load, "3V3 dip <= 150 mV\n3V3 recover <= 230 us", &copies(&load));
    all.extend(wrong(&clk, "CLK startup <= 1.2 ms after 3V3\nCLK amplitude <= 2.5 V", &copies(&clk)));
    none(all);
}

/// Line ends, a byte order mark, tabs, decimal commas, units, the order of the columns and the place of zero change nothing:
/// what fails still fails, and what passes still passes.
#[test]
fn a_harmless_copy_keeps_its_answers() {
    let bridge = shot(800, 1e-6, &[("CLK", &|t| clock(t, 62e-6)), ("B", &|t| clock(t - 9e-6, 62e-6))]);
    let up = "VOUT rise time <= 2.1 ms\nVOUT high level <= 4.8 V\nVOUT after EN <= 2.2 ms\nNRST release after VOUT >= 0.3 ms";
    let up_good = "VOUT rise time 2.1..2.3 ms\nVOUT high level 4.8..5.2 V\nVOUT after EN <= 2.4 ms\nNRST release after VOUT >= 0.1 ms";
    let on = "CLK frequency >= 10.5 kHz\nCLK duty cycle <= 58 %\nCLK positive width >= 66 us\nphase from CLK to B 45..60 deg\ntime from CLK rising through 1.6 V to B rising through 1.6 V <= 6 us";
    let on_good = "CLK frequency 9.9..10.1 kHz\nCLK duty cycle 60..64 %\nCLK positive width 60..64 us\nphase from CLK to B 20..45 deg\ntime from CLK rising through 1.6 V to B rising through 1.6 V <= 12 us";
    for (s, bad, good) in [(power_up(), up, up_good), (bridge, on, on_good)] {
        let plain = s.text();
        let mut turned = s.clone();
        turned.cols.reverse();
        let mut later = s.clone();
        later.time.iter_mut().for_each(|t| *t -= 1e-3);
        let in_units = |unit: &'static str, k: f64| {
            let mut to = s.values(|v, _| 1000. * v);
            to.unit = unit;
            to.time.iter_mut().for_each(|t| *t *= k);
            to.cols.iter_mut().for_each(|c| c.0 = c.0.replace("(V)", "(mV)"));
            to.text()
        };
        let copies = [
            ("nothing changed", plain.clone()),
            ("Windows line ends", plain.replace('\n', "\r\n")),
            ("a byte order mark", format!("\u{feff}{plain}")),
            ("tabs", plain.replace(',', "\t")),
            ("decimal commas", plain.replace(',', ";").replace('.', ",")),
            ("an empty last line", format!("{plain}\n")),
            ("ms and mV", in_units("ms", 1e3)),
            ("us and mV", in_units("us", 1e6)),
            ("the columns the other way round", turned.text()),
            ("zero at 1 ms", later.text()),
        ];
        let folder = Folder::new(&copies.iter().map(|c| c.1.clone()).collect::<Vec<_>>());
        for (ask, want) in [(bad, "FAIL"), (good, "PASS")] {
            let b = bench(&folder.0, limits(ask).unwrap()).unwrap();
            let all = answers(&b);
            assert_eq!(all.len(), copies.len() * ask.lines().count(), "{all:?}");
            for a in all {
                assert_eq!(a.2.word(), want, "{}: the copy with {} gives {:?}, {}", a.0, a.1.map_or("no file", |i| copies[i].0), a.2, a.3);
            }
        }
    }
}

/// One sample that is ten times too high is no level: the curve is there for one sample of 600. Taken as one, the only edge left
/// is that sample, and it is fast. The clock is still 62 us high and the rail still dips by 180 mV.
#[test]
fn one_bad_number_is_not_a_level() {
    let (up, load) = (power_up(), load_step());
    let clk = shot(800, 1e-6, &[("CLK", &|t| clock(t, 62e-6))]);
    let mut all = wrong(&up, "VOUT rise time <= 2 ms\nVOUT high level >= 5.2 V\nVOUT low level >= 0.2 V\nVOUT after EN <= 2 ms\nNRST release after VOUT >= 0.4 ms", &up.bad_numbers());
    all.extend(wrong(&clk, "CLK positive width <= 58 us\nCLK negative width <= 34 us\nCLK rise time <= 5 us\nCLK fall time <= 5 us\nCLK high level >= 3.4 V\nCLK low level >= 0.2 V", &clk.bad_numbers()));
    all.extend(wrong(&load, "3V3 dip <= 150 mV\n3V3 recover <= 230 us", &load.bad_numbers()));
    none(all);
}

/// A straight line from 0 V at 1 ms to 5 V at 5 ms: 80 % of 4 ms is 3.2 ms. A capture that begins on that line does not have the
/// 10 % of the edge, and what is left of it is shorter.
#[test]
fn an_edge_that_the_start_of_the_file_cuts_has_no_time() {
    let s = shot(600, 20e-6, &[("VOUT", &|t| 5. * ((t - 1e-3) / 4e-3).clamp(0., 1.))]);
    none(wrong(&s, "VOUT rise time <= 2.8 ms", &s.starts((50..=750).step_by(50))));
}

/// The curve still rises, or still rings, where the file ends. The level it goes to is not known then, nor is 90 % of it. True
/// are 2.303 ms and 0.197 ms, 2.313 ms from 50 % of EN, and an overshoot of 25.4 %.
#[test]
fn a_level_that_is_not_reached_yet_is_not_counted_from() {
    let (up, ring) = (power_up(), ringing());
    let mut all = wrong(&up, "VOUT rise time <= 2.1 ms\nVOUT after EN <= 2.2 ms\nNRST release after VOUT >= 0.3 ms\ntime from EN rising through 50 % to VOUT rising through 90 % <= 2.25 ms", &up.ends((100..1000).step_by(25)));
    all.extend(wrong(&ring, "VOUT overshoot <= 20 %\nVOUT overshoot >= 30 %", &ring.ends((250..350).step_by(5))));
    none(all);
}

/// With coarse steps the end of a slow edge looks flat, and a cut there looks like its level. 40 steps of 5 V are 125 mV each,
/// 128 are 39 mV. True are 2.197 ms and 2.303 ms. A high level under 4.8 V is not asked: it is true of a file that ends there.
#[test]
fn coarse_steps_do_not_make_a_cut_edge_whole() {
    let s = power_up();
    let mut copies = vec![];
    for (steps, coarse) in s.stepped(&[128, 64, 50, 40]) {
        copies.extend(coarse.ends((100..1000).step_by(50)).into_iter().map(|(cut, c)| (format!("{steps} and {cut}"), c)));
    }
    none(wrong(&s, "VOUT rise time <= 2.1 ms\nVOUT after EN <= 2 ms", &copies));
}

/// A rail that still comes back and a clock that still grows where the file ends have not come to their level. True are 254 us,
/// 180 mV and 1.66 ms. The steps are 50 mV, as of an 8 bit scope at 1.25 V a division. In such steps 180 mV can read 150 mV, so the
/// dip has a limit of 120 mV there. The swing of a clock that is cut early is under 2.5 V in the file, so that is not asked.
#[test]
fn a_recovery_or_a_start_that_is_cut_is_not_over() {
    let (load, clk) = (load_step(), growing_clock(1200));
    let coarse = load.values(|v, _| (v / 0.05).round() * 0.05);
    let cut = |s: &Shot| s.ends((150..1000).step_by(50));
    let stepped: Copies = cut(&coarse).into_iter().map(|(cut, c)| (format!("steps of 50 mV and {cut}"), c)).collect();
    let mut all = wrong(&load, "3V3 dip <= 150 mV\n3V3 recover <= 230 us", &cut(&load));
    all.extend(wrong(&load, "3V3 dip <= 120 mV\n3V3 recover <= 230 us", &stepped));
    all.extend(wrong(&clk, "CLK startup <= 1.2 ms after 3V3", &clk.ends((300..500).step_by(10))));
    none(all);
}

/// The same three in the steps of a scope, with the end cut at every place: with 8 mV steps the last tenth of a recovery stays on
/// one step while the rail still comes back. True are 254 us and 180 mV, 2.197 ms and 2.313 ms, and 1.66 ms.
#[test]
fn a_cut_anywhere_in_coarse_steps_never_passes() {
    fn cuts(s: &Shot, what: &str, rows: std::ops::RangeInclusive<usize>, by: usize) -> Copies {
        rows.step_by(by).map(|n| (format!("{what} and {n} rows"), s.rows(|i| i < n))).collect()
    }
    let load = load_step();
    let mut copies = vec![];
    for step in [0.004f64, 0.008] {
        copies.extend(cuts(&load.values(|v, _| (v / step).round() * step), &format!("steps of {step} V"), 300..=1200, 10));
    }
    let mut all = wrong(&load, "3V3 recover <= 200 us\n3V3 dip <= 165 mV", &copies);
    let up = power_up();
    let copies: Copies = up.stepped(&[25, 33, 50]).iter().flat_map(|(what, s)| cuts(s, what, 150..=600, 10)).collect();
    all.extend(wrong(&up, "VOUT rise time <= 2 ms\nVOUT after EN <= 2.1 ms", &copies));
    // Long enough for the whole file to be settled. Only the clock is in steps.
    let clk = growing_clock(3000);
    for (step, ask) in [(0.12f64, "CLK startup <= 1.2 ms after 3V3"), (0.1, "CLK startup <= 1.5 ms after 3V3")] {
        let mut coarse = clk.clone();
        coarse.cols[1].1.iter_mut().for_each(|v| *v = (*v / step).round() * step);
        all.extend(wrong(&clk, ask, &cuts(&coarse, &format!("steps of {step} V"), 300..=1200, 25)));
    }
    none(all);
}

/// Cut in its first turn, the ring has its peak for a level: 90 % of that is higher up, so the edge reads longer than it is. True
/// are 19.1 us and 11.7 us.
#[test]
fn a_ring_that_is_cut_is_not_slower() {
    let s = ringing();
    let copies: Copies = (215..=300).map(|n| (format!("{n} rows"), s.rows(|i| i < n))).collect();
    none(wrong(&s, "VOUT after EN >= 22 us\nVOUT rise time >= 14 us", &copies));
}

/// Not checked for everything would pass all of the above. These copies are cut or changed so little that the answer is still
/// clear, and each limit is well away from the true value: 2.197 ms, 5 V, 2.303 ms, 0.197 ms, 180 mV, 254 us, 25.4 %, 11.7 us
/// and 19.1 us.
#[test]
fn a_little_damage_keeps_a_clear_pass() {
    let (up, load, ring) = (power_up(), load_step(), ringing());
    let little = |s: &Shot| [s.ends([700, 800, 900, 950]), s.thinned()[..1].to_vec(), s.stepped(&[200, 128, 100, 64, 50]), s.noisy()].concat();
    let of = [
        (&up, "VOUT rise time <= 2.6 ms\nVOUT high level 4.7..5.3 V\nVOUT after EN <= 2.7 ms\nNRST release after VOUT >= 0.05 ms", little(&up)),
        (&load, "3V3 dip <= 250 mV\n3V3 recover <= 300 us", little(&load)),
        (&ring, "VOUT overshoot <= 30 %\nVOUT rise time <= 14 us\nVOUT after EN <= 22 us", ring.ends([450, 600, 750, 900])),
    ];
    for (whole, ask, copies) in of {
        let texts: Vec<String> = std::iter::once(whole).chain(copies.iter().map(|c| &c.1)).map(Shot::text).collect();
        let folder = Folder::new(&texts);
        let b = bench(&folder.0, limits(ask).unwrap()).unwrap();
        let all = answers(&b);
        assert_eq!(all.len(), texts.len() * ask.lines().count(), "{all:?}");
        for a in all {
            let done = match a.1 { Some(i) if i > 0 => copies[i - 1].0.as_str(), _ => "nothing done to it" };
            assert_eq!(a.2, &Answer::Held, "{}: the copy with {done} gives {}", a.0, a.3);
        }
    }
}
