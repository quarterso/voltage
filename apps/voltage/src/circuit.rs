//! What is on which net, from a KiCad schematic with all its sheets or from a board, for the commands that check a table
//! of pins against a design.

use std::path::Path;

use crate::netlist::{Netlist, Part, Pin};

pub struct Circuit {
    pub name: String,
    pub list: Netlist,
    /// Each file that was read, with its bytes.
    pub files: Vec<(String, Vec<u8>)>,
}

impl Circuit {
    pub fn sources(&self) -> Vec<quarter_report::Source> {
        self.files.iter().map(|f| quarter_report::Source { name: f.0.clone(), sha256: quarter_report::sha256(&f.1) }).collect()
    }
}

pub fn read(path: &Path) -> Result<Circuit, String> {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kicad_pcb")) {
        let l = crate::netlist::load(path)?;
        let why = l.found.wrong().into_iter().map(|(w, who)| format!("{w}: {}", who.join(", "))).chain(l.found.unfollowed()).next();
        return match why {
            Some(why) => Err(format!("{} cannot be read for its nets. {why}", l.path.display())),
            None => Ok(Circuit { name: l.name, list: l.list, files: l.files }),
        };
    }
    let board = crate::pcb::load(path)?;
    let twice = board.twice();
    if !twice.is_empty() {
        return Err(format!("more than one footprint has the reference {}", twice.join(", ")));
    }
    let mut list = Netlist::default();
    for f in &board.feet {
        list.parts.push(Part { name: f.reference.clone(), value: f.value.clone(), dnp: f.has("dnp"), ..Part::default() });
        for p in f.pads.iter().filter(|p| !p.unplated && !p.number.is_empty()) {
            let net = if p.net.is_empty() { format!("unconnected-({}-Pad{})", f.reference, p.number) } else { p.net.clone() };
            let pin = Pin { part: f.reference.clone(), pin: p.number.clone(), function: p.function.clone(), kind: p.pin_type.clone() };
            let on = list.nets.entry(net).or_default();
            if !on.contains(&pin) {
                on.push(pin);
            }
        }
    }
    let name = board.name.clone();
    Ok(Circuit { name: name.clone(), list, files: vec![(name, board.bytes)] })
}

/// The pins of a part that a person names by number or by name, each with its net.
pub fn pins<'a>(list: &'a Netlist, part: &str, written: &str) -> Vec<(&'a str, &'a Pin)> {
    let mut mine: Vec<(&'a str, &'a Pin)> = vec![];
    for (net, all) in &list.nets {
        mine.extend(all.iter().filter(|p| p.part == part).map(|p| (net.as_str(), p)));
    }
    if mine.iter().any(|x| x.1.pin == written) {
        mine.retain(|x| x.1.pin == written);
        return mine;
    }
    mine.retain(|x| {
        let suffix = format!("_{}", x.1.pin);
        let own = x.1.function.strip_suffix(suffix.as_str()).unwrap_or(&x.1.function);
        own.eq_ignore_ascii_case(written) || own.split('/').any(|n| n.eq_ignore_ascii_case(written))
    });
    mine
}

/// A name that says a signal and no supply: an enable, a select, a sync, a power good, a feedback or a sense line.
fn signal(net: &str) -> bool {
    let n = net.rsplit('/').next().unwrap_or("").to_uppercase();
    let n = n.trim_end_matches(|c: char| c.is_ascii_digit());
    n == "EN" || n.starts_with("EN_") || n.ends_with("_EN") || n.contains("_EN_") || ["SEL", "SYNC", "PG", "OK", "FB", "SENSE", "DET"].iter().any(|s| n.ends_with(s))
}

/// Whether a net carries a supply, by its name: "+5V", "3V3_AUX", "IOVDD", "VCC_IO", "VBAT".
pub fn supply(net: &str) -> bool {
    let n = net.trim_start_matches('/').to_uppercase();
    let volts = |w: &str| w.contains('V') && w.starts_with(|c: char| c.is_ascii_digit()) && w.chars().all(|c| c.is_ascii_digit() || c == 'V' || c == '.');
    if signal(net) && !n.starts_with('+') {
        return false;
    }
    n.starts_with('+') || n.contains("VCC") || n.contains("VDD") || ["VBAT", "VBUS", "VIN", "VREF"].iter().any(|p| n.starts_with(p)) || n.split('_').any(volts)
}

/// A net that may carry a supply although its name does not say which: "VSYS", "VMCU", "MAIN_PWR", "SYS3V3", or a net with
/// a power pin on it.
pub fn like_supply(list: &Netlist, net: &str) -> bool {
    if list.nets.get(net).into_iter().flatten().any(|p| p.kind.starts_with("power")) {
        return true;
    }
    if signal(net) {
        return false;
    }
    let n = net.rsplit('/').next().unwrap_or("").to_uppercase();
    let chars: Vec<char> = n.chars().collect();
    n.starts_with('V')
        || ["PWR", "POWER", "SUPPLY", "RAIL", "BAT"].iter().any(|w| n.contains(w))
        || chars.windows(2).any(|w| w[0].is_ascii_digit() && w[1] == 'V')
}

/// The same for the far end of a resistor, where a capacitor to ground is a sign of a supply too, unless a signal pin of a
/// chip is on the net, as behind an RC filter.
pub fn may_be_rail(list: &Netlist, net: &str) -> bool {
    let grounded = |part: &str| list.nets.iter().any(|(n, all)| crate::bring::ground(n) && all.iter().any(|p| p.part == part));
    let driven = list.nets.get(net).into_iter().flatten().any(|p| ["input", "output", "bidirectional", "tri_state", "open_collector", "open_emitter"].iter().any(|k| p.kind.starts_with(k)));
    like_supply(list, net) || !signal(net) && !driven && list.nets.get(net).into_iter().flatten().any(|p| letters(&p.part) == "C" && grounded(&p.part))
}

/// The letters that a reference begins with: "R" of "R12".
pub fn letters(part: &str) -> &str {
    &part[..part.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(part.len())]
}

/// A resistor on a net, with the net on its far side.
pub struct Resistor<'a> {
    pub name: &'a str,
    /// Ohms; None when the value is not a number.
    pub ohms: Option<f64>,
    pub to: &'a str,
}

/// The fitted resistors with one end on this net. The error names a resistor that does not have two ends.
pub fn resistors<'a>(list: &'a Netlist, net: &str) -> Result<Vec<Resistor<'a>>, String> {
    let mut out = vec![];
    for pin in list.nets.get(net).into_iter().flatten() {
        let kind = letters(&pin.part);
        if kind == "RN" || kind == "RP" {
            return Err(format!("{} is a resistor network on {net}, and which of its pins belong together is not known", pin.part));
        }
        if kind != "R" {
            continue;
        }
        let Some(part) = list.parts.iter().find(|p| p.name == pin.part) else { continue };
        if part.dnp {
            continue;
        }
        let mut ends: Vec<(&'a str, &'a str)> = vec![];
        for (n, all) in &list.nets {
            ends.extend(all.iter().filter(|p| p.part == pin.part).map(|p| (p.pin.as_str(), n.as_str())));
        }
        if ends.len() != 2 {
            return Err(format!("{} has {} pins, not 2", pin.part, ends.len()));
        }
        let far = if ends[0].0 == pin.pin { ends[1].1 } else { ends[0].1 };
        if far == net {
            continue;
        }
        let ohms = crate::value::parse_eng(&part.value).filter(|v| *v >= 0.);
        out.push(Resistor { name: part.name.as_str(), ohms, to: far });
    }
    Ok(out)
}

/// Resistors side by side; None when a value is not known.
pub fn parallel(all: &[&Resistor]) -> Option<f64> {
    let mut sum = 0.;
    for r in all {
        let v = r.ohms?;
        if v == 0. {
            return Some(0.);
        }
        sum += 1. / v;
    }
    (sum > 0.).then(|| 1. / sum)
}
