//! The voltages at rest of a board's schematic, at the places where they are: [`crate::bring`] works them out, and here
//! each goes back to its net. It runs again after every change of the drawing.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

use quarter_board::wired::Wired;
use quarter_board::At;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rest {
    /// The place of a net, its volts, and whether they were only taken from the name of its sign, and not worked out.
    pub volts: Vec<(At, f64, bool)>,
    /// What was left out or taken to be something, and what is wrong with the circuit.
    pub said: Vec<String>,
}

/// Where the number of a net has room: in the middle of its longest level wire, or at its first pin.
fn place(w: &Wired, net: usize) -> Option<At> {
    let wire = w.wires.iter().filter(|x| x.net == net && x.from.1 == x.to.1).max_by_key(|x| (x.from.0 - x.to.0).abs());
    wire.map(|x| ((x.from.0 + x.to.0) / 2, x.from.1)).or_else(|| w.units.iter().flat_map(|u| &u.pins).find(|p| p.net == net).map(|p| p.at))
}

pub fn rest(w: &Wired, open: &dyn Fn(&str) -> Option<String>, stop: &AtomicBool) -> Result<Rest, String> {
    let mut named = w.clone();
    // Nets without a name get one, so that their voltage finds the way back.
    for (i, n) in named.nets.iter_mut().enumerate().filter(|n| n.1.name.is_empty()) {
        n.name = format!("{}{i}", crate::bring::NAMELESS);
    }
    let b = crate::bring::bring(&named, open, &[])?;
    let a = crate::work::work(&b.sheet, "schematic", None, stop);
    let mut out = Rest { volts: vec![], said: a.faults.iter().map(|f| f.text.clone()).collect() };
    let first = a.plots.first();
    let value = |name: &str| first.and_then(|p| p.get(&format!("V({name})"))).and_then(|s| s.values.first()).copied();
    let written = |n: &str| n.trim_start_matches('/').chars().map(|c| if c.is_ascii_alphanumeric() || "_+-.".contains(c) { c } else { '_' }).collect::<String>();
    // Two names that are written the same way here cannot be told apart, so neither is shown.
    let mut seen: HashMap<String, usize> = HashMap::new();
    named.nets.iter().for_each(|n| *seen.entry(written(&n.name).to_lowercase()).or_default() += 1);
    for (i, n) in named.nets.iter().enumerate() {
        let name = written(&n.name);
        if let (Some(v), Some(at), 1, false) = (value(&name), place(w, i), seen[&name.to_lowercase()], b.has_no_voltage(i)) {
            out.volts.push((at, v, b.supplies.iter().any(|s| s.0 == n.name.trim_start_matches('/'))));
        }
    }
    // Said first: it is why numbers are missing on the schematic.
    out.said.splice(0..0, b.missing.iter().map(|m| m.why.clone()));
    out.said.extend(b.unknown.iter().map(|n| format!("{n}: voltage not known. The name of this power symbol does not give one.")));
    out.said.extend(b.taken.iter().cloned());
    out.said.extend(b.left.iter().map(|(n, v, why)| format!("{n} {v} not included: {why}.")));
    Ok(out)
}
