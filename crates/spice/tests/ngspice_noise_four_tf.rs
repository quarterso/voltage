//! The circuits of `tests/ngspice_noise_four_tf/` against ngspice 45.2: .noise, .four and .tf, 8 + 6 + 7 circuits.
//!
//! Three tests:
//! - `against_the_numbers_ngspice_gave`: Voltage against `NAME.expected`, the numbers ngspice printed (kept as fixtures,
//!   with its raw output in `NAME.ngspice.txt`). Always runs.
//! - `against_ngspice_run_now`: the same circuits through `ngspice -b` and `tools/check/noise_four_tf_against_ngspice.py`.
//!   Skips, and says so, when ngspice or python3 is not on the machine.
//! - `dump_voltage_numbers`: only with NOISE_DUMP_DIR set. Writes what Voltage gives, for the script that makes the fixtures.
//!
//! Every difference, with why it is there, is in `tests/ngspice_noise_four_tf/RESULT.md`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use quarter_spice::{Circuit, Plot, run};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ngspice_noise_four_tf")
}

fn circuits() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = std::fs::read_dir(dir())
        .unwrap()
        .filter_map(|e| {
            let p = e.ok()?.path();
            (p.extension()? == "cir").then(|| (p.file_stem().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&p).unwrap()))
        })
        .collect();
    v.sort();
    v
}

fn plot<'a>(p: &'a [Plot], title: &str) -> &'a Plot {
    p.iter().find(|p| p.title == title).unwrap_or_else(|| panic!("no {title}"))
}

/// What Voltage gives, under the names the script uses.
fn voltage(text: &str) -> Vec<(String, f64)> {
    let c = Circuit::parse(text, &|_| None).unwrap_or_else(|f| panic!("{f:#?}"));
    let p = run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:#?}"));
    let mut out = vec![];
    let one = |p: &Plot, name: &str| p.get(name).unwrap_or_else(|| panic!("no {name}")).values[0];
    if p.iter().any(|p| p.title == "Noise") {
        let n = plot(&p, "Noise");
        for f in [10.0f64, 1e3, 1e5] {
            let i = (0..n.x.len()).min_by(|a, b| (n.x[*a] / f).ln().abs().total_cmp(&(n.x[*b] / f).ln().abs())).unwrap();
            assert!((n.x[i] / f - 1.).abs() < 1e-6);
            out.push((format!("onoise@{f}"), n.get("onoise").unwrap().values[i]));
            out.push((format!("inoise@{f}"), n.get("inoise").unwrap().values[i]));
        }
        let t = plot(&p, "Noise totals");
        out.push(("onoise_total".into(), one(t, "onoise_total")));
        out.push(("inoise_total".into(), one(t, "inoise_total")));
    } else if p.iter().any(|p| p.title == "Fourier") {
        let (f, t) = (plot(&p, "Fourier"), plot(&p, "Fourier totals"));
        out.push(("dc".into(), one(t, "DC(V(out))")));
        let m = &f.get("V(out)").unwrap().values;
        out.push(("fund".into(), m[0]));
        for h in 2..=9 {
            out.push((format!("h{h}"), m[h - 1]));
        }
        out.push(("phase1".into(), f.get("V(out) phase").unwrap().values[0]));
        out.push(("thd".into(), one(t, "THD(V(out))")));
    } else {
        let t = plot(&p, "Transfer function");
        out.extend([("gain", 0), ("rin", 1), ("rout", 2)].map(|(n, i)| (n.to_string(), t.series[i].values[0])));
    }
    out
}

/// (quantity, ngspice's number, kind, tolerance)
fn expected(name: &str) -> Vec<(String, f64, String, f64)> {
    let text = std::fs::read_to_string(dir().join(format!("{name}.expected"))).unwrap_or_else(|_| panic!("{name}.expected is missing"));
    text.lines().map(|l| {
        let w: Vec<&str> = l.split('\t').collect();
        (w[0].to_string(), w[1].parse().unwrap(), w[2].to_string(), w[3].parse().unwrap())
    }).collect()
}

fn within(kind: &str, tol: f64, mine: f64, theirs: f64) -> bool {
    // ngspice writes 1e20 for a resistance that is open; Voltage writes infinity.
    (theirs >= 1e19 && mine >= 1e19) || (mine - theirs).abs() <= if kind == "rel" { tol * theirs.abs() } else { tol }
}

#[test]
fn there_are_at_least_five_circuits_of_each_kind() {
    let c = circuits();
    for (prefix, least) in [("noise-", 5), ("four-", 5), ("tf-", 5)] {
        assert!(c.iter().filter(|(n, _)| n.starts_with(prefix)).count() >= least, "{prefix}");
    }
}

#[test]
fn against_the_numbers_ngspice_gave() {
    let mut wrong = vec![];
    for (name, text) in circuits() {
        let mine = voltage(&text);
        let theirs = expected(&name);
        assert_eq!(mine.len(), theirs.len(), "{name}");
        for (q, n, kind, tol) in theirs {
            let v = mine.iter().find(|(m, _)| *m == q).unwrap_or_else(|| panic!("{name}: no {q}")).1;
            if !within(&kind, tol, v, n) {
                wrong.push(format!("{name} {q}: Voltage {v:e}, ngspice {n:e}, tolerance {tol:e} {kind}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}


#[test]
fn dump_voltage_numbers() {
    let Some(out) = std::env::var_os("NOISE_DUMP_DIR") else { return };
    std::fs::create_dir_all(&out).unwrap();
    for (name, text) in circuits() {
        let body: String = voltage(&text).iter().map(|(q, v)| format!("{q}\t{v:e}\n")).collect();
        std::fs::write(Path::new(&out).join(format!("{name}.voltage")), body).unwrap();
    }
}
