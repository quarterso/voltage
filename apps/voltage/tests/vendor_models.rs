//! Vendor models against ngspice. Each circuit in tests/models/ reads a model file beside it (`.include`, or `.lib FILE
//! SECTION`), and ngspice 45.2 worked the same text out: its `-b` output is kept as NAME.ngspice.txt. The fixture test
//! holds Voltage against those files with the tolerances below; the live test does the same against an ngspice that is
//! on the PATH, and skips when there is none. RESULT.md in tests/models says how far apart the two are.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use quarter_spice::{Circuit, Plot, run};

/// NAME, absolute tolerance for a voltage, absolute tolerance for a current, relative tolerance. A difference is a failure
/// when it is over `abs + rel * |ngspice|`. They are stated here and nowhere else.
///
/// Circuits with the name of a drawing are worked out by ngspice with its own defaults (RELTOL 1e-3), and are held to
/// that: 1e-3 of the value. The ones that end in `_tight` are the same circuits with RELTOL 1e-9 and the other limits
/// down, and they show that Voltage is where a converged ngspice is, to 1e-5 of the value.
const CIRCUITS: &[(&str, f64, f64, f64)] = &[
    ("opamp_noninv", 1e-5, 1e-9, 1e-3),
    ("opamp_noninv_tight", 2e-6, 1e-9, 1e-5),
    ("diode_iv", 1e-5, 1e-9, 1e-3),
    ("diode_iv_tight", 2e-6, 1e-9, 1e-5),
    // Options in the file: RELTOL 1e-6, steps of 2 us. The reference is converged.
    ("rectifier", 1e-3, 1e-9, 1e-3),
    // The same circuit with ngspice's own defaults. ngspice is 3.3e-2 V from its own converged answer there (RESULT.md), so
    // this one is held only to 6e-2 V: it shows the size of ngspice's step error, and is not a claim about Voltage.
    ("rectifier_default", 6e-2, 1e-9, 1e-2),
    ("bjt_bias", 1e-5, 1e-9, 1e-3),
    ("bjt_bias_tight", 2e-6, 1e-9, 1e-5),
    ("mosfet_switch", 1e-5, 1e-9, 1e-3),
    ("mosfet_switch_tight", 2e-6, 1e-9, 1e-5),
    ("func_subckt", 1e-6, 1e-9, 1e-6),
    ("zener_reg", 1e-5, 1e-9, 1e-3),
    ("zener_reg_tight", 2e-6, 1e-9, 1e-5),
];

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/models")
}

/// What ngspice -b printed: a column for each name, `vcc#branch` as `i(vcc)`, and the rows.
struct Table {
    x: Vec<f64>,
    cols: Vec<(String, Vec<f64>)>,
}

fn read_ngspice(text: &str) -> Table {
    // Blocks of columns: ngspice breaks a wide table in pieces, and prints the head again on each page.
    let mut blocks: Vec<(Vec<String>, Vec<Vec<f64>>)> = vec![];
    let mut now: Option<usize> = None;
    for l in text.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        if w.first() == Some(&"Index") {
            let names: Vec<String> = w[1..].iter().map(|n| n.to_lowercase()).collect();
            now = Some(match blocks.iter().position(|b| b.0 == names) {
                Some(i) => i,
                None => {
                    blocks.push((names.clone(), vec![vec![]; names.len()]));
                    blocks.len() - 1
                }
            });
            continue;
        }
        let Some(i) = now else { continue };
        let numbers: Vec<f64> = w.iter().filter_map(|t| t.parse().ok()).collect();
        if !w.is_empty() && numbers.len() == w.len() && w[0].parse::<usize>().is_ok() && w.len() == blocks[i].0.len() + 1 {
            for (k, v) in numbers[1..].iter().enumerate() {
                blocks[i].1[k].push(*v);
            }
        } else if !w.is_empty() && !l.starts_with('-') {
            now = None;
        }
    }
    assert!(!blocks.is_empty(), "ngspice printed no table:\n{text}");
    let x = blocks[0].1[0].clone();
    let mut cols = vec![];
    for (names, rows) in &blocks {
        assert_eq!(rows[0].len(), x.len(), "the blocks of one table have as many rows");
        for (n, r) in names.iter().zip(rows).skip(1) {
            let n = n.strip_suffix("#branch").map_or(n.clone(), |b| format!("i({b})"));
            cols.push((n, r.clone()));
        }
    }
    Table { x, cols }
}

fn voltage(name: &str) -> Plot {
    let d = dir();
    let text = std::fs::read_to_string(d.join(format!("{name}.cir"))).unwrap();
    let files = voltage::work::beside(&d);
    let c = Circuit::parse(&text, &files).unwrap_or_else(|f| panic!("{name}: {f:?}"));
    run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{name}: {f:?}")).pop().unwrap()
}

fn at(x: &[f64], y: &[f64], t: f64) -> f64 {
    let i = x.partition_point(|v| *v < t).clamp(1, x.len() - 1);
    let (a, b) = (x[i - 1], x[i]);
    if a == b { y[i - 1] } else { y[i - 1] + (y[i] - y[i - 1]) * (t - a) / (b - a) }
}

struct Diff {
    col: String,
    abs: f64,
    over: f64,
    at: f64,
    want: f64,
}

/// Voltage against ngspice at ngspice's own points: the largest difference of each column, and how far over the
/// tolerance the worst one is (a negative number is room to spare).
fn compare(name: &str, p: &Plot, n: &Table) -> Vec<Diff> {
    let c = CIRCUITS.iter().find(|c| c.0 == name).unwrap();
    n.cols
        .iter()
        .map(|(col, want)| {
            let s = p.get(col).unwrap_or_else(|| panic!("{name}: Voltage has no {col}, it has {:?}", p.series.iter().map(|s| &s.name).collect::<Vec<_>>()));
            let mut d = Diff { col: col.clone(), abs: 0., over: f64::MIN, at: 0., want: 0. };
            for (t, w) in n.x.iter().zip(want) {
                let got = at(&p.x, &s.values, *t);
                let diff = (got - w).abs();
                if diff > d.abs {
                    (d.abs, d.at, d.want) = (diff, *t, *w);
                }
                d.over = d.over.max(diff - (if col.starts_with("i(") { c.2 } else { c.1 } + c.3 * w.abs()));
            }
            d
        })
        .collect()
}

fn hold(name: &str, ngspice: &str) -> Result<(), String> {
    let (cir, rows) = (name, std::env::var("VOLTAGE_ROWS").is_ok());
    let (p, n) = (voltage(cir), read_ngspice(ngspice));
    if rows {
        for (col, want) in &n.cols {
            for (t, w) in n.x.iter().zip(want) {
                eprintln!("ROW {name} {col} x={t:.6e} ngspice={w:.8e} voltage={:.8e}", at(&p.x, &p.get(col).unwrap().values, *t));
            }
        }
    }
    let diffs = compare(name, &p, &n);
    for d in &diffs {
        eprintln!("{name:14} {:10} largest difference {:.3e} at {:.4e} (ngspice {:.6e}){}", d.col, d.abs, d.at, d.want, if d.over > 0. { "  OVER THE TOLERANCE" } else { "" });
    }
    let bad: Vec<&Diff> = diffs.iter().filter(|d| d.over > 0.).collect();
    if bad.is_empty() { Ok(()) } else { Err(format!("{name}: {} of {} columns are over the tolerance: {}", bad.len(), diffs.len(), bad.iter().map(|d| d.col.as_str()).collect::<Vec<_>>().join(", "))) }
}

#[test]
fn voltage_holds_with_the_ngspice_output_that_is_kept() {
    let mut wrong = vec![];
    for (name, ..) in CIRCUITS {
        let kept = std::fs::read_to_string(dir().join(format!("{name}.ngspice.txt"))).unwrap_or_else(|e| panic!("{name}.ngspice.txt: {e}"));
        wrong.extend(hold(name, &kept).err());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn voltage_holds_with_the_ngspice_on_this_machine_when_there_is_one() {
    let version = std::process::Command::new("ngspice").arg("--version").output();
    if version.is_err() {
        eprintln!("skipped: there is no ngspice on the PATH");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("voltage-ngspice-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    for f in std::fs::read_dir(dir()).unwrap().flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        if n.ends_with(".cir") || n.ends_with(".lib") || n.ends_with(".inc") {
            std::fs::copy(f.path(), tmp.join(&n)).unwrap();
        }
    }
    let mut wrong = vec![];
    for (name, ..) in CIRCUITS {
        let cir = name;
        let out = std::process::Command::new("ngspice").current_dir(&tmp).args(["-b", &format!("{cir}.cir")]).output().unwrap();
        wrong.extend(hold(name, &String::from_utf8_lossy(&out.stdout)).err());
    }
    std::fs::remove_dir_all(&tmp).ok();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn the_window_says_which_file_and_which_models_a_drawing_used() {
    use quarter_schematic::{Item, Placed, Sheet};
    let mut s = Sheet::default();
    for (k, (sym, name, value, nets)) in [("voltage", "V1", "3", ["a", "0"]), ("res", "R1", "1k", ["a", "d"]), ("diode", "D1", "1N4148", ["d", "0"])].iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    s.items.push(Item::Text { at: (0, 400), text: ".lib discrete.lib DIODE\n.op".into(), command: true, look: "Left 2".into() });
    let a = voltage::work::work(&s, "models", Some(&dir()), &AtomicBool::new(false));
    assert!(a.faults.is_empty(), "{:?}\n{}", a.faults, a.netlist);
    let say = a.models.join(" ");
    assert!(say.contains("discrete.lib") && say.contains("model 1N4148 (D, line"), "{say}");
    // The model of the file is the one that ran: the library of Voltage does not add its own 1N4148 beside it.
    assert_eq!(a.netlist.matches(".model 1N4148").count(), 0, "{}", a.netlist);
    let op = a.plots.iter().find(|p| p.title == "Operating point").unwrap();
    let vd = op.get("V(d)").unwrap().values[0];
    assert!((0.55..0.70).contains(&vd), "{vd}");
}

#[test]
fn a_refusal_of_a_model_is_said_in_the_answer_of_the_drawing() {
    use quarter_schematic::{Item, Placed, Sheet};
    let mut s = Sheet::default();
    for (k, (sym, name, value, nets)) in [("voltage", "V1", "3", ["a", "0"]), ("res", "R1", "1k", ["a", "d"]), ("diode", "D1", "DL3", ["d", "0"])].iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    s.items.push(Item::Text { at: (0, 400), text: ".model DL3 D(LEVEL=3 IS=1e-14)\n.op".into(), command: true, look: "Left 2".into() });
    let a = voltage::work::work(&s, "models", None, &AtomicBool::new(false));
    assert!(a.plots.is_empty(), "no answer is given");
    assert!(a.faults.iter().any(|f| f.text.contains("Not checked") && f.text.contains("level 3")), "{:?}", a.faults);
}

#[test]
fn the_example_drawings_run_and_say_which_files_they_read() {
    let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/vendor-models");
    let run = |file: &str| {
        let s = quarter_schematic::Sheet::read(&std::fs::read(d.join(file)).unwrap()).unwrap();
        let a = voltage::work::work(&s, file, Some(&d), &AtomicBool::new(false));
        assert!(a.faults.is_empty(), "{file}: {:?}\n{}", a.faults, a.netlist);
        a
    };
    let a = run("inverting-amp.asc");
    let out = a.plots[0].get("V(out)").unwrap().values[0];
    assert!((-1.05..-0.95).contains(&out), "gain -10 of 0.1 V: {out}");
    assert!(a.models.join(" ").contains("ua741.lib") && a.models.join(" ").contains("subcircuit ua741"), "{:?}", a.models);
    let a = run("bjt-bias.asc");
    let vb = a.plots[0].get("V(b)").unwrap().values[0];
    assert!((1.9..2.0).contains(&vb), "{vb}");
    assert!(a.models.join(" ").contains("discrete.lib") && a.models.join(" ").contains("Q2N3904"), "{:?}", a.models);
}
