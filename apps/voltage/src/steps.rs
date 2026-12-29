//! The way to the answer, as one would write it on paper: the currents at each wire, Ohm's law at each resistor,
//! where each transistor works and what it does to a small signal, and what one part sees of the rest (Thévenin).
//! Every number comes from the simulator's point of rest; the lines say how the numbers hang together.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use quarter_schematic::{Item, Nets, Placed, Sheet, nets, symbol};
use quarter_spice::{Circuit, Plot, parse_number, run};

use crate::work::{Answer, files, plain_name};

/// A heading and the lines under it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Block {
    pub title: String,
    /// The place of the part in the drawing's items, when it is about one.
    pub part: Option<usize>,
    pub lines: Vec<String>,
}

/// A number with three digits and its unit: "2.50 mA".
pub fn show(v: f64, unit: &str) -> String {
    if !v.is_finite() {
        return "–".into();
    }
    // Less than an atto of anything is the rounding of a computer.
    if v.abs() < 1e-18 {
        return format!("0 {unit}").trim_end().into();
    }
    let mut e = ((v.abs() * (1. + 1e-12)).log10() / 3.).floor().clamp(-6., 4.) as i32;
    // Two currents that are the same must not differ in their last digit.
    let mut s = v / 1000f64.powi(e) * (1. + 1e-9);
    if s.abs() >= 999.5 && e < 4 {
        (s, e) = (s / 1000., e + 1);
    }
    let places = if s.abs() >= 99.95 { 0 } else if s.abs() >= 9.995 { 1 } else { 2 };
    let prefix = ["a", "f", "p", "n", "µ", "m", "", "k", "M", "G", "T"][(e + 6) as usize];
    format!("{s:.places$} {prefix}{unit}").trim_end().replace('-', "−")
}

/// A number inside a sum: one below zero stands in brackets.
fn term(v: f64, unit: &str) -> String {
    let s = show(v, unit);
    if s.starts_with('−') { format!("({s})") } else { s }
}

/// The currents and voltages of one point of rest.
struct Rest<'a> {
    sheet: &'a Sheet,
    nets: Nets,
    op: &'a Plot,
    netlist: &'a str,
}

impl Rest<'_> {
    fn names(&self, p: &Placed) -> Vec<String> {
        p.pins().iter().filter_map(|q| self.nets.at(*q)).map(|n| n.name.clone()).collect()
    }

    fn volt(&self, net: &str) -> Option<f64> {
        if net == "0" { Some(0.) } else { self.op.get(&format!("V({net})"))?.values.first().copied() }
    }

    /// "I" of a part with two pins, "Ic" of a transistor.
    fn amp(&self, what: &str, part: &str) -> Option<f64> {
        self.op.series.iter().find(|s| s.name.split_once('(').is_some_and(|(a, b)| a == what && plain_name(b.trim_end_matches(')')) == part))?.values.first().copied()
    }

    /// The current into each pin of a part. The simulator counts it into the first pin and out of the second.
    fn into_pins(&self, p: &Placed) -> Option<Vec<f64>> {
        let sym = symbol(&p.symbol)?;
        match sym.prefix {
            "Q" => ["Ic", "Ib", "Ie"].iter().map(|w| self.amp(w, p.name())).collect(),
            "M" | "J" if sym.pins.len() == 3 => ["Id", "Ig", "Is"].iter().map(|w| self.amp(w, p.name())).collect(),
            _ if sym.pins.len() == 2 => self.amp("I", p.name()).map(|i| vec![i, -i]),
            _ => None,
        }
    }

    /// A number of the part's model, as the netlist has it.
    fn model(&self, name: &str, key: &str) -> Option<f64> {
        let line = self.netlist.lines().find(|l| {
            let mut w = l.split(|c: char| c.is_whitespace() || c == '(');
            w.next().is_some_and(|k| k.eq_ignore_ascii_case(".model")) && w.next().is_some_and(|n| n.eq_ignore_ascii_case(name))
        })?;
        line.split(|c: char| c.is_whitespace() || "(),".contains(c)).filter_map(|w| w.split_once('=')).find(|(k, _)| k.eq_ignore_ascii_case(key)).and_then(|(_, v)| parse_number(v))
    }
}

fn first_word(p: &Placed) -> &str {
    p.value().split_whitespace().next().unwrap_or_default()
}

/// Everything that can be said of a circuit at rest. Empty when there is no point of rest.
pub fn steps(s: &Sheet, a: &Answer) -> Vec<Block> {
    let Some(op) = a.plots.iter().find(|p| p.title == "Operating point") else { return vec![] };
    let r = Rest { sheet: s, nets: nets(s), op, netlist: &a.netlist };
    // A source that only moves leaves nothing to write down at rest.
    if op.series.iter().all(|x| x.values.first().is_none_or(|v| v.abs() < 1e-12)) {
        return vec![Block { title: "Everything rests at 0".into(), lines: vec!["No source gives anything steady here, so every voltage and current is 0 at rest.".into(), "What moves is under Curves. What a part sees of the rest holds all the same.".into()], part: None }];
    }
    let mut out = vec![];
    let mut ohm = Block { title: "Ohm's law and the heat".into(), ..Block::default() };
    for (i, p) in s.parts() {
        let Some(sym) = symbol(&p.symbol) else { continue };
        match sym.prefix {
            "R" => ohm.lines.extend(resistor(&r, p)),
            "D" => out.extend(diode(&r, i, p)),
            "Q" => out.extend(bipolar(&r, i, p)),
            "M" => out.extend(mosfet(&r, i, p)),
            "X" if sym.name.starts_with("OpAmps") => out.extend(op_amp(&r, i, p)),
            _ => {}
        }
    }
    // Where each transistor, diode and amplifier works comes first: it decides the rest.
    wires(&r, &mut out);
    if !ohm.lines.is_empty() {
        out.push(ohm);
    }
    out
}

/// Kirchhoff at every wire: what leaves it adds up to nothing.
fn wires(r: &Rest, out: &mut Vec<Block>) {
    for n in r.nets.all.iter().filter(|n| n.name != "0") {
        let Some(v) = r.volt(&n.name) else { continue };
        let mut b = Block { title: format!("Wire {}: {}", n.name, show(v, "V")), ..Block::default() };
        let (mut sum, mut whole) = (vec![], true);
        for (_, p) in r.sheet.parts() {
            let Some(sym) = symbol(&p.symbol) else { continue };
            let at = r.names(p);
            let Some(flows) = r.into_pins(p) else {
                // An op amp's output or a controlled source with four pins: its current has no line here.
                whole &= !at.contains(&n.name);
                continue;
            };
            for (k, _) in at.iter().enumerate().filter(|(_, x)| **x == n.name) {
                let i = flows[k];
                if at.len() == 2 && at[0] == at[1] {
                    continue;
                }
                let far = if at.len() == 2 { at[1 - k].as_str() } else { "" };
                let place = if far == "0" { "ground".to_string() } else { format!("wire {far}") };
                b.lines.push(match (sym.prefix, parse_number(first_word(p)), r.volt(far)) {
                    ("R", Some(ohm), Some(w)) if ohm != 0. => format!("through {} to {place}: ({} − {}) / {} = {}", p.name(), show(v, "V"), term(w, "V"), show(ohm, "Ω"), show(i, "A")),
                    ("C", ..) => format!("into {}: 0 A, for a capacitor lets no steady current through", p.name()),
                    _ if at.len() == 2 => format!("into {}: {}", p.name(), show(i, "A")),
                    _ => format!("into the {} of {}: {}", sym.pins.get(k).map_or("pin", |x| x.name), p.name(), show(i, "A")),
                });
                sum.push(i);
            }
        }
        if b.lines.is_empty() {
            continue;
        }
        let most = sum.iter().fold(0f64, |m, i| m.max(i.abs()));
        let total: f64 = sum.iter().sum();
        if whole && sum.len() > 1 && total.abs() <= 1e-6 * most + 1e-12 {
            b.lines.push(format!("Kirchhoff: {} = 0", sum.iter().enumerate().map(|(k, i)| if k == 0 { show(*i, "A") } else { term(*i, "A") }).collect::<Vec<_>>().join(" + ")));
        }
        out.push(b);
    }
}

fn resistor(r: &Rest, p: &Placed) -> Option<String> {
    let (at, i) = (r.names(p), r.amp("I", p.name())?);
    let v = r.volt(at.first()?)? - r.volt(at.get(1)?)?;
    let ohm = parse_number(first_word(p))?;
    Some(format!("{}: {} / {} = {}, and {} × {} = {}", p.name(), show(v.abs(), "V"), show(ohm, "Ω"), show(i.abs(), "A"), show(v.abs(), "V"), show(i.abs(), "A"), show((v * i).abs(), "W")))
}

/// kT/q at 27 °C, where the simulator works unless the drawing says otherwise.
const VT: f64 = 0.025865;

fn warm(r: &Rest) -> bool {
    at_27(r.netlist)
}

/// Whether nothing in a netlist sets the temperature. With `.step temp` the values at rest are those of the first step, and
/// that is seldom at 27 °C.
fn at_27(netlist: &str) -> bool {
    !netlist.lines().any(|l| {
        let l = l.trim().to_lowercase();
        let stepped = l.starts_with(".step") && l.split_whitespace().any(|w| w == "temp");
        l.starts_with(".temp") || stepped || l.split_whitespace().collect::<String>().contains("temp=")
    })
}

fn diode(r: &Rest, i: usize, p: &Placed) -> Option<Block> {
    let at = r.names(p);
    let (v, a) = (r.volt(at.first()?)? - r.volt(at.get(1)?)?, r.amp("I", p.name())?);
    let mut lines = vec![format!("VD = {}, ID = {}", show(v, "V"), show(a, "A"))];
    if a > 1e-6 {
        let n = r.model(first_word(p), "N").unwrap_or(1.);
        lines.push("It conducts.".into());
        if warm(r) {
            lines.push(format!("For a small signal: rd ≈ n · VT / ID = {n} × 25.9 mV / {} = {}", show(a, "A"), show(n * VT / a, "Ω")));
        }
    } else if a < -1e-6 {
        lines.push("It breaks through backwards, as a Zener diode does when it holds a voltage.".into());
    } else {
        lines.push("It blocks: hardly any current goes through.".into());
    }
    Some(Block { title: format!("Diode {}", p.name()), part: Some(i), lines })
}

fn bipolar(r: &Rest, i: usize, p: &Placed) -> Option<Block> {
    let at = r.names(p);
    let (vc, vb, ve) = (r.volt(at.first()?)?, r.volt(at.get(1)?)?, r.volt(at.get(2)?)?);
    let (ic, ib) = (r.amp("Ic", p.name())?, r.amp("Ib", p.name())?);
    let pnp = symbol(&p.symbol)?.name == "pnp";
    // A PNP works with every sign turned.
    let (way, be, ce) = if pnp { (-1., "VEB", "VEC") } else { (1., "VBE", "VCE") };
    let (vbe, vce, c, b) = (way * (vb - ve), way * (vc - ve), way * ic, way * ib);
    let mut lines = vec![format!("{be} = {}, {ce} = {}", show(vbe, "V"), show(vce, "V")), format!("IC = {}, IB = {}", show(c, "A"), show(b, "A"))];
    if c < 1e-7 {
        lines.push("It is off: hardly any current goes through the collector.".into());
    } else if vce < 0.2 {
        lines.push(format!("It is saturated: {ce} is below 0.2 V, so it is a closed switch and not an amplifier."));
    } else if b > 0. {
        let beta = c / b;
        lines.push(format!("It is active: β = IC / IB = {beta:.0}"));
        if warm(r) {
            let gm = c / VT;
            lines.push(format!("For a small signal: gm ≈ IC / VT = {} / 25.9 mV = {}", show(c, "A"), show(gm, "S")));
            lines.push(format!("rπ ≈ β / gm = {}", show(beta / gm, "Ω")));
        }
        if let Some(va) = r.model(first_word(p), "Vaf") {
            lines.push(format!("ro ≈ (VA + {ce}) / IC = ({} + {}) / {} = {}", show(va, "V"), show(vce, "V"), show(c, "A"), show((va + vce) / c, "Ω")));
        }
    }
    Some(Block { title: format!("Transistor {}", p.name()), part: Some(i), lines })
}

fn mosfet(r: &Rest, i: usize, p: &Placed) -> Option<Block> {
    let sym = symbol(&p.symbol)?;
    let at = r.names(p);
    let (vd, vg, vs) = (r.volt(at.first()?)?, r.volt(at.get(1)?)?, r.volt(at.get(2)?)?);
    let d = r.amp("Id", p.name())?;
    let pmos = sym.name.starts_with('p');
    let (way, gs, ds) = if pmos { (-1., "VSG", "VSD") } else { (1., "VGS", "VDS") };
    let (vgs, vds, d) = (way * (vg - vs), way * (vd - vs), way * d);
    let mut lines = vec![format!("{gs} = {}, {ds} = {}, ID = {}", show(vgs, "V"), show(vds, "V"), show(d, "A"))];
    // Only for the model of the textbooks, and with the body at the source, or the threshold is another one.
    let level = r.model(first_word(p), "Level").unwrap_or(1.);
    if let Some(vt) = r.model(first_word(p), "Vto").filter(|_| level == 1. && sym.pins.len() == 3) {
        let (vt, l) = (way * vt, r.model(first_word(p), "Lambda").unwrap_or(0.));
        let over = vgs - vt;
        lines.push(format!("Over the threshold: {gs} − Vt = {} − {} = {}", show(vgs, "V"), term(vt, "V"), show(over, "V")));
        if over <= 0. {
            lines.push("It is off: the gate is below the threshold.".into());
        } else if vds < over {
            lines.push(format!("It is in the triode region, as {ds} is below {}: a resistor of about {}.", show(over, "V"), show(vds / d, "Ω")));
        } else {
            lines.push(format!("It is in saturation, as {ds} is above {}: this is where it amplifies.", show(over, "V")));
            lines.push(format!("For a small signal: gm ≈ 2 · ID / ({gs} − Vt) = 2 × {} / {} = {}", show(d, "A"), show(over, "V"), show(2. * d / over, "S")));
            if l > 0. {
                lines.push(format!("ro ≈ (1 + λ · {ds}) / (λ · ID) = {}", show((1. + l * vds) / (l * d), "Ω")));
            }
        }
    }
    Some(Block { title: format!("MOSFET {}", p.name()), part: Some(i), lines })
}

fn op_amp(r: &Rest, i: usize, p: &Placed) -> Option<Block> {
    let sym = symbol(&p.symbol)?;
    let at = r.names(p);
    let pin = |n: &str| sym.pins.iter().position(|x| x.name == n).and_then(|k| at.get(k)).and_then(|n| r.volt(n));
    let (plus, minus, out) = (pin("plus")?, pin("minus")?, pin("out")?);
    let mut lines = vec![format!("V+ = {}, V− = {}, at the output {}", show(plus, "V"), show(minus, "V"), show(out, "V"))];
    lines.push(if (plus - minus).abs() < 2e-3 {
        "Both inputs are at nearly the same voltage, so the feedback holds: take V+ = V− and no current into the inputs.".into()
    } else {
        format!("The inputs are {} apart, so the feedback does not hold: the output is at its limit, or there is no feedback.", show((plus - minus).abs(), "V"))
    });
    Some(Block { title: format!("Op amp {}", p.name()), part: Some(i), lines })
}

/// What a part with two pins sees of the rest of the circuit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    /// Between its pins when it is taken out.
    pub volts: f64,
    pub ohms: f64,
}

/// Takes the part out, and asks the simulator twice: for the voltage that is left there, and for what one ampere
/// does there when every other source is at rest. That holds for a small signal where the circuit is not linear.
pub fn seen_by(s: &Sheet, part: usize, beside: Option<&Path>, stop: &AtomicBool) -> Result<Seen, String> {
    let Some(Item::Part(p)) = s.items.get(part) else { return Err("This is not a part.".into()) };
    let all = nets(s);
    let at: Vec<String> = p.pins().iter().filter_map(|q| all.at(*q)).map(|n| n.name.clone()).collect();
    let [a, b] = at.as_slice() else { return Err("Only for a part with two pins.".into()) };
    if a == b {
        return Err("Both its pins are on one wire.".into());
    }
    let (text, left) = quarter_schematic::netlist_with(s, "seen", &files(beside));
    if let Some((_, why)) = left.first() {
        return Err(format!("{why}."));
    }
    let mut out = String::new();
    for l in text.lines() {
        let first = l.split_whitespace().next().unwrap_or_default().to_lowercase();
        if plain_name(&first).eq_ignore_ascii_case(p.name()) || [".op", ".tran", ".ac", ".dc", ".end", ".meas", ".measure"].contains(&first.as_str()) {
            continue;
        }
        out += &if first.starts_with(['v', 'i']) { without_small_signal(l) } else { l.to_string() };
        out.push('\n');
    }
    let ask = |more: &str| -> Result<Plot, String> {
        let c = Circuit::parse(&format!("{out}{more}\n.end\n"), &files(beside)).map_err(|f| f.first().map(|f| f.message.clone()).unwrap_or_default())?;
        run(&c, stop).map_err(|f| f.first().map(|f| f.message.clone()).unwrap_or_default())?.pop().ok_or_else(|| "There is no answer.".to_string())
    };
    let none = |why: String| format!("Without {} the rest cannot be worked out. {why}", p.name());
    let op = ask(".op").map_err(none)?;
    let of = |p: &Plot, n: &str, imag: bool| if n == "0" { 0. } else { p.get(&format!("V({n})")).and_then(|s| if imag { s.imag.first() } else { s.values.first() }.copied()).unwrap_or(f64::NAN) };
    let volts = of(&op, a, false) - of(&op, b, false);
    let ac = ask(&format!("Iquarterprobe {b} {a} AC 1\n.ac lin 1 1u 1u")).map_err(none)?;
    let ohms = of(&ac, a, false) - of(&ac, b, false);
    if !volts.is_finite() || !ohms.is_finite() {
        return Err(none(String::new()).trim().to_string());
    }
    Ok(Seen { volts, ohms })
}

/// "V1 in 0 5 AC 1 0" without its "AC 1 0".
fn without_small_signal(line: &str) -> String {
    let words: Vec<&str> = line.split_whitespace().collect();
    let Some(at) = words.iter().position(|w| w.eq_ignore_ascii_case("ac")) else { return line.to_string() };
    let used = words[at + 1..].iter().take(2).take_while(|w| parse_number(w).is_some()).count();
    words[..at].iter().chain(&words[at + 1 + used..]).copied().collect::<Vec<_>>().join(" ")
}

/// The only capacitor or coil of a circuit: then there is one time constant, and it is worth saying without asking.
pub fn lone_store(s: &Sheet) -> Option<usize> {
    let mut all = s.parts().filter(|(_, p)| symbol(&p.symbol).is_some_and(|x| matches!(x.prefix, "C" | "L")));
    all.next().filter(|_| all.next().is_none()).map(|(i, _)| i)
}

/// What the picked part sees, in words: Thévenin, Norton, and the time constant for a capacitor or a coil.
pub fn thevenin(s: &Sheet, a: &Answer, part: usize, beside: Option<&Path>, stop: &AtomicBool) -> Option<Block> {
    let Some(Item::Part(p)) = s.items.get(part) else { return None };
    let sym = symbol(&p.symbol).filter(|x| x.pins.len() == 2 && matches!(x.prefix, "R" | "C" | "L" | "D"))?;
    let name = p.name();
    let mut b = Block { title: format!("What {name} sees"), part: Some(part), lines: vec![] };
    let seen = match seen_by(s, part, beside, stop) {
        Ok(x) => x,
        Err(why) => {
            b.lines.push(why);
            return Some(b);
        }
    };
    let (v, r) = (seen.volts, seen.ohms);
    b.lines.push(format!("Take {name} out. The voltage left between its places is VTh = {}", show(v, "V")));
    let curved = s.parts().any(|(i, q)| i != part && symbol(&q.symbol).is_some_and(|x| matches!(x.prefix, "D" | "Q" | "M" | "J" | "S" | "B")));
    b.lines.push(if curved { format!("For a small signal around rest, the rest of the circuit looks like RTh = {}", show(r, "Ω")) } else { format!("Set every other source to zero. Between the same places there is RTh = {}", show(r, "Ω")) });
    if r > 1e-6 && !curved {
        b.lines.push(format!("Short its places: IN = VTh / RTh = {}", show(v / r, "A")));
    }
    let value = parse_number(first_word(p));
    let rest = a.plots.iter().find(|x| x.title == "Operating point");
    match (sym.prefix, value) {
        ("R", Some(load)) if !curved && r > 1e-6 => {
            let expect = v * load / (r + load);
            b.lines.push(format!("With {name} back: {} × {} / ({} + {}) = {}", show(v, "V"), show(load, "Ω"), show(r, "Ω"), show(load, "Ω"), show(expect, "V")));
            let all = nets(s);
            let volt = |k: usize| p.pins().get(k).and_then(|q| all.at(*q)).and_then(|n| if n.name == "0" { Some(0.) } else { rest?.get(&format!("V({})", n.name))?.values.first().copied() });
            if let (Some(x), Some(y)) = (volt(0), volt(1)) {
                b.lines.push(format!("The whole circuit at rest gives {}{}", show(x - y, "V"), if (x - y - expect).abs() <= 1e-4 * expect.abs().max(1e-6) { ", the same." } else { ". That is not the same: the circuit is not linear here." }));
            }
            b.lines.push(format!("The most power a load can take here is VTh² / (4 · RTh) = {}, with a load of {}", show(v * v / (4. * r), "W"), show(r, "Ω")));
        }
        ("C" | "L", Some(x)) if !curved && r > 0. => {
            // With one store of energy there is one time constant. With two, a circuit may ring, and this says nothing.
            if s.parts().filter(|(_, q)| symbol(&q.symbol).is_some_and(|y| matches!(y.prefix, "C" | "L"))).count() == 1 {
                let (tau, how) = if sym.prefix == "C" { (r * x, format!("RTh · C = {} × {}", show(r, "Ω"), show(x, "F"))) } else { (x / r, format!("L / RTh = {} / {}", show(x, "H"), show(r, "Ω"))) };
                b.lines.push(format!("Time constant: τ = {how} = {}", show(tau, "s")));
                b.lines.push(format!("After a step, 63 % of the way is done after {}, and 99 % after 5 · τ = {}", show(tau, "s"), show(5. * tau, "s")));
                b.lines.push(format!("Corner: f = 1 / (2π · τ) = {}", show(1. / (std::f64::consts::TAU * tau), "Hz")));
            } else {
                b.lines.push("There is more than one capacitor or coil, so no single time constant tells the story.".into());
            }
        }
        _ => {}
    }
    Some(b)
}

/// As plain text, for a terminal and for an agent.
pub fn text(blocks: &[Block]) -> String {
    blocks.iter().map(|b| format!("{}\n{}", b.title, b.lines.iter().map(|l| format!("  {l}\n")).collect::<String>())).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::SAMPLES;
    use crate::work::work;

    fn sample(id: &str) -> (Sheet, Answer) {
        let s = SAMPLES.iter().find(|s| s.id == id).unwrap().sheet();
        let a = work(&s, id, None, &AtomicBool::new(false));
        assert!(a.faults.is_empty(), "{id}: {:?}", a.faults);
        (s, a)
    }

    fn part(s: &Sheet, name: &str) -> usize {
        s.parts().find(|(_, p)| p.name() == name).unwrap().0
    }

    #[test]
    fn a_divider_is_written_out_as_on_paper() {
        let (s, a) = sample("divider");
        let t = text(&steps(&s, &a));
        // 10 V × 2.2k / 3.2k = 6.875 V, and 10 V / 3.2k = 3.125 mA.
        assert!(t.contains("Wire out: 6.88 V") && t.contains("through R2 to ground: (6.88 V − 0 V) / 2.20 kΩ = 3.13 mA"), "{t}");
        assert!(t.contains("through R1 to wire in: (6.88 V − 10.0 V) / 1.00 kΩ = −3.13 mA"), "{t}");
        assert!(t.contains("Kirchhoff: −3.13 mA + 3.13 mA = 0"), "{t}");
        assert!(t.contains("R2: 6.88 V / 2.20 kΩ = 3.13 mA, and 6.88 V × 3.13 mA = 21.5 mW"), "{t}");
    }

    #[test]
    fn what_a_load_sees_is_thevenin() {
        let (s, a) = sample("divider");
        let stop = AtomicBool::new(false);
        // R2 sees 10 V behind 1 kΩ; R1 sees 10 V behind 2.2 kΩ.
        for (name, ohms) in [("R2", 1000.), ("R1", 2200.)] {
            let x = seen_by(&s, part(&s, name), None, &stop).unwrap();
            assert!((x.volts.abs() - 10.).abs() < 1e-6 && (x.ohms - ohms).abs() < 1e-3, "{name} {x:?}");
        }
        let t = text(&[thevenin(&s, &a, part(&s, "R2"), None, &stop).unwrap()]);
        assert!(t.contains("IN = VTh / RTh = 10.0 mA") && t.contains("gives 6.88 V, the same.") && t.contains("= 25.0 mW, with a load of 1.00 kΩ"), "{t}");
    }

    /// Parts joined by the names at their pins, with no wire drawn.
    fn circuit(parts: &[(&str, &str, &str, &[&str])]) -> (Sheet, Answer) {
        let mut s = Sheet::default();
        for (k, (sym, name, value, nets)) in parts.iter().enumerate() {
            let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
            s.items.extend(p.pins().into_iter().zip(*nets).map(|(q, n)| Item::Flag(q, (*n).into())));
            s.items.push(Item::Part(p));
        }
        let a = work(&s, "t", None, &AtomicBool::new(false));
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        (s, a)
    }

    #[test]
    fn thevenin_by_hand() {
        // 72 V over 5 Ω, 20 Ω to ground, then 8 Ω to the load. By hand: 72 · 20 / 25 = 57.6 V, 8 + 5 ∥ 20 = 12 Ω,
        // and at most 57.6² / 48 = 69.12 W.
        let (s, a) = circuit(&[("voltage", "V1", "72 AC 1", &["a", "0"]), ("res", "R1", "5", &["a", "b"]), ("res", "R2", "20", &["b", "0"]), ("res", "R3", "8", &["b", "c"]), ("res", "RL", "12", &["c", "0"])]);
        let (i, stop) = (part(&s, "RL"), AtomicBool::new(false));
        let x = seen_by(&s, i, None, &stop).unwrap();
        assert!((x.volts - 57.6).abs() < 1e-6 && (x.ohms - 12.).abs() < 1e-6, "{x:?}");
        let t = text(&[thevenin(&s, &a, i, None, &stop).unwrap()]);
        assert!(t.contains("IN = VTh / RTh = 4.80 A") && t.contains("= 69.1 W, with a load of 12.0 Ω") && t.contains("28.8 V, the same."), "{t}");
        // A source of current: 2 mA into 3 kΩ beside the load is 6 V behind 3 kΩ.
        let (s, _) = circuit(&[("current", "I1", "2m", &["0", "a"]), ("res", "R1", "3k", &["a", "0"]), ("res", "RL", "1k", &["a", "0"])]);
        let x = seen_by(&s, part(&s, "RL"), None, &stop).unwrap();
        assert!((x.volts - 6.).abs() < 1e-6 && (x.ohms - 3000.).abs() < 1e-2, "{x:?}");
        // Without the only way to ground there is nothing to work out, and it says so.
        let (s, a) = circuit(&[("current", "I1", "2m", &["0", "a"]), ("res", "R1", "3k", &["a", "0"])]);
        let t = text(&[thevenin(&s, &a, part(&s, "R1"), None, &stop).unwrap()]);
        assert!(t.contains("Without R1 the rest cannot be worked out."), "{t}");
    }

    #[test]
    fn a_coil_has_a_time_constant() {
        // 10 mH behind 100 Ω ∥ 100 Ω = 50 Ω: 200 µs, and 796 Hz.
        let (s, a) = circuit(&[("voltage", "V1", "10", &["a", "0"]), ("res", "R1", "100", &["a", "b"]), ("res", "R2", "100", &["b", "0"]), ("ind", "L1", "10m", &["b", "0"])]);
        assert_eq!(lone_store(&s), Some(part(&s, "L1")));
        let t = text(&[thevenin(&s, &a, part(&s, "L1"), None, &AtomicBool::new(false)).unwrap()]);
        assert!(t.contains("τ = L / RTh = 10.0 mH / 50.0 Ω = 200 µs") && t.contains("Corner: f = 1 / (2π · τ) = 796 Hz"), "{t}");
    }

    #[test]
    fn an_op_amp_holds_its_inputs_together_until_its_limit() {
        // A gain of −10: 0.5 V in gives −5 V, and the minus input stays at 0 V.
        let amp = |v: &'static str| circuit(&[("voltage", "V1", v, &["in", "0"]), ("res", "R1", "1k", &["in", "m"]), ("res", "R2", "10k", &["m", "out"]), ("OpAmps\\opamp2", "U1", "opamp_rails", &["0", "m", "p", "n", "out"]), ("voltage", "V2", "9", &["p", "0"]), ("voltage", "V3", "-9", &["n", "0"])]);
        let say = |(s, a): (Sheet, Answer)| text(&steps(&s, &a));
        let t = say(amp("0.5"));
        assert!(t.contains("at the output −5.00 V") && t.contains("take V+ = V−"), "{t}");
        let t = say(amp("2"));
        assert!(t.contains("the feedback does not hold"), "{t}");
    }

    #[test]
    fn a_capacitor_has_a_time_constant() {
        let (s, a) = sample("rc");
        let (i, stop) = (part(&s, "C1"), AtomicBool::new(false));
        let x = seen_by(&s, i, None, &stop).unwrap();
        let Item::Part(c) = &s.items[i] else { unreachable!() };
        let tau = x.ohms * parse_number(first_word(c)).unwrap();
        let t = text(&[thevenin(&s, &a, i, None, &stop).unwrap()]);
        assert!(t.contains(&format!("= {}", show(tau, "s"))) && t.contains("Corner: f ="), "{t}");
        let (s, a) = sample("rlc");
        let t = text(&[thevenin(&s, &a, part(&s, "C1"), None, &stop).unwrap()]);
        assert!(t.contains("more than one capacitor or coil"), "{t}");
    }

    /// A transistor between two sources, and what the simulator says of a small signal at its first and its second pin.
    fn alone(sym: &str, model: &str, first: &str, second: &str) -> (Vec<String>, f64, f64) {
        let pins = symbol(sym).unwrap().pins;
        let mut s = Sheet::default();
        s.items.push(Item::Part(Placed::new(sym, (0, 0), Default::default(), if sym == "npn" { "Q1" } else { "M1" }, model)));
        s.items.extend([Item::Flag(pins[0].at, "c".into()), Item::Flag(pins[1].at, "b".into()), Item::Flag(pins[2].at, "0".into())]);
        for (x, name, net, value) in [(400, "V1", "c", first), (600, "V2", "b", second)] {
            s.items.extend([Item::Part(Placed::new("voltage", (x, 0), Default::default(), name, value)), Item::Flag((x, 16), net.into()), Item::Flag((x, 96), "0".into())]);
        }
        let stop = AtomicBool::new(false);
        let a = work(&s, "t", None, &stop);
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        let lines = steps(&s, &a).into_iter().find(|b| b.title.ends_with("1") && b.part.is_some()).unwrap().lines;
        // The change of the first pin's current with the second pin's voltage, and with its own.
        let by = |which: &str| {
            let t: String = a.netlist.lines().filter(|l| *l != ".end").map(|l| if l.starts_with(which) { format!("{l} AC 1\n") } else { format!("{l}\n") }).collect();
            let p = run(&Circuit::parse(&format!("{t}.ac lin 1 1 1\n.end\n"), &|_| None).unwrap(), &stop).unwrap().pop().unwrap();
            p.get("I(V1)").unwrap().values[0].abs()
        };
        (lines, by("V2"), 1. / by("V1"))
    }

    fn near(lines: &[String], begins: &str, want: f64, unit: &str, within: f64) {
        let l = lines.iter().find(|l| l.contains(begins)).unwrap_or_else(|| panic!("no {begins} in {lines:?}"));
        let got = parse_number(&l.rsplit("= ").next().unwrap().replace([' '], "").replace('M', "Meg")).unwrap();
        assert!((got / want - 1.).abs() < within, "{l}: the simulator says {}", show(want, unit));
    }

    #[test]
    fn the_small_signal_of_a_transistor_agrees_with_the_simulator() {
        let (l, gm, ro) = alone("npn", "2N3904", "5", "0.65");
        assert!(l.iter().any(|l| l.starts_with("It is active: β = IC / IB =")), "{l:?}");
        near(&l, "gm ≈", gm, "S", 0.03);
        near(&l, "ro ≈", ro, "Ω", 0.03);
        let (l, gm, ro) = alone("nmos", "NMOS W=10u L=1u", "3", "1.2");
        assert!(l.iter().any(|l| l.starts_with("It is in saturation")), "{l:?}");
        near(&l, "gm ≈", gm, "S", 0.01);
        near(&l, "ro ≈", ro, "Ω", 0.01);
        let (l, ..) = alone("nmos", "NMOS W=10u L=1u", "0.1", "3");
        assert!(l.iter().any(|l| l.starts_with("It is in the triode region")), "{l:?}");
        let (l, ..) = alone("nmos", "NMOS W=10u L=1u", "3", "0.2");
        assert!(l.iter().any(|l| l.starts_with("It is off")), "{l:?}");
    }

    /// kT/q is 20.1 mV at -40 °C, where the first of these steps rests, and 25.9 mV at 27 °C: gm would be 29 % too low.
    #[test]
    fn a_stepped_temperature_is_not_27_degrees() {
        for set in [".step temp list -40 25 85", ".STEP TEMP -40 85 25", ".temp 85", ".options temp=85", ".options temp = 85"] {
            assert!(!at_27(&format!("* t\nV1 a 0 5\n{set}\n.op\n")), "{set}");
        }
        assert!(at_27("* t\nV1 a 0 5\n.step param R list 1k 2k\n.op\n"));
    }

    #[test]
    fn every_sample_has_its_steps() {
        for x in SAMPLES {
            let (s, a) = sample(x.id);
            let b = steps(&s, &a);
            assert!(b.iter().any(|b| b.title.starts_with("Wire ") || b.title.starts_with("Everything")) && b.iter().all(|b| !b.lines.is_empty()), "{}", x.id);
            assert!(!text(&b).contains("NaN") && !text(&b).contains('§'), "{}: {}", x.id, text(&b));
        }
        let (s, a) = sample("common-emitter");
        assert!(text(&steps(&s, &a)).contains("It is active"));
        assert!(steps(&Sheet::default(), &Answer::default()).is_empty());
        let (s, a) = sample("low-pass");
        assert_eq!(steps(&s, &a)[0].title, "Everything rests at 0");
        assert_eq!((lone_store(&s), lone_store(&sample("rlc").0), lone_store(&sample("divider").0)), (Some(part(&s, "C1")), None, None));
    }

    #[test]
    fn a_source_loses_only_its_small_signal() {
        assert_eq!(without_small_signal("V1 in 0 SINE(0 1 1k) AC 1 0"), "V1 in 0 SINE(0 1 1k)");
        assert_eq!(without_small_signal("V1 in 0 ac 1 SINE(0 1 1k)"), "V1 in 0 SINE(0 1 1k)");
        assert_eq!(without_small_signal("V1 in 0 5"), "V1 in 0 5");
    }
}
