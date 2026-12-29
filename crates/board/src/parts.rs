//! Our own small set of symbols, drawn here, in KiCad's format. A drawing holds the symbols that it uses, as KiCad's
//! files do, so it opens on a computer that has never seen this program.

use std::fmt::Write;

use crate::node::{MM, mm, quoted};

type P = (f32, f32);

enum Shape {
    Line(&'static [P]),
    /// Filled with the colour of its lines.
    Solid(&'static [P]),
    Box(P, P),
    Round(P, f32),
    Arc(P, P, P),
}
use Shape::{Arc, Box, Line, Round, Solid};

/// Number, name, the end that a wire meets, which way it goes from there in degrees, its length, and its kind.
type Pin = (&'static str, &'static str, P, i32, f32, &'static str);

pub struct Part {
    /// Its name in the file, behind "Quarter:".
    pub name: &'static str,
    pub title: &'static str,
    /// What its numbers begin with: R1.
    pub letter: &'static str,
    /// What it is worth until somebody says something else.
    pub value: &'static str,
    /// Other words that it is found by.
    pub words: &'static str,
    shapes: &'static [Shape],
    pins: &'static [Pin],
    /// The names of its pins are written, and their numbers.
    shows: (bool, bool),
}

const TWO: &[Pin] = &[("1", "", (0., 3.81), 270, 1.27, "passive"), ("2", "", (0., -3.81), 90, 1.27, "passive")];
const PLATES: &[Pin] = &[("1", "", (0., 3.81), 270, 3.175, "passive"), ("2", "", (0., -3.81), 90, 3.175, "passive")];
const DIODE: &[Pin] = &[("1", "K", (-3.81, 0.), 0, 2.54, "passive"), ("2", "A", (3.81, 0.), 180, 2.54, "passive")];
// The numbers are those of the small body with three legs, SOT-23, as KiCad's library has them for MMBT3904, MMBT3906,
// 2N7002 and BSS84. With long legs the order is another one, and the title says which one this is.
const BIPOLAR: &[Pin] = &[("1", "B", (-5.08, 0.), 0, 4.445, "passive"), ("2", "E", (2.54, -5.08), 90, 2.54, "passive"), ("3", "C", (2.54, 5.08), 270, 2.54, "passive")];
const NFET: &[Pin] = &[("1", "G", (-5.08, -1.27), 0, 4.318, "input"), ("2", "S", (2.54, -5.08), 90, 3.175, "passive"), ("3", "D", (2.54, 5.08), 270, 3.175, "passive")];
const PFET: &[Pin] = &[("1", "G", (-5.08, 1.27), 0, 4.318, "input"), ("2", "S", (2.54, 5.08), 270, 3.175, "passive"), ("3", "D", (2.54, -5.08), 90, 3.175, "passive")];

/// The channel of a field effect transistor with its three contacts and the way to drain and source.
macro_rules! channel {
    ($($more:expr),*) => { &[
        Line(&[(-0.762, -1.905), (-0.762, 1.905)]), Line(&[(0., 2.413), (0., 1.397)]), Line(&[(0., 0.508), (0., -0.508)]), Line(&[(0., -1.397), (0., -2.413)]),
        Line(&[(0., 1.905), (2.54, 1.905)]), Line(&[(0., -1.905), (2.54, -1.905)]), $($more),*
    ] };
}

/// A row of pins for wires that leave the board. The first is at the top.
macro_rules! row {
    ($name:literal, $title:literal, $top:literal, $low:literal, [$($n:literal $y:literal),*]) => {
        Part { name: $name, title: $title, letter: "J", value: $name, words: "connector header plug terminal pins", shows: (false, true),
            shapes: &[Box((-1.27, $top), (1.27, $low)), $(Solid(&[(-1.27, $y + 0.2), (-0.508, $y + 0.2), (-0.508, $y - 0.2), (-1.27, $y - 0.2)])),*],
            pins: &[$(($n, concat!("Pin_", $n), (-5.08, $y), 0, 3.81, "passive")),*] }
    };
}

pub const PARTS: &[Part] = &[
    Part { name: "R", title: "Resistor", letter: "R", value: "10k", words: "resistance ohm", shows: (false, false), shapes: &[Box((-1.016, 2.54), (1.016, -2.54))], pins: TWO },
    Part { name: "C", title: "Capacitor", letter: "C", value: "100nF", words: "condenser farad ceramic", shows: (false, false), shapes: &[Line(&[(-2.032, 0.635), (2.032, 0.635)]), Line(&[(-2.032, -0.635), (2.032, -0.635)])], pins: PLATES },
    Part { name: "C_Polarized", title: "Capacitor, polarized", letter: "C", value: "10uF", words: "electrolytic tantalum polarised polarized farad", shows: (false, false), shapes: &[Box((-2.032, 1.016), (2.032, 0.508)), Solid(&[(-2.032, -0.508), (2.032, -0.508), (2.032, -1.016), (-2.032, -1.016)]), Line(&[(-1.905, 2.286), (-0.889, 2.286)]), Line(&[(-1.397, 2.794), (-1.397, 1.778)])], pins: &[("1", "", (0., 3.81), 270, 2.794, "passive"), ("2", "", (0., -3.81), 90, 2.794, "passive")] },
    Part { name: "L", title: "Inductor", letter: "L", value: "10uH", words: "coil choke henry", shows: (false, false), shapes: &[Arc((0., 2.54), (0.635, 1.905), (0., 1.27)), Arc((0., 1.27), (0.635, 0.635), (0., 0.)), Arc((0., 0.), (0.635, -0.635), (0., -1.27)), Arc((0., -1.27), (0.635, -1.905), (0., -2.54))], pins: TWO },
    Part { name: "LED", title: "LED", letter: "D", value: "LED", words: "light diode lamp", shows: (false, false), shapes: &[Line(&[(-1.27, 1.27), (-1.27, -1.27)]), Line(&[(1.27, 1.27), (1.27, -1.27), (-1.27, 0.), (1.27, 1.27)]), Line(&[(1.27, 0.), (-1.27, 0.)]), Line(&[(-0.254, 1.524), (-1.524, 2.794), (-0.889, 2.794)]), Line(&[(-1.524, 2.794), (-1.524, 2.159)]), Line(&[(1.016, 1.524), (-0.254, 2.794), (0.381, 2.794)]), Line(&[(-0.254, 2.794), (-0.254, 2.159)])], pins: DIODE },
    Part { name: "D", title: "Diode", letter: "D", value: "1N4148", words: "rectifier", shows: (false, false), shapes: &[Line(&[(-1.27, 1.27), (-1.27, -1.27)]), Line(&[(1.27, 1.27), (1.27, -1.27), (-1.27, 0.), (1.27, 1.27)]), Line(&[(1.27, 0.), (-1.27, 0.)])], pins: DIODE },
    Part { name: "Q_NPN", title: "NPN transistor, SOT-23 pinout", letter: "Q", value: "MMBT3904", words: "bipolar bjt", shows: (false, true), shapes: &[Line(&[(-0.635, 1.905), (-0.635, -1.905)]), Line(&[(-0.635, 0.635), (2.54, 2.54)]), Line(&[(-0.635, -0.635), (2.54, -2.54)]), Solid(&[(2.286, -2.388), (1.556, -1.359), (1.034, -2.23)]), Round((1.27, 0.), 2.8194)], pins: BIPOLAR },
    Part { name: "Q_PNP", title: "PNP transistor, SOT-23 pinout", letter: "Q", value: "MMBT3906", words: "bipolar bjt", shows: (false, true), shapes: &[Line(&[(-0.635, 1.905), (-0.635, -1.905)]), Line(&[(-0.635, 0.635), (2.54, 2.54)]), Line(&[(-0.635, -0.635), (2.54, -2.54)]), Solid(&[(0.1, -1.076), (0.83, -2.105), (1.352, -1.234)]), Round((1.27, 0.), 2.8194)], pins: BIPOLAR },
    Part { name: "Q_NMOS", title: "N-channel MOSFET, SOT-23 pinout", letter: "Q", value: "2N7002", words: "fet field effect transistor", shows: (false, true), shapes: channel!(Line(&[(0., 0.), (2.54, 0.), (2.54, -1.905)]), Solid(&[(0.127, 0.), (1.143, 0.508), (1.143, -0.508)])), pins: NFET },
    Part { name: "Q_PMOS", title: "P-channel MOSFET, SOT-23 pinout", letter: "Q", value: "BSS84", words: "fet field effect transistor", shows: (false, true), shapes: channel!(Line(&[(0., 0.), (2.54, 0.), (2.54, 1.905)]), Solid(&[(2.286, 0.), (1.27, 0.508), (1.27, -0.508)])), pins: PFET },
    Part { name: "Regulator", title: "Linear regulator, 1117 pinout. Output capacitor as in the data sheet (AMS1117: 22 µF tantalum)", letter: "U", value: "AMS1117-3.3", words: "ldo three pins supply power voltage", shows: (true, true), shapes: &[Box((-5.08, 2.54), (5.08, -5.08))], pins: &[("1", "GND", (0., -7.62), 90, 2.54, "power_in"), ("2", "VOUT", (7.62, 0.), 180, 2.54, "power_out"), ("3", "VIN", (-7.62, 0.), 0, 2.54, "power_in")] },
    Part { name: "OpAmp", title: "Op amp, MCP6001 pinout", letter: "U", value: "MCP6001", words: "operational amplifier", shows: (true, true), shapes: &[Line(&[(-5.08, 5.08), (5.08, 0.), (-5.08, -5.08), (-5.08, 5.08)])], pins: &[("1", "", (7.62, 0.), 180, 2.54, "output"), ("2", "V-", (-2.54, -7.62), 90, 3.81, "power_in"), ("3", "+", (-7.62, 2.54), 0, 2.54, "input"), ("4", "-", (-7.62, -2.54), 0, 2.54, "input"), ("5", "V+", (-2.54, 7.62), 270, 3.81, "power_in")] },
    row!("Conn_1", "Connector, 1 pin", 1.27, -1.27, ["1" 0.]),
    row!("Conn_2", "Connector, 2 pins", 1.27, -3.81, ["1" 0., "2" -2.54]),
    row!("Conn_3", "Connector, 3 pins", 3.81, -3.81, ["1" 2.54, "2" 0., "3" -2.54]),
    row!("Conn_4", "Connector, 4 pins", 3.81, -6.35, ["1" 2.54, "2" 0., "3" -2.54, "4" -5.08]),
    row!("Conn_5", "Connector, 5 pins", 6.35, -6.35, ["1" 5.08, "2" 2.54, "3" 0., "4" -2.54, "5" -5.08]),
    row!("Conn_6", "Connector, 6 pins", 6.35, -8.89, ["1" 5.08, "2" 2.54, "3" 0., "4" -2.54, "5" -5.08, "6" -7.62]),
    row!("Conn_7", "Connector, 7 pins", 8.89, -8.89, ["1" 7.62, "2" 5.08, "3" 2.54, "4" 0., "5" -2.54, "6" -5.08, "7" -7.62]),
    row!("Conn_8", "Connector, 8 pins", 8.89, -11.43, ["1" 7.62, "2" 5.08, "3" 2.54, "4" 0., "5" -2.54, "6" -5.08, "7" -7.62, "8" -10.16]),
    Part { name: "TestPoint", title: "Test point", letter: "TP", value: "TestPoint", words: "probe pad measure", shows: (false, false), shapes: &[Round((0., 3.302), 0.762)], pins: &[("1", "", (0., 0.), 90, 2.54, "passive")] },
];

/// The power signs that the list offers. Any other name can be typed.
pub const SIGNS: &[&str] = &["GND", "+3V3", "+5V", "+12V", "VCC", "VDD", "VBUS", "+BATT", "-12V", "GNDA"];

/// Says where power comes in: a connector or a battery gives none by its symbol.
pub const FLAG: &str = "PWR_FLAG";

/// What the files of each version of KiCad want written in another way. The first versions of KiCad 7 and 8.
pub const SEVEN: u32 = 20230121;
pub const EIGHT: u32 = 20231120;

/// A symbol as it goes into a file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Symbol {
    /// "Quarter:R".
    pub name: String,
    /// The whole of it, in one line.
    pub text: String,
}

pub fn find(name: &str) -> Option<&'static Part> {
    PARTS.iter().find(|p| p.name.eq_ignore_ascii_case(name))
}

/// Those that fit what was typed, the best first.
pub fn search(typed: &str) -> Vec<&'static Part> {
    let words: Vec<String> = typed.to_lowercase().split_whitespace().map(String::from).collect();
    let mut out: Vec<(usize, &Part)> = PARTS.iter().filter_map(|p| {
        let (title, name) = (p.title.to_lowercase(), p.name.to_lowercase());
        let all = format!("{title} {name} {} {}", p.words, p.letter.to_lowercase());
        words.iter().all(|w| all.contains(w)).then(|| (usize::from(!words.iter().all(|w| title.starts_with(w) || name.starts_with(w))), p))
    }).collect();
    out.sort_by_key(|p| p.0);
    out.into_iter().map(|p| p.1).collect()
}

/// The symbol that a name stands for: one of ours, "R" or "Quarter:R", or one of the installed KiCad, "Device:R".
pub fn symbol_named(name: &str, version: u32) -> Result<Symbol, String> {
    if name.contains(':') && !name.starts_with("Quarter:") {
        let f = crate::library::folder().ok_or(format!("{name} is a KiCad library symbol, and KiCad was not found on this computer"))?;
        return crate::library::fetch(&f, name, version);
    }
    find(name.strip_prefix("Quarter:").unwrap_or(name)).map(|p| p.symbol(version)).ok_or_else(|| format!("symbol {name} not found. Symbols: {}", PARTS.iter().map(|p| p.name).collect::<Vec<_>>().join(", ")) + ", and those of an installed KiCad, such as Device:R")
}

fn n(v: f32) -> String {
    mm((f64::from(v) * MM).round() as i64)
}

fn points(p: &[P]) -> String {
    p.iter().map(|q| format!("(xy {} {})", n(q.0), n(q.1))).collect::<Vec<_>>().join(" ")
}

/// How a text is written. Without a side it stands in the middle of its place.
pub fn effects(hide: bool, side: &str, version: u32) -> String {
    let side = if side.is_empty() { String::new() } else { format!(" (justify {side})") };
    let hide = match (hide, version >= EIGHT) { (false, _) => "", (_, true) => " (hide yes)", _ => " hide" };
    format!("(effects (font (size 1.27 1.27)){side}{hide})")
}

pub fn property(k: usize, name: &str, value: &str, at: &str, effects: &str, version: u32) -> String {
    // Version 6 counts them.
    let id = if version < SEVEN { format!(" (id {k})") } else { String::new() };
    format!("(property {} {}{id} (at {at}) {effects})", quoted(name), quoted(value))
}

fn symbol(name: &str, letter: &str, value: &str, about: &str, places: [P; 2], head: &str, hides: bool, shapes: &[Shape], pins: &[Pin], version: u32) -> Symbol {
    let sim = if version >= EIGHT { "(exclude_from_sim no) " } else { "" };
    let mut t = format!("(symbol {} {head}{sim}(in_bom yes) (on_board yes)", quoted(&format!("Quarter:{name}")));
    let left = if places[0].0 > 0. { "left" } else { "" };
    let at = |p: P| format!("{} {} 0", n(p.0), n(p.1));
    let said = [("Reference", letter, at(places[0]), effects(hides, left, version)), ("Value", value, at(places[1]), effects(false, left, version)), ("Footprint", "", at((0., 0.)), effects(true, "", version)), ("Datasheet", "", at((0., 0.)), effects(true, "", version)), ("Description", about, at((0., 0.)), effects(true, "", version))];
    for (k, (name, value, at, e)) in said.iter().enumerate().take(if version >= EIGHT { 5 } else { 4 }) {
        _ = write!(t, " {}", property(k, name, value, at, e, version));
    }
    _ = write!(t, " (symbol {}", quoted(&format!("{name}_0_1")));
    for s in shapes {
        let look = |wide: f32, fill: &str| format!("(stroke (width {}) (type default)) (fill (type {fill}))", n(wide));
        _ = match s {
            Line(p) => write!(t, " (polyline (pts {}) {})", points(p), look(0.2032, "none")),
            Solid(p) => write!(t, " (polyline (pts {} {}) {})", points(p), points(&p[..1]), look(0., "outline")),
            Box(a, b) => write!(t, " (rectangle (start {} {}) (end {} {}) {})", n(a.0), n(a.1), n(b.0), n(b.1), look(0.254, "background")),
            Round(m, r) => write!(t, " (circle (center {} {}) (radius {}) {})", n(m.0), n(m.1), n(*r), look(0.2032, "none")),
            Arc(a, m, b) => write!(t, " (arc (start {} {}) (mid {} {}) (end {} {}) {})", n(a.0), n(a.1), n(m.0), n(m.1), n(b.0), n(b.1), look(0.2032, "none")),
        };
    }
    _ = write!(t, ") (symbol {}", quoted(&format!("{name}_1_1")));
    for (number, name, at, way, long, kind) in pins {
        let name = if name.is_empty() { "~" } else { name };
        let e = effects(false, "", version);
        _ = write!(t, " (pin {kind} line (at {} {} {way}) (length {}) (name {} {e}) (number {} {e}))", n(at.0), n(at.1), n(*long), quoted(name), quoted(number));
    }
    Symbol { name: format!("Quarter:{name}"), text: t + "))" }
}

impl Part {
    pub fn symbol(&self, version: u32) -> Symbol {
        let mut head = String::new();
        if !self.shows.1 {
            head += "(pin_numbers hide) ";
        }
        head += if self.shows.0 { "(pin_names (offset 0.508)) " } else { "(pin_names (offset 1.016) hide) " };
        let right = self.pins.iter().map(|p| p.2.0).fold(1.27f32, f32::max) + 1.27;
        symbol(self.name, self.letter, self.value, self.title, [(right, 1.27), (right, -1.27)], &head, false, self.shapes, self.pins, version)
    }
}

/// A power sign of any name. What stands for ground hangs down, everything else stands up.
pub fn sign(name: &str, version: u32) -> Result<Symbol, String> {
    if name.is_empty() || name.chars().count() > 40 || !name.chars().all(|c| c.is_ascii_alphanumeric() || "+-_.".contains(c)) {
        return Err(format!("{name:?} is not a valid power symbol name. Use letters, digits and + - _ ."));
    }
    let head = if version >= 20241004 { "(power global) " } else { "(power) " };
    let head = format!("{head}(pin_numbers hide) (pin_names (offset 0) hide) ");
    let flag = name == FLAG;
    let low = ground(name);
    let (letter, about) = if flag { ("#FLG", "Marks a net as powered, for ERC".to_string()) } else { ("#PWR", format!("Power symbol. All {name} symbols are on one net")) };
    let shapes: &[Shape] = if flag {
        &[Line(&[(0., 0.), (0., 1.27), (-1.016, 1.905), (0., 2.54), (1.016, 1.905), (0., 1.27)])]
    } else if low {
        &[Line(&[(0., 0.), (0., -1.27)]), Line(&[(-1.27, -1.27), (1.27, -1.27)]), Line(&[(-0.762, -1.778), (0.762, -1.778)]), Line(&[(-0.254, -2.286), (0.254, -2.286)])]
    } else {
        &[Line(&[(0., 0.), (0., 1.905)]), Line(&[(-1.016, 1.905), (1.016, 1.905)])]
    };
    let pins: &[Pin] = if flag { &[("1", "", (0., 0.), 90, 0., "power_out")] } else if low { &[("1", "", (0., 0.), 270, 0., "power_in")] } else { &[("1", "", (0., 0.), 90, 0., "power_in")] };
    let y = if low { -3.81 } else { 3.556 };
    Ok(symbol(name, letter, name, &about, [(0., if low { -6.35 } else { 6.35 }), (0., y)], &head, true, shapes, pins, version))
}

/// Whether a name stands for ground, as it is drawn.
pub fn ground(name: &str) -> bool {
    let n = name.to_uppercase();
    n.starts_with("GND") || n.ends_with("GND") || matches!(n.as_str(), "VSS" | "EARTH" | "0V")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::parse;

    #[test]
    fn every_symbol_is_whole_and_its_pins_are_on_the_grid() {
        for version in [20211123, SEVEN, EIGHT, 20260306] {
            for s in PARTS.iter().map(|p| p.symbol(version)).chain(SIGNS.iter().chain([&FLAG]).map(|s| sign(s, version).unwrap())) {
                let n = parse(&s.text).unwrap();
                assert_eq!(n.at(1), s.name);
                let pins: Vec<_> = n.all("symbol").flat_map(|u| u.all("pin")).collect();
                assert!(!pins.is_empty(), "{}", s.name);
                for (k, p) in pins.iter().enumerate() {
                    let a = p.spot();
                    assert!(a.0 % 12_700 == 0 && a.1 % 12_700 == 0, "{} {a:?}", s.name);
                    assert!(!pins[..k].iter().any(|q| q.spot() == a || q.one("number").unwrap().at(1) == p.one("number").unwrap().at(1)), "{}", s.name);
                }
            }
        }
    }

    #[test]
    fn parts_are_found_by_what_people_type() {
        let first = |t: &str| search(t).first().map(|p| p.name);
        assert_eq!((first("res"), first("led"), first("ldo"), first("cap"), first("conn 4"), first("npn")), (Some("R"), Some("LED"), Some("Regulator"), Some("C"), Some("Conn_4"), Some("Q_NPN")));
        assert!(search("flux capacitor").is_empty() && search("").len() == PARTS.len());
        assert!(sign("my net", EIGHT).is_err() && sign("a\"b", EIGHT).is_err() && sign("", EIGHT).is_err());
    }
}
