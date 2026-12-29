//! Damaged files in the lab commands: the eye, curve fits, the load step, corners, a capture against its simulation, and a
//! soak run. Each file is made up here from a formula, so its true answer is known. One that fails its limit is damaged in
//! many small ways, and no damaged copy may give PASS. The same data written in another way must keep its answer.
//!
//! Every test names each copy that went wrong, and what it said.

use std::f64::consts::TAU;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use voltage::against::{band, tolerance, unlike};
use voltage::bench::{bench, limits};
use voltage::fit_lab::{expect, run, verdict, Ask, Kind};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-big8-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        for (name, text) in files {
            let at = dir.join(name);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
        Folder(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// A small, fixed generator, the one of fit_lab.rs: splitmix64, and Box and Muller.
struct Noise(u64);

impl Noise {
    /// Between 0 and 1.
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn normal(&mut self) -> f64 {
        let (a, b) = (self.next().max(1e-300), self.next());
        (-2. * a.ln()).sqrt() * (TAU * b).cos()
    }
}

/// The columns of a file, in s, V and A. A cell that is NaN is written empty, and an infinite one as OL.
#[derive(Clone)]
struct Table {
    /// The name, the unit in the heading, and how many of that unit make one s, V or A.
    heads: Vec<(&'static str, &'static str, f64)>,
    cols: Vec<Vec<f64>>,
}

impl Table {
    /// `n` rows, one every `dt`: the first column is the number of the row times `dt`, and `f` gives the others.
    fn new(heads: &[(&'static str, &'static str)], n: usize, dt: f64, mut f: impl FnMut(f64) -> Vec<f64>) -> Table {
        let mut cols: Vec<Vec<f64>> = vec![vec![]; heads.len()];
        for i in 0..n {
            let t = i as f64 * dt;
            cols[0].push(t);
            for (k, v) in f(t).into_iter().enumerate() {
                cols[k + 1].push(v);
            }
        }
        Table { heads: heads.iter().map(|h| (h.0, h.1, 1.)).collect(), cols }
    }

    fn rows(&self) -> usize {
        self.cols[0].len()
    }

    fn text(&self) -> String {
        let head: Vec<String> = self.heads.iter().map(|h| format!("{} ({})", h.0, h.1)).collect();
        let mut out = head.join(",") + "\n";
        for i in 0..self.rows() {
            let row: Vec<String> = self.heads.iter().zip(&self.cols).map(|(h, c)| cell(c[i] * h.2)).collect();
            out += &row.join(",");
            out.push('\n');
        }
        out
    }

    /// Only the rows whose number `keep` wants.
    fn only(&self, keep: impl Fn(usize) -> bool) -> Table {
        let some = |c: &Vec<f64>| c.iter().enumerate().filter(|(i, _)| keep(*i)).map(|(_, v)| *v).collect::<Vec<f64>>();
        Table { heads: self.heads.clone(), cols: self.cols.iter().map(some).collect() }
    }

    /// Every column but the first changed by `f`, which is given the column's lowest value, its span and the value.
    fn changed(&self, mut f: impl FnMut(f64, f64, f64) -> f64) -> Table {
        let mut t = self.clone();
        for c in t.cols.iter_mut().skip(1) {
            let (low, high) = c.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, v| (b.0.min(*v), b.1.max(*v)));
            for v in c.iter_mut() {
                *v = f(low, high - low, *v);
            }
        }
        t
    }

    /// One cell of the first signal changed.
    fn with(&self, row: usize, v: f64) -> Table {
        let mut t = self.clone();
        t.cols[1][row] = v;
        t
    }
}

fn cell(v: f64) -> String {
    if v.is_nan() {
        String::new()
    } else if v.is_infinite() {
        "OL".to_string()
    } else {
        format!("{v:.7e}")
    }
}

/// A name for a copy, and its text.
type Copies = Vec<(String, String)>;

/// The same data written in another way. The answer has to stay as it is.
fn rewritten(t: &Table) -> Copies {
    let text = t.text();
    let mut small = t.clone();
    for h in &mut small.heads {
        *h = match h.1 {
            "s" => (h.0, "ms", 1e3),
            "V" => (h.0, "mV", 1e3),
            "A" => (h.0, "mA", 1e3),
            _ => *h,
        };
    }
    let mut turned = t.clone();
    turned.heads.reverse();
    turned.cols.reverse();
    vec![
        ("the file as it is".to_string(), text.clone()),
        ("other units, with the numbers to match".to_string(), small.text()),
        ("decimal commas".to_string(), text.replace(',', ";").replace('.', ",")),
        ("the columns in another order".to_string(), turned.text()),
        ("line ends of Windows".to_string(), text.replace('\n', "\r\n")),
        ("a byte order mark".to_string(), format!("\u{feff}{text}")),
    ]
}

const END: &str = "the end cut";
const START: &str = "the start cut";

/// Copies with something lost or wrong. The answer may be another one, and never PASS where the whole file fails.
fn damaged(t: &Table) -> Copies {
    let n = t.rows();
    let mut out: Copies = vec![];
    let mut add = |name: String, t: &Table| out.push((name, t.text()));
    for part in [3, 5, 8, 12, 16, 20, 30, 40, 50, 60, 70, 80, 90, 95] {
        add(format!("{END}, {part} % of the rows left"), &t.only(|i| i < n * part / 100));
    }
    for lost in [3, n / 20, n / 4, n / 2] {
        add(format!("{START}, {lost} rows lost"), &t.only(|i| i >= lost));
    }
    for each in [2, 10] {
        add(format!("one row kept of {each}"), &t.only(|i| i % each == 0));
    }
    // A scope is seldom set so that the curve fills its screen: 200 of its 256 steps, and 50.
    for steps in [200_f64, 50.] {
        add(format!("rounded to {steps} steps"), &t.changed(|low, span, v| low + ((v - low) / (span / steps)).round() * (span / steps)));
    }
    let mut noise = Noise(7);
    add("noise of 0.3 % of the span".to_string(), &t.changed(|_, span, v| v + 0.006 * span * (noise.next() - 0.5)));
    for k in 1..5 {
        let at = n * k / 5;
        add(format!("a gap of {} rows at row {at}", n / 20), &t.only(|i| i < at || i >= at + n / 20));
        add(format!("an empty cell in row {at}"), &t.with(at, f64::NAN));
        add(format!("OL in row {at}"), &t.with(at, f64::INFINITY));
        add(format!("a number ten times too large in row {at}"), &t.with(at, t.cols[1][at] * 10.));
    }
    let text = t.text();
    out.push(("the end cut in the middle of a number".to_string(), text[..text.len() * 9 / 10 - 1].trim_end().to_string()));
    out
}

/// The copies that `ask` answers in a way that `right` does not take, in words.
fn wrong(copies: Copies, ask: &dyn Fn(&str) -> &'static str, right: &dyn Fn(&str) -> bool) -> Vec<String> {
    copies.into_iter().map(|(name, text)| (name, ask(&text))).filter(|(_, said)| !right(said)).map(|(name, said)| format!("{name}: {said}")).collect()
}

/// The file fails its limit however it is written, and no damaged copy that `pick` takes passes it.
fn fails(what: &str, t: &Table, pick: &dyn Fn(&str) -> bool, ask: &dyn Fn(&str) -> &'static str) {
    let mut bad = wrong(rewritten(t), ask, &|said| said == "FAIL");
    bad.extend(wrong(damaged(t).into_iter().filter(|c| pick(&c.0)).collect(), ask, &|said| said != "PASS"));
    assert!(bad.is_empty(), "{what} fails, and these copies say otherwise:\n{}", bad.join("\n"));
}

/// The file passes its limit however it is written.
fn passes(what: &str, t: &Table, ask: &dyn Fn(&str) -> &'static str) {
    let bad = wrong(rewritten(t), ask, &|said| said == "PASS");
    assert!(bad.is_empty(), "{what} passes, and these copies say otherwise:\n{}", bad.join("\n"));
}

fn all(_: &str) -> bool {
    true
}

/// The exit code of a command as a word.
fn word(code: i32) -> &'static str {
    match code {
        0 => "PASS",
        3 => "FAIL",
        5 => "Not checked",
        _ => "refused",
    }
}

const BITS: &str = "010110100101101001011010010110100101101001011010010110100101";

/// 60 bits of 10 ns at 100 Mbit/s, one sample every 500 ps, with edges of 1 ns. Every fifth edge of the data comes `late`
/// seconds late, and half of the ones only reach `low`. DQS changes 6 ns after the start of each bit.
fn data(late: f64, low: f64) -> Table {
    let bits: Vec<f64> = BITS.bytes().map(|c| f64::from(c - b'0')).collect();
    let level: Vec<f64> = bits.iter().enumerate().map(|(k, b)| if k % 6 == 3 { b * low } else { *b }).collect();
    let ramp = |x: f64| (x / 1e-9 + 0.5).clamp(0., 1.);
    // Where each bit begins.
    let mut begins = vec![0.];
    let mut edges = 0;
    for k in 1..bits.len() {
        let edge = bits[k] != bits[k - 1];
        begins.push(k as f64 * 10e-9 + if edge && edges % 5 == 2 { late } else { 0. });
        edges += usize::from(edge);
    }
    Table::new(&[("Time", "s"), ("CH1", "V"), ("DQS", "V")], 1200, 500e-12, |t| {
        let (mut v, mut q) = (level[0], 0.);
        for k in 1..level.len() {
            v += (level[k] - level[k - 1]) * ramp(t - begins[k]);
            let way = if k % 2 == 1 { 1. } else { -1. };
            q += way * ramp(t - k as f64 * 10e-9 - 6e-9);
        }
        vec![v, q]
    })
}

fn eye(limit: &[&str], text: &str) -> &'static str {
    let f = Folder::new(&[("eye.csv", text)]);
    let mut args = vec![f.path("eye.csv")];
    args.extend(["--channel", "CH1", "--rate", "100"].iter().chain(limit).map(|a| a.to_string()));
    word(voltage::eye::cli(args.into_iter()))
}

/// Edges that are 1.8 ns late among others that are on time are at least 1.8 ns of jitter, and 1 ns is allowed. A cut copy
/// has late edges too, as every fifth edge is one, or it has fewer than the 20 edges that an eye needs.
#[test]
fn a_damaged_capture_with_late_edges_never_passes_its_jitter() {
    let ask = |text: &str| eye(&["--jitter", "1000"], text);
    fails("a jitter of 1.8 ns or more against 1 ns", &data(1.8e-9, 1.), &all, &ask);
    passes("no jitter against 1 ns", &data(0., 1.), &ask);
}

/// Ones of 0.6 V leave an eye of 0.6 V, where 0.8 V is asked. DQS comes 6 ns after an edge of the data, and 4.2 ns after a
/// late one, where 5.5 ns of setup are asked.
#[test]
fn a_damaged_capture_never_passes_its_eye_height_or_its_setup() {
    let height = |text: &str| eye(&["--height", "0.8"], text);
    fails("an eye of 0.6 V against 0.8 V", &data(0., 0.6), &all, &height);
    passes("an eye of 1 V against 0.8 V", &data(0., 1.), &height);
    let setup = |text: &str| eye(&["--strobe", "DQS", "--setup", "5500"], text);
    fails("a setup of 4.2 ns against 5.5 ns", &data(1.8e-9, 1.), &all, &setup);
    // 6 ns, and the setup is known to two samples, 1 ns.
    passes("a setup of 6 ns against 4.5 ns", &data(0., 1.), &|text| eye(&["--strobe", "DQS", "--setup", "4500"], text));
}

/// The fit of the second quantity against the first, held against `want`. A step is at 0.
fn fit(kind: Kind, names: [&str; 2], want: &str, text: &str) -> &'static str {
    let line = text.trim_start_matches('\u{feff}').lines().next().unwrap_or("");
    let [x, y] = names.map(|n| line.split([',', ';']).find(|h| h.starts_with(n)).unwrap_or("").to_string());
    let from = matches!(kind, Kind::Exp | Kind::Saturation).then(|| "0".to_string());
    let ask = Ask { x, y, kind, from, to: None, y_power: None, expect: Some(want.into()), derive: None, x_unit: None, y_unit: None, y_is: None };
    let Ok(d) = run(text, &ask) else { return "refused" };
    let Ok((e, at)) = expect(want, &d.numbers) else { return "refused" };
    verdict(&d, &d.numbers[at], &e).word()
}

/// 5 V through R and C from 0 on, for 6 ms: 5 V (1 - e^(-t / tau)), with 10 mV of noise, in steps of the converter.
fn charge(tau: f64, step: f64, seed: u64) -> Table {
    let mut noise = Noise(seed);
    Table::new(&[("Time", "s"), ("V", "V")], 600, 1e-5, |t| vec![((5. * (1. - (-t / tau).exp()) + 0.010 * noise.normal()) / step).round() * step])
}

const TAU_1_MS: &str = "tau=1 ms ± 5 %";

/// 1.15 ms is 15 % from 1 ms, and 5 % is allowed. The curve a e^(b x) + c has the same tau from wherever it is looked at.
#[test]
fn a_damaged_charge_never_passes_the_tau_of_an_exponential() {
    let ask = |text: &str| fit(Kind::Exp, ["Time", "V"], TAU_1_MS, text);
    fails("a tau of 1.15 ms against 1 ms ± 5 %", &charge(1.15e-3, 0.020, 3), &all, &ask);
    passes("a tau of 1 ms against 1 ms ± 5 %", &charge(1e-3, 0.020, 3), &ask);
}

/// 1.1 ms is 10 % from 1 ms, and 5 % is allowed. Half a millisecond of it is nearly a straight line, so what is left of a cut
/// file gives tau to 6 to 10 % at best: that is too loose to say that it is within 5 %.
#[test]
fn a_damaged_charge_never_passes_the_tau_of_a_saturation() {
    let ask = |text: &str| fit(Kind::Saturation, ["Time", "V"], TAU_1_MS, text);
    fails("a tau of 1.1 ms against 1 ms ± 5 %", &charge(1.1e-3, 0.020, 9), &all, &ask);
    passes("a tau of 1 ms against 1 ms ± 5 %", &charge(1e-3, 0.020, 9), &ask);
}

/// a (1 - e^(-b x)) starts at nothing, at the step. The step is said to be at 0 and the file begins some rows later, so the
/// first voltage is not 0. A scope of 10 V full scale has steps of 40 mV.
#[test]
fn a_charge_that_begins_after_its_step_never_passes_the_tau_of_a_saturation() {
    let whole = charge(1.1e-3, 0.040, 9);
    let ask = |text: &str| fit(Kind::Saturation, ["Time", "V"], TAU_1_MS, text);
    let cut: Copies = (0..=30).map(|lost| (format!("{START}, {lost} rows lost"), whole.only(|i| i >= lost).text())).collect();
    assert_eq!(ask(&cut[0].1), "FAIL", "the whole file");
    let bad = wrong(cut, &ask, &|said| said != "PASS");
    assert!(bad.is_empty(), "a tau of 1.1 ms against 1 ms ± 5 % fails, and these copies say otherwise:\n{}", bad.join("\n"));
}

/// 4 kΩ is 0.25 mA for each volt, and 0.2 mA ± 5 % is asked. 5 kΩ is 0.2 mA.
#[test]
fn a_damaged_line_never_passes_its_slope() {
    let line = |per_volt: f64| {
        let mut noise = Noise(5);
        Table::new(&[("V", "V"), ("I", "A")], 60, 0.1, |v| vec![2e-5 + per_volt * v + 4e-6 * (noise.next() - 0.5)])
    };
    let ask = |text: &str| fit(Kind::Line, ["V", "I"], "slope=0.2 mA/V ± 5 %", text);
    fails("a slope of 0.25 mA/V against 0.2 mA/V ± 5 %", &line(0.25e-3), &all, &ask);
    passes("a slope of 0.2 mA/V against 0.2 mA/V ± 5 %", &line(0.2e-3), &ask);
}

/// The load goes from 0.1 A to 0.5 A at 1 ms. 3V3 drops by `dip` at once and comes back as e^(-t / 10 ms), for 99 ms.
fn rail(dip: f64) -> Table {
    sags((3.3, dip), 10e-3, 1e-3, 1000, 1e-4)
}

/// The same for a rail of `level` volts that comes back with `tau`, with the step at `start`: `n` rows, one every `dt`.
fn sags((level, dip): (f64, f64), tau: f64, start: f64, n: usize, dt: f64) -> Table {
    Table::new(&[("Time", "s"), ("3V3", "V"), ("I(3V3)", "A")], n, dt, |t| {
        let since = t - start;
        if since < -1e-9 { vec![level, 0.1] } else { vec![((level - dip * (-since / tau).exp()) * 1e5).round() / 1e5, 0.5] }
    })
}

fn load(limit: &str, text: &str) -> &'static str {
    load_within("0.1 %", limit, text)
}

fn load_within(accuracy: &str, limit: &str, text: &str) -> &'static str {
    let f = Folder::new(&[("step.csv", text)]);
    let Ok(b) = bench(&f.0, limits(&format!("accuracy {accuracy}\n{limit}\n")).unwrap()) else { return "refused" };
    b.verdicts.first().map_or("refused", |v| v.answer.word())
}

const DIP: &str = "3V3 dip <= 100 mV";
const RECOVER: &str = "3V3 recover <= 10 ms";

/// A dip of 130 mV against 100 mV. It is within 1 % of 3.3 V, 33 mV, after 10 ms · ln(130 / 33) = 13.7 ms, against 10 ms.
/// With 60 mV it is 10 ms · ln(60 / 33) = 6.0 ms. A copy with its end cut is in the next test.
#[test]
fn a_damaged_load_step_never_passes_its_dip_or_its_recovery() {
    let pick = |name: &str| !name.starts_with(END);
    fails("a dip of 130 mV against 100 mV", &rail(0.13), &pick, &|text| load(DIP, text));
    passes("a dip of 60 mV against 100 mV", &rail(0.06), &|text| load(DIP, text));
    fails("a recovery of 13.7 ms against 10 ms", &rail(0.13), &pick, &|text| load(RECOVER, text));
    passes("a recovery of 6.0 ms against 10 ms", &rail(0.06), &|text| load(RECOVER, text));
}

/// The dip and the recovery are counted from the level at which the rail settles. A capture that ends while the rail still
/// climbs does not have that level: 8 ms after the step 58 mV are still missing.
#[test]
fn a_load_step_cut_while_the_rail_still_climbs_never_passes() {
    let pick = |name: &str| name.starts_with(END);
    fails("a dip of 130 mV against 100 mV", &rail(0.13), &pick, &|text| load(DIP, text));
    fails("a recovery of 13.7 ms against 10 ms", &rail(0.13), &pick, &|text| load(RECOVER, text));
    // A row every 10 us, and the end 0.2 to 1 ms after the step: 3V3 moves by less than 0.1 % in the last quarter, and is
    // still more than 117 mV under the 3.3 V to which it goes.
    for rows in [121, 151, 181, 191, 201] {
        let text = sags((3.3, 0.13), 10e-3, 1e-3, rows, 1e-5).text();
        assert_eq!(load(DIP, &text), "Not checked", "{rows} rows");
        assert_eq!(load(RECOVER, &text), "Not checked", "{rows} rows");
    }
}

/// The end 6, 7 and 5 time constants after the step: the rail is back where it stood, to 2 mV, and slows down. 200 mV are
/// within 33 mV after 100 us · ln(200 / 33) = 180 us.
#[test]
fn a_load_step_that_is_back_where_it_stood_is_judged() {
    let text = sags((3.3, 0.2), 100e-6, 100e-6, 701, 1e-6).text();
    for (limit, want) in [("dip <= 250 mV", "PASS"), ("dip <= 150 mV", "FAIL"), ("recover <= 300 us", "PASS"), ("recover <= 100 us", "FAIL")] {
        assert_eq!(load(&format!("3V3 {limit}"), &text), want, "{limit}");
    }
    assert_eq!(load("3V3 dip <= 120 mV", &sags((1., 0.1), 100e-6, 100e-6, 801, 1e-6).text()), "PASS");
    assert_eq!(load("3V3 dip <= 250 mV", &sags((3.3, 0.2), 100e-6, 100e-6, 601, 1e-6).text()), "PASS");
}

/// A dip of 101 mV against 100 mV, cut 4 time constants after the step: 3V3 is still 2 mV low, so 98.7 mV are read. What it
/// is from where it stood belongs to the doubt.
#[test]
fn what_a_load_step_still_has_to_climb_is_in_its_doubt() {
    let text = sags((3.3, 0.101), 100e-6, 100e-6, 501, 1e-6).text();
    assert_eq!(load_within("0.001 %", DIP, &text), "Not checked");
    assert_eq!(load_within("0.001 %", "3V3 dip <= 110 mV", &text), "PASS");
}

/// A clock of 500 Hz cold and 560 Hz hot, where 475 to 525 Hz are allowed: 12 % too fast. The hot capture is damaged.
#[test]
fn a_damaged_corner_never_passes_the_margins() {
    let clock = |hertz: f64| Table::new(&[("Time", "s"), ("CLK", "V")], 400, 50e-6, |t| vec![1.5 + (TAU * hertz * t + 0.3).sin()]);
    let cold = clock(500.).text();
    let ask = |hot: &str| {
        let f = Folder::new(&[("cold/run.csv", cold.as_str()), ("hot/run.csv", hot), ("limits.txt", "CLK frequency 475..525 Hz\n")]);
        let args = [format!("cold={}", f.path("cold")), format!("hot={}", f.path("hot")), "--limits".to_string(), f.path("limits.txt")];
        word(voltage::corners::cli(args.into_iter()))
    };
    fails("560 Hz hot against 475 to 525 Hz", &clock(560.), &all, &ask);
    passes("505 Hz hot against 475 to 525 Hz", &clock(505.), &ask);
}

/// The answer of `voltage against --band` with a curve in V, put together from its public parts as the command does it.
fn against(sim: (&[f64], &[f64]), tol: &str, text: &str) -> &'static str {
    let Ok((cap, _)) = voltage::scope::read_table_text(text) else { return "refused" };
    let Some(ch) = cap.channels.iter().find(|c| c.name == "CH1") else { return "refused" };
    if unlike(&cap, (ch.name.as_str(), ch.unit.as_deref()), ("V(out)", "V")).is_some() {
        return "Not checked";
    }
    let code = band((&cap.time, &ch.samples), sim, 0., tolerance(tol).unwrap()).exit();
    let cut = !cap.whole || !quarter_report::ends_its_line(text);
    word(if cut && code == 0 { 5 } else { code })
}

/// A charge of 5 V simulated with 1 ms and captured with 1.3 ms: they are 0.48 V apart at 1.1 ms, and 0.1 V is allowed. A cut
/// copy leaves a part of the simulation without a capture.
#[test]
fn a_damaged_capture_never_passes_the_band_of_its_simulation() {
    let rc = |tau: f64, t: f64| 5. * (1. - (-t / tau).exp());
    let x: Vec<f64> = (0..=450).map(|i| f64::from(i) * 1e-5).collect();
    let y: Vec<f64> = x.iter().map(|t| rc(1e-3, *t)).collect();
    let captured = |tau: f64| Table::new(&[("Time", "s"), ("CH1", "V")], 500, 1e-5, |t| vec![rc(tau, t)]);
    let ask = |text: &str| against((&x, &y), "0.1 V", text);
    fails("a tau of 1.3 ms against a simulated 1 ms", &captured(1.3e-3), &all, &ask);
    passes("a tau of 1 ms against a simulated 1 ms", &captured(1e-3), &ask);
}

/// A sine of 2 V where 1 V is simulated, 20 samples in a period. With one row kept of ten there are two in a period, each at
/// a zero crossing: the simulation goes 1 V up and back between them, and nobody saw what the capture did there.
#[test]
fn a_capture_with_two_samples_in_a_period_never_passes_the_band_of_its_simulation() {
    let x: Vec<f64> = (0..=1990).map(|i| f64::from(i) * 1e-5).collect();
    let y: Vec<f64> = x.iter().map(|t| (TAU * 1e3 * t).sin()).collect();
    let sine = |volts: f64| Table::new(&[("Time", "s"), ("CH1", "V")], 401, 5e-5, |t| vec![volts * (TAU * 1e3 * t).sin()]);
    let ask = |text: &str| against((&x, &y), "0.1 V", text);
    fails("a sine of 2 V against a simulated 1 V", &sine(2.), &all, &ask);
    passes("a sine of 1 V against a simulated 1 V", &sine(1.), &ask);
}

/// A supply on this computer that answers one connection: to each `MEAS:VOLT?` the next of `readings`, and nothing after them.
fn supply(readings: Vec<String>) -> (String, std::thread::JoinHandle<()>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap().to_string();
    let served = std::thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        let mut back = s.try_clone().unwrap();
        let mut left = readings.into_iter();
        for line in BufReader::new(s).lines() {
            let Ok(line) = line else { return };
            let answer = match line.as_str() {
                "*IDN?" => "Stand-in,PSU,1,1.0".to_string(),
                "SYST:ERR?" => "+0,\"No error\"".to_string(),
                "MEAS:VOLT?" => match left.next() {
                    Some(v) => v,
                    None => return,
                },
                _ => continue,
            };
            if back.write_all(format!("{answer}\n").as_bytes()).is_err() {
                return;
            }
        }
    });
    (at, served)
}

/// A run of four cycles with 3.2 to 3.4 V asked, in which the supply gives these readings. `write` gives the list of steps
/// its last form.
fn soak(readings: &[&str], write: &dyn Fn(&str) -> String) -> &'static str {
    let (at, served) = supply(readings.iter().map(|r| r.to_string()).collect());
    let steps = write(&format!("Step,At,Send,When,Least,Most,Unit\nRail,{at},MEAS:VOLT?,cycle,3.2,3.4,V\nOff,{at},OUTP OFF,end,,,\n"));
    let f = Folder::new(&[("steps.csv", steps.as_str())]);
    let args = [f.path("steps.csv"), "--cycles".into(), "4".into(), "--timeout".into(), "2".into(), "--log".into(), f.path("log.csv")];
    let code = voltage::soak::run(args.to_vec()).unwrap_or(2);
    // A list that was refused opened no connection, and the supply still waits for one.
    TcpStream::connect(&at).ok();
    served.join().unwrap();
    word(code)
}

/// 2.9 V in the third of four cycles is under 3.2 V. A copy of the steps that lost a whole row or a limit is left out: it asks
/// for less, and PASS is then true of what it asks.
#[test]
fn a_damaged_soak_run_never_passes() {
    const GOOD: &str = "3.301E+00";
    let mut bad: Vec<String> = vec![];
    // The third reading cannot be read as a voltage, or the run has no fourth one.
    for third in ["", "OL", "3,301E+00", "3.301E", "3.301 V", "9.90000000E+37", "-9.9E37", "NAN", "3.301,3.302", "3.301E+00\n3.302E+00"] {
        let said = soak(&[GOOD, GOOD, third, GOOD], &str::to_string);
        if said == "PASS" {
            bad.push(format!("a third reading of {third:?}: {said}"));
        }
    }
    for n in 0..4 {
        let said = soak(&[GOOD; 4][..n], &str::to_string);
        if said == "PASS" {
            bad.push(format!("the supply gone after {n} of 4 readings: {said}"));
        }
    }
    // The list of steps written in another way, and cut in its last row.
    let ways: [(&str, &dyn Fn(&str) -> String); 4] = [
        ("the steps as they are", &str::to_string),
        ("line ends of Windows", &|s| s.replace('\n', "\r\n")),
        ("a byte order mark", &|s| format!("\u{feff}{s}")),
        ("the columns in another order", &|s| s.lines().map(|l| l.split(',').rev().collect::<Vec<_>>().join(",") + "\n").collect()),
    ];
    for (name, write) in ways {
        for (third, want) in [("2.900E+00", "FAIL"), (GOOD, "PASS")] {
            let said = soak(&[GOOD, GOOD, third, GOOD], write);
            if said != want {
                bad.push(format!("{name}, with a third reading of {third}: {said} and not {want}"));
            }
        }
    }
    let said = soak(&[GOOD; 4], &|s| s[..s.len() - 4].to_string());
    if said == "PASS" {
        bad.push(format!("the steps cut in their last row: {said}"));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
