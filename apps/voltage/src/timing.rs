//! `voltage timing PATHS.csv [--sync SYNCS.csv] [--logic LOGIC.csv]` (row 155): setup and hold of the paths between flip-flops or
//! chips, how often a synchronizer fails, and logic that can glitch, from the numbers of the data sheets.
//!
//! Skew is the arrival of the clock at the receiver less its arrival at the sender. Setup: cycles x period + least skew - jitter
//! - (latest clock to out + longest delay + setup). Hold, at the same edge: earliest clock to out + shortest delay - hold - most
//! skew. A number that is missing leaves its check open, and is never taken as 0.

use std::collections::BTreeSet;

use quarter_report::{Answer, Part, Report, Table};

use crate::cmd::{number, verdict};

pub const USAGE: &str = "usage: voltage timing PATHS.csv [--sync SYNCS.csv] [--logic LOGIC.csv] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         setup and hold, metastability and glitches. PATHS.csv: Path,Clock MHz,Out min ns,Out max ns,Delay min ns,Delay max ns,Setup ns,Hold ns,Skew min ns,Skew max ns,Jitter ns, and Cycles (1 when empty). Out is clock to output of the sender, Delay the way and the logic between, Skew the clock at the receiver less the clock at the sender (below 0 when it comes earlier there); the release of a reset is such a path too, with recovery as setup and removal as hold. SYNCS.csv: Name,Clock MHz,Data MHz,Flops,Tau ns,Window ns,Out max ns,Delay max ns,Setup ns,Years, for a signal from another clock: Data is how often it changes, Tau and Window (T0) are the two metastability numbers of the flip-flop, Years the least mean time between failures. LOGIC.csv: Name,Function,Drives, such as A&B|!A&C and clock, reset or data; exit codes: 0 all hold, 2 could not run, 3 one does not, 5 a number is missing";

const YEAR: f64 = 365.25 * 86_400.;

/// Seconds between failures of a synchronizer, as the natural logarithm: the number itself can be beyond any float. Times in
/// ns, frequencies in MHz.
fn ln_mtbf(settle: f64, tau: f64, window: f64, clock: f64, data: f64) -> f64 {
    settle / tau - (window * 1e-9).ln() - (clock * 1e6).ln() - (data * 1e6).ln()
}

/// A product of a function: the inputs that have to be 1, and the ones that have to be 0.
type Product = (BTreeSet<String>, BTreeSet<String>);

/// "A&B|!A&C" as its products.
fn products(text: &str) -> Result<Vec<Product>, String> {
    let mut out = vec![];
    for product in text.split('|') {
        let (mut on, mut off) = (BTreeSet::new(), BTreeSet::new());
        for word in product.split('&').map(str::trim) {
            let (not, name) = match word.strip_prefix('!') {
                Some(n) => (true, n.trim()),
                None => (false, word),
            };
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(format!("\"{text}\" is not a sum of products such as A&B|!A&C"));
            }
            if not { off.insert(name.to_string()) } else { on.insert(name.to_string()) };
        }
        if on.intersection(&off).next().is_some() {
            return Err(format!("\"{text}\" has an input and its opposite in one product"));
        }
        out.push((on, off));
    }
    Ok(out)
}

/// The inputs whose change alone can make the output drop for a moment although it is 1 before and after: no single product
/// holds it over the change.
fn glitches(all: &[Product]) -> Result<Vec<String>, String> {
    let names: BTreeSet<&String> = all.iter().flat_map(|p| p.0.iter().chain(&p.1)).collect();
    let names: Vec<&String> = names.into_iter().collect();
    if names.len() > 16 {
        return Err("more than 16 inputs".into());
    }
    let bits = |set: &BTreeSet<String>| names.iter().enumerate().filter(|(_, n)| set.contains(**n)).fold(0u32, |b, (i, _)| b | 1 << i);
    let masks: Vec<(u32, u32)> = all.iter().map(|p| (bits(&p.0), bits(&p.1))).collect();
    let holds = |m: &(u32, u32), at: u32| at & m.0 == m.0 && at & m.1 == 0;
    let mut out = vec![];
    for (i, name) in names.iter().enumerate() {
        let one = 1u32 << i;
        let bad = (0..1u32 << names.len()).filter(|at| at & one == 0).any(|at| {
            let other = at | one;
            masks.iter().any(|m| holds(m, at)) && masks.iter().any(|m| holds(m, other)) && !masks.iter().any(|m| holds(m, at) && holds(m, other))
        });
        if bad {
            out.push(name.to_string());
        }
    }
    Ok(out)
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--sync", "--logic"])?;
    let [paths_file] = files.as_slice() else { return Err(USAGE.into()) };
    let columns = ["path", "clock mhz", "out min ns", "out max ns", "delay min ns", "delay max ns", "setup ns", "hold ns", "skew min ns", "skew max ns", "jitter ns", "cycles"];
    let table = crate::table::read(paths_file, &columns, &columns[..2])?;
    let mut sources = vec![crate::cmd::source(paths_file, &table.bytes)];
    let mut verdicts = vec![];
    let mut rows = vec![];
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let margin = |slack: f64| if slack >= -1e-9 { Answer::Held } else { Answer::Crossed };
    let missing = |all: &[(&str, Option<f64>)]| -> Answer { Answer::NotChecked(format!("The table has no {}.", all.iter().filter(|x| x.1.is_none()).map(|x| x.0).collect::<Vec<_>>().join(", "))) };
    for row in &table.rows {
        let name = table.get(row, "path");
        if name.is_empty() || !seen.insert(name.to_string()) {
            return Err(format!("{paths_file}: a row has no Path, or {name} has two rows"));
        }
        let cell = |c: &str| number(paths_file, name, c, table.get(row, c));
        // Only a skew may be below 0.
        let time = |c: &str| cell(c).and_then(|v| if v.is_some_and(|v| v < 0.) { Err(format!("{paths_file}: {name}: {c} is below 0")) } else { Ok(v) });
        let clock = cell("clock mhz")?.filter(|v| *v > 0.).ok_or_else(|| format!("{paths_file}: {name}: Clock MHz has to be above 0"))?;
        let cycles = cell("cycles")?.unwrap_or(1.);
        if cycles < 1. || cycles.fract() != 0. {
            return Err(format!("{paths_file}: {name}: Cycles has to be 1, 2, 3 and so on"));
        }
        let period = 1e3 / clock;
        let (out_min, out_max, delay_min, delay_max) = (time("out min ns")?, time("out max ns")?, time("delay min ns")?, time("delay max ns")?);
        let (setup, hold, jitter) = (time("setup ns")?, time("hold ns")?, time("jitter ns")?);
        let (skew_min, skew_max) = (cell("skew min ns")?, cell("skew max ns")?);
        for (what, a, b) in [("Out", out_min, out_max), ("Delay", delay_min, delay_max), ("Skew", skew_min, skew_max)] {
            if a.zip(b).is_some_and(|(a, b)| a > b) {
                return Err(format!("{paths_file}: {name}: the least {what} is more than the most"));
            }
        }
        let mut shown = [String::new(), String::new()];
        let what = format!("setup, {cycles} x {period:.3} ns");
        match (out_max, delay_max, setup, skew_min, jitter) {
            (Some(o), Some(d), Some(s), Some(k), Some(j)) => {
                let slack = cycles * period + k - j - o - d - s;
                shown[0] = format!("{slack:.3}");
                verdicts.push(verdict(name, what, format!("{slack:.3} ns left"), margin(slack)));
            }
            _ => verdicts.push(verdict(name, what, "", missing(&[("Out max ns", out_max), ("Delay max ns", delay_max), ("Setup ns", setup), ("Skew min ns", skew_min), ("Jitter ns", jitter)]))),
        }
        match (out_min, delay_min, hold, skew_max) {
            (Some(o), Some(d), Some(h), Some(k)) => {
                let slack = o + d - h - k;
                shown[1] = format!("{slack:.3}");
                verdicts.push(verdict(name, "hold", format!("{slack:.3} ns left"), margin(slack)));
            }
            _ => verdicts.push(verdict(name, "hold", "", missing(&[("Out min ns", out_min), ("Delay min ns", delay_min), ("Hold ns", hold), ("Skew max ns", skew_max)]))),
        }
        // The fastest clock at which setup still holds. Skew and jitter are taken as they are.
        let fastest = out_max.zip(delay_max).zip(setup).zip(skew_min).zip(jitter).map(|((((o, d), s), k), j)| o + d + s - k + j).filter(|t| *t > 0.).map_or(String::new(), |t| format!("{:.3}", 1e3 * cycles / t));
        let [a, b] = shown;
        rows.push(vec![name.into(), format!("{clock}").into(), a.into(), b.into(), fastest.into()]);
    }
    if let Some(f) = own.get("--sync") {
        let columns = ["name", "clock mhz", "data mhz", "flops", "tau ns", "window ns", "out max ns", "delay max ns", "setup ns", "years"];
        let t = crate::table::read(f, &columns, &columns)?;
        for row in &t.rows {
            let name = t.get(row, "name");
            let above = |c: &str| number(f, name, c, t.get(row, c)).and_then(|v| if v.is_some_and(|v| v < 0. || v == 0. && !["out max ns", "delay max ns", "setup ns"].contains(&c)) { Err(format!("{f}: {name}: {c} has to be above 0")) } else { Ok(v) });
            let what = "does not fail for years";
            let flops = above("flops")?;
            if flops.is_some_and(|n| n.fract() != 0.) {
                return Err(format!("{f}: {name}: Flops has to be a whole number"));
            }
            let (clock, data, tau, window) = (above("clock mhz")?, above("data mhz")?, above("tau ns")?, above("window ns")?);
            let (out, delay, setup, years) = (above("out max ns")?, above("delay max ns")?, above("setup ns")?, above("years")?);
            if flops == Some(1.) {
                verdicts.push(verdict(name, what, "one flip-flop is no synchronizer: nothing has time to settle", Answer::Crossed));
                continue;
            }
            let (Some(n), Some(clock), Some(data), Some(tau), Some(window), Some(out), Some(delay), Some(setup), Some(years)) = (flops, clock, data, tau, window, out, delay, setup, years) else {
                verdicts.push(verdict(name, what, "", Answer::NotChecked("The table has an empty cell for it.".into())));
                continue;
            };
            // Each flip-flop after the first gives what is left of its period.
            let settle = (n - 1.) * (1e3 / clock - out - delay - setup);
            if settle <= 0. {
                verdicts.push(verdict(name, what, format!("no time to settle: {settle:.3} ns"), Answer::Crossed));
                continue;
            }
            let ln = ln_mtbf(settle, tau, window, clock, data);
            // As a power of ten, for it can be larger than any number a computer holds.
            let ten = (ln - YEAR.ln()) / std::f64::consts::LN_10;
            verdicts.push(verdict(name, format!("does not fail for {years} years"), format!("{settle:.3} ns to settle, one failure in 10^{ten:.2} years"), if ten >= years.log10() { Answer::Held } else { Answer::Crossed }));
        }
        sources.push(crate::cmd::source(f, &t.bytes));
    }
    if let Some(f) = own.get("--logic") {
        let columns = ["name", "function", "drives"];
        let t = crate::table::read(f, &columns, &columns)?;
        for row in &t.rows {
            let (name, function, drives) = (t.get(row, "name"), t.get(row, "function"), t.get(row, "drives").to_lowercase());
            if !["clock", "reset", "data"].contains(&drives.as_str()) {
                return Err(format!("{f}: {name}: Drives has to be clock, reset or data"));
            }
            let all = products(function).map_err(|e| format!("{f}: {name}: {e}"))?;
            let what = format!("drives a {drives} and does not glitch when one input changes");
            let inputs: BTreeSet<&String> = all.iter().flat_map(|p| p.0.iter().chain(&p.1)).collect();
            let (found, answer) = match glitches(&all) {
                Err(e) => (String::new(), Answer::NotChecked(format!("It has {e}."))),
                // CLK&EN has no such change, and still cuts a pulse short when EN changes in the middle of it.
                Ok(g) if g.is_empty() && drives != "data" && inputs.len() > 1 => (String::new(), Answer::NotChecked("No single input makes it drop for a moment, but inputs that change together can, and a gate that opens or closes within a pulse cuts it short. Nothing here says when they change.".into())),
                Ok(g) if g.is_empty() => (String::new(), Answer::Held),
                // A flip-flop looks at data only at its edge, when setup and hold are kept.
                Ok(g) if drives == "data" => (format!("it can when {} changes, which a flip-flop behind it does not see while setup and hold are kept", g.join(", ")), Answer::Held),
                Ok(g) => (format!("it can drop for a moment when {} changes", g.join(", ")), Answer::Crossed),
            };
            verdicts.push(verdict(name, what, found, answer));
        }
        sources.push(crate::cmd::source(f, &t.bytes));
    }
    let r = Report {
        title: "Setup, hold and metastability".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} paths of {paths_file}.", table.rows.len()),
        places: vec!["Path".into()],
        limits: verdicts.len(),
        verdicts,
        parts: vec![Part::Table(Table { title: "Slack".into(), head: ["Path", "Clock (MHz)", "Setup left (ns)", "Hold left (ns)", "Fastest clock for setup (MHz)"].map(String::from).into(), rows })],
        how: vec![
            "Setup left = cycles x period + least skew - jitter - (Out max + Delay max + Setup). Hold left = Out min + Delay min - Hold - most skew.".into(),
            "Time to settle = (flops - 1) x (period - Out max - Delay max - Setup). Mean time between failures = exp(settle / Tau) / (Window x clock x data).".into(),
        ],
        sources,
        last_word: "The numbers are the ones of your tables, for the temperature and voltage that you took them at. A path that is not in the table is not checked. Several inputs of one function that change together can glitch whatever its products are, and a word of several bits needs more than a synchronizer for each bit.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 80 ns to settle, tau 1.5 ns, T0 0.4 s, 10 MHz and 100 kHz: exp(53.33) / (0.4 x 1e7 x 1e5) = 3.63e11 s.
    #[test]
    fn the_time_between_failures_is_as_by_hand() {
        let s = ln_mtbf(80., 1.5, 4e8, 10., 0.1).exp();
        assert!((s / 3.63e11 - 1.).abs() < 0.01, "{s}");
    }

    /// The textbook case: A&B|!A&C drops when A changes while B and C are 1, and the product B&C holds it.
    #[test]
    fn a_missing_product_makes_a_glitch() {
        assert_eq!(glitches(&products("A&B | !A&C").unwrap()).unwrap(), ["A"]);
        assert!(glitches(&products("A&B|!A&C|B&C").unwrap()).unwrap().is_empty());
        assert!(glitches(&products("A|B").unwrap()).unwrap().is_empty());
        for bad in ["A&!A", "A&&B", "", "A^B"] {
            assert!(products(bad).is_err(), "{bad}");
        }
    }
}
