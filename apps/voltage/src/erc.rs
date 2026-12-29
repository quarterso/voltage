//! `voltage erc SCHEMATIC` (row 39): the electrical rules of a whole project. Each sheet gets the checks that the drawing gets while it
//! is drawn, and over all sheets: which types of pins may meet on a net, inputs that nothing drives, supplies without a source, the pins
//! of sheets against the labels in them, names that differ in capitals only, and references.
//!
//! What KiCad calls a warning is not a pass here: it is Not checked, for a person to look at.

use std::collections::{BTreeMap, BTreeSet};

use quarter_board::{check, Doc};
use quarter_report::{Answer, Report};

use crate::board_check::sorted;
use crate::cmd::verdict;
use crate::wired::{Pin, Unit, Wired};

pub const USAGE: &str = "usage: voltage erc SCHEMATIC.kicad_sch|PROJECT [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         the electrical rule check of a KiCad schematic with all its sheets: each sheet for itself, and then pin types on one net, inputs without a driver, supplies without a source, sheet pins and their labels, similar names, references and open pins over the whole project; exit codes: 0 no errors, 2 could not run, 3 errors, 5 something needs a look or could not be followed";

#[derive(Clone, Copy, PartialEq)]
enum Meet {
    Fine,
    Look,
    Wrong,
}

/// What KiCad says by default when pins of these two types are on one net.
fn meet(a: &str, b: &str) -> Meet {
    let either = |x: &str, y: &str| a == x && b == y || a == y && b == x;
    let has = |x: &str| a == x || b == x;
    if has("no_connect") {
        return Meet::Wrong;
    }
    if has("free") {
        return Meet::Fine;
    }
    let sources = ["output", "power_out"];
    if sources.contains(&a) && sources.contains(&b) {
        return Meet::Wrong;
    }
    if [("output", "open_collector"), ("output", "open_emitter"), ("power_out", "open_collector"), ("power_out", "open_emitter"), ("power_out", "tri_state")].iter().any(|(x, y)| either(x, y)) {
        return Meet::Wrong;
    }
    if has("unspecified") || [("output", "tri_state"), ("bidirectional", "power_out"), ("bidirectional", "open_emitter"), ("tri_state", "power_in"), ("tri_state", "open_collector"), ("tri_state", "open_emitter")].iter().any(|(x, y)| either(x, y)) {
        return Meet::Look;
    }
    Meet::Fine
}

fn called(u: &Unit, p: &Pin) -> String {
    if u.name.starts_with('#') {
        return format!("power symbol {}", u.value);
    }
    let name = if matches!(p.name.as_str(), "" | "~") { String::new() } else { format!(" ({})", p.name) };
    format!("{} pin {}{name}", u.name, p.number)
}

/// What the pins of the project say: errors, and what a person has to look at.
fn types(w: &Wired, names: &[String]) -> (Vec<String>, Vec<String>, Vec<String>, Vec<String>) {
    let mut on: BTreeMap<usize, Vec<(&Unit, &Pin)>> = BTreeMap::new();
    for u in w.units.iter().chain(&w.signs) {
        u.pins.iter().for_each(|p| on.entry(p.net).or_default().push((u, p)));
    }
    let (mut wrong, mut look, mut idle, mut dead) = (vec![], vec![], vec![], vec![]);
    for (net, pins) in &on {
        let name = if names[*net].is_empty() { "a net" } else { names[*net].as_str() };
        for (i, (u, p)) in pins.iter().enumerate() {
            for (v, q) in &pins[i + 1..] {
                // Pins that a symbol draws at one place are one pin.
                if u.id == v.id && u.sheet == v.sheet && p.at == q.at {
                    continue;
                }
                let words = || format!("{name}: {} is {} and {} is {}", called(u, p), p.kind.replace('_', " "), called(v, q), q.kind.replace('_', " "));
                match meet(&p.kind, &q.kind) {
                    Meet::Fine => {}
                    Meet::Look => look.push(words()),
                    Meet::Wrong => wrong.push(words()),
                }
            }
        }
        let marked = w.crosses.iter().any(|c| c.2 == *net);
        if let Some((u, p)) = pins.iter().find(|(_, p)| p.kind == "input").filter(|_| !marked && pins.len() > 1 && pins.iter().all(|(_, p)| matches!(p.kind.as_str(), "input" | "power_in" | "free"))) {
            idle.push(format!("{name}: {}", called(u, p)));
        }
        // The part that needs the supply is named before the symbol that stands for it.
        let needs = pins.iter().filter(|(_, p)| p.feeds);
        if let Some((u, p)) = needs.clone().find(|(u, _)| !u.name.starts_with('#')).or_else(|| needs.clone().next()) {
            if !marked && !pins.iter().any(|(_, p)| p.kind == "power_out") {
                dead.push(format!("{name}: {}", called(u, p)));
            }
        }
    }
    (wrong, look, idle, dead)
}

/// The pins of each sheet symbol against the hierarchical labels of its file.
fn doors(files: &[(String, Vec<u8>)]) -> Result<Vec<String>, String> {
    let docs: Vec<(&str, Doc)> = files.iter().map(|(n, b)| Doc::read(b).map(|d| (n.as_str(), d)).map_err(|e| format!("{n}: {e}"))).collect::<Result<_, _>>()?;
    let mut out = vec![];
    for (name, d) in &docs {
        for s in d.root().all("sheet") {
            let file = s.field(&["Sheetfile", "Sheet file"]);
            let title = s.field(&["Sheetname", "Sheet name"]);
            let end = file.rsplit(['/', '\\']).next().unwrap_or("").to_string();
            let same: Vec<&(&str, Doc)> = docs.iter().filter(|o| o.0 == end).collect();
            let [(_, child)] = same.as_slice() else {
                return Err(format!("the sheet {title} of {name}: more than one file has the name {end}, or none"));
            };
            let pins: BTreeMap<String, String> = s.all("pin").map(|p| (p.at(1).to_string(), p.at(2).to_string())).collect();
            let labels: BTreeMap<String, String> = child.root().all("hierarchical_label").map(|l| (l.at(1).to_string(), l.one("shape").map_or(String::new(), |x| x.at(1).to_string()))).collect();
            for (p, kind) in &pins {
                match labels.get(p) {
                    None => out.push(format!("pin {p} of the sheet {title} has no label in {file}")),
                    Some(k) if k != kind => out.push(format!("pin {p} of the sheet {title} is {kind}, and its label in {file} is {k}")),
                    Some(_) => {}
                }
            }
            out.extend(labels.keys().filter(|l| !pins.contains_key(*l)).map(|l| format!("label {l} in {file} has no pin on the sheet {title}")));
        }
    }
    Ok(out)
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, _, opts) = crate::cmd::split(args, USAGE, &[])?;
    let [file] = files.as_slice() else { return Err(USAGE.into()) };
    let l = crate::netlist::load(file.as_ref())?;
    let dir = l.path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let w = crate::wired::read(&String::from_utf8_lossy(&l.files[0].1), &crate::work::beside(&dir))?;
    if w.units.is_empty() && w.lost.is_empty() {
        return Err(format!("{} has no component, so there is nothing to check", l.name));
    }
    let names = w.names();
    let mut verdicts = vec![];
    let docs: Vec<Doc> = l.files.iter().map(|(n, b)| Doc::read(b).map_err(|e| format!("{n}: {e}"))).collect::<Result<_, _>>()?;
    let powered: BTreeSet<String> = docs.iter().flat_map(check::powered).collect();
    for ((name, _), doc) in l.files.iter().zip(&docs) {
        let found: Vec<String> = check::check_in(doc, &powered).into_iter().map(|f| f.text.trim_end_matches('.').to_string()).collect();
        let n = found.len();
        verdicts.push(verdict(name, "has no errors on its own", if n == 0 { format!("{} checks", check::scope(doc).0.len()) } else { found.join("; ") }, if n == 0 { Answer::Held } else { Answer::Crossed }));
    }
    // What the nets of the whole project cannot say when they could not be followed.
    let lost = l.found.unfollowed();
    let mut rule = |what: &str, bad: Vec<String>, look: Vec<String>, needs_nets: bool| {
        let answer = if !bad.is_empty() {
            Answer::Crossed
        } else if needs_nets && !lost.is_empty() {
            Answer::NotChecked(format!("{}.", lost.join(". ")))
        } else if !look.is_empty() {
            Answer::NotChecked("KiCad warns of these by default. Look at each.".into())
        } else {
            Answer::Held
        };
        let all = if bad.is_empty() { look } else { bad };
        verdicts.push(verdict("Project", what, sorted(all).join("; "), answer));
    };
    let (wrong, look, idle, dead) = types(&w, &names);
    rule("pin types that may be connected", wrong, look, true);
    rule("inputs have a driver", idle, vec![], true);
    rule("supplies have a power output or a PWR_FLAG", dead, vec![], true);
    rule("pins are connected or marked", l.found.open.clone(), vec![], true);
    let twice = l.found.twice.iter().map(|t| format!("{t} is there twice"));
    let none = l.found.unnumbered.iter().map(|t| format!("{t} has no reference"));
    let torn = l.found.torn.iter().map(|t| format!("{t} is on two nets"));
    let forms = l.found.forms.iter().map(|t| format!("units of {t} have different footprints"));
    rule("each component has its own reference", twice.chain(none).chain(torn).chain(forms).collect(), vec![], false);
    rule("each net has its own name", l.found.one_name.clone(), vec![], true);
    // Names that a person takes for one, and KiCad for two.
    let mut alike: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for n in w.labels.iter().map(|l| &l.name).chain(w.signs.iter().filter(|s| s.pins.iter().any(|p| p.feeds)).map(|s| &s.value)) {
        alike.entry(n.to_lowercase()).or_default().insert(n.clone());
    }
    rule("names differ in more than capitals", vec![], alike.into_values().filter(|n| n.len() > 1).map(|n| n.into_iter().collect::<Vec<_>>().join(" and ")).collect(), false);
    let mut global: BTreeMap<&str, usize> = BTreeMap::new();
    w.labels.iter().filter(|l| l.global).for_each(|l| *global.entry(l.name.as_str()).or_default() += 1);
    let signs: BTreeSet<&str> = w.signs.iter().map(|s| s.value.as_str()).collect();
    rule("global labels are there more than once", vec![], global.into_iter().filter(|g| g.1 == 1 && !signs.contains(g.0)).map(|g| g.0.to_string()).collect(), false);
    rule("text variables are filled in", vec![], l.found.variables.clone(), false);
    match doors(&l.files) {
        Ok(bad) => rule("sheet pins have their labels", bad, vec![], false),
        Err(why) => verdicts.push(verdict("Project", "sheet pins have their labels", "", Answer::NotChecked(format!("{why}.")))),
    }
    let r = Report {
        title: "Electrical rule check".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{}: {} components on {} sheets.", l.name, l.list.parts.len(), w.sheets.len()),
        places: vec!["Sheet".into()],
        limits: verdicts.len(),
        verdicts,
        sources: l.files.iter().map(|(n, b)| crate::cmd::source(n, b)).collect(),
        last_word: "Pin types are judged as KiCad does by default. A project that changed these rules in KiCad has other ones. Not looked at: symbols against their libraries, simulation models and bus members; footprints are in voltage footprints. Whether the circuit is correct is your decision.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, "")
}

#[cfg(test)]
mod tests {
    use super::{meet, Meet};

    /// The table m_defaultPinMap of KiCad's erc_settings.cpp, read on 2026-12-24: . is OK, w a warning, E an error.
    #[test]
    fn row_39_pin_types_meet_as_in_kicad() {
        let kinds = ["input", "output", "bidirectional", "tri_state", "passive", "free", "unspecified", "power_in", "power_out", "open_collector", "open_emitter", "no_connect"];
        let rows = ["......w....E", ".E.w..w.EEEE", "......w.w.wE", ".w....wwEwwE", "......w....E", "...........E", "wwwww.wwwwwE", "...w..w....E", ".EwE..w.EEEE", ".E.w..w.E..E", ".Eww..w.E..E", "EEEEEEEEEEEE"];
        for (a, row) in kinds.iter().zip(rows) {
            for (b, want) in kinds.iter().zip(row.chars()) {
                let is = match meet(a, b) { Meet::Fine => '.', Meet::Look => 'w', Meet::Wrong => 'E' };
                assert_eq!(is, want, "{a} and {b}");
            }
        }
    }
}
