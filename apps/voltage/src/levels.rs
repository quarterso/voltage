//! `voltage levels BOARD|SCHEMATIC LEVELS.csv` (row 157): whether the parts on a net agree on its logic levels and on the
//! current of an open drain. Every voltage and current is one that a person wrote from a data sheet.

use std::collections::{BTreeMap, BTreeSet};

use quarter_report::{Answer, Report, Verdict};
use serde_json::json;

use crate::bring::ground;
use crate::circuit::{letters, may_be_rail, parallel, pins, resistors, supply, Resistor};
use crate::netlist::Netlist;
use crate::pcb::net_named;

pub const USAGE: &str = "usage: voltage levels BOARD.kicad_pcb|SCHEMATIC.kicad_sch LEVELS.csv [--rail NAME=VOLTS]... [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks logic levels net by net. LEVELS.csv: Part,Pin,Type,Voh,Vol,Vih,Vil,Vomax,Vimax,Iol[,Note]. Type is out, in, io or od (open drain). Voh is the least high output, Vol the most low output, Vih and Vil the input thresholds, Vomax the highest the pin drives, Vimax the absolute maximum at the pin, all in volts; Iol is the current an open drain can sink, with its unit, such as 3mA. --rail gives the voltage of a rail that pull-up resistors go to; exit codes: 0 all nets agree, 2 could not run, 3 a level or current is outside, 5 something not checked";

struct Entry {
    part: String,
    pin: String,
    kind: String,
    voh: Option<f64>,
    vol: Option<f64>,
    vih: Option<f64>,
    vil: Option<f64>,
    vomax: Option<f64>,
    vimax: Option<f64>,
    iol: Option<f64>,
}

impl Entry {
    fn name(&self) -> String {
        format!("{} {}", self.part, self.pin)
    }
    fn drives(&self) -> bool {
        matches!(self.kind.as_str(), "out" | "io" | "od")
    }
    fn listens(&self) -> bool {
        matches!(self.kind.as_str(), "in" | "io" | "od")
    }
}

/// What one net comes to: what was compared, what is outside, and what could not be compared.
#[derive(Default)]
struct Found {
    done: usize,
    wrong: Vec<String>,
    open: Vec<String>,
}

impl Found {
    /// `a` is at most `b`; a number that is missing is never taken as fine.
    fn at_most(&mut self, a: Option<f64>, b: Option<f64>, a_name: &str, b_name: &str) {
        match (a, b) {
            (Some(x), Some(y)) if x <= y + 1e-9 => self.done += 1,
            (Some(x), Some(y)) => self.wrong.push(format!("{a_name} {x} V is above {b_name} {y} V")),
            (None, _) => self.open.push(format!("{a_name} is not given")),
            (_, None) => self.open.push(format!("{b_name} is not given")),
        }
    }
}

/// The voltage that pull-up resistors hold a net at, with the resistors side by side. Ok(None) when there is none.
fn pull_up(list: &Netlist, net: &str, rails: &BTreeMap<String, f64>) -> Result<Option<(f64, Option<f64>)>, String> {
    let all = resistors(list, net)?;
    if let Some(r) = all.iter().find(|r| ground(r.to)) {
        return Err(format!("{} goes from {net} to ground, so the level is divided", r.name));
    }
    // A rail whose voltage was not given may lift the net above what a pin stands.
    if let Some(r) = all.iter().find(|r| (supply(r.to) || may_be_rail(list, r.to)) && !rails.contains_key(r.to.trim_start_matches('/'))) {
        return Err(format!("{} goes from {net} to {}: give its voltage with --rail", r.name, r.to));
    }
    let ups: Vec<(&Resistor, f64)> = all.iter().filter_map(|r| rails.get(r.to.trim_start_matches('/')).map(|v| (r, *v))).collect();
    let Some(first) = ups.first().map(|u| u.1) else { return Ok(None) };
    if ups.iter().any(|u| u.1 != first) {
        return Err(format!("resistors pull {net} to different voltages"));
    }
    Ok(Some((first, parallel(&ups.iter().map(|u| u.0).collect::<Vec<_>>()))))
}

fn net_found(list: &Netlist, net: &str, here: &[&Entry], rails: &BTreeMap<String, f64>, listed: &BTreeSet<(String, String)>) -> Found {
    let mut f = Found::default();
    let open_drain = here.iter().any(|e| e.kind == "od");
    let push = here.iter().filter(|e| matches!(e.kind.as_str(), "out" | "io")).count();
    let pulled = match pull_up(list, net, rails) {
        Ok(p) => p,
        Err(why) => {
            f.open.push(why);
            None
        }
    };
    if open_drain && here.iter().any(|e| e.kind == "out") {
        f.open.push("a push-pull output and an open drain drive this net".into());
    }
    if here.iter().filter(|e| e.kind == "out").count() > 1 {
        f.open.push("two outputs drive this net: which one is on at a time is not known".into());
    }
    if open_drain && pulled.is_none() {
        f.open.push("there is no pull-up resistor from this net to a rail named with --rail".into());
    }
    let mut pairs = 0;
    for d in here.iter().filter(|e| e.drives()) {
        for r in here.iter().filter(|e| e.listens() && !std::ptr::eq(**e, *d)) {
            pairs += 1;
            f.at_most(d.vol, r.vil, &format!("low of {}", d.name()), &format!("Vil of {}", r.name()));
            if d.kind == "od" {
                if let Some((v, _)) = pulled {
                    f.at_most(r.vih, Some(v), &format!("Vih of {}", r.name()), "the pull-up voltage");
                }
            } else {
                f.at_most(r.vih, d.voh, &format!("Vih of {}", r.name()), &format!("Voh of {}", d.name()));
                f.at_most(d.vomax, r.vimax, &format!("Vomax of {}", d.name()), &format!("Vimax of {}", r.name()));
            }
        }
    }
    if pairs == 0 {
        f.open.push("the table has no driver and receiver on this net".into());
    }
    // A pull-up holds the net at its rail whenever no output drives it, so every pin has to stand it.
    if let Some((v, ohms)) = pulled {
        for e in here {
            f.at_most(Some(v), e.vimax, "the pull-up voltage", &format!("Vimax of {}", e.name()));
        }
        for d in here.iter().filter(|e| e.kind == "od") {
            match (d.vol, d.iol, ohms) {
                (Some(vol), Some(iol), Some(ohms)) if ohms > 0. => {
                    let need = (v - vol).max(0.) / ohms;
                    if need <= iol {
                        f.done += 1;
                    } else {
                        f.wrong.push(format!("{} has to sink {:.3} mA through the pull-up, above its Iol {:.3} mA", d.name(), need * 1000., iol * 1000.));
                    }
                }
                _ => f.open.push(format!("the sink current of {}: Vol, Iol or the pull-up value is not given", d.name())),
            }
        }
    }
    // Pins of chips on the net that the table says nothing about.
    for p in list.nets.get(net).into_iter().flatten() {
        if !["R", "C", "L", "FB", "TP", "J", "P", "D", "SW", "H"].contains(&letters(&p.part)) && !listed.contains(&(p.part.clone(), p.pin.clone())) {
            f.open.push(format!("{} pin {} is on this net and not in the table", p.part, p.pin));
        }
    }
    f
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut files, mut opts, mut given) = (vec![], crate::cmd::Opts::default(), vec![]);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--rail" => given.push(crate::cmd::next(&a, &mut args)?),
            _ if opts.take(&a, &mut args)? => {}
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ => files.push(a),
        }
    }
    let [design, table_file] = files.as_slice() else { return Err(USAGE.into()) };
    let circuit = crate::circuit::read(design.as_ref())?;
    let list = &circuit.list;
    let mut rails = BTreeMap::new();
    for g in &given {
        let (name, v) = g.split_once('=').ok_or("--rail is NAME=VOLTS, such as +3V3=3.3")?;
        let v = v.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.).ok_or_else(|| format!("--rail {g}: {v} is not a number of volts above 0"))?;
        let net = net_named(list.nets.keys(), name)?;
        rails.insert(net.trim_start_matches('/').to_string(), v);
    }
    let table = crate::table::read(table_file, &["part", "pin", "type", "voh", "vol", "vih", "vil", "vomax", "vimax", "iol", "note"], &["part", "pin", "type"])?;
    let mut entries = vec![];
    let mut seen = BTreeSet::new();
    for row in &table.rows {
        let (part, pin) = (table.get(row, "part"), table.get(row, "pin"));
        let kind = table.get(row, "type").to_lowercase();
        if part.is_empty() || pin.is_empty() {
            return Err(format!("{table_file}: a row names no part or no pin"));
        }
        if !["out", "in", "io", "od"].contains(&kind.as_str()) {
            return Err(format!("{table_file}: {part} {pin}: Type is out, in, io or od"));
        }
        if !seen.insert((part.to_string(), pin.to_lowercase())) {
            return Err(format!("{table_file}: {part} {pin} has two rows"));
        }
        let number = |column: &str| -> Result<Option<f64>, String> {
            match table.get(row, column) {
                "" => Ok(None),
                s => crate::value::parse_eng(s).map(Some).ok_or_else(|| format!("{table_file}: {part} {pin}: {column} {s} is not a number. A decimal is written with a point")),
            }
        };
        let iol = table.get(row, "iol");
        // A bare 3 would be 3 A, and a current of 3 mA would pass as that.
        if !iol.is_empty() && !iol.ends_with('A') {
            return Err(format!("{table_file}: {part} {pin}: write Iol with its unit, such as 3mA"));
        }
        entries.push(Entry { part: part.into(), pin: pin.into(), kind, voh: number("voh")?, vol: number("vol")?, vih: number("vih")?, vil: number("vil")?, vomax: number("vomax")?, vimax: number("vimax")?, iol: number("iol")? });
    }
    let mut verdicts = vec![];
    let mut add = |place: String, what: String, found: String, answer: Answer| verdicts.push(Verdict { place: vec![place], what, value: None, found, least: None, most: None, unit: String::new(), answer });
    // The entries of each net, and each pin of the design that an entry stands for.
    let mut by_net: BTreeMap<String, Vec<&Entry>> = BTreeMap::new();
    let mut listed = BTreeSet::new();
    for e in &entries {
        let found = pins(list, &e.part, &e.pin);
        listed.extend(found.iter().map(|x| (e.part.clone(), x.1.pin.clone())));
        let mut nets: Vec<&str> = found.iter().map(|x| x.0).collect();
        nets.dedup();
        match nets.as_slice() {
            [net] => by_net.entry(net.to_string()).or_default().push(e),
            [] => add(e.name(), "is in the design".into(), String::new(), Answer::NotChecked(format!("{} has no pin {}.", e.part, e.pin))),
            many => add(e.name(), "is on one net".into(), String::new(), Answer::NotChecked(format!("The name is on {} nets. Write the pad number.", many.len()))),
        }
    }
    for (net, here) in &by_net {
        let f = net_found(list, net, here, &rails, &listed);
        let who = here.iter().map(|e| e.name()).collect::<Vec<_>>().join(", ");
        let answer = if !f.wrong.is_empty() {
            Answer::Crossed
        } else if !f.open.is_empty() {
            Answer::NotChecked(format!("{}.", f.open.join("; ")))
        } else {
            Answer::Held
        };
        let found = if f.wrong.is_empty() { format!("{who}: {} comparisons agree", f.done) } else { format!("{who}: {}", f.wrong.join("; ")) };
        add(net.clone(), "logic levels".into(), found, answer);
    }
    let mut sources = circuit.sources();
    sources.push(quarter_report::Source { name: table_file.clone(), sha256: quarter_report::sha256(&table.bytes) });
    let r = Report {
        title: "Logic levels between parts".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} pins of {table_file} on {} nets of {}.", entries.len(), by_net.len(), circuit.name),
        places: vec!["Net".into()],
        limits: verdicts.len(),
        verdicts,
        sources,
        last_word: "Levels are compared as written in the table. Edge speed, bus capacitance, level while a supply is off and resistors inside a chip are not checked.".into(),
        ..Report::default()
    };
    let words = format!("{}\n{}\n{}", r.headline(), r.summary, crate::cmd::points(&r));
    let rows: Vec<_> = r.verdicts.iter().map(|v| json!({"net": v.place[0], "what": v.what, "verdict": v.answer.word(), "found": v.found, "why": v.answer.why()})).collect();
    let json = json!({"headline": r.headline(), "exit_code": r.exit_code(), "nets": rows});
    opts.end(&r, &words, &json)
}
