//! Damaged files of board checks: scans against a limit line, RF masks, the power budget, the copper of a board and declared
//! substances. Each file is made here by a formula, so its true answer is known, and it fails its limit clearly. Then it is damaged in
//! many small ways. A damaged copy may say FAIL, Not checked, or be refused. It never passes. The same data written in
//! another way keeps its answer.
//!
//! Left out, because a PASS is truly right there: a table or a list that lost whole rows which nothing else in the files
//! asks for (it does not say how long it is), and the mean of a cut capture of 16 samples or more (it is the mean of that file).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-big8-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        let f = Folder(dir);
        files.iter().for_each(|(n, t)| f.put(n, t));
        f
    }

    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    /// The words of a command, where a name of a file in this folder becomes its path.
    fn args(&self, words: &[&str]) -> Vec<String> {
        words.iter().map(|w| if self.0.join(w).is_file() { self.0.join(w).display().to_string() } else { w.to_string() }).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// What was done to a file, and the file after it.
type Made = (String, String);

/// No copy ends with 0, all passed. 3 is a FAIL, 5 not checked and 2 refused.
fn never_passes(what: &str, copies: &[Made], ask: impl Fn(&str) -> i32) {
    let bad: Vec<String> = copies.iter().map(|(how, text)| (how, ask(text))).filter(|(_, code)| ![2, 3, 5].contains(code)).map(|(how, code)| format!("{how}: exit {code}")).collect();
    assert!(!copies.is_empty() && bad.is_empty(), "{what}: {} of {} damaged copies of a file that fails gave PASS:\n{}", bad.len(), copies.len(), bad.join("\n"));
}

fn always(what: &str, copies: &[Made], want: i32, ask: impl Fn(&str) -> i32) {
    let bad: Vec<String> = copies.iter().map(|(how, text)| (how, ask(text))).filter(|(_, code)| *code != want).map(|(how, code)| format!("{how}: exit {code}")).collect();
    assert!(!copies.is_empty() && bad.is_empty(), "{what}: the same data written in another way has to give exit {want}:\n{}", bad.join("\n"));
}

fn number(v: f64) -> String {
    format!("{v:.7}").trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A table: its heading, what stands between two cells, and its rows.
#[derive(Clone)]
struct Sheet {
    head: String,
    sep: &'static str,
    rows: Vec<Vec<String>>,
}

impl Sheet {
    fn new(head: &str, sep: &'static str, rows: impl Iterator<Item = Vec<f64>>) -> Sheet {
        Sheet { head: head.into(), sep, rows: rows.map(|r| r.into_iter().map(number).collect()).collect() }
    }

    fn with(&self, rows: Vec<Vec<String>>) -> String {
        rows.iter().fold(self.head.clone() + "\n", |a, r| a + &r.join(self.sep) + "\n")
    }

    fn text(&self) -> String {
        self.with(self.rows.clone())
    }

    /// Every number of one column in another unit, under another heading.
    fn unit(&self, column: usize, from: &str, to: &str, f: impl Fn(f64) -> f64) -> Sheet {
        let mut out = Sheet { head: self.head.replace(from, to), ..self.clone() };
        out.rows.iter_mut().for_each(|r| r[column] = number(f(r[column].parse().unwrap())));
        out
    }

    /// Every number behind the first column, by its column.
    fn values(&self, f: &mut dyn FnMut(usize, f64) -> f64) -> String {
        let mut rows = self.rows.clone();
        for r in &mut rows {
            for (i, c) in r.iter_mut().enumerate().skip(1) {
                if let Ok(v) = c.parse::<f64>() {
                    *c = number(f(i, v));
                }
            }
        }
        self.with(rows)
    }

    /// The least and the most of each column.
    fn spans(&self) -> Vec<(f64, f64)> {
        (0..self.rows[0].len()).map(|i| self.rows.iter().filter_map(|r| r[i].parse::<f64>().ok()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)))).collect()
    }

    fn coarse(&self, steps: f64) -> Made {
        let spans = self.spans();
        let text = self.values(&mut |i, v| {
            let (low, high) = spans[i];
            let one = (high - low) / steps;
            if one > 0. { low + ((v - low) / one).round() * one } else { v }
        });
        (format!("values in {steps} steps"), text)
    }

    /// Up to 1 % of the span of a column, from a fixed sequence.
    fn noise(&self) -> Made {
        let spans = self.spans();
        let mut x: u32 = 1;
        let text = self.values(&mut |i, v| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let (low, high) = spans[i];
            v + 0.01 * (high - low) * (f64::from(x >> 8) / f64::from(1u32 << 23) - 1.)
        });
        ("noise".into(), text)
    }

    fn cut(&self) -> Vec<Made> {
        let (text, n) = (self.text(), self.rows.len());
        let mut out = vec![];
        for at in (1..=8).chain((1..=15).map(|k| text.len() * k / 16)) {
            out.push((format!("the end cut at byte {at} of {}", text.len()), text[..at].to_string()));
            out.push((format!("the start cut at byte {at}"), text[at..].to_string()));
        }
        for at in (1..=10).map(|k| n * k / 11) {
            out.push((format!("only the first {at} of {n} rows"), self.with(self.rows[..at].to_vec())));
            out.push((format!("the first {at} rows gone"), self.with(self.rows[at..].to_vec())));
        }
        out
    }

    fn gap(&self) -> Vec<Made> {
        let n = self.rows.len();
        [n / 10, n / 4].map(|w| (n / 2 - w, n / 2 + w)).map(|(a, b)| (format!("rows {a} to {b} gone"), self.with([&self.rows[..a], &self.rows[b + 1..]].concat()))).into()
    }

    fn thin(&self) -> Vec<Made> {
        [(2, 0), (2, 1), (10, 0), (10, 5)].map(|(every, from)| (format!("one row in {every} kept, from row {from}"), self.with(self.rows.iter().skip(from).step_by(every).cloned().collect()))).into()
    }

    /// One cell or one row that went wrong.
    fn cells(&self) -> Vec<Made> {
        let n = self.rows.len();
        let mut out = vec![];
        for row in [0, n / 3, n / 2, n - 1] {
            let mut change = |how: String, f: &dyn Fn(&mut Vec<Vec<String>>)| {
                let mut rows = self.rows.clone();
                f(&mut rows);
                out.push((format!("row {row}, {how}"), self.with(rows)));
            };
            for column in 0..self.rows[row].len() {
                for bad in ["", "?", "1.2.3", "--", "NaN", "1e999"] {
                    change(format!("cell {column} is \"{bad}\""), &|r| r[row][column] = bad.into());
                }
            }
            change("its last cell gone".into(), &|r| _ = r[row].pop());
            change("one cell more".into(), &|r| r[row].push("1".into()));
            change("there twice".into(), &|r| r.insert(row, r[row].clone()));
        }
        out.push(("two rows changed over".into(), {
            let mut rows = self.rows.clone();
            rows.swap(n / 2, n / 2 + 1);
            self.with(rows)
        }));
        out
    }

    /// Decimal commas where the cells are not divided by a semicolon.
    fn torn(&self) -> Made {
        ("decimal commas".into(), self.with(self.rows.iter().map(|r| r.iter().map(|c| if c.parse::<f64>().is_ok() { c.replace('.', ",") } else { c.clone() }).collect()).collect()))
    }

    /// Every damage of a table whose rows are a curve.
    fn damaged(&self) -> Vec<Made> {
        let mut out = [self.cut(), self.gap(), self.thin(), self.cells()].concat();
        out.extend([self.coarse(256.), self.coarse(64.), self.coarse(16.), self.noise(), self.torn()]);
        out
    }

    /// The same table as other programs write it.
    fn again(&self) -> Vec<Made> {
        let text = self.text();
        let comma = |c: &String| if c.parse::<f64>().is_ok() { c.replace('.', ",") } else { c.clone() };
        let semicolons = Sheet { head: self.head.replace(',', ";"), sep: ";", rows: self.rows.iter().map(|r| r.iter().map(comma).collect()).collect() };
        vec![
            ("as it is".into(), text.clone()),
            ("\\r\\n at the line ends".into(), text.replace('\n', "\r\n")),
            ("a byte order mark".into(), format!("\u{feff}{text}")),
            ("a byte order mark and \\r\\n".into(), format!("\u{feff}{}", text.replace('\n', "\r\n"))),
            ("an empty line at the end".into(), format!("{text}\n")),
            ("semicolons and decimal commas".into(), semicolons.text()),
        ]
    }

    fn turned(&self) -> Made {
        let turn = |c: &mut Vec<String>| c.reverse();
        let mut out = self.clone();
        let mut head: Vec<String> = self.head.split(',').map(String::from).collect();
        turn(&mut head);
        out.rows.iter_mut().for_each(turn);
        out.head = head.join(",");
        ("the columns in another order".into(), out.text())
    }
}

/// A limit of 43.5 dBuV/m from 100 MHz to `to`, for a receiver of 120 kHz.
fn emc(f: &Folder, factors: bool, unsure: &str) -> i32 {
    let mut words = vec!["scan.csv", "--kind", "radiated", "--limit", "own.csv", "--detector", "quasi-peak", "--rbw", "120", "--unsure", unsure, "--distance", "3", "--clock", "48"];
    if factors {
        words.extend(["--factors", "factors.csv"]);
    }
    voltage::emc::run(f.args(&words)).unwrap_or(2)
}

/// 20 dBuV and a broad hump of `high` dB at 105 MHz, one point every 50 kHz.
fn hump(high: f64) -> Sheet {
    Sheet::new("MHz,dBuV", ",", (0..=200).map(|k| 100. + 0.05 * f64::from(k)).map(|f| vec![f, 20. + high * (-(f - 105.).powi(2)).exp()]))
}

/// The factors add 14 dB. A hump of 15 dB is 20 + 15 + 14 = 49 dBuV/m, 5.5 dB over the limit, and one of 3 dB is 6.5 dB under it.
#[test]
fn a_damaged_scan_over_its_limit_never_passes() {
    let f = Folder::new(&[("own.csv", "From MHz,To MHz,Quasi-peak,Average\n100,110,43.5,\n"), ("factors.csv", "MHz,Factor dB,Cable dB,Gain dB\n30,12,2,0\n1000,12,2,0\n"), ("scan.csv", "x")]);
    let ask = |text: &str| {
        f.put("scan.csv", text);
        emc(&f, true, "3")
    };
    for (high, want) in [(15., 3), (3., 0)] {
        let s = hump(high);
        let mut same = s.again();
        same.extend([s.turned(), s.coarse(256.), s.noise()]);
        same.push(("in kHz".into(), s.unit(0, "MHz", "kHz", |v| v * 1e3).text()));
        same.push(("in GHz".into(), s.unit(0, "MHz", "GHz", |v| v / 1e3).text()));
        // 0 dBm in 50 ohm is 106.99 dBuV.
        same.push(("in dBm".into(), s.unit(1, "dBuV", "dBm", |v| v - 106.9897).text()));
        always(&format!("a hump of {high} dB"), &same, want, ask);
    }
    never_passes("the scan", &hump(15.).damaged(), ask);
}

/// A carrier through a filter that is 6 dB down at half of its bandwidth of 120 kHz reads 6.02 (2 d / 120 kHz)² dB less at a distance d.
/// Its peak is 3 dB over the limit. In steps of 60 kHz one point is on it: FAIL. With every second row gone the nearest points
/// are 60 kHz away and read 3.02 dB under the limit. The scan did not see the carrier, so it cannot pass. A carrier of 36 dBuV/m reads
/// 7.5 dB under it on its peak, or 13.5 dB between two points: with 6.02 dB more it is still under, so it passes in both steps.
#[test]
fn a_scan_in_steps_of_its_whole_bandwidth_does_not_pass_over_a_carrier() {
    let f = Folder::new(&[("own.csv", "From MHz,To MHz,Quasi-peak,Average\n100,106,43.5,\n"), ("scan.csv", "x")]);
    let ask = |text: &str| {
        f.put("scan.csv", text);
        emc(&f, false, "2")
    };
    let s = Sheet::new("MHz,dBuV/m", ",", (0..=100).map(|k| 100. + 0.06 * f64::from(k)).map(|f| vec![f, (46.5 - 6.02 * (2. * (f - 103.06) / 0.12).powi(2)).max(20.)]));
    always("a carrier 3 dB over the limit", &[("as it is".into(), s.text())], 3, ask);
    never_passes("the carrier", &s.thin(), ask);
    let low = Sheet::new("MHz,dBuV/m", ",", (0..=100).map(|k| 100. + 0.06 * f64::from(k)).map(|f| vec![f, (36. - 6.02 * (2. * (f - 103.06) / 0.12).powi(2)).max(20.)]));
    let mut same = low.thin();
    same.truncate(2);
    same.push(("as it is".into(), low.text()));
    always("a carrier 7.5 dB under the limit", &same, 0, ask);
}

/// The same filter, and a carrier on an end of a band, where a point is on one side only. Points at 959.90 and 960.02 MHz: 48 dBuV/m at
/// 960 is 2 dB over the lower limit there and reads 48 - 6.02 (0.20 / 0.12)² = 31.3 in the lower band. 46 dBuV/m at the first or the
/// last frequency of a band is 6 dB over and reads 46 - 24.1 = 21.9 at 0.12 MHz from it. Without a carrier the scan passes.
#[test]
fn a_carrier_on_the_end_of_a_band_does_not_pass() {
    let scan = |from: f64, step: f64, n: u32, at: f64, top: f64| Sheet::new("MHz,dBuV/m", ",", (0..=n).map(|k| from + step * f64::from(k)).map(|f| vec![f, (top - 6.02 * (2. * (f - at) / 0.12).powi(2)).max(20.)])).text();
    let ask = |bands: &str, scan: &str| emc(&Folder::new(&[("own.csv", &format!("From MHz,To MHz,Quasi-peak,Average\n{bands}\n")), ("scan.csv", scan)]), false, "3");
    let two = "950,960,46,\n960,970,54,";
    assert_eq!(ask(two, &scan(950.06, 0.12, 166, 960., 48.)), 5, "between two bands");
    assert_eq!(ask("30,36,40,", &scan(30.12, 0.06, 98, 30., 46.)), 5, "at the start");
    assert_eq!(ask("30,36,40,", &scan(30., 0.06, 98, 36., 46.)), 5, "at the end");
    assert_eq!(ask(two, &scan(950.06, 0.12, 166, 960., 20.)), 0, "no carrier");
}

/// An antenna factor of 8 dB with a resonance of 14 dB more at 105 MHz, a cable of 2 dB. 25 dBuV reads as 49 dBuV/m there, 5.5 dB
/// over the limit.
fn resonance() -> Sheet {
    Sheet::new("MHz,Factor dB,Cable dB,Gain dB", ",", (95..=115).map(f64::from).map(|f| vec![f, 8. + 14. * (-((f - 105.) / 1.5).powi(2)).exp(), 2., 0.]))
}

fn with_factors(text: &str) -> i32 {
    let scan = Sheet::new("MHz,dBuV", ",", (0..=200).map(|k| vec![100. + 0.05 * f64::from(k), 25.])).text();
    let f = Folder::new(&[("own.csv", "From MHz,To MHz,Quasi-peak,Average\n100,110,43.5,\n"), ("scan.csv", &scan), ("factors.csv", text)]);
    emc(&f, true, "3")
}

/// Left out: every second or tenth row. A table of factors that is coarse all over looks like one that was measured so.
#[test]
fn a_damaged_table_of_antenna_factors_never_passes_the_scan() {
    let s = resonance();
    let text = s.text();
    let same: Vec<Made> = vec![("as it is".into(), text.clone()), ("\\r\\n at the line ends".into(), text.replace('\n', "\r\n")), ("a byte order mark".into(), format!("\u{feff}{text}")), s.turned()];
    always("the factors", &same, 3, with_factors);
    let mut copies = [s.cut(), s.cells()].concat();
    copies.extend([s.coarse(256.), s.coarse(16.), s.noise(), s.torn()]);
    never_passes("the factors", &copies, with_factors);
}

/// One row comes every MHz, and those around the resonance are gone. The line over the hole is 8.5 dB under the limit, and nobody
/// measured it. The same goes for 60 even parts of a decade scale without the rows from 80 to 130 MHz. A table that is coarse because a
/// person made it so has no gap: two rows, steps that grow from 10 to 50 to 100 MHz, or 10, 20 ... 100, 200, 300 MHz. 8 + 2 dB on
/// 25 dBuV is 8.5 dB under the limit.
#[test]
fn a_gap_in_the_table_of_antenna_factors_does_not_pass_the_scan() {
    let s = resonance();
    let around: Vec<Vec<String>> = s.rows.iter().filter(|r| !(102. ..=108.).contains(&r[0].parse::<f64>().unwrap())).cloned().collect();
    let mut copies = s.gap();
    copies.push(("the rows from 102 to 108 MHz gone".into(), s.with(around)));
    let flat = |all: &[f64]| Sheet::new("MHz,Factor dB,Cable dB,Gain dB", ",", all.iter().map(|f| vec![*f, 8., 2., 0.])).text();
    let parts: Vec<f64> = (0..=60).map(|k| 30. * (1000_f64 / 30.).powf(f64::from(k) / 60.)).collect();
    let lost: Vec<f64> = parts.iter().copied().filter(|f| !(80. ..=130.).contains(f)).collect();
    copies.push(("even parts of a decade, 80 to 130 MHz gone".into(), flat(&lost)));
    never_passes("the factors", &copies, with_factors);
    let steps: Vec<f64> = (30..200).step_by(10).chain((200..400).step_by(50)).chain((400..=1000).step_by(100)).map(f64::from).collect();
    let decade: Vec<f64> = [15, 20, 30, 40, 50, 60, 70, 80, 90, 100, 200, 300, 400, 500, 600, 700, 800, 900, 1000, 2000, 3000].map(|f| f64::from(f) / 10.).into();
    always("a coarse table of factors", &[("two rows".into(), flat(&[30., 1000.])), ("steps that grow".into(), flat(&steps)), ("even parts of a decade".into(), flat(&parts)), ("one row for each digit".into(), flat(&decade))], 0, with_factors);
}

fn rf(name: &str, text: &str, mask: &str) -> i32 {
    let Ok(r) = voltage::rf::run((name, text.as_bytes()), None, Some(("mask.txt", mask.as_bytes())), None) else { return 2 };
    voltage::rf::out::report(&r, "").exit_code()
}

/// A low pass of one pole with its corner at `corner` GHz, from 0.02 to 2 GHz: S21 = 1 / (1 + j f / corner), and S11 = S22 = 0.1.
fn low_pass(corner: f64, unit: (&str, f64), form: &str) -> Sheet {
    let pair = |m: f64, deg: f64| match form {
        "DB" => [20. * m.log10(), deg],
        "RI" => [m * deg.to_radians().cos(), m * deg.to_radians().sin()],
        _ => [m, deg],
    };
    Sheet::new(&format!("# {} S {form} R 50", unit.0), " ", (1..=100).map(|k| {
        let f = 0.02 * f64::from(k);
        let through = pair(1. / (1. + (f / corner).powi(2)).sqrt(), -(f / corner).atan().to_degrees());
        [&[f * unit.1][..], &pair(0.1, 0.), &through, &through, &pair(0.1, 0.)].concat()
    }))
}

/// At 1 GHz the low pass is 10 log(1 + (1 / corner)²) dB down: 4.09 dB with a corner at 0.8 GHz, 0.97 dB with one at 2 GHz. The noise is
/// K / f² from 1 kHz to 1 MHz with K = 0.1 Hz: its sum is K (1/1 kHz - 1/1 MHz) = -40.0 dBc and the jitter at 100 MHz
/// √(2 · 9.99e-5) / (2π · 100 MHz) = 22.5 ps. 20 dB less is -60 dBc and 2.25 ps.
#[test]
fn a_damaged_file_outside_its_rf_mask_never_passes() {
    let band = |text: &str| rf("a.s2p", text, "pass band S21 >= -3.5 dB 0.1..1 GHz\n");
    for (corner, want) in [(0.8, 3), (2., 0)] {
        let s = low_pass(corner, ("GHz", 1.), "DB");
        let text = s.text();
        let mut same: Vec<Made> = vec![("as it is".into(), text.clone()), ("\\r\\n at the line ends".into(), text.replace('\n', "\r\n")), ("\\r at the line ends".into(), text.replace('\n', "\r")), ("a byte order mark".into(), format!("\u{feff}{text}")), s.coarse(256.), s.noise()];
        same.push(("without its unit and form, which are GHz and MA".into(), low_pass(corner, ("GHz", 1.), "MA").text().replace("# GHz S MA R 50", "#")));
        for (unit, form) in [(("GHz", 1.), "MA"), (("GHz", 1.), "RI"), (("MHz", 1e3), "DB"), (("Hz", 1e9), "RI")] {
            same.push((format!("in {} and {form}", unit.0), low_pass(corner, unit, form).text()));
        }
        always(&format!("a low pass of {corner} GHz"), &same, want, band);
    }
    // Left out: the columns in another order. A Touchstone file has no heading that could name them.
    never_passes("the low pass in DB", &low_pass(0.8, ("GHz", 1.), "DB").damaged(), band);
    for form in ["MA", "RI"] {
        let s = low_pass(0.8, ("GHz", 1.), form);
        never_passes(&format!("the low pass in {form}"), &[s.cut(), s.gap(), s.thin()].concat(), band);
    }

    let noise = |top: f64| Sheet::new("Offset (Hz),Phase noise (dBc/Hz)", ",", (0..=60).map(|k| vec![1e3 * 10f64.powf(f64::from(k) / 20.), top - f64::from(k)]));
    for mask in ["integrated <= -45 dBc 1..1000 kHz\n", "carrier 100 MHz\njitter <= 10 ps 1..1000 kHz\n"] {
        let ask = |text: &str| rf("a.csv", text, mask);
        // Left out: the columns in another order, which are refused with a sentence.
        for (top, want) in [(-70., 3), (-90., 0)] {
            let s = noise(top);
            let mut same = s.again();
            same.extend([s.coarse(256.), s.noise(), ("in kHz".into(), s.unit(0, "(Hz)", "(kHz)", |v| v / 1e3).text())]);
            always(&format!("{} on {top} dBc/Hz at 1 kHz", mask.trim()), &same, want, ask);
        }
        never_passes(mask.trim(), &noise(-70.).damaged(), ask);
    }
}

const RAILS: &str = "rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0  efficiency 90 %\nsupply 5V0  5.0 V  max 1.5 A\n";

fn budget(f: &Folder, text: &str) -> i32 {
    f.put("a.csv", text);
    voltage::bench::bench(&f.0, voltage::bench::limits("").unwrap()).map_or(2, |b| b.exit())
}

/// 3.3 V and a current of `amps` with a ripple of 0.1 A, 20 samples a period, one every 0.1 ms.
fn rail(amps: f64) -> Sheet {
    Sheet::new("Time (s),3V3 (V),I(3V3) (A)", ",", (0..100).map(|k| {
        let wave = (std::f64::consts::TAU * f64::from(k) / 20.).sin();
        vec![1e-4 * f64::from(k), 3.3 + 0.02 * wave, amps + 0.1 * wave]
    }))
}

/// 0.6 A never falls below 0.5 A, so the mean of any part of it is over 0.45 A. The supply gives 3.3 V x 0.6 A / 0.9 = 2.2 W of 7.5 W.
#[test]
fn a_damaged_capture_of_a_rail_over_its_current_never_passes() {
    let f = Folder::new(&[("rails.txt", RAILS)]);
    let ask = |text: &str| budget(&f, text);
    for (amps, want) in [(0.6, 3), (0.3, 0)] {
        let s = rail(amps);
        let mut same = s.again();
        // In exactly 256 steps a curve looks cut off by its converter.
        same.extend([s.turned(), s.coarse(200.), s.noise()]);
        same.push(("in ms".into(), s.unit(0, "(s)", "(ms)", |v| v * 1e3).text()));
        same.push(("in mV".into(), s.unit(1, "(V)", "(mV)", |v| v * 1e3).text()));
        same.push(("in mA".into(), s.unit(2, "(A)", "(mA)", |v| v * 1e3).text()));
        always(&format!("a rail of {amps} A"), &same, want, ask);
    }
    never_passes("the rail", &rail(0.6).damaged(), ask);
}

/// The board sleeps with 0.1 A for 20 samples and then draws 0.8 A: 0.73 A on the mean, over 0.45 A. The file ends after the first few.
/// A limit of limits.txt passes from 16 samples on, and the budget needs no less and no more. 5 samples of 0.8 A are over it all the same.
#[test]
fn a_capture_of_a_rail_cut_to_a_few_samples_does_not_pass() {
    let f = Folder::new(&[("rails.txt", RAILS)]);
    let ask = |text: &str| budget(&f, text);
    let s = Sheet::new("Time (s),3V3 (V),I(3V3) (A)", ",", (0..200).map(|k| {
        let wave = if k % 2 == 0 { 1.002 } else { 0.998 };
        let amps = if k < 20 { 0.1 } else { 0.8 };
        vec![1e-4 * f64::from(k), 3.3 * wave, amps * wave]
    }));
    always("a board that wakes up", &[("as it is".into(), s.text())], 3, ask);
    let copies: Vec<Made> = [2, 3, 5, 8, 12, 15].map(|n| (format!("only the first {n} of 200 samples"), s.with(s.rows[..n].to_vec()))).into();
    never_passes("a board that wakes up", &copies, ask);
    always("16 samples of 0.1 A", &[("the first 16".into(), s.with(s.rows[..16].to_vec()))], 0, ask);
    always("5 samples of 0.8 A", &[("rows 20 to 24".into(), s.with(s.rows[20..25].to_vec()))], 3, ask);
}

/// A pad of 1 by 1 mm.
fn pad(name: &str, x: f64, net: &str) -> String {
    format!("(footprint \"X:Y\" (layer \"F.Cu\") (at {x} 0) (property \"Reference\" \"{name}\") (property \"Value\" \"x\")\n (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\") {net}))\n")
}

fn board(more: &str) -> String {
    format!("(kicad_pcb (version 20240108)\n{more}(gr_rect (start -10 -10) (end 30 10) (layer \"Edge.Cuts\"))\n)\n")
}

const L: &str = "(net \"L\")";
const V5: &str = "(net \"+5V\")";
/// Up to 250 V the way along the surface is 2.5 mm at least.
const RULES: &str = "Up to V,Clearance mm,Creepage mm\n50,0.5,0.6\n250,1.5,2.5\n1000,3,5\n";

fn spacing(board: &str, pair: &str, rules: &str) -> i32 {
    let f = Folder::new(&[("b.kicad_pcb", board), ("pairs.csv", &format!("Net A,Net B,Volts\n{pair}\n")), ("rules.csv", rules)]);
    voltage::spacing::cli(f.args(&["b.kicad_pcb", "pairs.csv", "rules.csv"]).into_iter())
}

/// The parts of a track of 0.2 mm on +5V from the pad at 20 mm to `end`.
fn track(end: f64) -> [String; 5] {
    ["(start 20 0)".into(), format!("(end {end} 0)"), "(width 0.2)".into(), "(layer \"F.Cu\")".into(), V5.into()]
}

fn tracked(parts: &[String]) -> String {
    board(&format!("{}{}(segment {})\n", pad("J1", 0., L), pad("U1", 20., V5), parts.join(" ")))
}

/// The pad of L ends at 0.5 mm. A track that ends at 2.6 mm is 2.6 - 0.5 - 0.1 = 2 mm away and too near for 230 V, one at 4 mm is
/// 3.4 mm away and far enough.
///
/// Left out: a whole track that is gone, or its net. A board does not say how many tracks it has, and KiCad writes copper on no net
/// without one.
#[test]
fn a_damaged_board_with_copper_too_near_never_passes() {
    let ask = |text: &str| spacing(text, "L,+5V,230", RULES);
    for (end, want) in [(2.6, 3), (4., 0)] {
        let whole = tracked(&track(end));
        let [a, b, c, d, e] = track(end);
        let mut same: Vec<Made> = vec![("as it is".into(), whole.clone()), ("\\r\\n at the line ends".into(), whole.replace('\n', "\r\n"))];
        same.push(("its parts in another order".into(), tracked(&[e, d, c, b, a])));
        same.push(("drawn from its other end".into(), tracked(&track(end)).replace("(start 20 0)", "(start S 0)").replace(&format!("(end {end} 0)"), "(end 20 0)").replace("(start S 0)", &format!("(start {end} 0)"))));
        same.push(("nets by their number".into(), whole.replace("(kicad_pcb (version 20240108)", "(kicad_pcb (version 20240108) (net 0 \"\") (net 1 \"L\") (net 2 \"+5V\")").replace(L, "(net 1 \"L\")").replace(&format!("{V5}))\n"), "(net 2 \"+5V\")))\n").replace(V5, "(net 2)")));
        always(&format!("a track to {end} mm"), &same, want, ask);
    }
    let whole = tracked(&track(2.6));
    let mut copies: Vec<Made> = (1..=20).map(|k| whole.len() * k / 21).flat_map(|at| [(format!("the end cut at byte {at}"), whole[..at].to_string()), (format!("the start cut at byte {at}"), whole[at..].to_string())]).collect();
    for (i, part) in track(2.6).iter().enumerate().take(3) {
        let with = |p: String| { let mut all = track(2.6); all[i] = p; tracked(&all) };
        copies.push((format!("without {part}"), with(String::new())));
        let value = part.split([' ', ')']).nth(1).unwrap();
        for bad in ["", "?", "2,6", "NaN", "1e999", "1.2.3"] {
            copies.push((format!("{part} with \"{bad}\""), with(part.replacen(value, bad, 1))));
        }
    }
    never_passes("the board", &copies, ask);

    let rows = [[50., 0.5, 0.6], [250., 1.5, 2.5], [1000., 3., 5.]];
    let rules = Sheet::new("Up to V,Clearance mm,Creepage mm", ",", rows.iter().map(|r| r.to_vec()));
    assert_eq!(rules.text(), RULES);
    never_passes("the table of rules", &rules.damaged(), |text| spacing(&whole, "L,+5V,230", text));
    let pairs: Vec<Made> = ["L,+5V,", "L,+5V,?", "L,+5V,NaN", "L,+5V,-230", "L,,230", ",+5V,230", "L,+5", "L,+5V,2,3", "L,+5V,1e999"].map(|p| (format!("the pair \"{p}\""), p.to_string())).into();
    never_passes("the list of pairs", &pairs, |pair| spacing(&whole, pair, RULES));
}

/// Copper 2 mm from L that no longer says all of itself: on which layer it is, or the name of its net. Other copper of +5V is 19 mm away
/// and far enough. A track that is open in the solder mask has two layers and is measured as any other. A pad for solder paste alone is no
/// copper, and leaves nothing open.
#[test]
fn copper_that_lost_its_layer_or_its_net_does_not_pass() {
    let ask = |text: &str| spacing(text, "L,+5V,230", RULES);
    let near = track(2.6);
    let tracks = tracked(&near);
    let pads = board(&[pad("J1", 0., L), pad("U2", 3., V5), pad("U1", 20., V5)].concat());
    let numbers = board(&format!("(net 1 \"L\")\n(net 2 \"+5V\")\n{}{}(segment {} (net 2))\n", pad("J1", 0., "(net 1 \"L\")"), pad("U1", 20., "(net 2 \"+5V\")"), near[..4].join(" ")));
    always("copper 2 mm away", &[("a track".into(), tracks.clone()), ("a pad".into(), pads), ("a track with the number of its net".into(), numbers.clone())], 3, ask);
    let bare = tracks.replace("(layer \"F.Cu\") (net \"+5V\"))", "(layers \"F.Cu\" \"F.Mask\") (net \"+5V\"))");
    assert!(bare != tracks);
    always("a track without solder mask 2 mm away", &[("with two layers".into(), bare)], 3, ask);
    let paste = board(&[pad("J1", 0., L), pad("U2", 3., V5).replace("\"F.Cu\" \"F.Mask\"", "\"F.Paste\""), pad("U1", 20., V5)].concat());
    always("solder paste 2 mm away", &[("a pad on F.Paste".into(), paste)], 0, ask);
    let no_layer = tracked(&[near[0].clone(), near[1].clone(), near[2].clone(), near[4].clone()]);
    let no_layers = board(&[pad("J1", 0., L), pad("U2", 3., V5).replace(" (layers \"F.Cu\" \"F.Mask\")", ""), pad("U1", 20., V5)].concat());
    let no_name = numbers.replace("(net 2 \"+5V\")\n(footprint", "(footprint");
    never_passes("copper 2 mm away", &[("the track without its layer".into(), no_layer), ("the pad without its layers".into(), no_layers), ("the list of nets without +5V".into(), no_name)], ask);
}

/// A zone of GND from 1 mm on, whose copper is drawn with a line of 0.254 mm around it: 1 - 0.5 - 0.127 = 0.373 mm from the pad of L, and
/// 1.5 mm are needed. From 4 mm on it is 3.373 mm away and far enough. KiCad 5 writes the layer of the zone and none in its filled copper.
/// KiCad 6 writes both.
#[test]
fn the_filled_zone_of_a_kicad_5_board_is_not_passed_over() {
    let pad = |name: &str, x: f64, net: &str| format!("(module X:Y (layer F.Cu) (tedit 0) (tstamp 0)\n (at {x} 0)\n (fp_text reference {name} (at 0 -2) (layer F.SilkS))\n (fp_text value x (at 0 2) (layer F.Fab))\n (pad 1 smd rect (at 0 0) (size 1 1) (layers F.Cu F.Mask) {net}))\n");
    let line = |a: &str, b: &str| format!("(gr_line (start {a}) (end {b}) (layer Edge.Cuts) (width 0.05))\n");
    let edge = [line("-10 -10", "30 -10"), line("30 -10", "30 10"), line("30 10", "-10 10"), line("-10 10", "-10 -10")].concat();
    let zone = |from: u32| {
        let square = format!("(pts (xy {from} -5) (xy 9 -5) (xy 9 5) (xy {from} 5))");
        format!("(zone (net 2) (net_name GND) (layer F.Cu) (tstamp 0) (hatch edge 0.508)\n (connect_pads (clearance 0.2))\n (min_thickness 0.254)\n (fill yes (arc_segments 32) (thermal_gap 0.508) (thermal_bridge_width 0.508))\n (polygon {square})\n (filled_polygon {square}))\n")
    };
    let five = |from: u32| format!("(kicad_pcb (version 20171130) (host pcbnew 5.1.12)\n(net 0 \"\")\n(net 1 L)\n(net 2 GND)\n{}{}{edge}{})\n", pad("J1", 0., "(net 1 L)"), pad("J2", 20., "(net 2 GND)"), zone(from));
    let six = |from: u32| five(from).replace("(filled_polygon ", "(filled_polygon (layer F.Cu) ");
    let ask = |text: &str| spacing(text, "L,GND,230", RULES);
    for (from, want) in [(1, 3), (4, 0)] {
        always(&format!("a zone from {from} mm on"), &[("with the layer in its filled copper".into(), six(from)), ("as KiCad 5 writes it".into(), five(from))], want, ask);
    }
    // No layer on the zone either.
    never_passes("a zone 0.373 mm away", &[("without any layer".into(), five(1).replace("(net_name GND) (layer F.Cu)", "(net_name GND)"))], ask);
}

/// IPC-2221 outside: I = 0.048 · 10^0.44 · A^0.725, A in square mils. 0.25 mm of 35 µm carries 0.875 A at a rise of 10 °C, and
/// 0.5 mm 1.447 A. 5 % more than the thin one carries is a FAIL, 5 % less is a PASS.
///
/// Left out: a track or a row of CURRENTS.csv that is gone. Neither file says how many it has.
#[test]
fn a_damaged_board_with_a_track_too_thin_never_passes() {
    let carries = 0.048 * 10f64.powf(0.44) * (0.25 * 0.035 / 0.0254f64.powi(2)).powf(0.725);
    assert!((carries - 0.875).abs() < 1e-3);
    let ask = |board: &str, row: &str| {
        let f = Folder::new(&[("b.kicad_pcb", board), ("n.csv", &format!("Net,Amps,Rise C\n{row}\n"))]);
        voltage::current::cli(f.args(&["b.kicad_pcb", "n.csv", "--outer-um", "35"]).into_iter())
    };
    let thin = ["(start 0 0)", "(end 10 0)", "(width 0.25)", "(layer \"F.Cu\")"];
    let whole = |thin: &[&str]| board(&format!("{}{}(segment (start 10 0) (end 20 0) (width 0.5) (layer \"F.Cu\") {V5})\n(segment {} {V5})\n", pad("J1", 0., V5), pad("U1", 20., V5), thin.join(" ")));
    let good = whole(&thin);
    let (over, under) = (format!("+5V,{:.3},10", 1.05 * carries), format!("+5V,{:.3},10", 0.95 * carries));
    let same: Vec<Made> = vec![("as it is".into(), good.clone()), ("\\r\\n at the line ends".into(), good.replace('\n', "\r\n"))];
    always("5 % more than the track carries", &same, 3, |b| ask(b, &over));
    always("5 % less than the track carries", &same, 0, |b| ask(b, &under));
    let mut copies: Vec<Made> = (1..=15).map(|k| good.len() * k / 16).map(|at| (format!("the end cut at byte {at}"), good[..at].to_string())).collect();
    for (i, part) in thin.iter().enumerate() {
        let with = |p: &str| { let mut all = thin; all[i] = p; whole(&all) };
        copies.push((format!("without {part}"), with("")));
    }
    for bad in ["", "?", "0,25", "NaN", "1e999", "0"] {
        copies.push((format!("a width of \"{bad}\""), good.replace("(width 0.25)", &format!("(width {bad})"))));
    }
    never_passes("the thin track", &copies, |b| ask(b, &over));
    let rows: Vec<Made> = ["+5V,,10", "+5V,?,10", "+5V,0,919,10", "+5V,NaN,10", "+5V,-1,10", "+5V,0.919 A,10", "+5V,0.919,", "+5V,0.919,1e999", "+5V,0.919", ",0.919,10"].map(|r| (format!("the row \"{r}\""), r.to_string())).into();
    never_passes("the list of currents", &rows, |r| ask(&good, r));
}

/// Two parts of one material each, with 10 ppm of all ten substances, but for the lead of CAP-1: 1200 ppm is over the 1000 ppm of RoHS and
/// 900 ppm is under it.
///
/// Left out: a BOM that is cut at the end of a line. It does not say how many parts the board has.
#[test]
fn a_damaged_declaration_of_a_part_over_the_limit_never_passes() {
    const BOM: &str = "Reference,Value,MPN,Quantity\nR1,10k,RES-1,1\nC1,100n,CAP-1,1\n";
    let ask = |bom: &str, text: &str| {
        let f = Folder::new(&[("bom.csv", bom), ("declared.csv", text)]);
        voltage::substances::cli(f.args(&["bom.csv", "declared.csv"]).into_iter())
    };
    let declared = |lead: &str| {
        let part = |mpn: &str, lead: &str| ["Pb", "Hg", "Cd", "Cr6", "PBB", "PBDE", "DEHP", "BBP", "DBP", "DIBP"].map(|s| [mpn, "body", s, if s == "Pb" { lead } else { "10" }, "", "maker.pdf"].map(String::from).to_vec());
        Sheet { head: "MPN,Material,Substance,ppm,Exemption,Source".into(), sep: ",", rows: [part("RES-1", "10"), part("CAP-1", lead)].concat() }
    };
    for (lead, want) in [("1200", 3), ("900", 0)] {
        let s = declared(lead);
        let mut same = s.again();
        same.extend([s.turned(), ("in %".into(), s.unit(3, ",ppm,", ",%,", |v| v / 1e4).text())]);
        let mut amount = Sheet { head: s.head.replace(",ppm,", ",Amount,"), ..s.clone() };
        amount.rows.iter_mut().for_each(|r| r[3] += " ppm");
        same.push(("each amount with its unit".into(), amount.text()));
        always(&format!("{lead} ppm of lead"), &same, want, |text| ask(BOM, text));
    }
    let bad = declared("1200");
    never_passes("the declaration", &bad.damaged(), |text| ask(BOM, text));
    let mut boms: Vec<Made> = (1..BOM.len()).filter(|at| !BOM[..*at].ends_with('\n')).map(|at| (format!("the end cut at byte {at}"), BOM[..at].to_string())).collect();
    boms.extend(["", "?"].map(|c| (format!("CAP-1 is \"{c}\""), BOM.replace("CAP-1", c))));
    never_passes("the BOM", &boms, |bom| ask(bom, &bad.text()));
}
