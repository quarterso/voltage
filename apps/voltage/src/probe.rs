//! `voltage probe SETUP.csv` (row 117): a measurement setup before it is used. For each signal: whether the probe stands the
//! voltage, how much probe and scope change the level and the edge, whether scope and probe have the same factor, whether both
//! are in calibration, and the photo of the setup.
//!
//! A signal with more than one row has more than one probe to choose from. The one that is fit is taken, and of those the one
//! that changes the signal least; the report is about that one, and says why the others were left.
//!
//! The probe is a resistance and a capacitance across the source: the level drops by Rs / (Rs + Rp), and the capacitance
//! charges through Rs and Rp side by side, which takes 2.2 R C from 10 to 90 %. A bandwidth B adds a rise time of 0.35 / B.
//! Rise times add as the root of the sum of their squares.

use quarter_report::{Answer, Cell, Part, Report, Source, Table, Verdict};

use crate::cmd::{number, verdict};

pub const USAGE: &str = "usage: voltage probe SETUP.csv --level-error PERCENT --edge-error PERCENT [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         chooses the probe and checks the setup before a measurement. A signal can have a row for each probe that you own: the fit one that changes the signal least is chosen, and only that one is checked. SETUP.csv: Signal,Peak V,Source ohm,Edge ns,Probe,Probe Mohm,Probe pF,Probe MHz,Probe max V,Probe x,Scope,Scope x,Scope MHz,Probe cal until,Scope cal until,Compensated,Photo. Edge ns is the fastest 10 to 90 % edge of the signal; Mohm, pF and MHz are of the probe at its tip, from its data sheet; Probe x and Scope x are the factors, such as 10; the cal dates are written 2026-12-24; Compensated is yes, no or n/a (an active or current probe); Photo is a picture beside the table. The two options are the most that the setup may change a level and an edge; exit codes: 0 fit for use, 2 could not run, 3 something is not, 5 something is not known";

const COLUMNS: [&str; 17] = ["signal", "peak v", "source ohm", "edge ns", "probe", "probe mohm", "probe pf", "probe mhz", "probe max v", "probe x", "scope", "scope x", "scope mhz", "probe cal until", "scope cal until", "compensated", "photo"];

/// The part of a level that is lost, in percent.
pub fn level_error(source: f64, probe: f64) -> f64 {
    100. * source / (source + probe)
}

/// The rise time that the setup has by itself, in ns: ohms, pF and MHz go in.
pub fn own_rise(source: f64, probe: f64, pf: f64, probe_mhz: f64, scope_mhz: f64) -> f64 {
    let charge = if source > 0. { 2.2 * (source * probe / (source + probe)) * pf * 1e-3 } else { 0. };
    charge.hypot(350. / probe_mhz).hypot(350. / scope_mhz)
}

/// One row: a probe on a signal, and what was found about it.
struct Way {
    signal: String,
    probe: String,
    scope: String,
    /// Peak, source and edge: they belong to the signal, and are the same for each of its probes.
    of_signal: [Option<f64>; 3],
    verdicts: Vec<Verdict>,
    /// How much longer the edge looks and how far the level drops, in percent; infinite when it is not known.
    change: f64,
    photo: Option<Source>,
}

impl Way {
    /// Fails and unknowns of the probe itself, then of the whole setup. The probe stands first in the verdicts: its voltage, the level,
    /// the edge and the two calibrations.
    fn rank(&self) -> [usize; 4] {
        let count = |v: &[Verdict]| (v.iter().filter(|v| v.answer == Answer::Crossed).count(), v.iter().filter(|v| matches!(v.answer, Answer::NotChecked(_))).count());
        let (own, all) = (count(&self.verdicts[..OWN]), count(&self.verdicts));
        [own.0, own.1, all.0, all.1]
    }
}

/// How many of the verdicts are about the probe itself.
const OWN: usize = 5;

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

/// Whether the file is a picture, by how it begins.
fn picture(b: &[u8]) -> bool {
    b.starts_with(&[0xff, 0xd8, 0xff]) || b.starts_with(b"\x89PNG\r\n\x1a\n") || b.get(4..12).is_some_and(|x| x.starts_with(b"ftyphei") || x.starts_with(b"ftypmif"))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--level-error", "--edge-error"])?;
    let [file] = files.as_slice() else { return Err(USAGE.into()) };
    let most = |k: &str| own.get(k).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.).ok_or_else(|| format!("{k} is needed: the most that you accept, in percent"));
    let (level_most, edge_most) = (most("--level-error")?, most("--edge-error")?);
    let table = crate::table::read(file, &COLUMNS, &COLUMNS)?;
    let folder = std::path::Path::new(file).parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let today = quarter_report::today();
    let mut sources = vec![crate::cmd::source(file, &table.bytes)];
    let mut ways: Vec<Way> = vec![];
    let mut rows: Vec<Vec<Cell>> = vec![];
    for row in &table.rows {
        let signal = table.get(row, "signal");
        if signal.is_empty() {
            return Err(format!("{file}: a row has no Signal"));
        }
        // Everything but the source resistance has to be above 0.
        let above = |c: &str| number(file, signal, c, table.get(row, c)).and_then(|v| if v.is_some_and(|v| v <= 0.) { Err(format!("{file}: {signal}: {c} has to be above 0")) } else { Ok(v) });
        let source = number(file, signal, "source ohm", table.get(row, "source ohm"))?;
        if source.is_some_and(|v| v < 0.) {
            return Err(format!("{file}: {signal}: Source ohm is below 0"));
        }
        let (peak, edge) = (above("peak v")?, above("edge ns")?);
        let (ohm, pf, mhz, stands, x) = (above("probe mohm")?.map(|v| v * 1e6), above("probe pf")?, above("probe mhz")?, above("probe max v")?, above("probe x")?);
        let (scope_x, scope_mhz) = (above("scope x")?, above("scope mhz")?);
        let missing = |what: &str| Answer::NotChecked(format!("The table does not give {what}."));
        let held = |ok: bool| if ok { Answer::Held } else { Answer::Crossed };
        let mut verdicts: Vec<Verdict> = vec![];
        let mut add = |what: String, found: String, answer: Answer| verdicts.push(verdict(signal, what, found, answer));
        match (peak, stands) {
            (Some(p), Some(s)) => add(format!("the probe stands {p} V"), format!("{s} V"), held(p <= s)),
            _ => add("the probe stands the voltage".into(), String::new(), missing("Peak V and Probe max V")),
        }
        let level = source.zip(ohm).map(|(s, p)| level_error(s, p));
        add(format!("the level drops by at most {level_most} %"), level.map_or(String::new(), |v| format!("{v:.3} %")), level.map_or_else(|| missing("Source ohm and Probe Mohm"), |v| held(v <= level_most)));
        let shown = match (source, ohm, pf, mhz, scope_mhz, edge) {
            (Some(s), Some(p), Some(c), Some(b), Some(o), Some(e)) => {
                let own = own_rise(s, p, c, b, o);
                Some((own, e.hypot(own), 100. * (e.hypot(own) / e - 1.)))
            }
            _ => None,
        };
        match shown {
            Some((own, seen, error)) => add(format!("the edge looks at most {edge_most} % longer"), format!("{error:.2} % (the setup alone rises in {own:.2} ns, the edge shows as {seen:.2} ns)"), held(error <= edge_most)),
            None => add(format!("the edge looks at most {edge_most} % longer"), String::new(), missing("Source ohm, Edge ns, Probe Mohm, Probe pF, Probe MHz and Scope MHz")),
        }
        for (who, column) in [("probe", "probe cal until"), ("scope", "scope cal until")] {
            let until = table.get(row, column);
            let name = table.get(row, who);
            let what = format!("the {who} is in calibration on {today}");
            if until.is_empty() || name.is_empty() {
                add(what, String::new(), missing("which one it is, and until when it is calibrated"));
            } else if !crate::cmd::day(until) {
                return Err(format!("{file}: {signal}: \"{until}\" is not a day. Write it as 2026-12-24"));
            } else {
                add(what, format!("{name}, until {until}"), held(until >= today.as_str()));
            }
        }
        match (x, scope_x) {
            (Some(a), Some(b)) => add("scope and probe have the same factor".into(), format!("probe x{a}, scope x{b}"), held(a == b)),
            _ => add("scope and probe have the same factor".into(), String::new(), missing("Probe x and Scope x")),
        }
        match table.get(row, "compensated").to_lowercase().as_str() {
            "yes" => add("the probe is compensated on this input".into(), "the table says yes".into(), Answer::Held),
            "n/a" => add("the probe is compensated on this input".into(), "the table says that it needs none".into(), Answer::Held),
            "no" => add("the probe is compensated on this input".into(), "the table says no".into(), Answer::Crossed),
            "" => add("the probe is compensated on this input".into(), String::new(), missing("it")),
            s => return Err(format!("{file}: {signal}: Compensated is yes, no or n/a, not \"{s}\"")),
        }
        let photo = table.get(row, "photo");
        let what = "there is a photo of the setup".to_string();
        let mut kept = None;
        if photo.is_empty() {
            add(what, String::new(), missing("a photo"));
        } else {
            match quarter_report::read_file(quarter_engine::reach::beside(&folder, photo), crate::csv::LARGEST_CAPTURE) {
                Ok(b) if picture(&b) => {
                    kept = Some(crate::cmd::source(photo, &b));
                    add(what, photo.into(), Answer::Held);
                }
                Ok(_) => add(what, format!("{photo} is not a JPEG, PNG or HEIC picture"), Answer::Crossed),
                Err(e) => add(what, format!("{photo} was not opened: {e}"), Answer::Crossed),
            }
        }
        let way = Way {
            signal: signal.into(),
            probe: table.get(row, "probe").into(),
            scope: table.get(row, "scope").into(),
            of_signal: [peak, source, edge],
            verdicts,
            change: shown.zip(level).map_or(f64::INFINITY, |(s, l)| s.2.max(0.) + l),
            photo: kept,
        };
        if let Some(other) = ways.iter().find(|w| w.signal == way.signal) {
            if other.of_signal != way.of_signal {
                return Err(format!("{file}: {signal}: Peak V, Source ohm and Edge ns are of the signal, and have to be the same in each of its rows"));
            }
            if way.probe.is_empty() || ways.iter().any(|w| w.signal == way.signal && (w.probe.is_empty() || w.probe == way.probe && w.scope == way.scope)) {
                return Err(format!("{file}: {signal} has two rows, and they do not name two probes or two scopes"));
            }
        }
        ways.push(way);
        rows.push(COLUMNS.iter().map(|c| table.get(row, c).into()).collect());
    }
    // One probe for each signal, in the order of the table.
    let mut signals: Vec<String> = vec![];
    for w in &ways {
        if !signals.contains(&w.signal) {
            signals.push(w.signal.clone());
        }
    }
    let mut verdicts: Vec<Verdict> = vec![];
    let mut notes = String::new();
    let mut choice: Vec<Vec<Cell>> = vec![];
    for signal in &signals {
        let mut mine: Vec<&Way> = ways.iter().filter(|w| w.signal == *signal).collect();
        mine.sort_by(|a, b| a.rank().cmp(&b.rank()).then_with(|| a.change.total_cmp(&b.change)));
        let Some(best) = mine.first() else { continue };
        verdicts.extend(best.verdicts.iter().cloned());
        sources.extend(best.photo.clone());
        if mine.len() < 2 {
            continue;
        }
        let fit = best.rank()[0] == 0 && best.rank()[1] == 0;
        notes += &if fit { format!("Probe for {signal}: {} on {}.\n", best.probe, best.scope) } else { format!("Probe for {signal}: none of the {} is known to be fit. {} on {} comes nearest.\n", mine.len(), best.probe, best.scope) };
        for (k, w) in mine.iter().enumerate() {
            let why: Vec<String> = w.verdicts.iter().filter(|v| v.answer != Answer::Held).map(|v| if v.answer == Answer::Crossed { format!("not so: {} ({})", v.what, v.found) } else { format!("not known: {}", v.what) }).collect();
            let why = if why.is_empty() && k > 0 { "it changes the signal more".to_string() } else { why.join("; ") };
            choice.push(vec![signal.as_str().into(), w.probe.as_str().into(), w.scope.as_str().into(), if k == 0 { if fit { "chosen" } else { "nearest, not fit" } } else { "no" }.into(), why.into(), if w.change.is_finite() { Cell::Shown(w.change, format!("{:.2}", w.change)) } else { Cell::Empty }]);
        }
    }
    let mut tables = vec![Part::Table(Table { title: "The setup as it was written down".into(), head: COLUMNS.map(String::from).into(), rows })];
    if !choice.is_empty() {
        tables.insert(0, Part::Table(Table { title: "The choice of the probe".into(), head: ["Signal", "Probe", "Scope", "Chosen", "What speaks against it", "Edge longer and level lower, % together"].map(String::from).into(), rows: choice }));
    }
    let r = Report {
        title: "Measurement setup".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: today.clone(),
        summary: format!("{} signals, looked at on {today}.", signals.len()),
        places: vec!["Signal".into()],
        limits: verdicts.len(),
        verdicts,
        parts: tables,
        how: vec!["Level: Rs / (Rs + Rp). Edge: the root of the sum of the squares of the edge, of 2.2 (Rs || Rp) C, and of 0.35 / bandwidth for probe and scope.".into()],
        sources,
        last_word: "0.35 / bandwidth is for a scope and a probe that roll off like one pole; a flat, steep one is a little slower than that. The voltage that a probe stands falls with frequency, the ground lead rings, and a source with inductance behaves otherwise: read the curves in the data sheet of the probe.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &notes)
}
