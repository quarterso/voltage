//! What is wrong with a drawing while it is drawn, each with its place. It looks at this one sheet: what leads to
//! another sheet is not judged here.

use std::collections::{BTreeMap, BTreeSet};

use crate::doc::Doc;
use crate::draw::{GRID, net_said};
use crate::look::{Kind, definition, things};
use crate::node::{At, MM, Node, mm};
use crate::wired::{Pin, Unit, Wired, between};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Wrong {
    /// A part with two legs has both on one net.
    BothLegs,
    /// Two power signs of different names on one net.
    TwoSupplies,
    TwoOutputs,
    TwoOfOneName,
    /// It takes power, and nothing on its net gives any.
    NoPower,
    OpenPin,
    /// A pin is marked as joined to nothing, and is joined.
    MarkedButJoined,
    WireBeside,
    WireEnds,
    LoneLabel,
    /// Two labels of different names on one net.
    TwoNames,
    /// A chip is drawn in pieces, and one of them is not on the sheet.
    MissingPiece,
    NoNumber,
    /// Its pins are not where wires usually go.
    OffGrid,
    NoValue,
}

impl Wrong {
    /// A word for programs.
    pub fn word(self) -> &'static str {
        match self {
            Wrong::BothLegs => "both-legs-on-one-net",
            Wrong::MissingPiece => "missing-piece",
            Wrong::TwoSupplies => "two-supplies",
            Wrong::TwoOutputs => "two-outputs",
            Wrong::TwoOfOneName => "two-of-one-name",
            Wrong::NoPower => "no-power",
            Wrong::OpenPin => "open-pin",
            Wrong::MarkedButJoined => "marked-but-joined",
            Wrong::WireBeside => "wire-beside-pin",
            Wrong::WireEnds => "wire-ends-in-nothing",
            Wrong::LoneLabel => "lone-label",
            Wrong::TwoNames => "two-names",
            Wrong::NoNumber => "no-number",
            Wrong::OffGrid => "off-grid",
            Wrong::NoValue => "no-value",
        }
    }
}

/// What was looked at, in the order of [`Wrong`], for the person to read beside the result.
const CHECKS: [&str; 15] = [
    "short-circuited components", "power symbols of different nets on one net", "output pins connected together", "duplicate references", "power input pins without a power output", "unconnected pins", "connected pins with a no-connect flag", "wire ends close to a pin", "unconnected wire ends", "labels on fewer than two pins", "nets with more than one name",
    "units that are not placed", "missing references", "off-grid pins", "missing values",
];

/// The nets that can go on where this sheet does not show it: on other sheets, or through a bus. On a single sheet a
/// global label is a label like any other.
fn leading(doc: &Doc, w: &Wired) -> BTreeSet<usize> {
    let single = doc.root().one("sheet").is_none() && doc.alone();
    let mut leads: BTreeSet<usize> = w.labels.iter().filter(|l| l.leads && !(single && l.global)).map(|l| l.net).chain(w.doors.iter().map(|d| d.2)).collect();
    if w.buses {
        leads.extend(w.labels.iter().map(|l| l.net));
    }
    leads
}

/// Outputs of one unit at one place. They are one output with several pins.
fn one_output<'a>(pins: &[(&'a Unit, &'a Pin)]) -> BTreeMap<(&'a str, At), Vec<(&'a Unit, &'a Pin)>> {
    let mut out: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (u, p) in pins.iter().filter(|(_, p)| matches!(p.kind.as_str(), "output" | "power_out")) {
        out.entry((u.id.as_str(), p.at)).or_default().push((*u, *p));
    }
    out
}

/// A list for a sentence that does not grow without end.
fn some(names: BTreeSet<String>) -> String {
    let more = names.len().saturating_sub(8);
    let list = names.into_iter().take(8).collect::<Vec<_>>().join(", ");
    if more == 0 { list } else { format!("{list} and {more} more") }
}

/// What was checked, and what was not. Nobody may take this for all that KiCad checks. What was not looked at on a net of
/// this very drawing is named.
pub fn scope(doc: &Doc) -> (Vec<&'static str>, Vec<String>) {
    let root = doc.root();
    let single = root.one("sheet").is_none() && doc.alone();
    let ran = CHECKS.into_iter().filter(|c| single || *c != "units that are not placed").collect();
    let mut not: Vec<String> = ["input pins without a driving output", "pin types other than output and power", "symbols and footprints against their libraries", "labels that differ only in upper and lower case", "simulation models"].map(String::from).to_vec();
    let w = doc.wired();
    let variables: BTreeSet<String> = w.units.iter().filter(|u| u.fields.iter().any(|f| f.1.contains("${"))).map(|u| u.name.clone()).collect();
    not.push(if variables.is_empty() { "text variables such as ${NAME}".into() } else { format!("text variables such as ${{NAME}}, used in {}", some(variables)) });
    let mut on: BTreeMap<usize, Vec<(&Unit, &Pin)>> = BTreeMap::new();
    w.units.iter().chain(&w.signs).for_each(|u| u.pins.iter().for_each(|p| on.entry(p.net).or_default().push((u, p))));
    let stacks: BTreeSet<String> = on.iter().filter(|(_, pins)| one_output(pins).values().any(|o| o.len() > 1)).map(|(n, _)| net_said(&w, *n)).collect();
    if !stacks.is_empty() {
        not.insert(0, format!("output pins at the same position of a symbol, assumed to be one output: {}", some(stacks)));
    }
    let names: BTreeSet<String> = leading(doc, &w).into_iter().filter(|n| on.contains_key(n)).map(|n| net_said(&w, n)).collect();
    if !names.is_empty() {
        not.insert(0, format!("power, unconnected pins and single-pin labels on nets that continue {}: {}", if w.buses { "through a bus or on other sheets" } else { "on other sheets" }, some(names)));
    }
    if !single {
        not.insert(0, "other sheets of the project".into());
        not.insert(1, "units that are not placed, since they can be on other sheets".into());
    }
    (ran, not)
}

/// The result in one line. What was checked stands under it, always.
pub fn headline(found: usize) -> String {
    match found {
        0 => "ERC: no errors".into(),
        1 => "ERC: 1 error".into(),
        n => format!("ERC: {n} errors"),
    }
}

/// Beside every result, with none found too.
pub const REST: &str = "Run KiCad's ERC before you order: it has more checks. Whether the circuit is correct is your decision.";

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub wrong: Wrong,
    pub at: At,
    pub text: String,
    /// The things it is about.
    pub ids: Vec<String>,
}

/// So near to a pin, a wire that ends was meant for it.
const NEAR: i64 = 25_400;

fn pin_called(u: &Unit, p: &Pin) -> String {
    let name = if u.name.starts_with('#') { format!("power symbol {}", u.value) } else { u.name.clone() };
    match p.name.as_str() {
        _ if u.name.starts_with('#') => name,
        "" | "~" => format!("{name} pin {}", p.number),
        n if n == p.number || n.ends_with(&format!("_{}", p.number)) => format!("{name} pin {}", p.number),
        n => format!("{name} pin {} ({n})", p.number),
    }
}

/// Pins of one part at one place, with all of their numbers: "Q1 pins 1, 2, 3 (S)".
fn pins_called(pins: &[(&Unit, &Pin)]) -> String {
    let (u, p) = pins[0];
    let mut numbers: Vec<&str> = pins.iter().map(|(_, p)| p.number.as_str()).collect();
    numbers.sort_by_key(|n| (n.parse::<u32>().unwrap_or(u32::MAX), *n));
    numbers.dedup();
    if numbers.len() < 2 || u.name.starts_with('#') {
        return pin_called(u, p);
    }
    let names: BTreeSet<&str> = pins.iter().map(|(_, p)| p.name.as_str()).filter(|n| !matches!(*n, "" | "~")).collect();
    let names = if names.is_empty() { String::new() } else { format!(" ({})", names.into_iter().collect::<Vec<_>>().join(", ")) };
    format!("{} pins {}{names}", u.name, numbers.join(", "))
}

/// Everything that was found, the worst first.
pub fn check(doc: &Doc) -> Vec<Finding> {
    check_in(doc, &BTreeSet::new())
}

/// The power symbols of this sheet whose net gets its power on it, by name. One name is one net on all sheets of a project.
pub fn powered(doc: &Doc) -> BTreeSet<String> {
    let w = doc.wired();
    let gives: BTreeSet<usize> = w.units.iter().chain(&w.signs).flat_map(|u| &u.pins).filter(|p| p.kind == "power_out").map(|p| p.net).collect();
    // Files of KiCad 6 can have signs without a value: nothing says that two of them are one supply.
    w.signs.iter().filter(|s| !matches!(s.value.trim(), "" | "~") && s.pins.iter().any(|p| p.feeds && gives.contains(&p.net))).map(|s| s.value.clone()).collect()
}

/// The ends of the entries of a bus that lie on no bus line: where a wire goes on into the bus. An entry that touches no bus leads
/// nowhere, and a wire that ends on it still ends in nothing.
fn entries(root: &Node, all: &[crate::look::Thing]) -> BTreeSet<At> {
    let on_bus = |p: At| all.iter().filter(|t| t.kind == Kind::Other).any(|t| t.points.contains(&p) || t.points.windows(2).any(|s| between(p, s[0], s[1])));
    root.all("bus_entry").filter_map(|e| {
        let (a, size) = (e.spot(), e.one("size")?);
        let b = (a.0 + size.step(1), a.1 + size.step(2));
        match (on_bus(a), on_bus(b)) {
            (true, _) => Some(b),
            (_, true) => Some(a),
            _ => None,
        }
    }).collect()
}

/// The same for a sheet of a project where these power symbols get their power on another sheet.
pub fn check_in(doc: &Doc, elsewhere: &BTreeSet<String>) -> Vec<Finding> {
    let w = doc.wired();
    let root = doc.root();
    let all = things(&root);
    let mut out = vec![];
    let mut add = |wrong, at, text: String, ids: Vec<String>| out.push(Finding { wrong, at, text, ids });
    // Who is on each net.
    let mut on: BTreeMap<usize, Vec<(&Unit, &Pin)>> = BTreeMap::new();
    for u in w.units.iter().chain(&w.signs) {
        u.pins.iter().for_each(|p| on.entry(p.net).or_default().push((u, p)));
    }
    // A net that leads to another sheet can be joined to anything there.
    let leads = leading(doc, &w);
    let signs: BTreeSet<&str> = w.signs.iter().map(|s| s.id.as_str()).collect();
    // Every sign of one name is one net, so a sign has to touch something where it stands.
    for u in &w.signs {
        let alone = |p: &Pin| !w.units.iter().chain(&w.signs).any(|o| o.id != u.id && o.pins.iter().any(|q| q.at == p.at)) && !w.wires.iter().any(|x| x.from == p.at || x.to == p.at || between(p.at, x.from, x.to) && w.dots.iter().any(|d| d.1 == p.at)) && !w.labels.iter().any(|l| l.at == p.at) && !w.doors.iter().any(|d| d.1 == p.at) && !w.crosses.iter().any(|c| c.1 == p.at);
        if let Some(p) = u.pins.iter().find(|p| alone(p)) {
            add(Wrong::OpenPin, p.at, format!("Power symbol {} is unconnected. Connect it, or delete it.", u.value), vec![u.id.clone()]);
        }
    }
    let marked: BTreeSet<usize> = w.crosses.iter().map(|c| c.2).collect();
    let labelled: BTreeSet<usize> = w.labels.iter().map(|l| l.net).collect();

    for (net, pins) in &on {
        let supplies: BTreeMap<&str, &Unit> = pins.iter().filter(|(u, p)| p.feeds && w.signs.iter().any(|s| s.id == u.id)).map(|(u, _)| (u.value.as_str(), *u)).collect();
        if supplies.len() > 1 {
            let names: Vec<&str> = supplies.keys().copied().collect();
            let last = supplies.values().last().expect("two");
            add(Wrong::TwoSupplies, last.at, format!("Short circuit between {}. These power symbols are on the same net.", names.join(" and ")), supplies.values().map(|u| u.id.clone()).collect());
        }
        let gives: Vec<&(&Unit, &Pin)> = pins.iter().filter(|(_, p)| matches!(p.kind.as_str(), "output" | "power_out")).collect();
        let outputs = one_output(pins);
        if outputs.len() > 1 {
            let first: Vec<(&Unit, &Pin)> = outputs.values().map(|o| o[0]).collect();
            let (u, p) = first[0];
            let names: Vec<String> = first.iter().take(3).map(|(u, p)| pin_called(u, p)).collect();
            let more = if first.len() > 3 { format!(" and {} more", first.len() - 3) } else { String::new() };
            // Two supply outputs of one name on one part, such as VCAP, can belong together.
            let text = if first.iter().all(|(v, q)| v.name == u.name && q.name == p.name && q.kind == "power_out") {
                format!("Power output pins of {} with the same name, {}, are connected: {}{more}. KiCad reports this as an error. Check the data sheet.", u.name, p.name, names.join(" and "))
            } else {
                format!("Output pins on the same net, {}: {}{more}. They can damage each other. Connect only one.", net_said(&w, *net), names.join(" and "))
            };
            add(Wrong::TwoOutputs, first[1].1.at, text, gives.iter().map(|g| g.0.id.clone()).collect());
        }
        // Pins that a symbol draws at one place are one place. Alone they are connected to nothing, however many they are.
        let one_place = pins.iter().all(|(u, p)| u.id == pins[0].0.id && p.at == pins[0].1.at);
        let alone = one_place && !labelled.contains(net);
        let fed = pins.iter().any(|(u, p)| p.feeds && signs.contains(u.id.as_str()) && elsewhere.contains(&u.value));
        if !leads.contains(net) && !alone && !fed && !gives.iter().any(|(_, p)| p.kind == "power_out") {
            // The part that needs it is named before the sign that stands for it.
            if let Some((u, p)) = pins.iter().find(|(u, p)| p.feeds && !u.name.starts_with('#')).or_else(|| pins.iter().find(|(_, p)| p.feeds)) {
                let who = if u.name.starts_with('#') { String::new() } else { format!(" {} needs power.", pin_called(u, p)) };
                add(Wrong::NoPower, p.at, format!("No power output on {}.{who} If power comes from outside this schematic, place a PWR_FLAG on the net.", net_said(&w, *net)), vec![u.id.clone()]);
            }
        }
        // What has a label and no other pin is told of the label.
        let (u, p) = *pins.iter().find(|(_, p)| !p.hidden).unwrap_or(&pins[0]);
        if alone && !leads.contains(net) && !marked.contains(net) && !signs.contains(u.id.as_str()) && pins.iter().any(|(_, p)| p.kind != "no_connect" && !(p.hidden && p.feeds)) {
            add(Wrong::OpenPin, p.at, format!("{} {} unconnected. Connect {}, or add a no-connect flag.", pins_called(pins), if pins.len() > 1 { "are" } else { "is" }, if pins.len() > 1 { "them" } else { "it" }), vec![u.id.clone()]);
        }
        for c in w.crosses.iter().filter(|c| c.2 == *net && !one_place) {
            let (u, p) = pins.iter().find(|(_, p)| p.at == c.1).unwrap_or(&pins[0]);
            add(Wrong::MarkedButJoined, c.1, format!("{} has a no-connect flag, but is connected to {}. Remove the flag or the connection.", pin_called(u, p), net_said(&w, *net)), vec![u.id.clone()]);
        }
    }

    for u in &w.units {
        // What is made to join two nets, or to be pressed onto a wire, may have both on one.
        let letters = u.name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '?');
        let bridge = matches!(letters, "J" | "P" | "CN" | "JP" | "NT" | "TP" | "H" | "MH" | "SB") || ["jumper", "nettie", "net-tie", "bridge", "mounting", "testpoint"].iter().any(|k| u.kind.to_lowercase().contains(k));
        if let [a, b] = &u.pins[..] && a.net == b.net && a.at != b.at && !bridge && !u.name.starts_with('#') {
            add(Wrong::BothLegs, u.at, format!("{} is short-circuited: both pins are on {}.", u.name, net_said(&w, a.net)), vec![u.id.clone()]);
        }
        if let Some(p) = u.pins.iter().find(|p| p.at.0 % GRID != 0 || p.at.1 % GRID != 0) {
            add(Wrong::OffGrid, p.at, format!("{} is off the 1.27 mm grid. A wire can look connected and miss its pins.", u.name), vec![u.id.clone()]);
        }
        if matches!(u.value.trim(), "" | "~") && !u.name.starts_with('#') {
            add(Wrong::NoValue, u.at, format!("{} has no value. Enter one.", u.name), vec![u.id.clone()]);
        }
    }

    // A sheet that is used twice has its parts twice, but it is read here on its own.
    let mut names: BTreeMap<&str, Vec<&Unit>> = BTreeMap::new();
    for u in &w.units {
        names.entry(&u.name).or_default().push(u);
    }
    for (name, units) in names {
        if name.ends_with('?') || !name.ends_with(|c: char| c.is_ascii_digit()) {
            for u in units.iter().filter(|u| !u.name.starts_with('#')) {
                add(Wrong::NoNumber, u.at, format!("{} has no reference designator. Run annotate.", if u.value.is_empty() { "A component" } else { &u.value }), vec![u.id.clone()]);
            }
            continue;
        }
        for (k, u) in units.iter().enumerate().skip(1) {
            let (double, other) = (units[..k].iter().any(|o| o.unit == u.unit || o.kind != u.kind), units[..k].iter().any(|o| o.value != u.value));
            if double || other {
                add(Wrong::TwoOfOneName, u.at, if double { format!("Duplicate reference {name}. Run annotate, or enter a different reference.") } else { format!("Units of {name} have different values. Enter the same value for all.") }, units.iter().map(|u| u.id.clone()).collect());
                break;
            }
        }
    }

    // The pieces of a chip can stand on other sheets, so only a drawing of one sheet is asked.
    if root.one("sheet").is_none() && doc.alone() {
        let mut there: BTreeMap<(&str, &str), (&Unit, BTreeSet<i64>)> = BTreeMap::new();
        for u in &w.units {
            there.entry((&u.name, &u.kind)).or_insert((u, BTreeSet::new())).1.insert(u.unit);
        }
        for ((name, _), (u, units)) in there {
            let Some((def, ..)) = Doc::thing(&root, &u.id).and_then(|n| definition(&root, n)) else { continue };
            let last = def.all("symbol").filter_map(|s| s.at(1).rsplitn(3, '_').nth(1)?.parse::<i64>().ok()).max().unwrap_or(1);
            // The pins of every piece stand under nought, and are there with the first.
            let own = |k: i64| def.all("symbol").filter(move |s| s.at(1).rsplitn(3, '_').nth(1) == Some(&k.to_string()[..])).flat_map(|s| s.all("pin")).map(|p| p.at(1).to_string()).collect::<Vec<_>>();
            for k in (1..=last).filter(|k| !units.contains(k)) {
                let pins = own(k);
                if pins.iter().any(|p| p == "power_in") {
                    add(Wrong::MissingPiece, u.at, format!("Unit {k} of {name} is not placed. It has the power pins, so {name} has no supply."), vec![u.id.clone()]);
                } else if pins.iter().any(|p| p == "input") {
                    add(Wrong::MissingPiece, u.at, format!("Unit {k} of {name} is not placed, so its inputs are unconnected."), vec![u.id.clone()]);
                }
            }
        }
    }

    // Wires that end where nothing is.
    let into_bus = entries(&root, &all);
    let pins: Vec<(&Unit, &Pin)> = w.units.iter().chain(&w.signs).flat_map(|u| u.pins.iter().map(move |p| (u, p))).collect();
    for t in all.iter().filter(|t| t.kind == Kind::Wire) {
        for p in [t.points.first(), t.points.last()].into_iter().flatten() {
            if into_bus.contains(p) || !dangles(&w, &pins, *p, &t.id, &all) {
                continue;
            }
            let near = pins.iter().map(|(u, q)| (((q.at.0 - p.0) as f64).hypot((q.at.1 - p.1) as f64), u, q)).filter(|n| n.0 <= NEAR as f64 && n.2.net != net_at(&w, *p)).min_by(|a, b| a.0.total_cmp(&b.0));
            match near {
                Some((far, u, q)) => add(Wrong::WireBeside, *p, format!("Wire end is {:.2} mm from {} and is not connected to it.", far / MM, pin_called(u, q)), vec![t.id.clone(), u.id.clone()]),
                None => add(Wrong::WireEnds, *p, format!("Unconnected wire end at {}, {} mm.", mm(p.0), mm(p.1)), vec![t.id.clone()]),
            }
        }
    }
    // A label has to touch something where it is, whatever else has its name.
    let bare = |p: At| !into_bus.contains(&p) && !pins.iter().any(|(_, q)| q.at == p) && !w.doors.iter().any(|d| d.1 == p) && !all.iter().any(|t| matches!(t.kind, Kind::Wire | Kind::Other) && t.points.windows(2).any(|s| s[0] == p || s[1] == p || between(p, s[0], s[1])));
    for t in all.iter().filter(|t| t.kind == Kind::Label) {
        if bare(t.at) {
            add(Wrong::LoneLabel, t.at, format!("Label {} is not connected to anything. Move it onto a pin or a wire, or delete it.", t.name), vec![t.id.clone()]);
            continue;
        }
        let Some(l) = w.labels.iter().find(|l| l.at == t.at && l.name == t.name && !leads.contains(&l.net)) else { continue };
        match on.get(&l.net).map_or(0, Vec::len) {
            0 => add(Wrong::LoneLabel, l.at, format!("Label {} is not connected to any pin.", l.name), vec![t.id.clone()]),
            1 => add(Wrong::LoneLabel, l.at, format!("Label {} is connected to only one pin. Check the spelling, and the other end of the net.", l.name), vec![t.id.clone()]),
            _ => {}
        }
    }
    let mut called: BTreeMap<usize, BTreeMap<&str, At>> = BTreeMap::new();
    for l in &w.labels {
        called.entry(l.net).or_default().entry(&l.name).or_insert(l.at);
    }
    // A power sign gives its net a name too.
    for (u, p) in w.signs.iter().flat_map(|u| u.pins.iter().map(move |p| (u, p))).filter(|(_, p)| p.feeds) {
        if let Some(names) = called.get_mut(&p.net) {
            names.entry(&u.value).or_insert(u.at);
        }
    }
    for names in called.values().filter(|n| n.len() > 1) {
        let said: Vec<&str> = names.keys().copied().take(3).collect();
        let at = *names.values().last().expect("two");
        add(Wrong::TwoNames, at, format!("More than one name on the same net: {}. The netlist uses only one.", said.join(" and ")), all.iter().filter(|t| t.kind == Kind::Label && names.contains_key(t.name.as_str())).map(|t| t.id.clone()).collect());
    }
    out.sort_by_key(|f| (f.wrong, f.at));
    out
}

fn net_at(w: &Wired, p: At) -> usize {
    w.wires.iter().find(|x| x.from == p || x.to == p).map_or(usize::MAX, |x| x.net)
}

/// Nothing else is at this end of a wire.
fn dangles(w: &Wired, pins: &[(&Unit, &Pin)], p: At, own: &str, all: &[crate::look::Thing]) -> bool {
    let met = pins.iter().any(|(_, q)| q.at == p) || w.labels.iter().any(|l| l.at == p) || w.doors.iter().any(|d| d.1 == p) || w.crosses.iter().any(|c| c.1 == p);
    let dot = w.dots.iter().any(|d| d.1 == p);
    let wires = all.iter().filter(|t| t.id != own && matches!(t.kind, Kind::Wire | Kind::Other));
    !met && !wires.into_iter().any(|t| t.points.first() == Some(&p) || t.points.last() == Some(&p) || (dot || t.kind == Kind::Other) && t.points.windows(2).any(|s| between(p, s[0], s[1])))
}
