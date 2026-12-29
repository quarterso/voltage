//! `voltage straps BOARD|SCHEMATIC STRAPS.csv` (row 101): strap, pull-up and boot pins against the table that a person
//! wrote from the chip's data sheet. Each pull is held against the resistors on the net of the pin.

use std::collections::BTreeSet;

use quarter_report::{Answer, Report, Verdict};
use serde_json::json;

use crate::bring::ground;
use crate::circuit::{like_supply, may_be_rail, parallel, pins, resistors, supply, Resistor};
use crate::netlist::Netlist;
use crate::pcb::net_named;

pub const USAGE: &str = "usage: voltage straps BOARD.kicad_pcb|SCHEMATIC.kicad_sch STRAPS.csv [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks strap, pull-up and boot pins. STRAPS.csv: Part,Pin,Pull,Rail,Min,Max[,Note]. Pull is up (a resistor to the net in Rail), down (a resistor to ground), none, or tie (wired straight to Rail, or to ground with Rail GND). Min and Max are ohms, such as 4k7, and may be empty. Take all of it from the data sheet of the chip; exit codes: 0 all as in the table, 2 could not run, 3 a pin is not, 5 a row could not be checked";

fn name(all: &[&Resistor]) -> String {
    all.iter().map(|r| r.name).collect::<Vec<_>>().join(" and ")
}

/// What the resistors on the net of a pin say about one row.
fn judge(list: &Netlist, net: &str, pull: &str, rail: &str, least: Option<f64>, most: Option<f64>) -> (String, Answer) {
    let open = |why: String| (String::new(), Answer::NotChecked(why));
    let wanted = if rail.is_empty() || rail.eq_ignore_ascii_case("gnd") { None } else { net_named(list.nets.keys(), rail).ok() };
    if pull == "tie" {
        if rail.is_empty() {
            return open("The row names no rail to tie to.".into());
        }
        let is = if rail.eq_ignore_ascii_case("gnd") { ground(net) } else { wanted.is_some_and(|w| w == net) };
        return (format!("the pin is on {net}"), if is { Answer::Held } else { Answer::Crossed });
    }
    if pull == "up" && wanted.is_none() {
        return open(if rail.is_empty() { "The row names no rail to pull up to.".into() } else { format!("The design has no one net {rail}.") });
    }
    if ground(net) || supply(net) || wanted.is_some_and(|w| w == net) {
        return (format!("the pin is wired straight to {net}, with no resistor"), Answer::Crossed);
    }
    if like_supply(list, net) {
        return open(format!("{net} may be a supply, and its name is not understood."));
    }
    let all = match resistors(list, net) {
        Ok(all) => all,
        Err(why) => return open(format!("{why}.")),
    };
    let downs: Vec<&Resistor> = all.iter().filter(|r| ground(r.to)).collect();
    let ups: Vec<&Resistor> = all.iter().filter(|r| !ground(r.to) && (supply(r.to) || wanted.is_some_and(|w| w == r.to))).collect();
    let linked = all.iter().any(|r| r.ohms == Some(0.) && !ground(r.to) && !supply(r.to));
    let through = "A 0 ohm link leads to a net that is not followed.";
    // A resistor to a net that may be a supply can be a pull that is not counted.
    let unsure = all.iter().find(|r| !ground(r.to) && !supply(r.to) && !wanted.is_some_and(|w| w == r.to) && may_be_rail(list, r.to)).map(|r| format!("{} goes from {net} to {}, which may be a supply and is not understood.", r.name, r.to));
    if pull == "none" {
        if let Some(why) = unsure.clone().filter(|_| ups.is_empty() && downs.is_empty()) {
            return open(why);
        }
        return match (ups.is_empty() && downs.is_empty(), linked) {
            (false, _) => (format!("{} pulls on {net}", name(&all.iter().filter(|r| ground(r.to) || supply(r.to)).collect::<Vec<_>>())), Answer::Crossed),
            (true, true) => open(through.into()),
            (true, false) => (format!("no resistor from {net} to a rail or ground"), Answer::Held),
        };
    }
    let (good, bad) = if pull == "up" { (&ups, &downs) } else { (&downs, &ups) };
    if !bad.is_empty() {
        return (format!("{} pulls the pin the wrong way, to {}", name(bad), bad[0].to), Answer::Crossed);
    }
    if let Some(why) = unsure {
        return open(why);
    }
    if good.is_empty() {
        if linked {
            return open(through.into());
        }
        return (format!("no resistor from {net} pulls it {pull}"), Answer::Crossed);
    }
    if pull == "up" {
        if let Some(r) = good.iter().find(|r| !wanted.is_some_and(|w| w == r.to)) {
            return (format!("{} pulls up to {}, not to {rail}", r.name, r.to), Answer::Crossed);
        }
    }
    let Some(ohms) = parallel(good) else { return open(format!("The value of {} is not a number.", name(good))) };
    let found = format!("{} {ohms:.0} ohm to {}", name(good), good[0].to);
    let inside = least.map_or(true, |v| ohms >= v * (1. - 1e-9)) && most.map_or(true, |v| ohms <= v * (1. + 1e-9));
    (found, if inside { Answer::Held } else { Answer::Crossed })
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut files, mut opts) = (vec![], crate::cmd::Opts::default());
    while let Some(a) = args.next() {
        match a.as_str() {
            _ if opts.take(&a, &mut args)? => {}
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ => files.push(a),
        }
    }
    let [design, table_file] = files.as_slice() else { return Err(USAGE.into()) };
    let circuit = crate::circuit::read(design.as_ref())?;
    let table = crate::table::read(table_file, &["part", "pin", "pull", "rail", "min", "max", "note"], &["part", "pin", "pull"])?;
    let list = &circuit.list;
    let mut seen = BTreeSet::new();
    let mut verdicts = vec![];
    for row in &table.rows {
        let (part, pin, rail) = (table.get(row, "part"), table.get(row, "pin"), table.get(row, "rail"));
        let pull = table.get(row, "pull").to_lowercase();
        if part.is_empty() || pin.is_empty() {
            return Err(format!("{table_file}: a row names no part or no pin"));
        }
        if !["up", "down", "none", "tie"].contains(&pull.as_str()) {
            return Err(format!("{table_file}: {part} {pin}: Pull is up, down, none or tie"));
        }
        if !seen.insert((part.to_string(), pin.to_lowercase())) {
            return Err(format!("{table_file}: {part} {pin} has two rows"));
        }
        let ohms = |column: &str| -> Result<Option<f64>, String> {
            match table.get(row, column) {
                "" => Ok(None),
                s => crate::value::parse_eng(s).filter(|v| *v >= 0.).map(Some).ok_or_else(|| format!("{table_file}: {part} {pin}: {s} is not a number of ohms")),
            }
        };
        let (least, most) = (ohms("min")?, ohms("max")?);
        let mut nets: Vec<&str> = pins(list, part, pin).iter().map(|x| x.0).collect();
        nets.dedup();
        let (found, answer) = match nets.as_slice() {
            [] => (String::new(), Answer::NotChecked(format!("{part} has no pin {pin}."))),
            [net] => judge(list, net, &pull, rail, least, most),
            many => (String::new(), Answer::NotChecked(format!("{part} {pin} names pins on {} nets.", many.len()))),
        };
        let limit = match (table.get(row, "min"), table.get(row, "max")) {
            ("", "") => String::new(),
            (a, "") => format!(", at least {a}"),
            ("", b) => format!(", at most {b}"),
            (a, b) => format!(", {a} to {b}"),
        };
        let what = if rail.is_empty() { format!("pull {pull}{limit}") } else { format!("pull {pull} {rail}{limit}") };
        verdicts.push(Verdict { place: vec![format!("{part} {pin}")], what, value: None, found, least: None, most: None, unit: String::new(), answer });
    }
    let mut sources = circuit.sources();
    sources.push(quarter_report::Source { name: table_file.clone(), sha256: quarter_report::sha256(&table.bytes) });
    let r = Report {
        title: "Strap, pull and boot pins".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} pins of {table_file} against {}.", verdicts.len(), circuit.name),
        places: vec!["Pin".into()],
        limits: verdicts.len(),
        verdicts,
        sources,
        last_word: "Resistors on the net of the pin are counted. Pull resistors inside a chip, and what a chip or a connector drives on the net, are not.".into(),
        ..Report::default()
    };
    let words = format!("{}\n{}\n{}", r.headline(), r.summary, crate::cmd::points(&r));
    let rows: Vec<_> = r.verdicts.iter().map(|v| json!({"pin": v.place[0], "what": v.what, "verdict": v.answer.word(), "found": v.found, "why": v.answer.why()})).collect();
    let json = json!({"headline": r.headline(), "exit_code": r.exit_code(), "rows": rows});
    opts.end(&r, &words, &json)
}
