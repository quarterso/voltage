//! Rows 123, 124, 55, 53, 57, 58, 89 and 4 of the old list, each from a file through the command to what a person reads:
//! the words, the exit code and the saved page and workbook read back. Every capture here is made up; the expected numbers
//! are worked by hand next to each assertion.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        // Tests run side by side: a name of its own for each folder, or one test would clear another's.
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-rows-{name}-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn file(&self, name: &str, text: &str) -> &Dir {
        std::fs::write(self.0.join(name), text).unwrap();
        self
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Ran {
    fn said(&self) -> String {
        format!("{}{}", self.out, self.err)
    }
}

fn voltage(args: &[&str], at: &Path) -> Ran {
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(at).output().unwrap();
    Ran { code: o.status.code().unwrap_or(-1), out: String::from_utf8_lossy(&o.stdout).into_owned(), err: String::from_utf8_lossy(&o.stderr).into_owned() }
}

/// 1 kHz between 0 and 3.3 V, 5 ms long, 10 µs apart.
fn square() -> String {
    (0..500).map(|i| format!("{:e},{}\n", f64::from(i) * 1e-5, if i % 100 < 50 { 0. } else { 3.3 })).fold("Time (s),CH 1 (V)\n".to_string(), |a, l| a + &l)
}

/// The rows of one sheet of a saved workbook, each as its cells by the names in the first row. An empty cell is not in a row.
fn sheet_rows(book: &[u8], sheet: &str) -> Vec<BTreeMap<String, String>> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(book)).unwrap();
    let mut read = |n: &str| {
        let mut s = String::new();
        z.by_name(n).unwrap_or_else(|_| panic!("no {n}")).read_to_string(&mut s).unwrap();
        s
    };
    let names = read("xl/workbook.xml");
    let at = names.split("<sheet name=\"").skip(1).position(|s| s.starts_with(&format!("{sheet}\""))).unwrap_or_else(|| panic!("no sheet {sheet} in {names}"));
    let xml = read(&format!("xl/worksheets/sheet{}.xml", at + 1));
    let cells = |row: &str| -> Vec<(String, String)> {
        row.split("<c r=\"").skip(1).filter_map(|c| {
            let col = c.chars().take_while(char::is_ascii_alphabetic).collect();
            let text = c.split_once("<v>").and_then(|(_, t)| t.split_once("</v>")).or_else(|| c.split_once("<t xml:space=\"preserve\">").and_then(|(_, t)| t.split_once("</t>")))?.0;
            (!text.is_empty()).then(|| (col, text.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">")))
        }).collect()
    };
    let rows: Vec<Vec<(String, String)>> = xml.split("<row ").skip(1).map(cells).collect();
    let head = rows[0].clone();
    rows[1..].iter().map(|r| r.iter().filter_map(|(col, text)| Some((head.iter().find(|h| h.0 == *col)?.1.clone(), text.clone()))).collect()).collect()
}

fn num(row: &BTreeMap<String, String>, col: &str) -> f64 {
    row.get(col).unwrap_or_else(|| panic!("no {col}: {row:?}")).parse().unwrap_or_else(|_| panic!("{col} is no number: {row:?}"))
}

fn near(got: f64, want: f64, by: f64, what: &str) {
    assert!((got - want).abs() <= by, "{what}: got {got}, by hand {want}");
}

// ---------------------------------------------------------------------------------------------------------------------
// Row 123: captures into a test report with limits, verdict and margin (voltage bench, Excel, margin column).

/// By hand, the capture is 3.3 V for half of every millisecond and 0 V for the other half, so:
/// highest 3.3 V against at most 4 V: +0.7 V, 17.5 % of the limit.
/// highest 3.3 V against at most 3 V: -0.3 V, -10 %.
/// mean 1.65 V (49 flat intervals at each level and two half-way ramps make exactly 165 of 100 steps) against 1.5..2 V:
///   the nearer end is 1.5, +0.15 V, 10 %. (Against 1.6..1.8 the +0.05 V margin is inside the 2 % doubt of a flat capture: Not checked.)
/// frequency 1000 Hz against 500..520 Hz: -480 Hz, -92.31 % of 520.
/// CH9 is not in the file: not checked, and no margin.
#[test]
fn bench_writes_the_margin_of_each_limit_into_the_page_the_workbook_and_the_words() {
    let d = Dir::new("bench-margin");
    d.file("a.csv", &square()).file("limits.txt", "CH1 highest <= 4 V\nCH1 highest <= 3 V\nCH1 mean 1.5..2 V\nCH1 frequency 0.5..0.52 kHz\nCH9 highest <= 3 V\n");
    let r = voltage(&["bench", &d.path(""), "--to", &d.path("r.html"), "--to", &d.path("r.xlsx"), "--to", &d.path("r.csv")], &d.0);
    // A limit failed, so 3; the not checked limit does not hide that.
    assert_eq!(r.code, 3, "{}", r.said());
    assert!(r.out.contains("[FAIL]") && r.out.contains("[PASS]") && r.out.contains("[not checked]"), "{}", r.out);

    let page = std::fs::read_to_string(d.0.join("r.html")).unwrap();
    assert!(page.contains("<th class=\"n\">Margin</th>") && page.contains("+700 mV (+17.5 %)") && page.contains("-300 mV (-10.0 %)"), "{page}");

    let rows = sheet_rows(&std::fs::read(d.0.join("r.xlsx")).unwrap(), "Limits");
    assert_eq!(rows.len(), 5, "{rows:?}");
    let want = [("Max", "PASS", 0.7, 17.5), ("Max", "FAIL", -0.3, -10.), ("Mean", "PASS", 0.15, 10.), ("Frequency", "FAIL", -480., -480. / 520. * 100.)];
    for (row, (what, result, amount, percent)) in rows.iter().zip(want) {
        assert_eq!((row["Measurement"].as_str(), row["Result"].as_str(), row["File"].as_str(), row["Channel"].as_str()), (what, result, "a.csv", "CH 1"), "{row:?}");
        near(num(row, "Margin"), amount, 1e-3 * amount.abs().max(1.), "margin");
        near(num(row, "Margin (%)"), percent, 1e-3 * percent.abs().max(1.), "margin %");
    }
    // The limits as written are in the sheet, so that the margin can be read against them.
    near(num(&rows[0], "Upper limit"), 4., 1e-9, "upper limit");
    near(num(&rows[2], "Lower limit"), 1.5, 1e-9, "lower limit");
    near(num(&rows[2], "Upper limit"), 2., 1e-9, "upper limit");
    near(num(&rows[0], "Value"), 3.3, 1e-9, "value");
    assert_eq!(rows[4]["Result"], "Not checked");
    assert!(!rows[4].contains_key("Margin") && !rows[4].contains_key("Margin (%)"), "{:?}", rows[4]);
    assert!(rows[4]["Reason"].contains("no CH9") || rows[4]["Reason"].contains("no channel") || rows[4]["Reason"].contains("CH 1"), "{:?}", rows[4]);

    // The CSV is the table of measurements of every channel, one row for the one channel.
    let csv = std::fs::read_to_string(d.0.join("r.csv")).unwrap();
    assert!(csv.lines().next().unwrap().starts_with("File,Channel,Unit,Samples"), "{csv}");
    assert_eq!(csv.lines().count(), 2, "{csv}");
}

/// A value at its own limit cannot be told from either side by a scope that writes in steps: not checked, with no margin and
/// exit 5, never PASS. A folder without any capture and a capture with no sample in it are not passed either.
#[test]
fn bench_never_passes_a_value_at_its_limit_an_empty_file_or_an_empty_folder() {
    let d = Dir::new("bench-harsh");
    d.file("a.csv", &square()).file("limits.txt", "CH1 highest <= 3.3 V\n");
    let at = voltage(&["bench", &d.path(""), "--to", &d.path("at.xlsx")], &d.0);
    assert_eq!(at.code, 5, "{}", at.said());
    assert!(at.out.contains("[not checked]") && !at.out.contains("[PASS]"), "{}", at.out);
    let rows = sheet_rows(&std::fs::read(d.0.join("at.xlsx")).unwrap(), "Limits");
    assert_eq!((rows[0]["Result"].as_str(), rows[0].contains_key("Margin")), ("Not checked", false), "{rows:?}");

    let empty = Dir::new("bench-empty");
    empty.file("a.csv", "").file("limits.txt", "CH1 highest <= 4 V\n");
    let r = voltage(&["bench", &empty.path("")], &empty.0);
    assert!(r.code == 2 || r.code == 5, "{}", r.said());
    assert!(!r.out.contains("[PASS]"), "{}", r.out);

    let none = Dir::new("bench-none");
    none.file("limits.txt", "CH1 highest <= 4 V\n");
    let r = voltage(&["bench", &none.path("")], &none.0);
    assert!(r.code == 2 || r.code == 5, "{}", r.said());
    assert!(!r.out.contains("[PASS]"), "{}", r.out);
}

// ---------------------------------------------------------------------------------------------------------------------
// Row 124: hold a capture against a limit line and name the requirement (`CH1 mean 3.2..3.4 V [PWR-001]`).

/// The requirement is named in the words, the page, the workbook and the JSON, each as it was written (capitals kept), and
/// two ids in one pair of brackets are both kept, sorted. By hand: mean 1.65 V against 1.5..2 V is +0.15 V.
#[test]
fn bench_names_the_requirement_of_a_limit_everywhere_as_it_was_written() {
    let d = Dir::new("req-named");
    d.file("a.csv", &square()).file("limits.txt", "CH1 mean 1.5..2 V [PWR-001]\nCH1 highest <= 3 V [SYS-017, PWR-002]\nCH1 lowest >= -1 V\n");
    let r = voltage(&["bench", &d.path(""), "--to", &d.path("r.html"), "--to", &d.path("r.xlsx"), "--json"], &d.0);
    assert_eq!(r.code, 3, "{}", r.said());
    let j: serde_json::Value = serde_json::from_str(&r.out).unwrap();
    let names: Vec<&str> = j["limits"].as_array().unwrap().iter().map(|l| l["what"].as_str().unwrap()).collect();
    assert_eq!(names, ["Mean (PWR-001)", "Max (PWR-002,SYS-017)", "Min"], "{}", r.out);

    let rows = sheet_rows(&std::fs::read(d.0.join("r.xlsx")).unwrap(), "Limits");
    assert_eq!(rows.iter().map(|r| r["Measurement"].as_str()).collect::<Vec<_>>(), ["Mean (PWR-001)", "Max (PWR-002,SYS-017)", "Min"]);
    assert_eq!(rows.iter().map(|r| r["Result"].as_str()).collect::<Vec<_>>(), ["PASS", "FAIL", "PASS"]);
    near(num(&rows[0], "Margin"), 0.15, 1e-6, "margin of the mean");
    let page = std::fs::read_to_string(d.0.join("r.html")).unwrap();
    assert!(page.contains("Mean (PWR-001)") && page.contains("Max (PWR-002,SYS-017)"), "{page}");
}

/// The words of the terminal keep the requirement's capitals: a requirement id is looked up by what it says.
#[test]
fn the_words_keep_the_requirement_id_as_written() {
    let d = Dir::new("req-words");
    d.file("a.csv", &square()).file("limits.txt", "CH1 highest <= 3 V [SYS-017]\nCH1 mean 1.5..2 V [PWR-001]\n");
    let r = voltage(&["bench", &d.path("")], &d.0);
    assert_eq!(r.code, 3, "{}", r.said());
    assert!(r.out.contains("(SYS-017)") && r.out.contains("(PWR-001)"), "the id is changed: {}", r.out);
    assert!(r.out.lines().any(|l| l.starts_with("[FAIL]") && l.contains("max (SYS-017)")), "{}", r.out);
}

/// A requirement that is no id refuses the whole list, names the line's id and checks nothing; a requirement on a limit that
/// is not checked stays on it.
#[test]
fn a_bad_requirement_refuses_the_list_and_one_on_a_limit_not_checked_stays_named() {
    let d = Dir::new("req-bad");
    d.file("a.csv", &square()).file("limits.txt", "CH1 highest <= 4 V\nCH1 highest <= 3 V [PWR 001]\n");
    let r = voltage(&["bench", &d.path("")], &d.0);
    assert_eq!(r.code, 2, "{}", r.said());
    assert!(r.err.contains("PWR 001") && r.err.contains("no requirement id") && r.out.is_empty(), "{}", r.said());

    let d = Dir::new("req-open");
    d.file("a.csv", &square()).file("limits.txt", "CH9 highest <= 4 V [PWR-009]\n");
    let r = voltage(&["bench", &d.path(""), "--to", &d.path("r.xlsx")], &d.0);
    assert_eq!(r.code, 5, "{}", r.said());
    assert!(r.out.contains("(PWR-009)") && !r.out.contains("[PASS]"), "{}", r.out);
    let rows = sheet_rows(&std::fs::read(d.0.join("r.xlsx")).unwrap(), "Limits");
    assert_eq!((rows[0]["Measurement"].as_str(), rows[0]["Result"].as_str()), ("Max (PWR-009)", "Not checked"));
}

// ---------------------------------------------------------------------------------------------------------------------
// Row 55: limits on a simulation, pass or fail (`* limit` lines, `voltage check`). Row 53: worst case and Monte Carlo.

use quarter_schematic::{Item, Placed, Sheet};

/// 10 V across R1 from a to b and R2 from b to ground, so that V(b) = 10 × R2 / (R1 + R2). `extra` are the text lines of
/// the drawing (directives and `* limit` lines); `more` is the number of extra resistors from b to ground, each {mc(1Meg,0.05)}.
fn divider_asc(r1: &str, r2: &str, extra: &[impl AsRef<str>], more: usize) -> String {
    let mut s = Sheet::default();
    let mut parts = vec![("voltage", "V1".to_string(), "10".to_string(), ["a", "0"]), ("res", "R1".into(), r1.into(), ["a", "b"]), ("res", "R2".into(), r2.into(), ["b", "0"])];
    parts.extend((0..more).map(|k| ("res", format!("R{}", k + 3), "{mc(1Meg,0.05)}".to_string(), ["b", "0"])));
    for (k, (sym, name, value, nets)) in parts.iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    for (k, t) in extra.iter().enumerate() {
        s.items.push(Item::Text { at: (0, 400 + 48 * k as i32), text: t.as_ref().into(), command: true, look: "Left 2".into() });
    }
    s.write()
}

/// The values of V(b), one for each run, and the answer of each, from the JSON of `voltage check`.
fn checks(r: &Ran) -> Vec<(f64, String)> {
    let j: serde_json::Value = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("{e}: {}", r.said()));
    j["checks"].as_array().unwrap().iter().map(|c| (c["value"].as_f64().unwrap_or(f64::NAN), c["verdict"].as_str().unwrap().to_string())).collect()
}

/// Worst case, by hand. R1 = mc(1k, 5 %) is 950 to 1050 Ω. R2 = 1k × (1 + gauss(0.01)) is at its worst 3 sigma, 970 to 1030 Ω.
/// V(b) = 10 × R2 / (R1 + R2) for the four corners:
///   R1 950,  R2 970:  9700 / 1920  = 5.052083
///   R1 950,  R2 1030: 10300 / 1980 = 5.202020
///   R1 1050, R2 970:  9700 / 2020  = 4.801980
///   R1 1050, R2 1030: 10300 / 2080 = 4.951923
/// A limit of 4.81 to 5.2 V fails at the two ends and passes in the middle.
#[test]
fn check_runs_every_corner_of_the_tolerances_and_fails_the_one_outside_the_limit() {
    let d = Dir::new("worst");
    d.file("d.asc", &divider_asc("{mc(1k,0.05)}", "{1k*(1+gauss(0.01))}", &[".options worst", ".op", "* limit V(b) value 4.81..5.2 V"], 0));
    let r = voltage(&["check", "d.asc", "--json", "--to", "d.xlsx"], &d.0);
    assert_eq!(r.code, 3, "{}", r.said());
    let mut got = checks(&r);
    got.sort_by(|a, b| a.0.total_cmp(&b.0));
    let want = [(4.801980, "FAIL"), (4.951923, "PASS"), (5.052083, "PASS"), (5.202020, "FAIL")];
    assert_eq!(got.len(), 4, "{got:?}");
    for ((value, word), (hand, hand_word)) in got.iter().zip(want) {
        near(*value, hand, 2e-6, "corner");
        assert_eq!(word, hand_word, "{got:?}");
    }
    // The workbook has the four runs, each named by its corner.
    let rows = sheet_rows(&std::fs::read(d.0.join("d.xlsx")).unwrap(), "Limits");
    assert_eq!(rows.iter().filter(|r| r["Curve"].contains("corner=")).count(), 4, "{rows:?}");

    // The same corners inside a wider limit pass: 0 and no failure named.
    d.file("w.asc", &divider_asc("{mc(1k,0.05)}", "{1k*(1+gauss(0.01))}", &[".options worst", ".op", "* limit V(b) value 4.7..5.3 V"], 0));
    let r = voltage(&["check", "w.asc"], &d.0);
    assert_eq!(r.code, 0, "{}", r.said());
    assert!(r.out.starts_with("All 1 checks passed") || r.out.starts_with("All 1 check passed") || r.out.contains("passed"), "{}", r.out);
}

/// More than 8 values with a tolerance are 512 runs or more: refused with the reason, and nothing is passed.
#[test]
fn check_does_not_pass_a_worst_case_it_will_not_run() {
    let d = Dir::new("worst-many");
    d.file("m.asc", &divider_asc("{mc(1k,0.05)}", "{mc(1k,0.05)}", &[".options worst", ".op", "* limit V(b) value 0..10 V"], 8));
    let r = voltage(&["check", "m.asc"], &d.0);
    assert_eq!(r.code, 5, "{}", r.said());
    assert!(r.out.contains("Not checked") && !r.out.contains("PASS"), "{}", r.out);
    assert!(r.out.contains("worst case with 10 values"), "{}", r.out);
}

/// Monte Carlo: 40 random runs of the same divider. Every value lies inside the worst case, 4.75 to 5.25 V (R1 and R2 each
/// 950 to 1050 Ω). The same seed gives the same runs, another seed other ones, and with no seed written the run says which
/// it took, so that the same runs can be made again.
#[test]
fn check_runs_monte_carlo_with_a_seed_that_is_kept() {
    let d = Dir::new("mc");
    let lines = |seed: &str| {
        let mut v: Vec<String> = [".step param run 1 40 1", ".op", "* limit V(b) value 4.75..5.25 V"].map(String::from).into();
        if !seed.is_empty() {
            v.push(seed.to_string());
        }
        v
    };
    d.file("a.asc", &divider_asc("{mc(1k,0.05)}", "{mc(1k,0.05)}", &lines(".options seed=7"), 0));
    d.file("b.asc", &divider_asc("{mc(1k,0.05)}", "{mc(1k,0.05)}", &lines(".options seed=8"), 0));
    let (a1, a2, b) = (voltage(&["check", "a.asc", "--json"], &d.0), voltage(&["check", "a.asc", "--json"], &d.0), voltage(&["check", "b.asc", "--json"], &d.0));
    assert_eq!((a1.code, a2.code, b.code), (0, 0, 0), "{}", a1.said());
    let (va, vb) = (checks(&a1), checks(&b));
    assert_eq!(va.len(), 40);
    assert_eq!(va, checks(&a2), "the same seed, the same runs");
    assert_ne!(va, vb, "another seed, other runs");
    let values: Vec<f64> = va.iter().map(|c| c.0).collect();
    assert!(values.iter().all(|v| (4.75 - 1e-9..=5.25 + 1e-9).contains(v)), "inside the worst case: {values:?}");
    let (lo, hi) = (values.iter().copied().fold(f64::MAX, f64::min), values.iter().copied().fold(f64::MIN, f64::max));
    assert!(hi - lo > 0.1, "40 runs spread over a good part of the 0.5 V range: {lo} to {hi}");

    // No seed written: one is picked and said, and writing it gives the same runs.
    d.file("n.asc", &divider_asc("{mc(1k,0.05)}", "{mc(1k,0.05)}", &lines(""), 0));
    let n = voltage(&["check", "n.asc", "--json"], &d.0);
    let said = n.err.split("Random values from seed ").nth(1).unwrap_or_else(|| panic!("the seed is not said: {}", n.said()));
    let seed: u64 = said.split('.').next().unwrap().parse().unwrap();
    assert!(n.err.contains(&format!(".options seed={seed}")), "{}", n.err);
    d.file("k.asc", &divider_asc("{mc(1k,0.05)}", "{mc(1k,0.05)}", &lines(&format!(".options seed={seed}")), 0));
    assert_eq!(checks(&n), checks(&voltage(&["check", "k.asc", "--json"], &d.0)), "the seed that was said gives the runs again");

    // A limit tighter than the spread fails some runs, and the exit code says so.
    d.file("t.asc", &divider_asc("{mc(1k,0.05)}", "{mc(1k,0.05)}", &[".step param run 1 40 1", ".op", "* limit V(b) value 4.99..5.01 V", ".options seed=7"], 0));
    let t = voltage(&["check", "t.asc", "--json"], &d.0);
    assert_eq!(t.code, 3, "{}", t.said());
    assert!(checks(&t).iter().any(|c| c.1 == "FAIL") && checks(&t).len() == 40);
}

// ---------------------------------------------------------------------------------------------------------------------
// Row 57: lay a scope capture over a simulation, with a mask (`voltage against --band`).

/// 5 V step through 10 kΩ into 100 nF (tau = 1 ms), worked out to 6 ms. The nodes are a (source), b (the capacitor).
fn rc_asc() -> String {
    let mut s = Sheet::default();
    for (k, (sym, name, value, nets)) in [("voltage", "V1", "PULSE(0 5 0 1n 1n 20m 40m)", ["a", "0"]), ("res", "R1", "10k", ["a", "b"]), ("cap", "C1", "100n", ["b", "0"])].iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    s.items.push(Item::Text { at: (0, 400), text: ".tran 6m".into(), command: true, look: "Left 2".into() });
    s.write()
}

/// A capture of that circuit from `from` to `to` seconds of the scope's clock, every 10 µs, whose trigger lay 1 ms before
/// the step (so the scope's time is the simulation's plus 1 ms), with 10 mV of a sine over it.
fn rc_capture(from: f64, to: f64) -> String {
    let rc = |t: f64| if t < 0. { 0. } else { 5. * (1. - (-t / 1e-3).exp()) };
    let n = ((to - from) / 1e-5).round() as i64;
    (0..=n).map(|i| {
        let t = from + i as f64 * 1e-5;
        format!("{t:.6},{:.5}\n", rc(t - 1e-3) + 0.01 * (t * 1e5).sin())
    }).fold("Time (s),CH1 (V)\n".to_string(), |a, l| a + &l)
}

/// The number of a word like "80.0 µs" at the start of `text`, in seconds.
fn seconds(text: &str) -> f64 {
    let n: String = text.trim().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let unit = text.trim()[n.len()..].trim().split_whitespace().next().unwrap_or("");
    n.parse::<f64>().unwrap() * match unit { "s" => 1., "ms" => 1e-3, "µs" | "us" => 1e-6, "ns" => 1e-9, other => panic!("unit {other} in {text}") }
}

#[test]
fn against_holds_a_shifted_capture_inside_its_band_and_names_the_first_point_outside_when_it_is_not_shifted() {
    let d = Dir::new("against");
    d.file("rc.asc", &rc_asc()).file("cap.csv", &rc_capture(0., 7e-3));
    // Shifted by -1 ms the capture is the simulation with 10 mV on it: inside 0.1 V and 50 µs at every point it has in the
    // simulation's 6 ms (601 of them, at 10 µs).
    let ok = voltage(&["against", "rc.asc", "cap.csv", "--trace", "V(b)", "--shift", "-1 ms", "--band", "0.1 V, 50 us"], &d.0);
    assert_eq!(ok.code, 0, "{}", ok.said());
    assert!(ok.out.contains("CH1 against V(b): largest difference") && ok.out.contains("inside the band of"), "{}", ok.out);
    let n: usize = ok.out.split("at all ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
    assert!((600..=601).contains(&n), "{}", ok.out);
    // By hand the largest difference is the 10 mV sine, a little more where the simulator's straight lines cut the curve.
    let big = ok.out.split("largest difference ").nth(1).unwrap();
    let mv = big.split(" mV").next().unwrap().parse::<f64>().unwrap_or_else(|_| panic!("{big}"));
    assert!((9. ..=40.).contains(&mv), "{}", ok.out);

    // Not shifted, the capture lies 1 ms late. At 70 µs the simulation 50 µs earlier is at 5 × (1 - e^-0.02) = 0.099 V, so
    // the lower edge of the band (0.099 - 0.1) is below the 0 V that the capture has; at 80 µs it is
    // 5 × (1 - e^-0.03) - 0.1 = 0.048 V, above it. The first point outside is at 80 µs.
    let late = voltage(&["against", "rc.asc", "cap.csv", "--trace", "V(b)", "--band", "0.1 V, 50 us"], &d.0);
    assert_eq!(late.code, 3, "{}", late.said());
    let first = late.out.split("the first at ").nth(1).unwrap_or_else(|| panic!("{}", late.out)).split(':').next().unwrap();
    assert!((seconds(first) - 80e-6).abs() < 5e-6, "the first point outside: {first}");
    assert!(late.out.contains("outside the band of"), "{}", late.out);

    // Without a band the answer is the largest difference only, and 0.
    let plain = voltage(&["against", "rc.asc", "cap.csv", "--trace", "V(b)", "--shift", "-1 ms"], &d.0);
    assert_eq!(plain.code, 0, "{}", plain.said());
}

/// The same capture as a spreadsheet with a decimal comma writes it was split at its decimals, and a channel "col3" was compared.
#[test]
fn against_reads_a_capture_with_decimal_commas_as_the_same_capture() {
    let d = Dir::new("against-comma");
    let points = rc_capture(0., 7e-3);
    d.file("rc.asc", &rc_asc()).file("cap.csv", &points).file("comma.csv", &points.replace(',', ";").replace('.', ","));
    let go = |file: &str, band: &[&str]| {
        let mut args = vec!["against", "rc.asc", file, "--trace", "V(b)", "--shift", "-1 ms"];
        args.extend_from_slice(band);
        voltage(&args, &d.0)
    };
    let bands: [&[&str]; 2] = [&[], &["--band", "0.1 V, 50 us"]];
    for band in bands {
        let (point, comma) = (go("cap.csv", band), go("comma.csv", band));
        assert_eq!((comma.code, comma.out.as_str()), (0, point.out.as_str()), "{}", comma.said());
        assert!(comma.out.contains("CH1 against V(b)"), "{}", comma.out);
    }
}

#[test]
fn against_does_not_pass_time_the_capture_does_not_cover_or_a_capture_with_no_numbers_in_it() {
    let d = Dir::new("against-open");
    // The capture ends at 3 ms of its clock, 2 ms of the simulation's: the 4 ms after it are named, and nothing passes.
    d.file("rc.asc", &rc_asc()).file("short.csv", &rc_capture(0., 3e-3));
    let r = voltage(&["against", "rc.asc", "short.csv", "--trace", "V(b)", "--shift", "-1 ms", "--band", "0.1 V, 50 us"], &d.0);
    assert_eq!(r.code, 5, "{}", r.said());
    assert!(r.out.contains("not checked from") && r.out.contains("ms to 6.00 ms") && r.out.contains("inside the band"), "{}", r.out);

    // The same numbers in amperes, or over a time without a unit, are not inside a band in volts and seconds.
    let whole = rc_capture(0., 7e-3);
    d.file("amps.csv", &whole.replace("CH1 (V)", "CH1 (A)")).file("when.csv", &whole.replace("Time (s)", "Time"));
    for (file, why) in [("amps.csv", "CH1 is in A and V(b) is in V"), ("when.csv", "does not say the unit of its time")] {
        let r = voltage(&["against", "rc.asc", file, "--trace", "V(b)", "--shift", "-1 ms", "--band", "0.1 V, 50 us"], &d.0);
        assert!(r.code == 5 && r.out.contains(why) && !r.out.contains("inside the band"), "{file}: {}", r.said());
    }

    // The same numbers under a heading without a unit may be anything.
    d.file("bare.csv", &whole.replace("CH1 (V)", "CH1"));
    let r = voltage(&["against", "rc.asc", "bare.csv", "--trace", "V(b)", "--shift", "-1 ms", "--band", "0.1 V, 50 us"], &d.0);
    assert!(r.code == 5 && r.out.contains("CH1 has no unit in the file") && !r.out.contains("inside the band"), "{}", r.said());

    // Every value is not a number: nothing is inside, nothing is checked.
    let nan = (0..=700).fold("Time (s),CH1 (V)\n".to_string(), |a, i| a + &format!("{:.6},nan\n", f64::from(i) * 1e-5));
    d.file("nan.csv", &nan);
    let r = voltage(&["against", "rc.asc", "nan.csv", "--trace", "V(b)", "--shift", "-1 ms", "--band", "0.1 V"], &d.0);
    assert!(r.code == 2 || r.code == 5, "{}", r.said());
    assert!(!r.out.contains("inside the band"), "{}", r.said());

    // A capture that shares no time with the run: moved a second away.
    let r = voltage(&["against", "rc.asc", "short.csv", "--trace", "V(b)", "--shift", "1 s", "--band", "0.1 V"], &d.0);
    assert_eq!(r.code, 5, "{}", r.said());
    assert!(r.out.contains("share no time") && r.out.contains("not checked"), "{}", r.out);
}

/// The current of R1 is (5 - V(b)) / 10k: 500 uA at the step, falling with 1 ms. A capture that reads 0 A all the time is 500 uA
/// away from it. Inside 0.1 "V", read as 0.1 A, it passed; around a current the band is in amperes.
#[test]
fn against_holds_a_current_in_a_band_of_amperes_and_never_of_volts() {
    let d = Dir::new("against-amps");
    let zero = (0..=600).fold("Time (s),I1 (A)\n".to_string(), |a, i| a + &format!("{:.6},0\n", f64::from(i) * 1e-5));
    d.file("rc.asc", &rc_asc()).file("zero.csv", &zero);
    let go = |band: &str| voltage(&["against", "rc.asc", "zero.csv", "--trace", "I(R1)", "--band", band], &d.0);
    let r = go("0.1 V, 50 us");
    assert!(r.code == 2 && r.err.contains("--band is a tolerance in A") && !r.out.contains("inside the band"), "{}", r.said());
    let r = go("50 uA");
    assert!(r.code == 3 && r.out.contains("outside the band of 50.0 µA"), "{}", r.said());
    // 1 mA is more than the 500 uA that the two are apart at most.
    let r = go("1 mA, 50 us");
    assert!(r.code == 0 && r.out.contains("inside the band of 1.00 mA"), "{}", r.said());
}

#[test]
fn against_refuses_what_it_cannot_read_with_exit_2_and_a_reason() {
    let d = Dir::new("against-bad");
    d.file("rc.asc", &rc_asc()).file("cap.csv", &rc_capture(0., 7e-3)).file("empty.csv", "").file("hello.csv", "hello\nworld\n").file("cut.csv", "Time (s),CH1 (V)\n0.0,");
    let head: &[&str] = &["against", "rc.asc"];
    let run = |args: &[&str]| voltage(&[head, args].concat(), &d.0);
    for (args, word) in [
        (vec!["empty.csv", "--trace", "V(b)"], "empty.csv"),
        (vec!["hello.csv", "--trace", "V(b)"], "no capture that can be read"),
        (vec!["cap.csv", "--trace", "V(zz)"], "is not in the run in time"),
        (vec!["cap.csv", "--trace", "V(b)", "--channel", "CH9"], "has no channel CH9"),
        (vec!["cap.csv", "--trace", "V(b)", "--band", "0.1 A"], "--band is a tolerance"),
        (vec!["cap.csv", "--trace", "V(b)", "--band", ""], "--band is a tolerance"),
        (vec!["cap.csv", "--trace", "V(b)", "--band", "-0.1 V"], "--band is a tolerance"),
        (vec!["cap.csv", "--trace", "V(b)", "--shift", "soon"], "--shift is a time"),
        (vec!["missing.csv", "--trace", "V(b)"], "missing.csv was not opened"),
    ] {
        let r = run(&args);
        assert_eq!(r.code, 2, "{args:?}: {}", r.said());
        assert!(r.err.contains(word) && r.out.is_empty(), "{args:?}: {}", r.said());
    }
    // A file cut inside its first row has no sample: it is no pass.
    let r = run(&["cut.csv", "--trace", "V(b)", "--band", "0.1 V"]);
    assert!(r.code == 2 || r.code == 5, "{}", r.said());
    assert!(!r.out.contains("inside the band"), "{}", r.said());
}

// ---------------------------------------------------------------------------------------------------------------------
// Row 58: fit a curve to a capture: the time constant of a decay.

/// A capacitor of 220 nF discharging through 4.7 kΩ from 5 V: tau = R × C = 4.7e3 × 220e-9 = 1.034 ms, 0 to 8 ms every 10 µs,
/// read by an 8-bit scope at 1 V a division (31.25 mV a step).
fn discharge() -> String {
    (0..=800).fold("Time (s),CH1 (V)\n".to_string(), |s, k| {
        let t = f64::from(k) * 1e-5;
        s + &format!("{t:.6},{:.5}\n", ((5. * (-t / 1.034e-3).exp()) / 0.03125).round() * 0.03125)
    })
}

#[test]
fn fit_gives_the_time_constant_of_a_decay_and_holds_it_against_r_times_c() {
    let d = Dir::new("decay");
    d.file("dis.csv", &discharge());
    let fit = |extra: &[&str]| {
        let mut a = vec!["fit", "dis.csv", "--x", "Time (s)", "--y", "CH1 (V)", "--model", "exp", "--x-from", "0"];
        a.extend_from_slice(extra);
        voltage(&a, &d.0)
    };
    // With the right parts: tau is 1.034 ms to well under a percent (the data are exact but for the converter's steps),
    // inside R × C with 1 % and 5 %, and the exit code is 0.
    let ok = fit(&["--r", "4.7 kohm +- 1 %", "--c", "220 nF +- 5 %", "--to", "d.html", "--to", "d.xlsx"]);
    assert_eq!(ok.code, 0, "{}", ok.said());
    let tau = seconds(ok.out.split("tau = ").nth(1).unwrap_or_else(|| panic!("{}", ok.out)));
    assert!((tau - 1.034e-3).abs() < 0.015e-3, "tau {tau}: {}", ok.out);
    assert!(ok.out.contains("[agree]"), "{}", ok.out);
    // The numbers are in the workbook, in plain seconds: tau and the expected R x C.
    let rows = sheet_rows(&std::fs::read(d.0.join("d.xlsx")).unwrap(), "What the data give");
    let row = rows.iter().find(|r| r.values().any(|v| v.starts_with("tau"))).unwrap_or_else(|| panic!("{rows:?}"));
    let val = row.iter().find(|(k, _)| k.to_lowercase().starts_with("value")).map(|(_, v)| v.parse::<f64>().unwrap()).unwrap_or_else(|| panic!("{row:?}"));
    near(val, 1.034e-3, 0.015e-3, "tau in the workbook");
    assert!(std::fs::read_to_string(d.0.join("d.html")).unwrap().contains("R × C"));

    // A capacitor of half the value is a tau of 0.517 ms: the fit does not agree, and the exit code is 3.
    let wrong = fit(&["--r", "4.7 kohm +- 1 %", "--c", "100 nF +- 5 %"]);
    assert_eq!(wrong.code, 3, "{}", wrong.said());
    assert!(wrong.out.contains("[DISAGREE]"), "{}", wrong.out);
    // A tolerance that does not reach: 1.034 ms against 0.99 ms ± 0.5 % is 4 % off.
    assert_eq!(fit(&["--expect", "tau=0.99 ms ± 0.5 %"]).code, 3);
    assert_eq!(fit(&["--expect", "tau=1.034 ms ± 3 %"]).code, 0);
}

#[test]
fn fit_does_not_agree_for_a_decay_that_may_start_before_the_step_or_for_data_that_are_no_decay() {
    let d = Dir::new("decay-bad");
    // Not cut at the step: held to nothing, said so, exit 5.
    d.file("dis.csv", &discharge());
    let r = voltage(&["fit", "dis.csv", "--x", "Time (s)", "--y", "CH1 (V)", "--model", "exp", "--r", "4.7 kohm +- 1 %", "--c", "220 nF +- 5 %"], &d.0);
    assert_eq!(r.code, 5, "{}", r.said());
    assert!(r.out.contains("--x-from"), "{}", r.out);
    // A straight line is no decay: never agree.
    let line = (0..=800).fold("Time (s),CH1 (V)\n".to_string(), |s, k| s + &format!("{:.6},{:.5}\n", f64::from(k) * 1e-5, 5. - f64::from(k) * 1e-3));
    d.file("line.csv", &line);
    let r = voltage(&["fit", "line.csv", "--x", "Time (s)", "--y", "CH1 (V)", "--model", "exp", "--x-from", "0", "--expect", "tau=1.034 ms ± 5 %"], &d.0);
    assert!(r.code == 3 || r.code == 5, "{}", r.said());
    assert!(!r.out.contains("[agree]"), "{}", r.out);
    // Empty file, a header and no rows, a column that is not there, a column of words, and two points are refused: exit 2.
    d.file("empty.csv", "").file("head.csv", "Time (s),CH1 (V)\n").file("two.csv", "Time (s),CH1 (V)\n0,5\n0.001,1.8\n");
    let words = (0..50).fold("Time (s),CH1 (V)\n".to_string(), |s, k| s + &format!("{},high\n", f64::from(k) * 1e-5));
    d.file("words.csv", &words);
    for (file, y) in [("empty.csv", "CH1 (V)"), ("head.csv", "CH1 (V)"), ("dis.csv", "CH9"), ("words.csv", "CH1 (V)"), ("two.csv", "CH1 (V)")] {
        let r = voltage(&["fit", file, "--x", "Time (s)", "--y", y, "--model", "exp", "--x-from", "0", "--expect", "tau=1 ms"], &d.0);
        assert_eq!(r.code, 2, "{file}: {}", r.said());
        assert!(!r.out.contains("[agree]"), "{file}: {}", r.said());
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Row 89: noise, RMS and peak to peak with a bandwidth limit (`bandwidth 1 kHz` in the limits).
//
// The filter is ONE POLE, first order: the RC circuit with its -3 dB point at the bandwidth, worked out with the trapezoid
// rule. For a sine of frequency f sampled every dt, its gain is 1 / sqrt(1 + (tan(pi f dt) / (pi fc dt))^2).

fn sine(f: f64, dt: f64, ms: f64) -> String {
    let n = (ms * 1e-3 / dt).round() as i64;
    (0..=n).fold("Time (s),CH1 (V)\n".to_string(), |s, k| {
        let t = k as f64 * dt;
        s + &format!("{t:.9},{:.9}\n", (std::f64::consts::TAU * f * t).sin())
    })
}

/// The `value` of the limits of a `voltage bench --json` run, in the order of the limits.
fn values(r: &Ran) -> Vec<(Option<f64>, String)> {
    let j: serde_json::Value = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("{e}: {}", r.said()));
    j["limits"].as_array().unwrap().iter().map(|l| (l["value"].as_f64(), l["verdict"].as_str().map_or_else(|| l["answer"].as_str().unwrap_or("").to_string(), String::from))).collect()
}

/// By hand: a sine of 1 V peak at 1 kHz has an RMS of 0.7071 V and 2 V peak to peak. Through the one pole at 1 kHz its gain
/// is 1/sqrt(2) (1 / sqrt(1 + 1.0000066) = 0.707106 x (1 - 1.6e-6) for dt = 1 us): RMS 0.5000 V, peak to peak 1.4142 V. Its highest
/// stays 1.0 V: the bandwidth limit is on RMS and peak to peak only, and the report says so.
#[test]
fn a_bandwidth_limit_takes_the_rms_and_peak_to_peak_of_a_sine_through_one_pole() {
    let d = Dir::new("bw-sine");
    d.file("a.csv", &sine(1e3, 1e-6, 20.));
    let limits = "CH1 rms <= 0.6 V\nCH1 rms <= 0.45 V\nCH1 pk-pk <= 1.5 V\nCH1 highest <= 1.1 V\n";
    d.file("limits.txt", &format!("bandwidth 1 kHz\n{limits}"));
    let r = voltage(&["bench", ".", "--json", "--to", "r.html", "--to", "r.xlsx"], &d.0);
    assert_eq!(r.code, 3, "{}", r.said());
    let v = values(&r);
    near(v[0].0.unwrap(), 0.5, 1e-3, "rms through the pole");
    near(v[2].0.unwrap(), 2f64.sqrt(), 1e-3, "peak to peak through the pole");
    near(v[3].0.unwrap(), 1.0, 1e-3, "highest is of the raw samples");
    let page = std::fs::read_to_string(d.0.join("r.html")).unwrap();
    assert!(page.contains("Bandwidth limit") && page.contains("first-order low-pass") && page.contains("one pole"), "{page}");
    let rows = sheet_rows(&std::fs::read(d.0.join("r.xlsx")).unwrap(), "Limits");
    assert_eq!(rows.iter().map(|r| r["Result"].as_str()).collect::<Vec<_>>(), ["PASS", "FAIL", "PASS", "PASS"]);
    near(num(&rows[0], "Margin"), 0.1, 1e-3, "margin of the rms");
    near(num(&rows[1], "Margin"), -0.05, 1e-3, "margin of the rms that is over");
    // Without the line the same limits are held on the raw samples: 0.7071 V is over 0.6 V and 2 V is over 1.5 V.
    d.file("limits.txt", limits);
    let raw = voltage(&["bench", ".", "--json"], &d.0);
    let w = values(&raw);
    near(w[0].0.unwrap(), 0.5f64.sqrt(), 1e-3, "rms of the raw sine");
    near(w[2].0.unwrap(), 2., 1e-3, "peak to peak of the raw sine");
    assert_eq!(raw.code, 3);
    assert!(!raw.out.contains("bandwidth_hz\": 1000"), "{}", raw.out);
}

/// 10 kHz through one pole at 1 kHz: the analog gain is 1/sqrt(1 + 100) = 0.099504 and with dt = 1 us the sampled one is
/// 1/sqrt(1 + (tan(pi 0.01) / (pi 0.001))^2) = 1/sqrt(1 + 100.0658) = 0.099468. RMS = gain / sqrt(2) = 0.070334 V.
#[test]
fn a_sine_ten_times_the_bandwidth_is_taken_down_by_the_gain_of_one_pole() {
    let d = Dir::new("bw-ten");
    d.file("a.csv", &sine(1e4, 1e-6, 20.)).file("limits.txt", "bandwidth 1 kHz\nCH1 rms <= 0.2 V\n");
    let r = voltage(&["bench", ".", "--json"], &d.0);
    assert_eq!(r.code, 0, "{}", r.said());
    near(values(&r)[0].0.unwrap(), 0.070334, 3e-4, "rms of 10 kHz through one pole at 1 kHz");
}

/// White noise, uniform between -0.1 V and 0.1 V (sigma = 0.2 / sqrt(12) = 0.057735 V), every 10 us. The trapezoid one pole at
/// 1 kHz has a = pi fc dt = 0.0314159 and passes a / (1 + a) = 0.030453 of the variance, so an RMS of 0.057735 x 0.17451 =
/// 0.010075 V. Four hundred independent values in a capture make the estimate good to about 5 %, so it is held to 12 %.
#[test]
fn a_bandwidth_limit_takes_the_noise_of_a_capture_down_by_the_square_root_of_its_share_of_the_band() {
    let d = Dir::new("bw-noise");
    let mut z = 12345u64;
    let mut next = move || {
        z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = z;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    };
    let text = (0..=10_000).fold("Time (s),CH1 (V)\n".to_string(), |s, k| s + &format!("{:.7},{:.6}\n", k as f64 * 1e-5, (next() - 0.5) * 0.2));
    d.file("n.csv", &text).file("limits.txt", "bandwidth 1 kHz\nCH1 rms <= 0.02 V\n");
    let r = voltage(&["bench", ".", "--json"], &d.0);
    assert_eq!(r.code, 0, "{}", r.said());
    near(values(&r)[0].0.unwrap(), 0.010075, 0.0012, "noise rms in 1 kHz");
    // The RMS of the raw samples is sigma: the capture is its samples, and a straight line between two of them is no measure.
    d.file("limits.txt", "CH1 rms <= 0.02 V\n");
    let raw = voltage(&["bench", ".", "--json"], &d.0);
    near(values(&raw)[0].0.unwrap(), 0.057735, 0.003, "noise rms over the whole band");
    assert_eq!(raw.code, 3, "{}", raw.said());
}

/// Nothing is guessed: a bandwidth that is no frequency refuses the list; a capture too short for the filter to settle, a
/// capture without time and a bandwidth in millihertz are not checked, and none passes.
#[test]
fn a_bandwidth_that_cannot_be_applied_is_refused_or_not_checked_and_never_passed() {
    for bad in ["bandwidth 0 Hz", "bandwidth -5 kHz", "bandwidth 20 V", "bandwidth fast", "bandwidth 1e999 Hz", "bandwidth 20 MHz 3"] {
        let d = Dir::new("bw-bad");
        d.file("a.csv", &sine(1e3, 1e-6, 20.)).file("limits.txt", &format!("{bad}\nCH1 rms <= 0.6 V\n"));
        let r = voltage(&["bench", "."], &d.0);
        assert_eq!(r.code, 2, "{bad}: {}", r.said());
        assert!(r.err.contains("bandwidth") && r.out.is_empty(), "{bad}: {}", r.said());
    }
    // 2 ms is shorter than the 2 x 8 time constants (2.55 ms) that 1 kHz needs.
    let d = Dir::new("bw-short");
    d.file("a.csv", &sine(1e3, 1e-6, 2.)).file("limits.txt", "bandwidth 1 kHz\nCH1 rms <= 0.6 V\n");
    let r = voltage(&["bench", "."], &d.0);
    assert_eq!(r.code, 5, "{}", r.said());
    assert!(r.out.contains("[not checked]") && r.out.contains("for the filter to settle") && !r.out.contains("[PASS]"), "{}", r.out);
    // mHz is a thousandth of a hertz and not 1 MHz: the 20 ms capture is far too short for it.
    d.file("limits.txt", "bandwidth 1 mHz\nCH1 rms <= 0.6 V\n");
    let r = voltage(&["bench", "."], &d.0);
    assert_eq!(r.code, 5, "{}", r.said());
    // A column that counts samples has no time: no bandwidth to apply it to.
    let d = Dir::new("bw-untimed");
    d.file("a.csv", "CH1 (V)\n0.1\n-0.1\n0.2\n-0.2\n0.1\n-0.1\n0.2\n-0.2\n").file("limits.txt", "bandwidth 1 kHz\nCH1 rms <= 0.6 V\n");
    let r = voltage(&["bench", "."], &d.0);
    assert_eq!(r.code, 5, "{}", r.said());
    assert!(!r.out.contains("[PASS]"), "{}", r.out);
}

// ---------------------------------------------------------------------------------------------------------------------
// Row 4: pick standard resistor values and their tolerance, E24 and E96, for a value that is free (`voltage calc resistor`).

fn calc_json(args: &[&str]) -> (i32, serde_json::Value, String) {
    let d = std::env::temp_dir();
    let (head, tail): (&[&str], &[&str]) = (&["calc", "resistor"], &["--json"]);
    let r = voltage(&[head, args, tail].concat(), &d);
    (r.code, serde_json::from_str(&r.out).unwrap_or(serde_json::Value::Null), r.said())
}

fn picked(j: &serde_json::Value) -> Vec<(String, f64, String)> {
    j["outputs"].as_array().unwrap().iter().map(|o| (o["name"].as_str().unwrap().to_string(), o["value"].as_f64().unwrap(), o["note"].as_str().unwrap_or("").to_string())).collect()
}

/// 4321 Ω by hand, from the IEC 60063 lists: E96 has 4.32, E24 has 4.3 and 4.7, E12 has 4.7 and 3.9.
///   E96 (1 %):  4320 Ω, 4320 / 4321 - 1 = -0.0231 %
///   E24 (5 %):  4300 Ω (ratio 0.99514 against 1.0877 for 4700), -0.4864 %
///   E12 (10 %): 4700 Ω (ratio 1.0877 against 4321 / 3900 = 1.1079), +8.7712 %
#[test]
fn calc_resistor_gives_the_standard_value_and_the_tolerance_of_its_series() {
    let (code, j, said) = calc_json(&["value=4321"]);
    assert_eq!(code, 0, "{said}");
    let p = picked(&j);
    assert_eq!(p.iter().map(|x| (x.0.as_str(), x.1)).collect::<Vec<_>>(), [("Nearest of E96, 1 %", 4320.), ("Nearest of E24, 5 %", 4300.), ("Nearest of E12, 10 %", 4700.)], "{said}");
    assert_eq!(p.iter().map(|x| x.2.as_str()).collect::<Vec<_>>(), ["-0.02 % from what you want", "-0.49 % from what you want", "+8.77 % from what you want"]);
    // In words, as a person reads it, and the same with a prefix.
    let r = voltage(&["calc", "resistor", "value=4.321k"], &std::env::temp_dir());
    assert_eq!(r.code, 0, "{}", r.said());
    assert!(r.out.contains("4.32 kΩ") && r.out.contains("4.3 kΩ") && r.out.contains("4.7 kΩ") && r.out.contains("E96, 1 %") && r.out.contains("E24, 5 %"), "{}", r.out);
}

/// A value that is in a series is itself, to the last digit: 4.75 k is in E96 (and not in E24, where 4.7 k is the nearest, +1.06 %
/// away from 4.75 k? No: 4700 / 4750 - 1 = -1.0526 %). 9.9 k is closer to 10 k (ratio 1.0101) than to 9.76 k (1.0143), in E96,
/// and the next decade is a value of every series: 10 k.
#[test]
fn calc_resistor_keeps_a_value_that_is_in_the_series_and_crosses_to_the_next_decade() {
    let (_, j, said) = calc_json(&["value=4.75k"]);
    let p = picked(&j);
    assert_eq!((p[0].1, p[0].2.as_str()), (4750., "+0.00 % from what you want"), "{said}");
    assert_eq!((p[1].1, p[1].2.as_str()), (4700., "-1.05 % from what you want"), "{said}");
    let (_, j, said) = calc_json(&["value=9.9k"]);
    assert_eq!(picked(&j).iter().map(|x| x.1).collect::<Vec<_>>(), [10_000., 10_000., 10_000.], "{said}");
    // The very small and the very large are still in a series.
    let (code, j, said) = calc_json(&["value=1e-3"]);
    assert_eq!(code, 0, "{said}");
    assert_eq!(picked(&j)[0].1, 1e-3, "{said}");
    let (code, j, said) = calc_json(&["value=2.2e12"]);
    assert_eq!(code, 0, "{said}");
    assert_eq!(picked(&j)[1].1, 2.2e12, "{said}");
}

/// A value that cannot be a resistor, or is not a number, is refused with exit 2 and picks nothing.
#[test]
fn calc_resistor_refuses_what_is_no_resistor() {
    for bad in ["value=0", "value=-4.7k", "value=nan", "value=inf", "value=-inf", "value=", "value=abc", "value=1e400", "value=4.7k,5k", "value=4.7kV", "value=4.7k Hz"] {
        let (code, j, said) = calc_json(&[bad]);
        assert_eq!(code, 2, "{bad}: {said}");
        assert!(j.is_null() && !said.contains("Nearest of"), "{bad}: {said}");
    }
    let (code, _, said) = calc_json(&["value=4.7k", "value=5k"]);
    assert_eq!(code, 2, "{said}");
    let (code, _, said) = calc_json(&["colour=red"]);
    assert_eq!(code, 2, "{said}");
}

// ---------------------------------------------------------------------------------------------------------------------
// Row 89, near the sample rate: the two ways of working the pole out bracket the truth for noise.
// White noise of sigma s, one pole at fs/10: the trapezoid reads LOW, 0.489 s (a / (1 + a) with a = pi / 10 = 0.31416, square
// root); the exact step reads HIGH, 0.5516 s ((1 - p) / (1 + p) with p = e^(-2 pi / 10) = 0.5335, square root); the analog
// pole up to half the sample rate is 0.524 s. Uniform noise of +-0.1 V has s = 0.2 / sqrt(12) = 0.057735 V: 0.02823 V and 0.03185 V.

fn white(dt: f64, n: i64, seed: u64) -> String {
    let mut z = seed;
    let mut next = move || {
        z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = z;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    };
    (0..=n).fold("Time (s),CH1 (V)\n".to_string(), |s, k| s + &format!("{:.9},{:.6}\n", k as f64 * dt, (next() - 0.5) * 0.2))
}

fn noise_run(limit: &str, bw: &str, text: &str) -> (Ran, Option<f64>, String) {
    let d = Dir::new("bw-near");
    d.file("n.csv", text).file("limits.txt", &format!("bandwidth {bw}\nCH1 rms {limit}\n"));
    let r = voltage(&["bench", ".", "--json"], &d.0);
    let j: serde_json::Value = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("{e}: {}", r.said()));
    let (v, a) = (j["limits"][0]["value"].as_f64(), j["limits"][0]["verdict"].as_str().unwrap_or("").to_string());
    (r, v, a)
}

#[test]
fn near_the_sample_rate_the_higher_of_two_ways_is_shown_and_a_limit_between_them_is_not_called() {
    let text = white(1e-5, 20_000, 99);
    let (r, v, a) = noise_run("<= 0.03 V", "10 kHz", &text);
    // Shown: the higher, 0.03185 V (the sample's own estimate is good to about 2 %). Between the two (0.0282 and 0.0319): not checked.
    near(v.unwrap(), 0.03185, 0.0010, "the higher way");
    assert_eq!((a.as_str(), r.code), ("Not checked", 5), "{}", r.said());
    assert!(r.out.contains("two ways"), "{}", r.out);
    // Above both is a pass, below both a fail.
    let (r, _, a) = noise_run("<= 0.06 V", "10 kHz", &text);
    assert_eq!((a.as_str(), r.code), ("PASS", 0), "{}", r.said());
    let (r, _, a) = noise_run("<= 0.02 V", "10 kHz", &text);
    assert_eq!((a.as_str(), r.code), ("FAIL", 3), "{}", r.said());
}

#[test]
fn a_bandwidth_above_a_quarter_of_the_sample_rate_is_not_checked_with_the_most_it_can_hold() {
    let text = white(1e-5, 20_000, 7);
    // 100 kHz sampled: a quarter is 25 kHz. fs/2 is 50 kHz and ten times fs is 1 MHz: refused. 20 kHz is held.
    for bw in ["50 kHz", "1 MHz", "30 kHz"] {
        let (r, v, a) = noise_run("<= 0.06 V", bw, &text);
        assert_eq!((v, a.as_str(), r.code), (None, "Not checked", 5), "{bw}: {}", r.said());
        assert!(r.out.contains("sampled too slowly for this bandwidth") && r.out.contains("at most 25"), "{bw}: {}", r.out);
    }
    let (r, v, _) = noise_run("<= 0.06 V", "20 kHz", &text);
    assert!(v.is_some() && !r.out.contains("sampled too slowly"), "{}", r.said());
}

/// Steps of 8 and 12 us in turn (10 us on average, 12 us the largest, so a quarter of the rate is 20.83 kHz): a 1 kHz sine of 1 V
/// through a 1 kHz pole is still 0.5000 V of RMS; 21 kHz is refused because of the largest step and 20 kHz is held.
#[test]
fn uneven_steps_count_by_the_largest_and_a_sine_still_has_its_hand_value() {
    let mut t = 0.;
    let mut text = "Time (s),CH1 (V)\n".to_string();
    for k in 0..20_000 {
        text += &format!("{t:.9},{:.9}\n", (std::f64::consts::TAU * 1000.37 * t).sin());
        t += if k % 2 == 0 { 8e-6 } else { 12e-6 };
    }
    let (r, v, a) = noise_run("<= 0.6 V", "1 kHz", &text);
    near(v.unwrap(), 0.5, 3e-3, "rms of the sine through one pole, uneven steps");
    assert_eq!((a.as_str(), r.code), ("PASS", 0), "{}", r.said());
    let (r, v, _) = noise_run("<= 0.6 V", "21 kHz", &text);
    assert!(v.is_none() && r.out.contains("sampled too slowly"), "{}", r.said());
    let (r, v, _) = noise_run("<= 0.6 V", "20 kHz", &text);
    assert!(v.is_some() && !r.out.contains("sampled too slowly"), "{}", r.said());
}

// ---------------------------------------------------------------------------------------------------------------------
// The example captures that ship in the repository (made up, said so in their README; there is no real scope file here).

fn example(name: &str, cut: bool) -> (Dir, Ran) {
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join(name);
    let d = Dir::new(&format!("ex-{name}-{cut}"));
    for e in std::fs::read_dir(&from).unwrap().map(|e| e.unwrap()).filter(|e| e.path().extension().is_some_and(|x| x == "csv" || x == "txt")) {
        d.file(&e.file_name().to_string_lossy(), &std::fs::read_to_string(e.path()).unwrap());
    }
    if cut {
        // The last number is cut in the middle: its row ends with "0.0" and half of the value is gone, no line break.
        let t = std::fs::read_to_string(d.0.join("capture.csv")).unwrap();
        let t = t.trim_end();
        d.file("capture.csv", &t[..t.len() - 2]);
    }
    let r = voltage(&["bench", "."], &d.0);
    (d, r)
}

#[test]
fn the_clock_and_reset_example_gives_its_readme_answers_whole_and_none_of_them_pass_when_cut() {
    let (_d, r) = example("clock-reset", false);
    assert_eq!(r.code, 3, "{}", r.said());
    let line = |what: &str| r.out.lines().find(|l| l.contains(what)).unwrap_or_else(|| panic!("no {what}: {}", r.out)).to_string();
    assert!(line("start-up is 1.05 ms").starts_with("[PASS]") && line("amplitude is 2.90 V").starts_with("[PASS]"), "{}", r.out);
    assert!(line("release is 600").starts_with("[FAIL]") && line("no 1V2").starts_with("[not"), "{}", r.out);
    let (_c, cut) = example("clock-reset", true);
    assert!(!cut.out.contains("[PASS]") || cut.out.contains("cut"), "a capture cut in its last number still passes: {}", cut.said());
    assert_ne!(cut.code, 0, "{}", cut.said());
}
