//! `voltage rails SCHEMATIC.kicad_sch`: the rail budget of a KiCad schematic. Each power rail, the parts that draw from
//! it, the load on each regulator, its dropout and its heat, and what is over its limit.
//!
//! A current comes from a line of `rail-budget.txt` beside the schematic, or from a field of the part (`Supply current`,
//! `Icc` or `Idd`). A current that is not there is Not checked, never zero: the sum is then "at least". A limit that is
//! over even so is a FAIL.
//!
//! ```text
//! ambient 40 C
//! rail +3V3 3.3 V max 500 mA
//! U3 120 mA
//! D1 +3V3 5 mA
//! load +5V 200 mA
//! regulator U1 dropout 2 V max 1 A theta 50 C/W tjmax 125 C
//! regulator U7 from +12V to +5V efficiency 85 %
//! not regulator U9
//! derate 80 %
//! ```
//!
//! Each capacitor between two rails, or a rail and ground, is held against its rated voltage (a field such as `Voltage`, or
//! a value such as `10u 25V`), at 80 % of it unless the plan says otherwise.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

use crate::board_check::order;
use crate::netlist::{Netlist, Part};

pub const USAGE: &str = "usage: voltage rails SCHEMATIC.kicad_sch|PROJECT [--to TABLE.csv] [--force]\n         the rail budget of a KiCad schematic: each power rail, what draws from it, and each regulator with its load, dropout and heat. Currents come from the fields Supply current, Icc or Idd, or from rail-budget.txt beside the schematic: `U3 120 mA`, `rail +3V3 3.3 V max 500 mA`, `regulator U1 dropout 2 V theta 50 C/W tjmax 125 C max 1 A` (or efficiency 85 %), `ambient 40 C`, `derate 80 %` for the capacitors; exit codes: 0 all passed, 2 could not run, 3 a limit failed, 5 something not checked";

/// The file beside the schematic with what the schematic does not say.
pub const PLAN: &str = "rail-budget.txt";

/// More than any plan has.
const MOST: u64 = 1 << 20;

const CURRENT: &[&str] = &["Supply current", "Supply_current", "SupplyCurrent", "Icc", "Idd"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    Pass,
    Fail,
    NotChecked,
}

impl Word {
    pub fn says(self) -> &'static str {
        match self {
            Word::Pass => "PASS",
            Word::Fail => "FAIL",
            Word::NotChecked => "Not checked",
        }
    }
}

/// One thing that draws from a rail.
#[derive(Debug, Clone, PartialEq)]
pub struct Draw {
    pub who: String,
    pub value: String,
    /// None when it is not known. `from` then says why.
    pub amps: Option<f64>,
    /// The sum behind it is not whole, so it draws at least this.
    pub least: bool,
    pub from: String,
}

impl Draw {
    pub fn shown(&self) -> String {
        match self.amps {
            Some(a) if self.least => format!("at least {}", quarter_report::text(a, "A")),
            Some(a) => quarter_report::text(a, "A"),
            None => "Not checked".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rail {
    pub name: String,
    pub volts: Option<f64>,
    /// What feeds it.
    pub fed_by: String,
    pub draws: Vec<Draw>,
    /// The sum of the currents that are known. None when none is.
    pub load: Option<f64>,
    /// Every current of the sum is known.
    pub whole: bool,
    /// Parts on the rail that are not in the sum, such as a connector or a resistor.
    pub not_counted: Vec<String>,
}

impl Rail {
    pub fn load_text(&self) -> String {
        match self.load {
            Some(a) if self.whole => quarter_report::text(a, "A"),
            Some(a) => format!("at least {}", quarter_report::text(a, "A")),
            None => "Not checked".into(),
        }
    }

    pub fn title(&self) -> String {
        match self.volts {
            Some(v) => format!("{}, {}", self.name, quarter_report::text(v, "V")),
            None => format!("{}, voltage not known", self.name),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub of: String,
    pub what: &'static str,
    pub value: String,
    pub limit: String,
    pub result: Word,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Budget {
    /// The file name of the schematic.
    pub name: String,
    pub rails: Vec<Rail>,
    pub checks: Vec<Check>,
    pub notes: Vec<String>,
}

// ---- The plan file ----

#[derive(Debug, Clone, Default)]
struct RailSet {
    line: usize,
    name: String,
    volts: Option<f64>,
    max: Option<f64>,
}

#[derive(Debug, Clone)]
struct DrawSet {
    line: usize,
    /// None for a `load` line, which is no part.
    part: Option<String>,
    rail: Option<String>,
    amps: f64,
}

#[derive(Debug, Clone, Default)]
struct RegSet {
    line: usize,
    part: String,
    from: Option<String>,
    to: Option<String>,
    max: Option<f64>,
    dropout: Option<f64>,
    theta: Option<f64>,
    efficiency: Option<f64>,
    quiescent: Option<f64>,
    tjmax: Option<f64>,
    linear: bool,
}

#[derive(Debug, Clone, Default)]
struct Plan {
    rails: Vec<RailSet>,
    draws: Vec<DrawSet>,
    regs: Vec<RegSet>,
    not_regs: Vec<String>,
    ambient: Option<f64>,
    /// The part of its rating that a capacitor may see, of 1.
    derate: Option<f64>,
}

/// A quantity with its unit, as "120mA". Only above 0.
fn quantity(text: &str, unit: &str) -> Option<f64> {
    let t: String = text.split_whitespace().collect();
    crate::lab::unit_name(&t).filter(|u| *u == unit)?;
    crate::lab::number(&t).filter(|v| v.is_finite() && *v > 0.)
}

/// A number that may have one of these units behind it: "90", "90 C/W".
fn plain(text: &str, units: &[&str]) -> Option<f64> {
    let t: String = text.split_whitespace().collect();
    let bare = units.iter().find_map(|u| t.strip_suffix(u)).unwrap_or(&t);
    bare.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The quantity at `tok[*i]`, written as one word ("120mA") or two ("120", "mA").
fn take(tok: &[&str], i: &mut usize, unit: &str) -> Option<f64> {
    let a = *tok.get(*i)?;
    if let Some(v) = quantity(a, unit) {
        *i += 1;
        return Some(v);
    }
    let v = quantity(&format!("{a}{}", tok.get(*i + 1)?), unit)?;
    *i += 2;
    Some(v)
}

/// A number with its unit in one word or two, for units that are not electrical.
fn take_plain(tok: &[&str], i: &mut usize, units: &[&str]) -> Option<f64> {
    let v = plain(tok.get(*i)?, units)?;
    *i += 1;
    if tok.get(*i).is_some_and(|u| units.contains(u)) {
        *i += 1;
    }
    Some(v)
}

fn plan(text: &str) -> Result<Plan, String> {
    let (mut out, mut bad) = (Plan::default(), vec![]);
    for (n, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Err(e) = line(&mut out, n + 1, t) {
            bad.push(format!("{PLAN} line {}, \"{t}\": {e}", n + 1));
        }
    }
    if bad.is_empty() { Ok(out) } else { Err(bad.join("\n")) }
}

fn line(p: &mut Plan, n: usize, t: &str) -> Result<(), String> {
    let spaced = t.replace('%', " % ");
    let tok: Vec<&str> = spaced.split_whitespace().collect();
    let first = tok.first().copied().unwrap_or_default();
    let mut i = 1;
    let end = |i: usize| if i == tok.len() { Ok(()) } else { Err(format!("\"{}\" is not understood here", tok[i])) };
    match first.to_ascii_lowercase().as_str() {
        "ambient" => {
            p.ambient = Some(take_plain(&tok, &mut i, &["C", "°C"]).ok_or("write it as: ambient 40 C")?);
            end(i)
        }
        "derate" => {
            let v = take_plain(&tok, &mut i, &["%"]).filter(|v| *v > 0. && *v <= 100.).ok_or("write it as: derate 80 %")?;
            p.derate = Some(v / 100.);
            end(i)
        }
        "rail" => {
            let name = tok.get(1).ok_or("the name of the rail is missing")?.to_string();
            let mut r = RailSet { line: n, name, ..RailSet::default() };
            i = 2;
            while i < tok.len() {
                if tok[i].eq_ignore_ascii_case("max") {
                    i += 1;
                    r.max = Some(take(&tok, &mut i, "A").ok_or("max needs a current with its unit, such as max 500 mA")?);
                } else {
                    r.volts = Some(take(&tok, &mut i, "V").ok_or("a rail line has a voltage such as 3.3 V, and max with a current")?);
                }
            }
            p.rails.push(r);
            Ok(())
        }
        "load" => {
            let rail = tok.get(1).ok_or("write it as: load +5V 200 mA")?.to_string();
            i = 2;
            let amps = take(&tok, &mut i, "A").ok_or("write the current with its unit, such as 200 mA")?;
            p.draws.push(DrawSet { line: n, part: None, rail: Some(rail), amps });
            end(i)
        }
        "not" => {
            if !tok.get(1).is_some_and(|w| w.eq_ignore_ascii_case("regulator")) || tok.len() != 3 {
                return Err("write it as: not regulator U9".into());
            }
            p.not_regs.push(tok[2].to_string());
            Ok(())
        }
        "regulator" => {
            let part = tok.get(1).ok_or("the reference of the part is missing")?.to_string();
            let mut r = RegSet { line: n, part, ..RegSet::default() };
            i = 2;
            while i < tok.len() {
                let key = tok[i].to_ascii_lowercase();
                i += 1;
                let need = |what: &str| format!("{key} needs {what}");
                match key.as_str() {
                    "from" | "to" => {
                        let rail = Some(tok.get(i).ok_or_else(|| need("the name of a rail"))?.to_string());
                        i += 1;
                        if key == "from" { r.from = rail } else { r.to = rail }
                    }
                    "max" => r.max = Some(take(&tok, &mut i, "A").ok_or_else(|| need("a current, such as 1 A"))?),
                    "quiescent" => r.quiescent = Some(take(&tok, &mut i, "A").ok_or_else(|| need("a current, such as 5 mA"))?),
                    "dropout" => r.dropout = Some(take(&tok, &mut i, "V").ok_or_else(|| need("a voltage, such as 1.1 V"))?),
                    "theta" => r.theta = Some(take_plain(&tok, &mut i, &["C/W", "°C/W", "K/W"]).filter(|v| *v > 0.).ok_or_else(|| need("a number, such as 50 C/W"))?),
                    "tjmax" => r.tjmax = Some(take_plain(&tok, &mut i, &["C", "°C"]).ok_or_else(|| need("a temperature, such as 125 C"))?),
                    "efficiency" => {
                        let v = take_plain(&tok, &mut i, &["%"]).filter(|v| *v > 0. && *v <= 100.).ok_or_else(|| need("a percent, such as 85 %"))?;
                        r.efficiency = Some(v / 100.);
                    }
                    "linear" => r.linear = true,
                    _ => return Err(format!("\"{key}\" is not understood. A regulator line has from, to, max, dropout, theta, tjmax, efficiency, quiescent and linear")),
                }
            }
            if r.linear && r.efficiency.is_some() {
                return Err("a linear regulator has no efficiency to enter".into());
            }
            p.regs.push(r);
            Ok(())
        }
        _ => {
            let rail = if tok.len() > 1 && take(&tok, &mut 1_usize, "A").is_none() {
                i = 2;
                Some(tok[1].to_string())
            } else {
                None
            };
            let amps = take(&tok, &mut i, "A").ok_or("write a part and its current, such as U3 120 mA, or a line with rail, load, regulator or ambient")?;
            p.draws.push(DrawSet { line: n, part: Some(first.to_string()), rail, amps });
            end(i)
        }
    }
}

// ---- The budget ----

/// A net as a person names it: "+3V3", "Power/VCC".
fn shown(net: &str) -> String {
    net.trim_start_matches('/').replace("{slash}", "/")
}

fn is_ground(name: &str) -> bool {
    let n = name.rsplit('/').next().unwrap_or(name).to_ascii_uppercase();
    n.contains("GND") || n.starts_with("VSS") || n == "0" || n == "EARTH"
}

/// "+3V3", "5V", "+12V_A", "-5V", "VCC_1V8". Nothing is guessed for a name such as VCC or VBUS.
fn named_volts(name: &str) -> Option<f64> {
    name.rsplit('/').next().unwrap_or(name).split(['_', ' ']).find_map(|t| {
        let (sign, t) = match t.strip_prefix('-') {
            Some(r) => (-1., r),
            None => (1., t.strip_prefix('+').unwrap_or(t)),
        };
        let (whole, part) = t.split_once(['V', 'v'])?;
        let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
        if whole.is_empty() || !whole.chars().all(|c| c.is_ascii_digit() || c == '.') || !digits(part) || (!part.is_empty() && whole.contains('.')) {
            return None;
        }
        let v: f64 = if part.is_empty() { whole.parse().ok()? } else { format!("{whole}.{part}").parse().ok()? };
        (v > 0.).then_some(sign * v)
    })
}

fn field<'a>(p: &'a Part, names: &[&str]) -> Option<(&'a str, &'a str)> {
    p.fields.iter().find(|(k, v)| names.iter().any(|n| k.eq_ignore_ascii_case(n)) && !v.trim().is_empty()).map(|(k, v)| (k.as_str(), v.trim()))
}

/// A regulator: from one rail to another, with what is known of it.
#[derive(Debug, Clone)]
struct Reg {
    part: String,
    from: Option<usize>,
    to: usize,
    set: RegSet,
    /// Why `from` is not known.
    why: String,
}

/// The sum of a rail.
struct Sum {
    draws: Vec<Draw>,
    amps: f64,
    any: bool,
    unknown: Vec<String>,
}

impl Sum {
    fn whole(&self) -> bool {
        self.unknown.is_empty()
    }
    fn known(&self) -> Option<f64> {
        self.any.then_some(self.amps)
    }
}

struct Work<'a> {
    volts: Vec<Option<f64>>,
    names: Vec<String>,
    direct: Vec<Vec<Draw>>,
    regs: Vec<Reg>,
    list: &'a Netlist,
    /// Why no sum of this schematic is whole.
    torn: Vec<String>,
}

impl Work<'_> {
    fn sum(&self, k: usize, above: &mut Vec<usize>) -> Sum {
        let mut s = Sum { draws: vec![], amps: 0., any: false, unknown: self.torn.clone() };
        if above.contains(&k) {
            s.unknown.push("the regulators feed each other in a circle".into());
            return s;
        }
        above.push(k);
        let mut all = self.direct[k].clone();
        for r in self.regs.iter().filter(|r| r.from == Some(k)) {
            let out = self.sum(r.to, above);
            let value = self.list.part(&r.part).map_or(String::new(), |p| p.value.clone());
            let to = &self.names[r.to];
            let none = |why: String| Draw { who: r.part.clone(), value: value.clone(), amps: None, least: false, from: why };
            let q = r.set.quiescent.unwrap_or(0.);
            let input = match (out.known(), r.set.efficiency, r.set.linear || r.set.dropout.is_some()) {
                (None, ..) => Err(format!("nothing that draws from {to} has a known current")),
                (Some(a), Some(eff), _) => match (self.volts[k], self.volts[r.to]) {
                    (Some(vin), Some(vout)) => Ok(vout.abs() * a / (eff * vin.abs()) + q),
                    _ => Err(format!("the voltage of {} or of {to} is not known", self.names[k])),
                },
                (Some(a), None, true) => Ok(a + q),
                (Some(_), None, false) => Err(format!("write `regulator {} linear` or its efficiency in {PLAN}", r.part)),
            };
            all.push(match input {
                Ok(a) => Draw { who: r.part.clone(), value: value.clone(), amps: Some(a), least: !out.whole(), from: format!("regulator that feeds {to}") },
                Err(why) => none(why),
            });
        }
        above.pop();
        for d in &all {
            match d.amps {
                Some(a) => {
                    s.amps += a;
                    s.any = true;
                    if d.least {
                        s.unknown.push(format!("{} draws more than is known", d.who));
                    }
                }
                None => s.unknown.push(format!("{}: {}", d.who, d.from)),
            }
        }
        s.draws = all;
        s
    }
}

/// The rails that the pins of this part with this kind are on.
fn on(pins: &BTreeMap<&str, Vec<(usize, &str, &str)>>, part: &str, kind: &str) -> BTreeSet<usize> {
    pins.get(part).into_iter().flatten().filter(|p| p.1.starts_with(kind)).map(|p| p.0).collect()
}

/// The budget of a netlist with the text of `rail-budget.txt`, which may be empty. `torn` says why the nets are not whole.
pub fn make(name: &str, list: &Netlist, torn: Vec<String>, text: &str) -> Result<Budget, String> {
    let set = plan(text)?;
    // The nets that can be rails, by their names.
    let grounds: BTreeSet<&str> = list.nets.iter().filter(|(n, pins)| is_ground(&shown(n)) || pins.iter().any(|p| p.kind.starts_with("power_in") && is_ground(&p.function))).map(|(n, _)| n.as_str()).collect();
    let nets: Vec<(&String, &Vec<crate::netlist::Pin>)> = list.nets.iter().filter(|(n, _)| !grounds.contains(n.as_str()) && !n.starts_with("unconnected-")).collect();
    let net_named = |want: &str| -> Option<usize> {
        nets.iter().position(|n| shown(n.0).eq_ignore_ascii_case(want)).or_else(|| {
            let mut leaf = nets.iter().enumerate().filter(|(_, n)| shown(n.0).rsplit('/').next().is_some_and(|l| l.eq_ignore_ascii_case(want)));
            let one = leaf.next()?.0;
            leaf.next().is_none().then_some(one)
        })
    };
    let mut bad = vec![];
    let mut named: BTreeSet<usize> = BTreeSet::new();
    let mut rail = |name: &str, line: usize, bad: &mut Vec<String>| {
        let k = net_named(name);
        match k {
            Some(k) => {
                named.insert(k);
            }
            None => bad.push(format!("{PLAN} line {line}: the schematic has no rail {name}, or more than one net ends with that name")),
        }
        k
    };
    let set_rails: Vec<(Option<usize>, &RailSet)> = set.rails.iter().map(|r| (rail(&r.name, r.line, &mut bad), r)).collect();
    let set_draws: Vec<(Option<usize>, &DrawSet)> = set.draws.iter().map(|d| (d.rail.as_deref().and_then(|n| rail(n, d.line, &mut bad)), d)).collect();
    let set_regs: Vec<(Option<usize>, Option<usize>, &RegSet)> = set.regs.iter().map(|r| (r.from.as_deref().and_then(|n| rail(n, r.line, &mut bad)), r.to.as_deref().and_then(|n| rail(n, r.line, &mut bad)), r)).collect();

    let part_named = |want: &str| list.parts.iter().find(|p| p.name.eq_ignore_ascii_case(want));
    for (line, part) in set.draws.iter().filter_map(|d| Some((d.line, d.part.as_ref()?))).chain(set.regs.iter().map(|r| (r.line, &r.part))) {
        match part_named(part) {
            None => bad.push(format!("{PLAN} line {line}: the schematic has no part {part}")),
            Some(p) if p.dnp => bad.push(format!("{PLAN} line {line}: {part} is marked do not fit (DNP)")),
            Some(_) => {}
        }
    }

    // For each part its pins on the nets that can be rails: the net, the kind and the name of the pin.
    let mut pins: BTreeMap<&str, Vec<(usize, &str, &str)>> = BTreeMap::new();
    for (k, (_, on_it)) in nets.iter().enumerate() {
        for p in on_it.iter() {
            pins.entry(p.part.as_str()).or_default().push((k, p.kind.as_str(), p.function.as_str()));
        }
    }

    // The regulators: those the plan names with both rails, and the parts with a power output and a power input.
    let mut regs: Vec<Reg> = vec![];
    for p in list.parts.iter().filter(|p| !p.dnp && !set.not_regs.iter().any(|n| n.eq_ignore_ascii_case(&p.name))) {
        let mine = set_regs.iter().filter(|r| r.2.part.eq_ignore_ascii_case(&p.name));
        let outs = on(&pins, &p.name, "power_out");
        let ins: Vec<usize> = on(&pins, &p.name, "power_in").difference(&outs).copied().collect();
        let mut base = RegSet { part: p.name.clone(), ..RegSet::default() };
        let mut from = None;
        let mut to = None;
        let mut written = false;
        for (f, t, r) in mine {
            written = true;
            from = f.or(from);
            to = t.or(to);
            base.max = r.max.or(base.max);
            base.dropout = r.dropout.or(base.dropout);
            base.theta = r.theta.or(base.theta);
            base.efficiency = r.efficiency.or(base.efficiency);
            base.quiescent = r.quiescent.or(base.quiescent);
            base.tjmax = r.tjmax.or(base.tjmax);
            base.linear |= r.linear;
        }
        let outputs: Vec<usize> = match to {
            Some(t) => vec![t],
            None => outs.into_iter().collect(),
        };
        if outputs.is_empty() || (ins.is_empty() && from.is_none()) {
            if written {
                bad.push(format!("{PLAN}: the pins of {} do not say what it is fed from and what it feeds. Write from and to on its regulator line", p.name));
            }
            continue;
        }
        let mut why = String::new();
        let from = from.or_else(|| {
            if ins.len() == 1 {
                return Some(ins[0]);
            }
            let named: BTreeSet<usize> = pins.get(p.name.as_str()).into_iter().flatten().filter(|x| x.1.starts_with("power_in") && ["VIN", "IN", "VI"].iter().any(|n| x.2.to_ascii_uppercase().starts_with(n)) && ins.contains(&x.0)).map(|x| x.0).collect();
            let one = (named.len() == 1).then(|| named.iter().next().copied()).flatten();
            if one.is_none() {
                why = format!("{} has several power inputs. Write `regulator {} from RAIL` in {PLAN}", p.name, p.name);
            }
            one
        });
        for t in outputs {
            let mut s = base.clone();
            // The fields of the part, where the plan says nothing.
            let amps = |names: &[&str]| field(p, names).and_then(|f| quantity(f.1, "A"));
            s.max = s.max.or_else(|| amps(&["Imax", "Current max", "Output current max"]));
            s.quiescent = s.quiescent.or_else(|| amps(&["Quiescent current", "Iq"]));
            s.dropout = s.dropout.or_else(|| field(p, &["Dropout"]).and_then(|f| quantity(f.1, "V")));
            s.theta = s.theta.or_else(|| field(p, &["ThetaJA", "Theta JA", "RthJA"]).and_then(|f| plain(f.1, &["C/W", "°C/W", "K/W"])).filter(|v| *v > 0.));
            s.tjmax = s.tjmax.or_else(|| field(p, &["Tjmax", "Tj max"]).and_then(|f| plain(f.1, &["C", "°C"])));
            if !s.linear && s.efficiency.is_none() {
                s.efficiency = field(p, &["Efficiency"]).and_then(|f| plain(f.1, &["%"])).filter(|v| *v > 0. && *v <= 100.).map(|v| v / 100.);
            }
            regs.push(Reg { part: p.name.clone(), from, to: t, set: s, why: why.clone() });
        }
    }

    // A rail has a power pin, or a voltage in its name, or the plan names it, or a regulator hangs on it.
    let is_rail = |k: usize| nets[k].1.iter().any(|p| p.kind.starts_with("power_")) || named_volts(&shown(nets[k].0)).is_some() || named.contains(&k) || regs.iter().any(|r| r.to == k || r.from == Some(k));
    let rails: Vec<usize> = (0..nets.len()).filter(|k| is_rail(*k)).collect();

    let mut direct: Vec<Vec<Draw>> = vec![vec![]; nets.len()];
    let mut counted: Vec<BTreeSet<&str>> = vec![BTreeSet::new(); nets.len()];
    for p in list.parts.iter().filter(|p| !p.dnp) {
        let is_reg = regs.iter().any(|r| r.part == p.name);
        // A regulator takes its input current, which is worked out, and gives its output.
        let mut not: BTreeSet<usize> = on(&pins, &p.name, "power_out");
        for r in regs.iter().filter(|r| r.part == p.name) {
            not.extend(r.from.into_iter().chain([r.to]));
            counted[r.to].insert(p.name.as_str());
            r.from.into_iter().for_each(|f| {
                counted[f].insert(p.name.as_str());
            });
        }
        let power: Vec<usize> = on(&pins, &p.name, "power_in").difference(&not).copied().collect();
        let touches: Vec<usize> = pins.get(p.name.as_str()).into_iter().flatten().map(|x| x.0).filter(|k| rails.contains(k) && !not.contains(k)).collect::<BTreeSet<_>>().into_iter().collect();
        let written: Vec<&(Option<usize>, &DrawSet)> = set_draws.iter().filter(|d| d.1.part.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(&p.name))).collect();
        let mut done: BTreeSet<usize> = BTreeSet::new();
        for (at, d) in &written {
            let k = match at {
                Some(k) => Some(*k),
                None if power.len() == 1 => Some(power[0]),
                None if power.is_empty() && touches.len() == 1 => Some(touches[0]),
                None => None,
            };
            match k {
                Some(k) if !done.insert(k) => bad.push(format!("{PLAN} line {}: the current of {} on this rail is written twice", d.line, p.name)),
                Some(k) if !touches.contains(&k) => bad.push(format!("{PLAN} line {}: no pin of {} is on that rail", d.line, p.name)),
                Some(k) => direct[k].push(Draw { who: p.name.clone(), value: p.value.clone(), amps: Some(d.amps), least: false, from: format!("{PLAN} line {}", d.line) }),
                None => bad.push(format!("{PLAN} line {}: it is not clear which rail {} draws from. Write it as: {} RAIL 10 mA", d.line, p.name, p.name)),
            }
        }
        let said = field(p, CURRENT);
        // A regulator with a current field on another rail than its input draws that too. One with no such pin does not.
        let targets: Vec<usize> = if !power.is_empty() { power.clone() } else if said.is_some() && !is_reg { touches.clone() } else { vec![] };
        for &k in &targets {
            if done.contains(&k) || !rails.contains(&k) {
                continue;
            }
            let (amps, from) = match said {
                Some((key, v)) if targets.len() == 1 => match quantity(v, "A") {
                    Some(a) => (Some(a), format!("field {key}")),
                    None => (None, format!("its field {key} says \"{v}\", which is not a current with a unit")),
                },
                Some(_) => (None, format!("it is on several rails. Write `{} RAIL 10 mA` in {PLAN} for each", p.name)),
                None => (None, "no current entered".to_string()),
            };
            direct[k].push(Draw { who: p.name.clone(), value: p.value.clone(), amps, least: false, from });
        }
        for k in done.into_iter().chain(targets) {
            counted[k].insert(p.name.as_str());
        }
    }
    for (at, d) in set_draws.iter().filter(|d| d.1.part.is_none()) {
        if let Some(k) = at {
            direct[*k].push(Draw { who: "Load".into(), value: String::new(), amps: Some(d.amps), least: false, from: format!("{PLAN} line {}", d.line) });
        }
    }
    if !bad.is_empty() {
        return Err(bad.join("\n"));
    }
    direct.iter_mut().for_each(|d| d.sort_by_key(|d| order(&d.who)));

    let volts: Vec<Option<f64>> = (0..nets.len()).map(|k| set_rails.iter().filter(|r| r.0 == Some(k)).find_map(|r| r.1.volts.map(|v| if named_volts(&shown(nets[k].0)).is_some_and(|n| n < 0.) { -v } else { v })).or_else(|| named_volts(&shown(nets[k].0)))).collect();
    let names: Vec<String> = nets.iter().map(|n| shown(n.0)).collect();
    let work = Work { volts, names, direct, regs, list, torn };

    let mut out = Budget { name: name.to_string(), ..Budget::default() };
    let sums: BTreeMap<usize, Sum> = rails.iter().map(|&k| (k, work.sum(k, &mut vec![]))).collect();
    for (&k, s) in &sums {
        let feeders: Vec<&str> = work.regs.iter().filter(|r| r.to == k).map(|r| r.part.as_str()).collect();
        let fed_by = if feeders.is_empty() { "no regulator found on the schematic".to_string() } else { format!("fed by {}", feeders.join(", ")) };
        let not_counted: Vec<String> = {
            let mut all: Vec<String> = nets[k].1.iter().map(|p| p.part.clone()).filter(|p| !counted[k].contains(p.as_str()) && !p.starts_with('C') && !p.starts_with("TP") && list.part(p).is_some_and(|x| !x.dnp)).collect::<BTreeSet<_>>().into_iter().collect();
            all.sort_by_key(|n| order(n));
            all
        };
        let rail = Rail { name: work.names[k].clone(), volts: work.volts[k], fed_by, draws: s.draws.clone(), load: s.known(), whole: s.whole(), not_counted };
        let max = set_rails.iter().filter(|r| r.0 == Some(k)).find_map(|r| r.1.max);
        let limited = work.regs.iter().any(|r| r.to == k && r.set.max.is_some());
        if max.is_some() || !limited {
            out.checks.push(load_check(rail.title(), "Rail load", s, max, &rail.not_counted));
        }
        out.rails.push(rail);
    }
    for r in &work.regs {
        let of = format!("{} {} to {}", r.part, r.from.map_or("?", |f| work.names[f].as_str()), work.names[r.to]);
        let out_sum = &sums[&r.to];
        if r.set.max.is_some() {
            out.checks.push(load_check(of.clone(), "Regulator load", out_sum, r.set.max, &out.rails.iter().find(|x| x.name == work.names[r.to]).map_or(vec![], |x| x.not_counted.clone())));
        }
        let vin = r.from.and_then(|f| work.volts[f]).map(f64::abs);
        let vout = work.volts[r.to].map(f64::abs);
        let unknown_volts = || if r.why.is_empty() { "the voltage of a rail of it is not known. Write `rail NAME 5 V` in rail-budget.txt".to_string() } else { r.why.clone() };
        let switching = r.set.efficiency.is_some();
        // Dropout: only a linear regulator has to have its input above its output.
        if !switching || r.set.dropout.is_some() {
            let limit = r.set.dropout.map_or(String::new(), |d| format!("≥ {}", quarter_report::text(d, "V")));
            let (value, result, reason) = match (vin.zip(vout), r.set.dropout) {
                (None, _) => (String::new(), Word::NotChecked, unknown_volts()),
                (Some((i, o)), d) => {
                    let head = i - o;
                    let value = quarter_report::beside(head, &[d.unwrap_or(0.)], "V");
                    match d {
                        Some(d) if head + 1e-9 < d => (value, Word::Fail, "the input is too close to the output".into()),
                        Some(_) => (value, Word::Pass, String::new()),
                        None if head < 0. && r.set.linear => (value, Word::Fail, "the input is below the output".into()),
                        None => (value, Word::NotChecked, format!("no dropout entered. Write `regulator {} dropout 1.1 V`", r.part)),
                    }
                }
            };
            out.checks.push(Check { of: of.clone(), what: "Dropout", value, limit, result, reason });
        }
        // Heat.
        let q = r.set.quiescent.unwrap_or(0.);
        let kind = switching || r.set.linear || r.set.dropout.is_some();
        let power: Result<f64, String> = match (vin.zip(vout), out_sum.known()) {
            _ if !kind => Err(format!("it is not said whether it is linear or switching. Write `regulator {} linear` or `efficiency 85 %`", r.part)),
            (None, _) => Err(unknown_volts()),
            (_, None) => Err("nothing that draws from its output has a known current".into()),
            (Some((i, o)), Some(a)) => match r.set.efficiency {
                Some(eff) => Ok(o * a * (1. / eff - 1.) + i * q),
                None if i >= o => Ok((i - o) * a + i * q),
                None => Err("the input is below the output".into()),
            },
        };
        let limit = r.set.tjmax.map_or(String::new(), |t| format!("junction ≤ {}", quarter_report::text(t, "°C")));
        let several = work.regs.iter().filter(|x| x.part == r.part).count() > 1;
        let (value, result, reason) = match power {
            Err(why) => (String::new(), Word::NotChecked, why),
            Ok(p) => {
                let least = if out_sum.whole() { "" } else { "at least " };
                let mut value = format!("{least}{}", quarter_report::text(p, "W"));
                if let Some(t) = r.set.theta {
                    value += &match set.ambient {
                        Some(a) => format!(", junction {least}{}", quarter_report::text(a + p * t, "°C")),
                        None => format!(", rise {least}{}", quarter_report::text(p * t, "°C")),
                    };
                }
                let missing: Vec<&str> = [(r.set.theta.is_none(), "theta"), (set.ambient.is_none(), "ambient"), (r.set.tjmax.is_none(), "tjmax")].iter().filter(|m| m.0).map(|m| m.1).collect();
                match (r.set.theta, set.ambient, r.set.tjmax) {
                    (Some(t), Some(a), Some(most)) if a + p * t > most => (value, Word::Fail, "the junction is over its limit".to_string()),
                    _ if several => (value, Word::NotChecked, "it has several outputs, and their heat is not added up here".into()),
                    (Some(_), Some(_), Some(_)) if out_sum.whole() => (value, Word::Pass, String::new()),
                    (Some(_), Some(_), Some(_)) => (value, Word::NotChecked, out_sum.unknown.join("; ")),
                    _ => (value, Word::NotChecked, format!("not entered: {}", missing.join(", "))),
                }
            }
        };
        out.checks.push(Check { of, what: "Heat", value, limit, result, reason });
    }
    let at_ground = |n: &str| grounds.contains(n).then_some(0.);
    let volts_of = |n: &str| at_ground(n).or_else(|| nets.iter().position(|x| x.0.as_str() == n).and_then(|k| work.volts[k]));
    capacitors(list, &volts_of, set.derate.unwrap_or(DERATE), &mut out);
    out.checks.sort_by_key(|c| match c.result { Word::Fail => 0, Word::NotChecked => 1, Word::Pass => 2 });
    if out.rails.is_empty() {
        out.notes.push("No power rail was found: no power pin, and no net with a voltage in its name, such as +3V3".into());
    }
    let dnp: Vec<&str> = list.parts.iter().filter(|p| p.dnp).map(|p| p.name.as_str()).collect();
    if !dnp.is_empty() {
        out.notes.push(format!("Left out, marked do not fit (DNP): {}", dnp.join(", ")));
    }
    out.notes.push(format!("Counted: parts with a power input pin, parts with a field Supply current, Icc or Idd, and lines of {PLAN}. The quiescent current of a regulator counts only when it is entered"));
    Ok(out)
}

/// The part of its rating that a capacitor may see when the plan says nothing. A choice of the app, and it says so.
const DERATE: f64 = 0.8;

/// The rated voltage of a part: a field that names it, or a word of the value such as `25V`.
fn rated(p: &Part) -> Option<f64> {
    let field = p.fields.iter().find(|(k, v)| crate::bom::rates(k) && !v.trim().is_empty()).map(|(_, v)| v.as_str());
    match field {
        Some(v) => quantity(v, "V"),
        None => p.value.split([' ', '/', ',', '_']).find_map(|w| quantity(w, "V")),
    }
}

/// One line for all capacitors with the same voltage, rating and result.
fn capacitors(list: &Netlist, volts_of: &dyn Fn(&str) -> Option<f64>, derate: f64, out: &mut Budget) {
    let mut on: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (net, pins) in &list.nets {
        for p in pins {
            on.entry(p.part.as_str()).or_default().insert(net.as_str());
        }
    }
    let mut groups: BTreeMap<(u8, String, String, String), Vec<&str>> = BTreeMap::new();
    let mut unknown = 0;
    for p in list.parts.iter().filter(|p| !p.dnp && p.name.starts_with('C') && p.name[1..].starts_with(|c: char| c.is_ascii_digit())) {
        let nets: Vec<&str> = on.get(p.name.as_str()).into_iter().flatten().copied().collect();
        let &[a, b] = nets.as_slice() else { continue };
        let (Some(a), Some(b)) = (volts_of(a), volts_of(b)) else {
            unknown += 1;
            continue;
        };
        let across = (a - b).abs();
        let value = quarter_report::text(across, "V");
        let (rank, limit, reason) = match rated(p) {
            None => (1, String::new(), "no rated voltage. Give the part a field Voltage, such as 25V".to_string()),
            Some(r) => {
                let limit = format!("≤ {} of {}", quarter_report::text(derate * 100., "%"), quarter_report::text(r, "V"));
                if across > r * derate * (1. + 1e-9) {
                    (0, limit, if across > r { "over its rating".to_string() } else { "over the share of its rating that is allowed".to_string() })
                } else {
                    (2, limit, String::new())
                }
            }
        };
        groups.entry((rank, value, limit, reason)).or_default().push(p.name.as_str());
    }
    for ((rank, value, limit, reason), mut names) in groups {
        names.sort_by_key(|n| order(n));
        let result = match rank {
            0 => Word::Fail,
            1 => Word::NotChecked,
            _ => Word::Pass,
        };
        out.checks.push(Check { of: names.join(", "), what: "Capacitor voltage", value, limit, result, reason });
    }
    if unknown > 0 {
        out.notes.push(format!("Capacitors on a net whose voltage is not known, which were not checked: {unknown}"));
    }
}

fn load_check(of: String, what: &'static str, s: &Sum, max: Option<f64>, not_counted: &[String]) -> Check {
    let value = match s.known() {
        Some(a) if s.whole() => quarter_report::beside(a, &[max.unwrap_or(0.)], "A"),
        Some(a) => format!("at least {}", quarter_report::beside(a, &[max.unwrap_or(0.)], "A")),
        None => String::new(),
    };
    let limit = max.map_or(String::new(), |m| format!("≤ {}", quarter_report::text(m, "A")));
    let (result, reason) = match (max, s.known()) {
        (Some(m), Some(a)) if a > m * (1. + 1e-9) => (Word::Fail, "over the limit".to_string()),
        _ if !s.whole() => (Word::NotChecked, s.unknown.join("; ")),
        (_, None) => (Word::NotChecked, "nothing that draws from it is known".to_string()),
        (None, _) => (Word::NotChecked, "no current limit entered".to_string()),
        _ if !not_counted.is_empty() => (Word::Pass, format!("not counted: {}", not_counted.join(", "))),
        _ => (Word::Pass, String::new()),
    };
    Check { of, what, value, limit, result, reason }
}

fn cell(s: &str) -> String {
    // A spreadsheet would run it as a formula, so it gets a mark before it, as in the BOM.
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

impl Budget {
    pub fn count(&self, w: Word) -> usize {
        self.checks.iter().filter(|c| c.result == w).count()
    }

    pub fn headline(&self) -> String {
        format!("{}: {} rails. {} passed, {} failed, {} not checked", self.name, self.rails.len(), self.count(Word::Pass), self.count(Word::Fail), self.count(Word::NotChecked))
    }

    pub fn exit_code(&self) -> i32 {
        if self.count(Word::Fail) > 0 {
            3
        } else if self.count(Word::NotChecked) > 0 || self.checks.is_empty() {
            5
        } else {
            0
        }
    }

    /// The table, one row of cells for each line: the checks, then what draws from each rail.
    fn rows(&self) -> Vec<[String; 7]> {
        let mut out = vec![["Kind", "Item", "Quantity", "Value", "Limit", "Result", "Reason"].map(String::from)];
        for c in &self.checks {
            out.push(["Check".into(), c.of.clone(), c.what.into(), c.value.clone(), c.limit.clone(), c.result.says().into(), c.reason.clone()]);
        }
        for r in &self.rails {
            out.push(["Rail".into(), r.title(), "Load".into(), r.load_text(), String::new(), String::new(), r.fed_by.clone()]);
            for d in &r.draws {
                let who = if d.value.is_empty() { d.who.clone() } else { format!("{} {}", d.who, d.value) };
                out.push(["Draw".into(), r.name.clone(), who, d.shown(), String::new(), String::new(), d.from.clone()]);
            }
            if !r.not_counted.is_empty() {
                out.push(["Not counted".into(), r.name.clone(), r.not_counted.join(", "), String::new(), String::new(), String::new(), String::new()]);
            }
        }
        out
    }

    /// Split by tabs, so that a spreadsheet takes it as columns.
    pub fn text(&self) -> String {
        let mut out = format!("{}.\n", self.headline());
        for r in self.rows() {
            _ = writeln!(out, "{}", r.join("\t"));
        }
        for n in &self.notes {
            _ = writeln!(out, "Note: {n}.");
        }
        out
    }

    pub fn csv(&self) -> String {
        self.rows().iter().map(|r| r.iter().map(|c| cell(c)).collect::<Vec<_>>().join(",") + "\r\n").collect()
    }

    pub fn write(&self, to: &Path, force: bool) -> Result<(), String> {
        let mut open = std::fs::OpenOptions::new();
        if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
        open.open(to).and_then(|mut f| std::io::Write::write_all(&mut f, self.csv().as_bytes())).map_err(|e| {
            let why = if e.kind() == std::io::ErrorKind::AlreadyExists { "it is there already. Use --force to replace it, or name another file".to_string() } else { e.to_string() };
            format!("{} was not written: {why}", to.display())
        })
    }
}

/// The plan beside a schematic.
pub fn plan_beside(schematic: &Path) -> PathBuf {
    schematic.with_file_name(PLAN)
}

fn read_plan(at: &Path) -> Result<String, String> {
    match quarter_report::read_text(at, MOST) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{} was not read: {e}", at.display())),
    }
}

fn of(path: &Path, more: Option<&str>) -> Result<(Budget, PathBuf, String), String> {
    let l = crate::netlist::load(path)?;
    let mut torn = l.found.unfollowed();
    if !l.found.unnumbered.is_empty() {
        torn.push(format!("parts without a reference: {}", l.found.unnumbered.join(", ")));
    }
    if !l.found.twice.is_empty() {
        torn.push(format!("references used twice: {}", l.found.twice.join(", ")));
    }
    let at = plan_beside(&l.path);
    let mut text = read_plan(&at)?;
    if let Some(more) = more {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(more.trim());
        text.push('\n');
    }
    Ok((make(&l.name, &l.list, torn, &text)?, at, text))
}

/// The rail budget of a schematic file or a KiCad project, with `rail-budget.txt` beside it.
pub fn file(path: &Path) -> Result<Budget, String> {
    of(path, None).map(|r| r.0)
}

/// Adds a line to `rail-budget.txt` beside the schematic and gives the budget with it. A line that cannot be read or that
/// names a part or a rail that is not there is not written.
pub fn add(path: &Path, line: &str) -> Result<Budget, String> {
    if line.trim().is_empty() || line.contains('\n') {
        return Err("write one line, such as U3 120 mA".into());
    }
    let (budget, at, text) = of(path, Some(line))?;
    let half = at.with_extension("quarter.half");
    std::fs::write(&half, text).and_then(|()| std::fs::rename(&half, &at)).map_err(|e| format!("{} was not written: {e}", at.display()))?;
    Ok(budget)
}

/// A made-up board to try it on: two regulators, one of which gets too hot, and a sensor whose current is not entered.
pub fn put_sample(place: &Path) -> Result<PathBuf, String> {
    let folder = place.join("rail-budget-example");
    let failed = |e: std::io::Error| format!("The example could not be written into {}: {e}", folder.display());
    std::fs::create_dir_all(&folder).map_err(failed)?;
    let board = folder.join("board.kicad_sch");
    for (at, text) in [(board.clone(), include_str!("../tests/data/rail-budget/board.kicad_sch")), (folder.join(PLAN), include_str!("../tests/data/rail-budget/rail-budget.txt"))] {
        // One that is there already is left as it is, with what somebody did in it.
        if !at.exists() {
            std::fs::write(&at, text).map_err(failed)?;
        }
    }
    Ok(board)
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let name = args.next().filter(|a| !a.starts_with("--")).ok_or(USAGE)?;
    let (mut to, mut force) = (None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--force" => force = true,
            _ => return Err(USAGE.into()),
        }
    }
    if let Some(t) = to.as_ref().filter(|t| !t.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"))) {
        return Err(format!("{} does not end with .csv", t.display()));
    }
    let b = file(Path::new(&name))?;
    print!("{}", b.text());
    if let Some(t) = &to {
        b.write(t, force)?;
        println!("Written: {}.", t.display());
    }
    Ok(b.exit_code())
}
