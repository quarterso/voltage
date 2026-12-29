//! A KiCad schematic as a circuit that Voltage can work out: the parts it knows, at the places where they stand, the
//! supplies that the power signs name, and a word on everything that had to stay out. The result is a drawing like any
//! other, so it can be changed, saved, and opened in LTspice.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use quarter_schematic::parts::LIBRARY;
use quarter_schematic::{Item, Placed, Point, Sheet, Turn, nets, symbol};

use crate::value::parse_eng;
use crate::wired::{At, Pin, Unit, Wired};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Brought {
    pub sheet: Sheet,
    /// How many parts the circuit has.
    pub parts: usize,
    /// Supplies that came from the names of power signs, and their volts.
    pub supplies: Vec<(String, f64)>,
    /// Power signs whose name says no voltage. Their nets have no source.
    pub unknown: Vec<String>,
    /// Parts that stayed out, and why.
    pub left: Vec<(String, String, String)>,
    /// What was taken to be something, in words.
    pub taken: Vec<String>,
    /// Names of nets that were given here, by a part and its pin. The others are the person's.
    pub ours: BTreeSet<String>,
    /// Nets that have no voltage, with the reason. The simulator has a number for them all the same, and it is not shown.
    pub missing: Vec<Missing>,
    /// The names of those nets on the drawing.
    hidden: BTreeSet<String>,
    /// The name of each net of the schematic on the drawing, and a place of it on the first sheet.
    named: BTreeMap<usize, String>,
    places: BTreeMap<usize, At>,
}

/// Nets whose voltage cannot be told, and why.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Missing {
    /// One sentence for a person.
    pub why: String,
    /// The nets by their place in [`Wired::nets`], and by a name or a pin.
    pub nets: BTreeMap<usize, String>,
}

impl Missing {
    /// The reason with the nets that it is about, for the sentences that name only the chip.
    pub fn said(&self) -> String {
        if !self.why.starts_with("Not calculated: depends on") || self.nets.is_empty() {
            return self.why.clone();
        }
        let names: BTreeSet<&str> = self.nets.values().map(String::as_str).filter(|n| !n.is_empty()).collect();
        format!("{} Without a voltage for that reason: {}.", self.why, names.into_iter().collect::<Vec<_>>().join(", "))
    }
}

impl Brought {
    /// The voltage at rest of each net that has one, at a place on the first sheet of the schematic, in millimetres. A net
    /// whose voltage cannot be told says so, and nothing is written when the circuit has a fault.
    pub fn on_the_sheet(&self, said: &Said) -> Vec<((f32, f32), String)> {
        if !said.faults.is_empty() {
            return vec![];
        }
        let at = |net: &usize| self.places.get(net).map(|p| (p.0 as f32 / 10000., p.1 as f32 / 10000.));
        let no = |net: &usize| self.missing.iter().any(|m| m.nets.contains_key(net));
        let known = self.named.iter().filter(|(net, _)| !no(net)).filter_map(|(net, name)| Some((at(net)?, quarter_report::text(said.nets.iter().find(|n| n.0 == *name)?.1, "V"))));
        let unknown = self.missing.iter().flat_map(|m| m.nets.keys()).collect::<BTreeSet<_>>();
        known.chain(unknown.into_iter().filter_map(|net| Some((at(net)?, "not calculated".to_string())))).collect()
    }

    pub fn has_no_voltage(&self, net: usize) -> bool {
        self.missing.iter().any(|m| m.nets.contains_key(&net))
    }
}

/// What a part of the schematic becomes.
enum Made<'a> {
    Part { symbol: &'static str, value: String, pins: Vec<&'a Pin>, prefix: &'static str },
    /// Nothing that carries a current: a hole, a logo, a test point.
    Nothing,
    Left(&'static str),
}

const CHIP: &str = "no simulation model";

/// A number with the letter that engineers put behind it, as SPICE reads it.
fn written(v: f64) -> String {
    let (scale, letter) = [(1e12, "T"), (1e9, "G"), (1e6, "Meg"), (1e3, "k"), (1., ""), (1e-3, "m"), (1e-6, "u"), (1e-9, "n"), (1e-12, "p"), (1e-15, "f")].into_iter().find(|(s, _)| v.abs() >= *s * 0.999_999).unwrap_or((1., ""));
    let n = format!("{:.9}", v / scale);
    format!("{}{letter}", n.trim_end_matches('0').trim_end_matches('.'))
}

/// The value of a resistor, a capacitor or a coil in what a person wrote: "4k7 1%", "100nF/50V", "2.2UF",
/// "R1206_10K_1%_0.25W". Nothing when it can be read in two ways: a wrong value that nobody sees is worse than none.
fn size(text: &str, of: char) -> Option<f64> {
    const PACKAGES: &[&str] = &["0201", "0402", "0603", "0805", "1206", "1210", "1806", "1808", "1812", "2010", "2220", "2512"];
    let mut words: Vec<String> = text.split([' ', '/', ';', '_', '|', '(', ')', '±', '@']).filter(|w| !w.is_empty()).map(String::from).collect();
    // "10 kΩ" and "100 nF" are one value each, and 10 alone would be a wrong one.
    let mut k = 0;
    while k + 1 < words.len() {
        let (a, b) = (&words[k], &words[k + 1]);
        if a.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',')) && !b.starts_with(|c: char| c.is_ascii_digit()) && parse_eng(&format!("{}{b}", a.replace(',', "."))).is_some() {
            let one = format!("{a}{b}");
            words.splice(k..k + 2, [one]);
        }
        k += 1;
    }
    let mut found: Vec<f64> = vec![];
    for w in &words {
        let bare = w.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        // The size of its body, its tolerance, its volts and its watts are no value. "R47" is one only on its own.
        if PACKAGES.contains(&bare) || w.ends_with(['%', 'V', 'W', 'v', 'w']) || bare.len() < w.len() && words.len() > 1 {
            continue;
        }
        let mut w = w.replace(',', ".");
        if of == 'R' {
            // "10kR" is 10k.
            if w.len() > 2 && w.ends_with(['R', 'r']) && w[..w.len() - 1].ends_with(|c: char| c.is_ascii_alphabetic()) {
                w.pop();
            }
        } else {
            // Nobody has a farad or a henry in capitals: "2.2UF" and "100NF" come from parts lists. And a number
            // without a letter can be anything: 0.1 on an old drawing is 0.1 µF.
            w = w.replace('U', "u").replace('N', "n").replace('P', "p");
            if w.chars().all(|c| c.is_ascii_digit() || c == '.') {
                continue;
            }
        }
        if let Some(v) = parse_eng(&w).filter(|v| *v >= 0. && v.is_finite() && (of == 'R' || *v < 100.)) {
            found.push(v);
        }
    }
    found.dedup_by(|a, b| (*a - *b).abs() <= 1e-9 * b.abs());
    if found.len() == 1 { found.pop() } else { None }
}

/// The volts in the name of a supply: "+3V3", "+3,3V", "5V_USB", "-12V". Nothing for "VCC".
pub fn volts(name: &str) -> Option<f64> {
    let n = name.trim_start_matches('/').to_uppercase().replace(',', ".");
    if n == "VBUS" {
        return Some(5.);
    }
    let b: Vec<char> = n.chars().collect();
    let from = b.iter().position(char::is_ascii_digit)?;
    let minus = from > 0 && b[from - 1] == '-';
    let mut to = from;
    while to < b.len() && (b[to].is_ascii_digit() || b[to] == '.') {
        to += 1;
    }
    if b.get(to) != Some(&'V') {
        return None;
    }
    let whole: String = b[from..to].iter().collect();
    let after: String = b[to + 1..].iter().take_while(|c| c.is_ascii_digit()).collect();
    // "3V3" is 3.3, and "5V2" behind a point would be no number.
    let v: f64 = if after.is_empty() || whole.contains('.') { whole.parse().ok()? } else { format!("{whole}.{after}").parse().ok()? };
    (v < 100_000.).then_some(if minus { -v } else { v })
}

pub(crate) fn ground(name: &str) -> bool {
    let n = name.trim_start_matches('/').to_uppercase();
    n == "0" || n.starts_with("GND") || n.ends_with("GND") || matches!(n.as_str(), "EARTH" | "EARTH_PROTECTIVE" | "MASSE")
}

/// `name=value` pairs, where a value in quotes may hold spaces.
fn pairs(text: &str) -> HashMap<String, String> {
    let text = text.replace("\\\"", "\"");
    let (mut out, mut rest) = (HashMap::new(), text.as_str());
    while let Some((name, after)) = rest.split_once('=') {
        let (value, next) = match after.strip_prefix('"') {
            Some(q) => q.split_once('"').unwrap_or((q, "")),
            None => after.split_once(' ').unwrap_or((after, "")),
        };
        out.insert(name.trim().to_lowercase(), value.to_string());
        rest = next;
    }
    out
}

/// What a source gives, from KiCad's fields of the two ages, or from its value.
fn source(u: &Unit) -> Option<String> {
    let p = pairs(u.field("Sim.Params"));
    let model = [p.get("model").map(String::as_str).unwrap_or_default(), u.field("Spice_Model")].into_iter().find(|m| !m.is_empty()).unwrap_or_default().to_string();
    if !model.is_empty() {
        return Some(model);
    }
    let wave = u.value.trim().to_lowercase();
    let told = !u.field("Sim.Type").is_empty() || !p.is_empty();
    if !told && ["sin", "sine", "pulse", "exp", "pwl", "sffm"].iter().any(|w| wave.strip_prefix(w).is_some_and(|r| r.trim_start().starts_with('('))) || !told && ["dc ", "ac "].iter().any(|w| wave.starts_with(w)) {
        return Some(u.value.trim().into());
    }
    let get = |k: &str| p.get(k).map(String::as_str).unwrap_or("0").to_string();
    let all = |k: &[&str]| {
        // Numbers behind the last one that is given stay away.
        let n = k.iter().rposition(|k| p.contains_key(*k)).map_or(0, |i| i + 1);
        k[..n].iter().map(|k| get(k)).collect::<Vec<_>>().join(" ")
    };
    let small = p.get("ac").map(|a| format!(" AC {a} {}", get("ph"))).unwrap_or_default();
    let wave = match u.field("Sim.Type") {
        "SIN" => format!("SIN({})", all(&["dc", "ampl", "f", "td", "theta", "phase"])),
        "PULSE" => format!("PULSE({})", all(&["y1", "y2", "td", "tr", "tf", "tw", "per"])),
        "EXP" => format!("EXP({})", all(&["y1", "y2", "td1", "tau1", "td2", "tau2"])),
        "PWL" => format!("PWL({})", p.get("pwl")?),
        "SFFM" => format!("SFFM({})", all(&["dc", "ampl", "f", "mdi", "fs"])),
        "" | "DC" => match p.get("dc") {
            Some(v) => v.clone(),
            None => match u.value.split_whitespace().next().and_then(parse_eng) {
                Some(v) => written(v),
                // A source only for small signals.
                None if !small.is_empty() => "0".into(),
                None => return None,
            },
        },
        _ => return None,
    };
    Some(wave.trim().to_string() + &small)
}

/// A diode, transistor or the like that stands for what is written: a name in our library, or the model that goes with
/// it, and whether it is only like it.
fn like(value: &str, kind: &str, of: &str) -> (String, bool) {
    let v = value.to_uppercase();
    let table: &[(&str, &str)] = match of {
        "D" => &[("4148", "1N4148"), ("914", "1N4148"), ("400", "1N4007"), ("M7", "1N4007"), ("S1M", "1N4007"), ("581", "1N5819"), ("SS1", "1N5819"), ("SS3", "1N5819"), ("BAT54", "BAT54"), ("BAT", "BAT54")],
        "NPN" => &[("3904", "2N3904"), ("2222", "2N2222"), ("547", "BC547B"), ("847", "BC547B"), ("817", "2N2222")],
        "PNP" => &[("3906", "2N3906"), ("557", "BC557B"), ("857", "BC557B"), ("807", "BC557B")],
        "NMOS" => &[("2N700", "2N7000"), ("BSS138", "2N7000")],
        _ => &[("BS250", "BS250"), ("BSS84", "BS250")],
    };
    if let Some((_, m)) = table.iter().find(|(k, _)| v.contains(k)) {
        return ((*m).into(), !v.starts_with(&m.to_uppercase()));
    }
    let k = kind.to_lowercase();
    let m = match of {
        "D" if k.contains("led") => match ["red", "green", "blue"].iter().find(|c| v.to_lowercase().contains(**c)) {
            // A lamp that says its colour is that lamp.
            Some(c) => return (format!("LED_{c}"), false),
            None => "LED_red".into(),
        },
        "D" if k.contains("schottky") => "1N5819".into(),
        "D" => "1N4148".into(),
        "NPN" => "2N3904".into(),
        "PNP" => "2N3906".into(),
        "NMOS" => "2N7000".into(),
        _ => "BS250".into(),
    };
    (m, true)
}

/// The volts of a Zener diode: "5V1", "BZX84C3V3", "12V".
fn zener(value: &str) -> Option<f64> {
    let b: Vec<char> = value.to_uppercase().replace(',', ".").chars().collect();
    let at = b.iter().enumerate().position(|(i, c)| *c == 'V' && i > 0 && b[i - 1].is_ascii_digit())?;
    let from = (0..at).rev().take_while(|i| b[*i].is_ascii_digit() || b[*i] == '.').last()?;
    let whole: String = b[from..at].iter().collect();
    let after: String = b[at + 1..].iter().take_while(|c| c.is_ascii_digit()).collect();
    (if after.is_empty() || whole.contains('.') { whole.parse() } else { format!("{whole}.{after}").parse() }).ok().filter(|v| (1. ..500.).contains(v))
}

/// What came of it, to print: the nets at rest first.
#[derive(Debug, Clone, Default)]
pub struct Said {
    pub parts: usize,
    pub supplies: Vec<(String, f64, Option<f64>)>,
    pub nets: Vec<(String, f64)>,
    /// The names among them that were given here.
    pub ours: BTreeSet<String>,
    pub unknown: Vec<String>,
    pub left: Vec<(String, String, String)>,
    pub taken: Vec<String>,
    pub missing: Vec<Missing>,
    pub faults: Vec<String>,
}

pub fn said(b: &Brought, a: &crate::work::Answer) -> Said {
    let rest = a.plots.first();
    let value = |name: &str| rest.and_then(|p| p.get(name)).and_then(|s| s.values.first()).copied();
    let named = |n: &str| !(n.len() == 4 && n.starts_with('n') && n[1..].chars().all(|c| c.is_ascii_digit()));
    let mut all: Vec<(String, f64)> = nets(&b.sheet).all.into_iter().filter(|n| n.named && n.name != "0" && named(&n.name) && !b.hidden.contains(&n.name.to_lowercase())).filter_map(|n| value(&format!("V({})", n.name)).map(|v| (n.name, v))).collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    // What a supply gives is what its source takes, the other way round.
    let current = |name: &str| {
        let word: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
        value(&format!("I(V_{word})")).map(|i| -i)
    };
    Said {
        parts: b.parts,
        supplies: b.supplies.iter().map(|s| (s.0.clone(), s.1, current(&s.0))).collect(),
        nets: all,
        ours: b.ours.clone(),
        unknown: b.unknown.clone(),
        left: b.left.clone(),
        taken: b.taken.clone(),
        missing: b.missing.clone(),
        faults: a.faults.iter().map(|f| f.text.clone()).collect(),
    }
}

impl Said {
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "parts": self.parts,
            "supplies": self.supplies.iter().map(|s| serde_json::json!({"net": s.0, "volts": s.1, "amps": s.2})).collect::<Vec<_>>(),
            "at_rest": self.nets.iter().map(|n| serde_json::json!({"net": n.0, "volts": n.1})).collect::<Vec<_>>(),
            "no_voltage_known": self.unknown,
            "left_out": self.left.iter().map(|l| serde_json::json!({"part": l.0, "value": l.1, "why": l.2})).collect::<Vec<_>>(),
            "taken_to_be": self.taken,
            "not_calculated": self.missing.iter().map(|m| serde_json::json!({"why": m.why, "nets": m.nets.values().collect::<Vec<_>>()})).collect::<Vec<_>>(),
            "faults": self.faults,
        })
    }

    pub fn text(&self, title: &str) -> String {
        let number = |v: f64, unit: &str| if v.abs() < 1e-12 { format!("0 {unit}") } else { let w = written(v); let (n, l) = w.split_at(w.trim_end_matches(|c: char| c.is_ascii_alphabetic()).len()); format!("{} {}{unit}", n.parse::<f64>().map_or(n.into(), |n| format!("{}", (n * 1e4).round() / 1e4)), if l == "Meg" { "M" } else { l }) };
        let mut o = format!("{title}: {} components simulated, {} not included.\n", self.parts, self.left.len());
        for (n, v, i) in &self.supplies {
            o += &format!("  supply {n}: {}{}\n", number(*v, "V"), i.map_or(String::new(), |i| format!(", gives {}", number(i, "A"))));
        }
        for n in &self.unknown {
            o += &format!("  {n}: voltage not known. The name does not give one. Enter it with --volts {n}=VOLTS\n");
        }
        for f in &self.faults {
            o += &format!("  FAULT {f}\n");
        }
        for m in &self.missing {
            o += &format!("{}\n", m.said());
        }
        if !self.nets.is_empty() {
            o += "DC operating point:\n";
            // A net that nobody gave a name and that is at zero is not worth a line.
            let shown: Vec<&(String, f64)> = self.nets.iter().filter(|n| !self.ours.contains(&n.0) || n.1.abs() > 1e-6).collect();
            let hidden = self.nets.len() - shown.len();
            let wide = shown.iter().map(|n| n.0.chars().count()).max().unwrap_or(0).min(32);
            for (n, v) in shown {
                o += &format!("  {n:<wide$}  {}\n", number(*v, "V"));
            }
            if hidden > 0 {
                o += &format!("  and {hidden} unnamed nets at 0 V\n");
            }
        }
        for t in &self.taken {
            o += &format!("{t}\n");
        }
        // One line for each reason, so that a board with fifty chips stays readable.
        let mut why: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        self.left.iter().for_each(|l| why.entry(&l.2).or_default().push(&l.0));
        for (w, parts) in why {
            o += &format!("Not included, {w}: {}.\n", parts.join(", "));
        }
        o
    }
}

struct Work<'a> {
    w: &'a Wired,
    /// What the person has beside the schematic: model files.
    open: &'a dyn Fn(&str) -> Option<String>,
    commands: BTreeSet<String>,
    taken: BTreeSet<String>,
}

impl<'a> Work<'a> {
    /// The pins of a part in the order of these names of the model: by KiCad's "1=K 2=A", else by the names of the
    /// pins, else by their numbers.
    fn pins(&self, u: &'a Unit, names: &[&[&str]]) -> Option<Vec<&'a Pin>> {
        let given: Vec<(&str, &str)> = u.field("Sim.Pins").split_whitespace().filter_map(|p| p.split_once('=')).collect();
        let by_model: Option<Vec<&Pin>> = names.iter().map(|n| given.iter().find(|g| n.iter().any(|x| x.eq_ignore_ascii_case(g.1))).and_then(|g| u.number(g.0))).collect();
        by_model.or_else(|| names.iter().map(|n| u.pin(n)).collect()).or_else(|| (u.pins.len() == names.len() && names.len() == 2).then(|| vec![u.number("1").unwrap_or(&u.pins[0]), u.number("2").unwrap_or(&u.pins[1])]))
    }

    /// The model of a part by its name in a file beside the schematic. Says what kind it is: a model or a subcircuit.
    fn model(&mut self, u: &Unit) -> Option<(String, &'static str, Vec<String>)> {
        let (file, name) = (u.field("Sim.Library"), u.field("Sim.Name"));
        if file.is_empty() || name.is_empty() {
            return None;
        }
        let text = (self.open)(file)?;
        let find = |what: &str| text.lines().find(|l| { let mut w = l.split_whitespace(); w.next().is_some_and(|k| k.eq_ignore_ascii_case(what)) && w.next().is_some_and(|n| n.split('(').next().is_some_and(|n| n.eq_ignore_ascii_case(name))) }).map(str::to_string);
        let found = find(".model").map(|_| ("model", vec![])).or_else(|| find(".subckt").map(|l| ("sub", l.split_whitespace().skip(2).take_while(|w| !w.contains('=') && !w.eq_ignore_ascii_case("params:")).map(String::from).collect())))?;
        self.commands.insert(format!(".include {file}"));
        Some((name.into(), found.0, found.1))
    }

    /// A subcircuit of the person wants its wires in an order of its own. This gives it a name under which it takes them
    /// in the order of our symbol. KiCad says "pin of the part = port", by the port's name, or else by its number.
    fn ordered(&mut self, u: &Unit, name: &str, ports: &[String], pins: &[&Pin]) -> String {
        let given: Vec<(&str, &str)> = u.field("Sim.Pins").split_whitespace().filter_map(|p| p.split_once('=')).collect();
        let letter = |k: usize| char::from(b'a' + k as u8).to_string();
        let wires: Vec<String> = ports
            .iter()
            .enumerate()
            .map(|(i, port)| {
                let number = given.iter().find(|g| g.1.eq_ignore_ascii_case(port)).or_else(|| given.iter().find(|g| g.1.parse() == Ok(i + 1) && !ports.iter().any(|p| p == g.1))).map(|g| g.0);
                number.and_then(|n| pins.iter().position(|p| p.number == n)).map_or(format!("open{i}"), letter)
            })
            .collect();
        let own = format!("{name}_for_{}", u.name.replace('?', ""));
        self.commands.insert(format!(".subckt {own} {}\nX1 {} {name}\n.ends", (0..pins.len()).map(letter).collect::<Vec<_>>().join(" "), wires.join(" ")));
        own
    }

    /// A transistor or a diode, with the model of the person or one that is like it.
    fn device(&mut self, u: &'a Unit, of: &'static str, pins: Vec<&'a Pin>) -> Made<'a> {
        let k = u.kind.to_lowercase();
        let part = match of {
            "D" if k.contains("led") || u.name.starts_with("LED") => "LED",
            "D" if k.contains("zener") => "zener",
            "D" if k.contains("schottky") => "schottky",
            "D" => "diode",
            "NPN" => "npn",
            "PNP" => "pnp",
            "NMOS" => "nmos",
            _ => "pmos",
        };
        if let Some((name, what, ports)) = self.model(u) {
            return match what {
                "sub" => Made::Part { symbol: part, value: self.ordered(u, &name, &ports, &pins), pins, prefix: "X" },
                _ => Made::Part { symbol: part, value: name, pins, prefix: "" },
            };
        }
        if let Some(v) = zener(&u.value).filter(|_| part == "zener") {
            let name = format!("Zener{}", written(v).replace('.', "V"));
            if !LIBRARY.contains(&format!(".model {name} ")) {
                self.commands.insert(format!(".model {name} D(Is=1e-14 Rs=3 Bv={v} Ibv=5m Cjo=100p)"));
            }
            return Made::Part { symbol: part, value: name, pins, prefix: "" };
        }
        let (name, only) = like(&u.value, &u.kind, of);
        if only {
            self.taken.insert(format!("{} ({}) is simulated as {name}.", u.name, u.value));
        }
        Made::Part { symbol: part, value: name, pins, prefix: "" }
    }

    fn make(&mut self, u: &'a Unit) -> Made<'a> {
        let letters: String = u.name.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_uppercase();
        let kind = u.kind.rsplit(':').next().unwrap_or_default().to_lowercase();
        let has = |w: &[&str]| w.iter().any(|w| kind.contains(w));
        if u.name.starts_with('#') || matches!(letters.as_str(), "H" | "MH" | "FID" | "TP" | "LOGO" | "SYM" | "G") || has(&["mounting", "testpoint", "fiducial", "logo", "hole"]) {
            return Made::Nothing;
        }
        if u.left_out {
            return Made::Left("not fitted, or excluded from simulation");
        }
        if u.field("Sim.Enable") == "0" || u.field("Spice_Netlist_Enabled") == "N" {
            return Made::Left("excluded from simulation");
        }
        let sim = u.field("Sim.Device");
        let old = pairs(u.field("Sim.Params")).get("type").cloned().unwrap_or_else(|| u.field("Spice_Primitive").into());
        // A subcircuit says nothing of what the part is.
        let device = match sim { "" | "SPICE" | "SUBCKT" => old.to_uppercase(), _ => sim.to_uppercase() };
        let device = if device == "X" { String::new() } else { device };
        let two: &[&[&str]] = &[&["+", "1", "anode"], &["-", "2", "cathode"]];
        // What KiCad is told comes first, then the letters of its name, then the kind of its symbol.
        let is = |d: &str, l: &[&str], w: &[&str]| device == d || device.is_empty() && l.contains(&letters.as_str()) && (w.is_empty() || has(w));
        if device == "V" || device == "I" || device.is_empty() && u.pins.len() == 2 && (matches!(letters.as_str(), "V" | "I" | "BT" | "BAT") || has(&["battery", "vdc", "vsin", "vpulse"])) {
            let current = device == "I" || device.is_empty() && letters == "I";
            let Some(pins) = self.pins(u, two) else { return Made::Left("pins not recognized") };
            return match source(u) {
                Some(value) => Made::Part { symbol: if current { "current" } else { "voltage" }, value, pins, prefix: "" },
                None => Made::Left("source type not supported"),
            };
        }
        // By the letters, or by the symbol: "R", "R_Small_US", "Csmall".
        let one = |l: &str| kind == l || kind.strip_prefix(l).is_some_and(|r| r.starts_with('_') || r == "small" || r == "p");
        if u.pins.len() == 2 && (is("R", &["R", "RT", "RS", "RN"], &[]) || is("C", &["C", "CB"], &[]) || is("L", &["L", "FB"], &[]) || letters == "F" || device.is_empty() && ["r", "c", "l"].iter().any(|l| one(l)) || has(&["net-tie", "nettie", "jumper"])) {
            let pins = self.pins(u, two).unwrap_or_else(|| u.pins.iter().collect());
            // Only what passes a current at once: a fuse, a bead, a bridge of solder.
            let through = if letters == "F" { Some(("a fuse", 0.02)) } else if letters == "FB" || has(&["ferrite"]) { Some(("a bead", 0.05)) } else if has(&["net-tie", "nettie", "bridged"]) { Some(("a bridge", 0.001)) } else { None };
            if let Some((what, ohms)) = through {
                self.taken.insert(format!("{} is {what}, simulated as {} Ω.", u.name, written(ohms)));
                return Made::Part { symbol: "res", value: written(ohms), pins, prefix: "R" };
            }
            if has(&["jumper"]) {
                return Made::Left("jumper, assumed open");
            }
            let part = if device == "C" || device.is_empty() && (letters.starts_with('C') || one("c")) { "cap" } else if device == "L" || device.is_empty() && (letters == "L" || one("l")) { "ind" } else { "res" };
            let letter = match part { "cap" => 'C', "ind" => 'L', _ => 'R' };
            let params = pairs(u.field("Sim.Params"));
            let given = params.get(&device.to_lowercase()).map(String::as_str);
            return match given.and_then(|g| size(g, letter)).or_else(|| size(&u.value, letter)) {
                // No resistance at all is a wire, and a wire has no current that can be asked for.
                Some(0.) if part == "res" => Made::Part { symbol: "res", value: "1m".into(), pins, prefix: "" },
                Some(v) if v > 0. => Made::Part { symbol: part, value: written(v), pins, prefix: "" },
                _ => Made::Left("value not recognized"),
            };
        }
        if u.pins.len() == 2 && is("D", &["D", "LED", "DZ", "ZD"], &[]) {
            if has(&["tvs"]) {
                return Made::Left("TVS diode, conducts only in a surge");
            }
            return match self.pins(u, &[&["A", "anode", "+"], &["K", "cathode", "C", "-"]]) {
                Some(pins) => self.device(u, "D", pins),
                None => Made::Left("pins not recognized"),
            };
        }
        let bipolar = device == "NPN" || device == "PNP" || device.is_empty() && letters == "Q" && u.pin(&["B"]).is_some() && u.pin(&["E"]).is_some();
        if let Some(pins) = self.pins(u, &[&["C"], &["B"], &["E"]]).filter(|_| bipolar) {
            let up = device == "PNP" || device.is_empty() && (has(&["pnp"]) || ["3906", "557", "857", "807"].iter().any(|n| u.value.contains(n) || kind.contains(n)));
            return self.device(u, if up { "PNP" } else { "NPN" }, pins);
        }
        let field_effect = device == "NMOS" || device == "PMOS" || device.is_empty() && letters.starts_with(['Q', 'M', 'T']) && u.pin(&["G"]).is_some() && u.pin(&["S"]).is_some();
        if let Some(pins) = self.pins(u, &[&["D"], &["G"], &["S"]]).filter(|_| field_effect) {
            let up = device == "PMOS" || device.is_empty() && (has(&["pmos", "bss84", "bs250", "ao3401", "si2301"]) || ["BSS84", "BS250", "AO3401", "SI2301"].iter().any(|n| u.value.to_uppercase().contains(n)));
            return self.device(u, if up { "PMOS" } else { "NMOS" }, pins);
        }
        if let Some((plus, minus)) = u.pin(&["+"]).zip(u.pin(&["-"])).filter(|_| !u.kind.to_lowercase().contains("comparator") && u.pins.len() <= 8) {
            let mut rest = u.pins.iter().filter(|p| !matches!(p.name.as_str(), "+" | "-" | "NC") && !is_supply(&p.name) && !p.name.to_lowercase().contains("null"));
            let out = u.pin(&["~", "", "OUT", "VO", "VOUT"]).or_else(|| rest.next().filter(|_| rest.next().is_none()));
            let supply = |names: &[&str]| self.w.units.iter().filter(|x| x.name == u.name).find_map(|x| x.pin(names));
            let (up, down) = (supply(UP), supply(DOWN));
            if let Some(out) = out {
                let model = if up.is_some() && down.is_some() { self.model(u) } else { None };
                let value = match model {
                    Some((name, "sub", ports)) => self.ordered(u, &name, &ports, &[plus, minus, up.unwrap_or(plus), down.unwrap_or(minus), out]),
                    _ => {
                        self.taken.insert(format!("{} ({}) is simulated as a 10 MHz rail-to-rail op amp.", u.name, u.value));
                        "opamp_rails".into()
                    }
                };
                return match (up, down) {
                    (Some(a), Some(b)) => Made::Part { symbol: "OpAmps\\opamp2", value, pins: vec![plus, minus, a, b, out], prefix: "" },
                    _ => Made::Part { symbol: "OpAmps\\opamp", value: "opamp".into(), pins: vec![minus, plus, out], prefix: "" },
                };
            }
        }
        if u.pins.iter().all(|p| is_supply(&p.name)) && self.w.units.iter().any(|x| x.name == u.name && x.pin(&["+"]).is_some()) {
            // The supply pins of an op amp that is drawn in pieces.
            return Made::Nothing;
        }
        match letters.as_str() {
            "J" | "P" | "CN" | "X" | "CON" => Made::Left("connector, nothing connected to it"),
            "SW" | "S" | "BTN" | "K" => Made::Left("switch or relay, assumed open"),
            _ => Made::Left(CHIP),
        }
    }
}

const UP: &[&str] = &["V+", "VCC+", "VCC", "VDD", "VS+", "+VS", "VS"];
const DOWN: &[&str] = &["V-", "VCC-", "VEE", "VSS", "VS-", "-VS", "GND"];

fn is_supply(name: &str) -> bool {
    UP.iter().chain(DOWN).any(|n| n.eq_ignore_ascii_case(name))
}

/// KiCad's 1.27 mm are two steps of the grid here, so that each part fits between its pins.
fn place(at: At) -> Point {
    let on = |v: i64| (v as f64 * 32. / 12700.).round() as i32;
    (on(at.0), on(at.1))
}

/// The circuit. `given` are the volts of supplies that the person told.
pub fn bring(w: &Wired, open: &dyn Fn(&str) -> Option<String>, given: &[(String, f64)]) -> Result<Brought, String> {
    let mut work = Work { w, open, commands: BTreeSet::new(), taken: BTreeSet::new() };
    let mut b = Brought::default();
    let mut made: Vec<(String, &'static str, String, &'static str, Vec<&Pin>, &Unit)> = vec![];
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut left: BTreeMap<String, (String, String)> = BTreeMap::new();
    // Pins of parts that stayed out and that can set a voltage: the part, the pin, and why it stayed out.
    let mut lost: Vec<(&Unit, &Pin, &'static str)> = vec![];
    for u in &w.units {
        match work.make(u) {
            Made::Part { symbol, value, pins, prefix } => {
                // Several units of one part, and parts without a number yet, need a name of their own.
                let many = symbol.starts_with("OpAmps") && w.units.iter().filter(|x| x.name == u.name && x.pin(&["+"]).is_some()).count() > 1;
                let base = if many { format!("{}{}", u.name, char::from(b'A' + (u.unit.clamp(1, 26) - 1) as u8)) } else { u.name.replace('?', "") };
                let name = (0..).map(|k| if k == 0 { base.clone() } else { format!("{base}_{k}") }).find(|n| !names.contains(&n.to_lowercase())).unwrap_or(base);
                names.insert(name.to_lowercase());
                made.push((name, symbol, value, prefix, pins, u));
            }
            Made::Nothing => {}
            Made::Left(why) => {
                left.insert(u.name.clone(), (u.value.clone(), why.into()));
                // What is not fitted drives nothing. Of a part that could not be read, every pin counts.
                let unread = matches!(why, "value not recognized" | "pins not recognized" | "source type not supported") && !is_capacitor(u);
                let drives = |p: &Pin| matches!(p.kind.as_str(), "output" | "bidirectional" | "tri_state" | "open_collector" | "open_emitter" | "power_out" | "unspecified");
                lost.extend(u.pins.iter().filter(|p| !u.dnp && (unread || drives(p))).map(|p| (u, p, why)));
            }
        }
    }
    w.lost.iter().for_each(|n| _ = left.insert(n.clone(), (String::new(), "its symbol is not in the file".into())));
    b.left = left.into_iter().map(|(n, (v, why))| (n, v, why)).collect();
    if w.bus_names {
        work.taken.insert("The schematic has a bus, which Voltage does not follow. What only a bus joins is not joined here, so its voltages can be wrong.".into());
    }
    let unused = lines(w).1;
    if !unused.is_empty() {
        work.taken.insert(format!("Commands on the sheet that were not taken along: {}.", unused.join(", ")));
    }
    b.parts = made.len();
    if made.is_empty() {
        return Err("it has no component that Voltage can simulate".into());
    }
    // Which nets are ground, and which have a supply.
    let driven: BTreeSet<usize> = made.iter().filter(|m| m.1 == "voltage").flat_map(|m| m.4.iter().map(|p| p.net)).collect();
    let mut grounds: BTreeSet<usize> = (0..w.nets.len()).filter(|n| ground(&w.nets[*n].name)).collect();
    if grounds.is_empty() {
        grounds = (0..w.nets.len()).filter(|n| matches!(w.nets[*n].name.trim_start_matches('/').to_uppercase().as_str(), "VSS" | "VEE" | "BAT-" | "V-")).collect();
    }
    let said: BTreeSet<&str> = grounds.iter().map(|n| w.nets[*n].name.as_str()).collect();
    if said.len() > 1 {
        work.taken.insert(format!("{} are treated as one ground.", said.into_iter().collect::<Vec<_>>().join(", ")));
    }
    let used: BTreeSet<usize> = made.iter().flat_map(|m| m.4.iter().map(|p| p.net)).collect();
    let mut sources: Vec<(usize, String, f64)> = vec![];
    for n in used.iter().filter(|n| !grounds.contains(n)) {
        let net = &w.nets[*n];
        let short = net.name.trim_start_matches('/');
        let told = given.iter().find(|g| g.0.eq_ignore_ascii_case(short) || g.0 == net.name).map(|g| g.1);
        // A plain label is a supply only when it looks like one, such as "+5V" and "3V3".
        let looks = net.power || net.global && volts(short).is_some() || short.starts_with('+') && volts(short).is_some();
        match told.or_else(|| looks.then(|| volts(short)).flatten()) {
            Some(v) if told.is_some() || !driven.contains(n) => sources.push((*n, short.into(), v)),
            None if net.power && !driven.contains(n) => b.unknown.push(short.into()),
            _ => {}
        }
    }
    b.missing = missing(w, &made, &grounds, &sources, &lost, &b.unknown);
    // Drawn as it stands; when two nets would touch by that, with names on the pins and no wires.
    b.places = places(w);
    (b.sheet, b.ours, b.named) = draw(w, &made, &grounds, &sources, &work.commands, true).or_else(|| draw(w, &made, &grounds, &sources, &work.commands, false)).ok_or("the simulation schematic could not be drawn without shorting two nets")?;
    let written = |n: &str| n.trim_start_matches('/').chars().map(|c| if c.is_ascii_alphanumeric() || "_+-.".contains(c) { c } else { '_' }).collect::<String>().to_lowercase();
    b.hidden = b.missing.iter().flat_map(|m| m.nets.keys()).flat_map(|n| if w.nets[*n].name.is_empty() || w.nets[*n].name.starts_with(NAMELESS) { made.iter().flat_map(|m| m.4.iter().filter(|p| p.net == *n).map(|p| format!("{}_{}", m.0, p.number).to_lowercase()).collect::<Vec<_>>()).collect() } else { vec![written(&w.nets[*n].name)] }).collect();
    for (at, text) in notes(&b, w) {
        b.sheet.items.push(Item::Text { at, text, command: false, look: "Left 2".into() });
    }
    b.supplies = sources.into_iter().map(|s| (s.1, s.2)).collect();
    b.taken = work.taken.into_iter().collect();
    Ok(b)
}

fn notes(b: &Brought, _: &Wired) -> Vec<(Point, String)> {
    let Some((l, t, ..)) = b.sheet.bounds() else { return vec![] };
    let list: Vec<String> = b.left.iter().take(40).map(|x| format!("{} {}", x.0, x.1)).collect();
    let left = (!list.is_empty()).then(|| format!("From KiCad. Not included: {}{}", list.join(", "), if b.left.len() > 40 { ", and more." } else { "." }));
    // The simulator has a number for these nets too, and whoever reads it on the drawing has to know that it means nothing.
    left.into_iter().chain(b.missing.iter().map(Missing::said)).enumerate().map(|(k, text)| ((l, t - 96 - 32 * k as i32), text)).collect()
}

/// A schematic file as a circuit, worked out at rest, with what is to be said about it: what the window shows.
pub fn file(path: &std::path::Path, given: &[(String, f64)]) -> Result<(Brought, Said), String> {
    let text = quarter_report::read_text(path, crate::csv::LARGEST_CAPTURE).map_err(|e| e.to_string())?;
    let dir = path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let open = crate::work::beside(&dir);
    let b = bring(&crate::wired::read(&text, &open)?, &open, given)?;
    let title = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let a = crate::work::work(&b.sheet, &title, Some(&dir), &std::sync::atomic::AtomicBool::new(false));
    let said = said(&b, &a);
    Ok((b, said))
}

type Row<'a> = (String, &'static str, String, &'static str, Vec<&'a Pin>, &'a Unit);

/// The drawing, or nothing when places that belong to two nets would touch.
fn draw(w: &Wired, made: &[Row], grounds: &BTreeSet<usize>, sources: &[(usize, String, f64)], commands: &BTreeSet<String>, wires: bool) -> Option<(Sheet, BTreeSet<String>, BTreeMap<usize, String>)> {
    let mut s = Sheet::default();
    // One sheet beside the other.
    let count = w.sheets.len();
    let mut room = vec![(i32::MAX, i32::MIN, i32::MAX); count];
    for (sheet, at) in made.iter().map(|m| (m.5.sheet, m.5.at)).chain(w.wires.iter().flat_map(|x| [(x.sheet, x.from), (x.sheet, x.to)])) {
        let p = place(at);
        room[sheet] = (room[sheet].0.min(p.0), room[sheet].1.max(p.0), room[sheet].2.min(p.1));
    }
    let (mut shift, mut x) = (vec![(0, 0); count], 400);
    for (k, r) in room.iter().enumerate().filter(|r| r.1.0 <= r.1.1) {
        let even = |v: i32| v.div_euclid(16) * 16;
        shift[k] = (x - even(r.0), 200 - even(r.2));
        x += even(r.1 - r.0) + 480;
    }
    let on = |sheet: usize, at: At| {
        let p = place(at);
        (p.0 + shift[sheet].0, p.1 + shift[sheet].1)
    };
    // Every place that has a net, to look at it afterwards.
    let mut spots: Vec<(Point, usize)> = vec![];
    let used: BTreeSet<usize> = made.iter().flat_map(|m| m.4.iter().map(|p| p.net)).collect();
    if wires {
        for x in w.wires.iter().filter(|x| used.contains(&x.net)) {
            let (a, b) = (on(x.sheet, x.from), on(x.sheet, x.to));
            if a != b {
                s.items.push(Item::Wire(a, b));
                spots.extend([(a, x.net), (b, x.net)]);
            }
        }
    }
    for (k, (name, kind, value, prefix, pins, u)) in made.iter().enumerate() {
        let sym = symbol(kind)?;
        let at: Vec<Point> = pins.iter().map(|p| on(u.sheet, p.at)).collect();
        let long = |p: Point, q: Point| (q.0 - p.0).abs() + (q.1 - p.1).abs();
        let mut part;
        let straight = wires && at.len() == 2 && (at[0].0 == at[1].0 || at[0].1 == at[1].1);
        let (p, q) = (sym.pins[0].at, sym.pins[1].at);
        if straight && long(at[0], at[1]) >= long(p, q) {
            // Turned so that its first pin looks to the first one of the schematic, in the middle between the two.
            let way = ((at[1].0 - at[0].0).signum(), (at[1].1 - at[0].1).signum());
            let turn = (0..4).map(|quarters| Turn { mirror: false, quarters }).find(|t| { let (a, b) = (t.point(p), t.point(q)); ((b.0 - a.0).signum(), (b.1 - a.1).signum()) == way })?;
            let rest = (long(at[0], at[1]) - long(p, q)) / 2 / 16 * 16;
            let first = (at[0].0 + way.0 * rest, at[0].1 + way.1 * rest);
            let t = turn.point(p);
            part = Placed::new(kind, (first.0 - t.0, first.1 - t.1), turn, name, value);
            let ends = part.pins();
            for (end, to) in ends.iter().zip(&at) {
                if end != to {
                    s.items.push(Item::Wire(*to, *end));
                }
            }
            spots.extend(at.iter().zip(pins).map(|(a, p)| (*a, p.net)));
        } else {
            // Its picture has other pins than ours: it stands in the middle, and names join it. By names alone they
            // stand in rows, where none meets another.
            let mid = if wires { on(u.sheet, u.at) } else { (400 + (k % 12) as i32 * 224, 200 + (k / 12) as i32 * 224) };
            let (l, t, r, b) = sym.bounds;
            let even = |v: i32| v.div_euclid(16) * 16;
            part = Placed::new(kind, (even(mid.0 - (l + r) / 2), even(mid.1 - (t + b) / 2)), Turn::default(), name, value);
            if wires {
                spots.extend(at.iter().zip(pins).map(|(a, p)| (*a, p.net)));
            }
        }
        if !prefix.is_empty() && *prefix != sym.prefix {
            part.set("Prefix", prefix);
        }
        spots.extend(part.pins().into_iter().zip(pins).map(|(a, p)| (a, p.net)));
        s.items.push(Item::Part(part));
    }
    // The supplies stand at the left, one under the other.
    let mut y = 200;
    for (net, name, v) in sources {
        let word: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
        let part = Placed::new("voltage", (80, y), Turn::default(), &s.free_name(&format!("V_{word}_")).trim_end_matches("_1").to_string(), &written(*v));
        let p = part.pins();
        s.items.push(Item::Part(part));
        spots.push((p[0], *net));
        s.items.push(Item::Flag(p[1], "0".into()));
        y += 192;
    }
    // An open end has no voltage of its own. A thousand megohms to ground give it one and take nothing.
    for net in open_ends(made, grounds, sources) {
        let part = Placed::new("res", (208, y), Turn::default(), &s.free_name("R_open"), "1G");
        let p = part.pins();
        s.items.push(Item::Part(part));
        spots.push((p[0], net));
        s.items.push(Item::Flag(p[1], "0".into()));
        y += 160;
    }
    // Names where the pieces of a net do not touch, and never two nets in one piece.
    let found = nets(&s);
    let mut piece: HashMap<String, usize> = HashMap::new();
    let mut places: BTreeMap<usize, BTreeMap<String, Point>> = BTreeMap::new();
    for (at, net) in &spots {
        let n = found.at(*at)?;
        let net = if grounds.contains(net) { usize::MAX } else { *net };
        if n.name == "0" && net != usize::MAX || *piece.entry(n.name.clone()).or_insert(net) != net {
            return None;
        }
        places.entry(net).or_default().entry(n.name.clone()).or_insert(*at);
    }
    let mut taken: BTreeSet<String> = ["0".into(), "gnd".into()].into();
    let mut ours = BTreeSet::new();
    let mut names_of = BTreeMap::new();
    for (net, pieces) in places {
        let name = if net == usize::MAX { "0".to_string() } else {
            let own = w.nets[net].name.trim_start_matches('/');
            if own.is_empty() && pieces.len() == 1 {
                continue;
            }
            let plain: String = own.chars().map(|c| if c.is_ascii_alphanumeric() || "_+-.".contains(c) { c } else { '_' }).collect();
            let first = made.iter().find_map(|m| m.4.iter().find(|p| p.net == net).map(|p| format!("{}_{}", m.0, p.number))).unwrap_or_default();
            let plain = if plain.is_empty() { first } else if plain.len() == 4 && plain.to_lowercase().starts_with('n') && plain[1..].chars().all(|c| c.is_ascii_digit()) { format!("_{plain}") } else { plain };
            (0..).map(|k| if k == 0 { plain.clone() } else { format!("{plain}_{k}") }).find(|n| !taken.contains(&n.to_lowercase()))?
        };
        taken.insert(name.to_lowercase());
        if net != usize::MAX {
            names_of.insert(net, name.clone());
        }
        if net != usize::MAX && w.nets[net].name.is_empty() {
            ours.insert(name.clone());
        }
        for at in pieces.values() {
            s.items.push(Item::Flag(*at, name.clone()));
        }
    }
    // Looked at once more, with the names on it.
    let found = nets(&s);
    let mut back: HashMap<&str, usize> = HashMap::new();
    let mut of: HashMap<usize, &str> = HashMap::new();
    for (at, net) in &spots {
        let net = if grounds.contains(net) { usize::MAX } else { *net };
        let n = found.at(*at)?.name.as_str();
        if *back.entry(n).or_insert(net) != net || *of.entry(net).or_insert(n) != n {
            return None;
        }
    }
    let (mut y, x) = (200, 400);
    for c in lines(w).0.into_iter().chain(commands.iter().cloned()) {
        y -= 40 + 24 * c.matches('\n').count() as i32;
        s.items.push(Item::Text { at: (x, y - 120), text: c, command: true, look: "Left 2".into() });
    }
    Some((s, ours, names_of))
}

/// Where the voltage of each net is written on the first sheet: the middle of its longest wire, or else one of its pins.
fn places(w: &Wired) -> BTreeMap<usize, At> {
    let mut longest: BTreeMap<usize, (i64, At)> = BTreeMap::new();
    for x in w.wires.iter().filter(|x| x.sheet == 0) {
        let long = (x.to.0 - x.from.0).abs() + (x.to.1 - x.from.1).abs();
        let middle = ((x.from.0 + x.to.0) / 2, (x.from.1 + x.to.1) / 2);
        let e = longest.entry(x.net).or_insert((long, middle));
        if long > e.0 {
            *e = (long, middle);
        }
    }
    let mut out: BTreeMap<usize, At> = longest.into_iter().map(|(n, x)| (n, x.1)).collect();
    for p in w.units.iter().filter(|u| u.sheet == 0).flat_map(|u| u.pins.iter()) {
        out.entry(p.net).or_insert(p.at);
    }
    out
}

/// Nets that nothing holds at a voltage when no current runs: behind capacitors, at gates, and where a part was left
/// out. One of each piece.
fn open_ends(made: &[Row], grounds: &BTreeSet<usize>, sources: &[(usize, String, f64)]) -> Vec<usize> {
    held(made, grounds, sources, false).1
}

/// How [`crate::rest`] calls nets that nobody named, so that their voltage finds the way back. Nobody else sees it.
pub(crate) const NAMELESS: &str = "quarter_net_";

/// All grounds as one net.
const GROUND: usize = usize::MAX;

fn is_capacitor(u: &Unit) -> bool {
    u.pins.len() == 2 && (u.name.starts_with('C') && u.name[1..].starts_with(|c: char| c.is_ascii_digit() || c == '?') || u.kind.rsplit(':').next().is_some_and(|k| k == "C" || k.starts_with("C_")))
}

/// A list for a sentence that does not grow without end.
fn some(all: &[String]) -> String {
    let more = all.len().saturating_sub(6);
    format!("{}{}", all[..all.len() - more].join(", "), if more > 0 { format!(" and {more} more") } else { String::new() })
}

/// Which nets have no voltage that can be told, and why: there is no ground; a part that is not simulated can set them, or
/// a supply whose voltage nobody knows; or no steady current reaches them from ground. Each net is told once.
fn missing(w: &Wired, made: &[Row], grounds: &BTreeSet<usize>, sources: &[(usize, String, f64)], lost: &[(&Unit, &Pin, &'static str)], unknown: &[String]) -> Vec<Missing> {
    let is = |n: usize| if grounds.contains(&n) { GROUND } else { n };
    let used: BTreeSet<usize> = made.iter().flat_map(|m| m.4.iter().map(|p| p.net)).filter(|n| is(*n) != GROUND).collect();
    let called = |n: usize| {
        let net = &w.nets[n];
        if net.name.is_empty() || net.name.starts_with(NAMELESS) {
            made.iter().find_map(|m| m.4.iter().find(|p| p.net == n).map(|p| format!("{} pin {}", m.5.name, p.number))).unwrap_or_default()
        } else {
            format!("net {}", net.name.trim_start_matches('/'))
        }
    };
    let named = |nets: &BTreeSet<usize>| nets.iter().map(|n| (*n, called(*n))).collect::<BTreeMap<_, _>>();
    if grounds.is_empty() && sources.is_empty() {
        return vec![Missing { why: "Not calculated: no ground. Place a GND symbol where 0 V is.".into(), nets: named(&used) }];
    }
    // What has a voltage of its own, whatever else is on it: ground, the supplies, and what a source ties to them.
    let mut fixed: BTreeSet<usize> = sources.iter().map(|s| s.0).chain([GROUND]).collect();
    while let Some(n) = made.iter().filter(|m| m.1 == "voltage").map(|m| (is(m.4[0].net), is(m.4[1].net))).find_map(|(a, b)| match (fixed.contains(&a), fixed.contains(&b)) { (true, false) => Some(b), (false, true) => Some(a), _ => None }) {
        fixed.insert(n);
    }
    // Where a change of one net changes another.
    let mut moves: HashMap<usize, Vec<usize>> = HashMap::new();
    for (_, kind, _, _, pins, _) in made {
        let n: Vec<usize> = pins.iter().map(|p| is(p.net)).collect();
        let mut go = |a: usize, b: usize| moves.entry(a).or_default().push(b);
        match *kind {
            "cap" | "current" => {}
            // A gate steers the two others, and nothing comes back from them.
            "nmos" | "pmos" => [(0, 2), (2, 0), (1, 0), (1, 2)].iter().for_each(|(a, b)| go(n[*a], n[*b])),
            k if k.starts_with("OpAmps") => (0..n.len() - 1).for_each(|i| go(n[i], n[n.len() - 1])),
            _ => (0..n.len()).for_each(|a| (0..n.len()).filter(|b| *b != a).for_each(|b| go(n[a], n[b]))),
        }
    }
    let spread = |from: &[usize]| {
        let (mut seen, mut next) = (BTreeSet::new(), from.to_vec());
        while let Some(n) = next.pop() {
            if !fixed.contains(&n) && seen.insert(n) {
                next.extend(moves.get(&n).into_iter().flatten().copied());
            }
        }
        seen
    };
    let mut out: Vec<Missing> = vec![];
    let mut told: BTreeSet<usize> = BTreeSet::new();
    let mut tell = |why: &dyn Fn(&BTreeMap<usize, String>) -> String, nets: BTreeSet<usize>| {
        let nets = named(&nets.into_iter().filter(|n| used.contains(n) && told.insert(*n)).collect());
        if !nets.is_empty() {
            out.push(Missing { why: why(&nets), nets });
        }
    };
    let mut parts: BTreeMap<&str, Vec<&(&Unit, &Pin, &'static str)>> = BTreeMap::new();
    lost.iter().filter(|l| !fixed.contains(&is(l.1.net))).for_each(|l| parts.entry(&l.0.name).or_default().push(l));
    for (name, pins) in parts {
        // Only pins that set something here are worth a word: most pins of a processor lead to nothing that is simulated.
        let pins: Vec<_> = pins.into_iter().filter(|l| spread(&[is(l.1.net)]).iter().any(|n| used.contains(n))).collect();
        let list: Vec<String> = pins.iter().map(|(_, p, _)| if matches!(p.name.as_str(), "" | "~") || p.name == p.number { p.number.clone() } else { format!("{} ({})", p.number, p.name) }).collect();
        let Some((_, _, why)) = pins.first() else { continue };
        let because = if matches!(*why, "value not recognized" | "pins not recognized" | "source type not supported") { format!("{name} is not simulated: {why}") } else { format!("{name} is not simulated") };
        let from: Vec<usize> = pins.iter().map(|l| is(l.1.net)).collect();
        tell(&|_| format!("Not calculated: depends on {name} pin{} {}, and {because}.", if list.len() > 1 { "s" } else { "" }, some(&list)), spread(&from));
    }
    for name in unknown {
        let from: Vec<usize> = used.iter().copied().filter(|n| w.nets[*n].name.trim_start_matches('/') == name).collect();
        tell(&|_| format!("Not calculated: depends on {name}, whose voltage is not known."), spread(&from));
    }
    // Behind a diode that is shut there is only leakage, and which one is shut is not known before.
    let (reached, firm) = (held(made, grounds, sources, true).0, held(made, grounds, sources, false).0);
    tell(&|nets| format!("Not calculated: only diodes lead to {}.", some(&nets.values().cloned().collect::<Vec<_>>())), reached.difference(&firm).copied().filter(|n| used.contains(n)).collect());
    tell(&|nets| format!("Not calculated: no DC path to ground for {}.", some(&nets.values().cloned().collect::<Vec<_>>())), used.iter().copied().filter(|n| !reached.contains(n)).collect());
    out
}

/// The nets that a steady current can reach from ground, and one net of each piece that it cannot. Through a capacitor, a
/// gate or a current source there is no way. `diodes`: whether one leads through a diode, which
/// depends on which way it is shut.
fn held(made: &[Row], grounds: &BTreeSet<usize>, sources: &[(usize, String, f64)], diodes: bool) -> (BTreeSet<usize>, Vec<usize>) {
    let is = |n: usize| if grounds.contains(&n) { GROUND } else { n };
    let mut joined: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut join = |a: usize, b: usize| {
        joined.entry(a).or_default().push(b);
        joined.entry(b).or_default().push(a);
    };
    let mut all: BTreeSet<usize> = BTreeSet::new();
    for (_, kind, _, _, pins, _) in made {
        let n: Vec<usize> = pins.iter().map(|p| is(p.net)).collect();
        all.extend(&n);
        match *kind {
            // A diode that is shut holds nothing: the far end of a lamp whose chip was left out hangs in the air.
            "cap" | "current" => {}
            "diode" | "LED" | "zener" | "schottky" if !diodes => {}
            "nmos" | "pmos" => join(n[0], n[2]),
            "OpAmps\\opamp2" => {
                join(n[0], n[1]);
                join(n[4], GROUND);
            }
            "OpAmps\\opamp" => {
                join(n[0], n[1]);
                join(n[2], GROUND);
            }
            _ => n.windows(2).for_each(|p| join(p[0], p[1])),
        }
    }
    sources.iter().for_each(|s| join(s.0, GROUND));
    let mut held: BTreeSet<usize> = BTreeSet::new();
    let go = |from: usize, held: &mut BTreeSet<usize>| {
        let mut next = vec![from];
        while let Some(n) = next.pop() {
            if held.insert(n) {
                next.extend(joined.get(&n).into_iter().flatten().copied());
            }
        }
    };
    go(GROUND, &mut held);
    let reached = held.clone();
    let mut open = vec![];
    for n in all {
        if !held.contains(&n) {
            open.push(n);
            go(n, &mut held);
        }
    }
    (reached, open)
}

/// The commands that stand on the sheets as text, for the simulator: those that begin with a point. What belongs to a
/// script of another simulator stays out. Then the words of those that stay out, to be said.
fn lines(w: &Wired) -> (Vec<String>, Vec<String>) {
    const KNOWN: &[&str] = &[".tran", ".ac", ".dc", ".op", ".param", ".params", ".model", ".subckt", ".ends", ".include", ".inc", ".lib", ".ic", ".nodeset", ".options", ".option", ".temp", ".func", ".meas", ".measure"];
    let (mut out, mut unused) = (vec![], BTreeSet::new());
    for (_, _, text) in &w.texts {
        let (mut keep, mut skip, mut inside) = (vec![], false, false);
        for l in text.lines().map(str::trim_end) {
            let word = l.split_whitespace().next().unwrap_or_default().to_lowercase();
            match word.as_str() {
                ".control" => {
                    skip = true;
                    unused.insert(word.clone());
                }
                ".endc" => skip = false,
                _ if skip => {}
                ".subckt" => { inside = true; keep.push(l.to_string()); }
                ".ends" => { inside = false; keep.push(l.to_string()); }
                _ if inside || KNOWN.contains(&word.as_str()) || word.starts_with('+') && !keep.is_empty() => keep.push(l.to_string()),
                w if w.len() > 2 && w.starts_with('.') && w[1..].chars().all(|c| c.is_ascii_alphabetic()) && w != ".end" => _ = unused.insert(w.to_string()),
                _ => {}
            }
        }
        if !keep.is_empty() {
            out.push(keep.join("\n"));
        }
    }
    (out, unused.into_iter().collect())
}
