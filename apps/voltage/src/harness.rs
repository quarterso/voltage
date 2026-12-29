//! `voltage harness WIRES.csv CONNECTORS.csv` (row 46): a wire harness from the table of its wires: whether every wire has two ends that
//! exist, no cavity has more wires than it may, the wires carry their current and lose little voltage; a drawing with every connector
//! and wire, and the list to cut them by.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;

use quarter_report::{Answer, Part, Report, Table};

use crate::board_check::order;
use crate::cmd::{number, verdict};
use crate::paper::xml;

pub const USAGE: &str = "usage: voltage harness WIRES.csv CONNECTORS.csv [--drop PERCENT] [--extra MM] [--svg DRAWING.svg] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks and draws a wire harness. WIRES.csv: Wire,From,To,Signal,Color,Area mm2,Length mm and any of Amps,Most amps,Volts,Return,Bundle. From and To are a connector and its cavity, X1.3. Most amps is what the wire may carry, from the table of its maker for your bundle and temperature. With Volts and --drop the voltage lost in the wire, and in the wire that Return names, is checked, for copper at 20 °C. Wires with one Bundle are drawn and listed together. CONNECTORS.csv: Connector,Part number,Cavities and any of Unused (the cavities that stay empty, with spaces) and Wires each (how many wires a cavity may hold, 1 when empty). --extra is added to the cut length of each wire. --svg draws it; exit codes: 0 the harness is right, 2 could not run, 3 something is wrong, 5 something could not be checked";

/// Ohm mm2 / m, of annealed copper at 20 °C.
const COPPER: f64 = 0.01724;

struct Wire {
    name: String,
    ends: [(String, String); 2],
    signal: String,
    color: String,
    area: f64,
    mm: f64,
    amps: Option<f64>,
    most: Option<f64>,
    volts: Option<f64>,
    back: String,
    bundle: String,
}

impl Wire {
    fn ohm(&self) -> f64 {
        COPPER * self.mm / 1000. / self.area
    }
}

/// Whether these wires carry signals of different names. A wire without a name is not counted.
fn several(wires: &[&Wire]) -> bool {
    wires.iter().map(|w| w.signal.as_str()).filter(|s| !s.is_empty()).collect::<BTreeSet<_>>().len() > 1
}

struct Connector {
    name: String,
    part: String,
    cavities: usize,
    unused: BTreeSet<String>,
    each: usize,
}

fn wires(file: &str) -> Result<(Vec<Wire>, Vec<u8>), String> {
    let needed = ["wire", "from", "to", "signal", "color", "area mm2", "length mm"];
    let known = ["wire", "from", "to", "signal", "color", "area mm2", "length mm", "amps", "most amps", "volts", "return", "bundle"];
    let table = crate::table::read(file, &known, &needed)?;
    let mut out: Vec<Wire> = vec![];
    for r in &table.rows {
        let name = table.get(r, "wire").to_string();
        if name.is_empty() || out.iter().any(|w| w.name == name) {
            return Err(format!("{file}: a wire has no name, or {name} is there twice"));
        }
        let cell = |c: &str| number(file, &name, c, table.get(r, c)).and_then(|v| if v.is_some_and(|v| v <= 0.) { Err(format!("{file}: {name}: {c} has to be above 0")) } else { Ok(v) });
        let end = |c: &str| table.get(r, c).rsplit_once('.').filter(|(a, b)| !a.is_empty() && !b.is_empty()).map(|(a, b)| (a.to_string(), b.to_string())).ok_or_else(|| format!("{file}: {name}: {c} is a connector and its cavity, such as X1.3"));
        let must = |c: &str| cell(c)?.ok_or_else(|| format!("{file}: {name} has no {c}"));
        out.push(Wire {
            ends: [end("from")?, end("to")?],
            signal: table.get(r, "signal").into(),
            color: table.get(r, "color").into(),
            area: must("area mm2")?,
            mm: must("length mm")?,
            amps: cell("amps")?,
            most: cell("most amps")?,
            volts: cell("volts")?,
            back: table.get(r, "return").into(),
            bundle: table.get(r, "bundle").into(),
            name,
        });
    }
    if let Some(w) = out.iter().find(|w| !w.back.is_empty() && (w.back == w.name || !out.iter().any(|o| o.name == w.back))) {
        return Err(format!("{file}: {}: there is no other wire {}", w.name, w.back));
    }
    Ok((out, table.bytes))
}

fn connectors(file: &str) -> Result<(Vec<Connector>, Vec<u8>), String> {
    let table = crate::table::read(file, &["connector", "part number", "cavities", "unused", "wires each"], &["connector", "part number", "cavities"])?;
    let mut out: Vec<Connector> = vec![];
    for r in &table.rows {
        let name = table.get(r, "connector").to_string();
        if name.is_empty() || out.iter().any(|c| c.name == name) {
            return Err(format!("{file}: a connector has no name, or {name} is there twice"));
        }
        let whole = |c: &str| number(file, &name, c, table.get(r, c)).and_then(|v| if v.is_some_and(|v| v.fract() != 0. || !(1. ..=1000.).contains(&v)) { Err(format!("{file}: {name}: {c} is a whole number from 1 to 1000")) } else { Ok(v.map(|v| v as usize)) });
        let cavities = whole("cavities")?.ok_or_else(|| format!("{file}: {name} has no Cavities"))?;
        let unused: BTreeSet<String> = table.get(r, "unused").split_whitespace().map(String::from).collect();
        out.push(Connector { part: table.get(r, "part number").into(), cavities, unused, each: whole("wires each")?.unwrap_or(1), name });
    }
    Ok((out, table.bytes))
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--drop", "--extra", "--svg"])?;
    let [wire_file, connector_file] = files.as_slice() else { return Err(USAGE.into()) };
    let value = |k: &str| own.get(k).map(|v| v.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.).ok_or_else(|| format!("{k} is a number of 0 or more"))).transpose();
    let (drop, extra) = (value("--drop")?, value("--extra")?.unwrap_or(0.));
    let (wires, wire_bytes) = wires(wire_file)?;
    let (all, connector_bytes) = connectors(connector_file)?;
    let mut verdicts = vec![];

    // Every end is in a cavity that the connector has, and that is not said to be empty.
    let mut in_it: BTreeMap<(&str, &str), Vec<&Wire>> = BTreeMap::new();
    for w in &wires {
        let mut bad = vec![];
        for (c, cavity) in &w.ends {
            match all.iter().find(|x| x.name == *c) {
                None => bad.push(format!("there is no connector {c}")),
                Some(x) if !(1..=x.cavities).any(|n| n.to_string() == *cavity) => bad.push(format!("{c} has no cavity {cavity}")),
                Some(x) if x.unused.contains(cavity) => bad.push(format!("cavity {cavity} of {c} is said to be unused")),
                Some(_) => {}
            }
            in_it.entry((c.as_str(), cavity.as_str())).or_default().push(w);
        }
        if w.ends[0] == w.ends[1] {
            bad.push("both ends are in one cavity".into());
        }
        verdicts.push(verdict(&w.name, "goes from one cavity to another", if bad.is_empty() { format!("{}.{} to {}.{}", w.ends[0].0, w.ends[0].1, w.ends[1].0, w.ends[1].1) } else { bad.join("; ") }, if bad.is_empty() { Answer::Held } else { Answer::Crossed }));
    }
    for c in &all {
        let (mut full, mut empty, mut mixed, mut unsaid) = (vec![], vec![], vec![], vec![]);
        for n in (1..=c.cavities).map(|n| n.to_string()) {
            let here = in_it.get(&(c.name.as_str(), n.as_str())).map_or(&[][..], Vec::as_slice);
            if here.len() > c.each {
                full.push(format!("{n} has {}", here.iter().map(|w| w.name.as_str()).collect::<Vec<_>>().join(" and ")));
            }
            if here.is_empty() && !c.unused.contains(&n) {
                empty.push(n.clone());
            }
            if several(here) {
                let signals: BTreeSet<&str> = here.iter().map(|w| w.signal.as_str()).filter(|s| !s.is_empty()).collect();
                mixed.push(format!("{n} has {}", signals.into_iter().collect::<Vec<_>>().join(" and ")));
            } else if here.len() > 1 && here.iter().any(|w| w.signal.is_empty()) {
                unsaid.push(n.clone());
            }
        }
        let mut say = |what: String, bad: Vec<String>, open: Vec<String>| {
            let answer = if !bad.is_empty() { Answer::Crossed } else if open.is_empty() { Answer::Held } else { Answer::NotChecked(format!("Signal is empty for a wire in cavity {}.", open.join(", "))) };
            verdicts.push(verdict(&c.name, what, bad.join("; "), answer));
        };
        say(format!("has at most {} wire{} in a cavity", c.each, if c.each == 1 { "" } else { "s" }), full, vec![]);
        say("has one signal in each cavity".into(), mixed, unsaid);
        say("has a wire in each cavity that is not listed as unused".into(), empty, vec![]);
        if let Some(u) = c.unused.iter().find(|u| !(1..=c.cavities).any(|n| n.to_string() == **u)) {
            return Err(format!("{connector_file}: {}: there is no cavity {u}", c.name));
        }
    }
    let mut color: BTreeMap<(&str, &str), Vec<&Wire>> = BTreeMap::new();
    for w in wires.iter().filter(|w| !w.color.is_empty() && !w.bundle.is_empty()) {
        // Two wires of one color in one bundle are told apart by nothing, which matters when their signals differ.
        color.entry((w.bundle.as_str(), w.color.as_str())).or_default().push(w);
    }
    let alike: Vec<String> = color.iter().filter(|c| several(c.1)).map(|((b, c), w)| format!("{} are {c} in {b}", w.iter().map(|w| w.name.as_str()).collect::<Vec<_>>().join(" and "))).collect();
    // Of two wires of one color, one without a signal may be another one.
    let nameless: Vec<&str> = color.values().filter(|w| w.len() > 1).flat_map(|w| w.iter()).filter(|w| w.signal.is_empty()).map(|w| w.name.as_str()).collect();
    let plain: Vec<&str> = wires.iter().filter(|w| w.color.is_empty()).map(|w| w.name.as_str()).collect();
    verdicts.push(verdict("Harness", "signals of one bundle have different colors", alike.join("; "), if !alike.is_empty() { Answer::Crossed } else if !nameless.is_empty() { Answer::NotChecked(format!("No signal is given for {}, which shares its color with another wire.", nameless.join(", "))) } else if plain.is_empty() { Answer::Held } else { Answer::NotChecked(format!("No color is given for {}.", plain.join(", "))) }));

    let mut without: Vec<&str> = vec![];
    for w in &wires {
        if let (Some(a), most) = (w.amps, w.most) {
            let answer = match most {
                None => Answer::NotChecked("Most amps is not given.".into()),
                Some(m) if a > m * (1. + 1e-9) => Answer::Crossed,
                Some(_) => Answer::Held,
            };
            verdicts.push(verdict(&w.name, format!("carries {a} A"), most.map_or(String::new(), |m| format!("at most {m} A")), answer));
        }
        if let (None, Some(m)) = (w.amps, w.most) {
            verdicts.push(verdict(&w.name, format!("carries at most {m} A"), "", Answer::NotChecked("Amps is empty.".into())));
        }
        let Some(limit) = drop else { continue };
        let (Some(a), Some(v)) = (w.amps, w.volts) else {
            // A wire with neither, such as a signal, was not asked about. It is named below.
            if w.amps.is_some() || w.volts.is_some() {
                without.push(w.name.as_str());
            }
            continue;
        };
        let back = wires.iter().find(|o| o.name == w.back);
        // The way back carries the same current here; what other wires send over it comes on top.
        let lost = a * (w.ohm() + back.map_or(0., Wire::ohm));
        let percent = lost / v * 100.;
        let answer = if percent > limit * (1. + 1e-9) {
            Answer::Crossed
        } else if back.is_none() {
            Answer::NotChecked("Return is not given, so the wire back is not in it.".into())
        } else if wires.iter().any(|o| o.name != w.name && o.back == w.back) {
            Answer::NotChecked(format!("Other wires send their current back over {} too.", w.back))
        } else {
            Answer::Held
        };
        verdicts.push(verdict(&w.name, format!("loses at most {limit} % of {v} V"), format!("{lost:.3} V, {percent:.2} %"), answer));
    }

    let asked = wires.iter().any(|w| w.amps.is_some() && w.volts.is_some());
    if let Some(limit) = drop.filter(|_| !without.is_empty() || !asked) {
        let who = if without.is_empty() { "any wire".to_string() } else { without.join(", ") };
        verdicts.push(verdict("Harness", format!("no wire loses more than {limit} %"), "", Answer::NotChecked(format!("Amps and Volts are not both given for {who}."))));
    }
    let mut cut: Vec<&Wire> = wires.iter().collect();
    cut.sort_by_key(|w| (w.bundle.clone(), order(&w.name)));
    let list = Table {
        title: "Wires to cut".into(),
        head: ["Bundle", "Wire", "Signal", "Color", "Area (mm²)", "Cut length (mm)", "From", "To"].map(String::from).into(),
        rows: cut.iter().map(|w| vec![w.bundle.as_str().into(), w.name.as_str().into(), w.signal.as_str().into(), w.color.as_str().into(), w.area.to_string().into(), (w.mm + extra).to_string().into(), format!("{}.{}", w.ends[0].0, w.ends[0].1).into(), format!("{}.{}", w.ends[1].0, w.ends[1].1).into()]).collect(),
    };
    let mut pins = vec![];
    for c in &all {
        for n in (1..=c.cavities).map(|n| n.to_string()) {
            let here = in_it.get(&(c.name.as_str(), n.as_str())).map_or(&[][..], Vec::as_slice);
            let of = |f: fn(&Wire) -> &str| here.iter().map(|w| f(w)).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(", ");
            pins.push(vec![c.name.as_str().into(), c.part.as_str().into(), n.as_str().into(), of(|w| &w.name).into(), if here.is_empty() { "empty".into() } else { of(|w| &w.signal).into() }]);
        }
    }
    let mut totals: BTreeMap<(String, &str), f64> = BTreeMap::new();
    wires.iter().for_each(|w| *totals.entry((w.area.to_string(), w.color.as_str())).or_default() += (w.mm + extra) / 1000.);
    let need = totals.iter().map(|((a, c), m)| vec![a.as_str().into(), (*c).into(), format!("{m:.3}").into()]).collect();
    let mut notes = String::new();
    let silent: Vec<&str> = wires.iter().filter(|w| w.amps.is_none()).map(|w| w.name.as_str()).collect();
    if !silent.is_empty() {
        let _ = writeln!(notes, "No current is given for {}, so neither what they carry nor what they lose is checked.", silent.join(", "));
    }
    for w in &cut {
        let _ = writeln!(notes, "Cut {}: {} mm of {} mm² {}, {}.{} to {}.{}, {}.", w.name, w.mm + extra, w.area, if w.color.is_empty() { "wire" } else { &w.color }, w.ends[0].0, w.ends[0].1, w.ends[1].0, w.ends[1].1, w.signal);
    }
    if let Some(path) = own.get("--svg") {
        let mut open = std::fs::OpenOptions::new();
        if opts.force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
        open.open(path).and_then(|mut o| o.write_all(drawing(&all, &wires).as_bytes())).map_err(|e| format!("{path} was not written: {e}. A file that is there is replaced with --force only"))?;
        let _ = writeln!(notes, "The harness is drawn in {path}.");
    }
    let r = Report {
        title: "Wire harness".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} wires, {} connectors, {:.3} m of wire.", wires.len(), all.len(), totals.values().sum::<f64>()),
        places: vec!["Wire or connector".into()],
        limits: verdicts.len(),
        verdicts,
        parts: vec![
            Part::Table(list),
            Part::Table(Table { title: "Connectors".into(), head: ["Connector", "Part number", "Cavity", "Wire", "Signal"].map(String::from).into(), rows: pins }),
            Part::Table(Table { title: "Wire to buy".into(), head: ["Area (mm²)", "Color", "Length (m)"].map(String::from).into(), rows: need }),
        ],
        how: vec![format!("Voltage lost: current times {COPPER} Ω mm²/m times length over area, there and back, at 20 °C. A warm wire loses more, 0.4 % for each °C.")],
        sources: vec![crate::cmd::source(wire_file, &wire_bytes), crate::cmd::source(connector_file, &connector_bytes)],
        last_word: "Contacts, seals, bend radius, fuses and the resistance of the contacts are not in it. The current a wire may carry is the one of your table.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &notes)
}

/// The colors that a browser knows by another name than a harness table has, by the short names of IEC 60757.
fn ink(color: &str) -> String {
    let c = color.to_lowercase();
    let first = c.split(['/', '-', ' ']).next().unwrap_or("");
    let known = match first {
        "bk" | "black" => "#111",
        "bn" | "brown" => "#8b4a1d",
        "rd" | "red" => "#c8201c",
        "og" | "orange" => "#f08010",
        "ye" | "yellow" => "#d8b400",
        "gn" | "green" => "#1f8a3a",
        "bu" | "blue" => "#1f5fbf",
        "vt" | "violet" | "purple" => "#7a3fa0",
        "gy" | "gray" | "grey" => "#888",
        "wh" | "white" => "#bbb",
        "pk" | "pink" => "#e87aa0",
        _ => "#444",
    };
    known.into()
}

/// Connectors as boxes in two columns, and every wire as a line with its name, color and size.
fn drawing(all: &[Connector], wires: &[Wire]) -> String {
    const ROW: f64 = 22.;
    // A connector stands at the right when more of its wires end there than begin.
    let right = |c: &Connector| wires.iter().filter(|w| w.ends[1].0 == c.name).count() > wires.iter().filter(|w| w.ends[0].0 == c.name).count();
    let mut out = String::new();
    let mut spots: BTreeMap<(String, String), (f64, f64)> = BTreeMap::new();
    let mut down = [20., 20.];
    for c in all {
        let side = usize::from(right(c));
        let (x, y) = (if side == 0 { 20. } else { 760. }, down[side]);
        let _ = writeln!(out, "<text x=\"{x}\" y=\"{:.0}\" font-weight=\"bold\">{} {}</text>", y + 10., xml(&c.name), xml(&c.part));
        for n in 1..=c.cavities {
            let top = y + 16. + ROW * (n - 1) as f64;
            let _ = writeln!(out, "<rect x=\"{x}\" y=\"{top:.0}\" width=\"120\" height=\"{ROW}\" fill=\"#fff\" stroke=\"#333\"/>");
            let signal = wires.iter().find(|w| w.ends.iter().any(|e| e.0 == c.name && e.1 == n.to_string())).map_or("", |w| w.signal.as_str());
            let _ = writeln!(out, "<text x=\"{:.0}\" y=\"{:.0}\">{n} {}</text>", x + 6., top + 15., xml(signal));
            spots.insert((c.name.clone(), n.to_string()), (if side == 0 { x + 120. } else { x }, top + ROW / 2.));
        }
        down[side] = y + 16. + ROW * c.cavities as f64 + 24.;
    }
    for (k, w) in wires.iter().enumerate() {
        let (Some(a), Some(b)) = (spots.get(&w.ends[0]), spots.get(&w.ends[1])) else { continue };
        let ink = ink(&w.color);
        // Two ends on one side: the wire goes out and comes back, each a little farther.
        let bow = 60. + 14. * (k % 8) as f64;
        let way = |x: f64| if x < 400. { x + bow } else { x - bow };
        let _ = writeln!(out, "<path d=\"M {:.0} {:.0} C {:.0} {:.0} {:.0} {:.0} {:.0} {:.0}\" fill=\"none\" stroke=\"{ink}\" stroke-width=\"2\"/>", a.0, a.1, way(a.0), a.1, way(b.0), b.1, b.0, b.1);
        let (x, side) = if a.0 < 400. { (a.0 + 6., "start") } else { (a.0 - 6., "end") };
        let _ = writeln!(out, "<text x=\"{x:.0}\" y=\"{:.0}\" font-size=\"10\" text-anchor=\"{side}\">{} {} {} mm² {} mm</text>", a.1 - 3., xml(&w.name), xml(&w.color), w.area, w.mm);
    }
    let tall = down[0].max(down[1]) + 10.;
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 900 {tall:.0}\" font-family=\"sans-serif\" font-size=\"12\">\n<rect width=\"900\" height=\"{tall:.0}\" fill=\"#fff\"/>\n{out}</svg>\n")
}
