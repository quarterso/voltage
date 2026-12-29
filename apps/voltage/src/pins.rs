//! `voltage pinmap BOARD|SCHEMATIC PINS.csv --part U1` (row 156): the pin table of the firmware against the design. Each
//! row says on which net a pin of the part is expected to be.

use std::collections::BTreeSet;

use quarter_report::{Answer, Report, Verdict};
use serde_json::json;

use crate::pcb::net_named;

pub const USAGE: &str = "usage: voltage pinmap BOARD.kicad_pcb|SCHEMATIC.kicad_sch PINS.csv --part U1 [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks the pin table of the firmware against the design. PINS.csv: Pin,Net[,Note]. Pin is the pad number or the pin name (PA4); Net is the net it is expected on, or NC for a pin that stays open; exit codes: 0 all as in the table, 2 could not run, 3 a pin is on a different net, 5 a row could not be checked, or a connected pin has no row";

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut files, mut opts, mut part) = (vec![], crate::cmd::Opts::default(), None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--part" => part = Some(crate::cmd::next(&a, &mut args)?),
            _ if opts.take(&a, &mut args)? => {}
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ => files.push(a),
        }
    }
    let ([design, table_file], Some(part)) = (files.as_slice(), part) else { return Err(USAGE.into()) };
    let circuit = crate::circuit::read(design.as_ref())?;
    let table = crate::table::read(table_file, &["pin", "net", "note"], &["pin", "net"])?;
    let list = &circuit.list;
    if !list.parts.iter().any(|p| p.name == part) {
        return Err(format!("{design} has no component {part}"));
    }
    let mut seen = BTreeSet::new();
    let mut used = BTreeSet::new();
    let mut verdicts = vec![];
    for row in &table.rows {
        let (pin, net) = (table.get(row, "pin"), table.get(row, "net"));
        if pin.is_empty() {
            return Err(format!("{table_file}: a row names no pin"));
        }
        if !seen.insert(pin.to_lowercase()) {
            return Err(format!("{table_file}: the pin {pin} has two rows"));
        }
        let found = crate::circuit::pins(list, &part, pin);
        used.extend(found.iter().map(|x| x.1.pin.clone()));
        let says = found.iter().map(|x| format!("pin {} on {}", x.1.pin, x.0)).collect::<Vec<_>>().join(", ");
        let open = |n: &str| n.starts_with("unconnected-(") || list.nets.get(n).is_some_and(|all| all.len() == 1);
        let answer = if found.is_empty() {
            Answer::NotChecked(format!("{part} has no pin {pin}."))
        } else if net.is_empty() {
            Answer::NotChecked("The table names no net for this pin. Write NC for a pin that stays open.".into())
        } else if net.eq_ignore_ascii_case("nc") {
            if found.iter().all(|x| open(x.0)) { Answer::Held } else { Answer::Crossed }
        } else {
            match net_named(list.nets.keys(), net) {
                Ok(want) => if found.iter().all(|x| x.0 == want.as_str()) { Answer::Held } else { Answer::Crossed },
                Err(e) if e.starts_with("there is no net") => Answer::Crossed,
                Err(e) => Answer::NotChecked(format!("{e}.")),
            }
        };
        verdicts.push(Verdict { place: vec![format!("{part} {pin}")], what: format!("on {}", if net.is_empty() { "a net" } else { net }), value: None, found: says, least: None, most: None, unit: String::new(), answer });
    }
    // Signals of the part that the table says nothing about: each is Not checked. Power pins and grounds are not listed.
    let mut missing = vec![];
    for (net, all) in &list.nets {
        let short = net.trim_start_matches('/');
        if net.starts_with("unconnected-(") || short.starts_with('+') || crate::bring::ground(net) {
            continue;
        }
        for p in all.iter().filter(|p| p.part == part && !used.contains(&p.pin) && !p.kind.starts_with("power")) {
            missing.push(format!("pin {} on {net}", p.pin));
            verdicts.push(Verdict { place: vec![format!("{part} {}", p.pin)], what: "in the table".into(), value: None, found: format!("on {net}"), least: None, most: None, unit: String::new(), answer: Answer::NotChecked("The table has no row for this pin.".into()) });
        }
    }
    let mut sources = circuit.sources();
    sources.push(quarter_report::Source { name: table_file.clone(), sha256: quarter_report::sha256(&table.bytes) });
    let r = Report {
        title: format!("Pin table of {part}"),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} rows of {table_file} against {}. {} connected pins of {part} are not in the table.", table.rows.len(), circuit.name, missing.len()),
        places: vec!["Pin".into()],
        limits: verdicts.len(),
        verdicts,
        sources,
        last_word: "This compares the table with the nets. Whether the firmware sets each pin as the table says is not checked.".into(),
        ..Report::default()
    };
    let mut words = format!("{}\n{}\n{}", r.headline(), r.summary, crate::cmd::points(&r));
    if !missing.is_empty() {
        words += &format!("Not in your table: {}.\n", missing.join(", "));
    }
    let rows: Vec<_> = r.verdicts.iter().map(|v| json!({"pin": v.place[0], "what": v.what, "verdict": v.answer.word(), "found": v.found, "why": v.answer.why()})).collect();
    let json = json!({"headline": r.headline(), "exit_code": r.exit_code(), "rows": rows, "not_in_table": missing});
    opts.end(&r, &words, &json)
}
