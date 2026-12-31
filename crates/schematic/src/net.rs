//! From a drawing to a netlist: which pins are on one wire, and the line of each part.

use std::collections::HashMap;

use crate::parts::{LIBRARY, symbol};
use crate::{Item, Point, Sheet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Net {
    pub name: String,
    /// A place on it, to show its voltage at or to point at it.
    pub at: Point,
    /// The name is written on the sheet, not given here.
    pub named: bool,
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Nets {
    pub all: Vec<Net>,
    of: HashMap<Point, usize>,
    /// Two names on one wire: the wire has the first.
    pub twice: Vec<(Point, String, String)>,
}

impl Nets {
    pub fn at(&self, p: Point) -> Option<&Net> {
        self.of.get(&p).map(|i| &self.all[*i])
    }

    pub fn named(&self, name: &str) -> Option<&Net> {
        self.all.iter().find(|n| n.name.eq_ignore_ascii_case(name))
    }
}

/// Does a straight wire pass over this point?
pub fn on_wire((x, y): Point, a: Point, b: Point) -> bool {
    let (abx, aby) = (i64::from(b.0 - a.0), i64::from(b.1 - a.1));
    let (apx, apy) = (i64::from(x - a.0), i64::from(y - a.1));
    abx * apy == aby * apx && x >= a.0.min(b.0) && x <= a.0.max(b.0) && y >= a.1.min(b.1) && y <= a.1.max(b.1)
}

fn top(g: &mut [usize], mut i: usize) -> usize {
    while g[i] != i {
        g[i] = g[g[i]];
        i = g[i];
    }
    i
}

/// Which places are joined. Wires join at their ends and where an end or a pin stands on another wire. Two wires
/// that only cross are not joined.
pub fn nets(s: &Sheet) -> Nets {
    let mut points: Vec<Point> = vec![];
    let mut place: HashMap<Point, usize> = HashMap::new();
    let mut put = |p: Point| {
        *place.entry(p).or_insert_with(|| {
            points.push(p);
            points.len() - 1
        })
    };
    for i in &s.items {
        match i {
            Item::Part(p) => p.pins().into_iter().for_each(|p| _ = put(p)),
            Item::Wire(a, b) => {
                put(*a);
                put(*b);
            }
            Item::Flag(p, _) => _ = put(*p),
            _ => {}
        }
    }
    let mut g: Vec<usize> = (0..points.len()).collect();
    for (_, a, b) in s.wires() {
        let first = place[&a];
        for (i, p) in points.iter().enumerate() {
            if on_wire(*p, a, b) {
                let (x, y) = (top(&mut g, first), top(&mut g, i));
                g[y] = x;
            }
        }
    }
    // Wires with one name are one net, wherever they are.
    let mut name_of: HashMap<usize, String> = HashMap::new();
    let mut by_name: HashMap<String, usize> = HashMap::new();
    let mut twice = vec![];
    for i in &s.items {
        let Item::Flag(p, name) = i else { continue };
        let name = if name.is_empty() || name.eq_ignore_ascii_case("gnd") { "0" } else { name };
        let me = top(&mut g, place[p]);
        match by_name.get(&name.to_lowercase()).map(|n| top(&mut g, *n)) {
            Some(other) if other != me => {
                let old = name_of.remove(&me);
                g[me] = other;
                if let Some(old) = old {
                    twice.push((*p, name_of.get(&other).cloned().unwrap_or_default(), old));
                }
            }
            Some(_) => {}
            None => {
                by_name.insert(name.to_lowercase(), me);
                match name_of.get(&me) {
                    // Ground wins over any other name.
                    Some(old) if name == "0" => {
                        twice.push((*p, "0".into(), old.clone()));
                        name_of.insert(me, "0".into());
                    }
                    Some(old) => twice.push((*p, old.clone(), name.into())),
                    None => _ = name_of.insert(me, name.into()),
                }
            }
        }
    }
    let mut all: Vec<Net> = vec![];
    let mut of = HashMap::new();
    let mut number: HashMap<usize, usize> = HashMap::new();
    let mut unnamed = 0;
    for (i, p) in points.iter().enumerate() {
        let t = top(&mut g, i);
        let n = *number.entry(t).or_insert_with(|| {
            let named = name_of.get(&t).cloned();
            all.push(Net {
                named: named.is_some(),
                name: named.unwrap_or_else(|| loop {
                    unnamed += 1;
                    let free = format!("n{unnamed:03}");
                    // A label N001 on the sheet is another wire, and one name is one node in the simulator.
                    if !by_name.contains_key(&free) {
                        break free;
                    }
                }),
                at: *p,
                points: vec![],
            });
            all.len() - 1
        });
        all[n].points.push(*p);
        of.insert(*p, n);
    }
    Nets { all, of, twice }
}

/// Names of parts whose model or subcircuit the drawing does not bring itself.
fn needs(line: &str, text: &str, defs: &str) -> bool {
    let mut w = line.split_whitespace();
    let (key, name) = (w.next().unwrap_or_default(), w.next().unwrap_or_default().split('(').next().unwrap_or_default().to_lowercase());
    let used = text.lines().filter(|l| !l.starts_with(['.', '*'])).any(|l| l.split_whitespace().any(|x| x.to_lowercase() == name));
    let own = defs.lines().any(|l| {
        let mut x = l.split_whitespace();
        x.next().is_some_and(|k| k.eq_ignore_ascii_case(key)) && x.next().is_some_and(|n| n.split('(').next().is_some_and(|n| n.eq_ignore_ascii_case(&name)))
    });
    used && !own
}

/// The model of a part whose value nobody changed. LTspice leaves the value out of the file then, or writes `D`, and means
/// the plain diode or transistor, or the drawing's own `.model D D(...)`: no 1N4148, and no zener of 5.1 V.
fn plain_model(sym: &crate::Symbol) -> &'static str {
    match sym.name {
        "diode" | "LED" | "zener" | "schottky" => "D",
        "npn" => "NPN",
        "pnp" => "PNP",
        "nmos" => "NMOS",
        "pmos" => "PMOS",
        "njf" => "NJF",
        "pjf" => "PJF",
        _ => sym.value,
    }
}

/// LTspice's own library files that a drawing names and that our library stands in for.
pub fn ours(file: &str) -> bool {
    let name = file.rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase();
    ["opamp.sub", "universalopamp.lib", "universalopamps2.sub", "universalopamps.sub", "standard.dio", "standard.bjt", "standard.mos", "standard.jft", "ltc.lib"].contains(&name.as_str())
}

/// Stands before what Voltage's own library adds to a netlist that came as a file.
pub const LIBRARY_HEAD: &str = "* From Voltage's own library: neither this netlist nor its files have these.";

/// The text of every file that the `.include` and `.lib` lines name, and those that these files name, as far as `read` gives them.
fn named_files(text: &str, read: &dyn Fn(&str) -> Option<String>, depth: usize, out: &mut String) {
    for l in text.lines() {
        let l = l.trim();
        let mut w = l.splitn(2, char::is_whitespace);
        if !w.next().is_some_and(|k| matches!(k.to_ascii_lowercase().as_str(), ".include" | ".inc" | ".lib")) {
            continue;
        }
        let rest = w.next().unwrap_or_default().trim();
        // As the simulator reads them: the whole line when that is a file, else its first word, else the file of that name beside
        // the circuit.
        let whole = rest.trim_matches(['"', '\'']);
        let first = match rest.strip_prefix(['"', '\'']) {
            Some(q) => q.split(['"', '\'']).next().unwrap_or_default(),
            None => rest.split_whitespace().next().unwrap_or_default(),
        };
        let bare = first.rsplit(['\\', '/']).next().unwrap_or_default();
        let Some(more) = [whole, first, bare].into_iter().filter(|n| !n.is_empty()).find_map(read) else { continue };
        out.push('\n');
        *out += &more.lines().map(|x| x.trim_start().trim_start_matches('+').to_string()).collect::<Vec<_>>().join("\n");
        // A library of hundreds of files that name each other is not walked to its end: 20 MB of models are enough to look in.
        if depth < 6 && out.len() < 20_000_000 {
            named_files(&more, read, depth + 1, out);
        }
    }
}

/// The models and subcircuits of Voltage's own library that a netlist uses and that neither it nor its files have.
fn from_library(out: &str, read: &dyn Fn(&str) -> Option<String>) -> String {
    let mut defs = out.to_string();
    named_files(out, read, 0, &mut defs);
    let mut added = String::new();
    let mut lines = LIBRARY.lines();
    while let Some(l) = lines.next() {
        let take = !l.starts_with('*') && needs(l, out, &defs);
        let mut block = vec![l];
        if l.starts_with(".subckt") {
            for x in lines.by_ref() {
                block.push(x);
                if x.starts_with(".ends") {
                    break;
                }
            }
        }
        if take {
            added += &block.join("\n");
            added.push('\n');
        }
    }
    added
}

/// A netlist that came as a file: as it stands, line for line, with what it takes from the library before its `.end`.
fn deck_netlist(text: &str, read: &dyn Fn(&str) -> Option<String>) -> String {
    let mut lines: Vec<&str> = text.trim_start_matches('\u{feff}').lines().collect();
    if let Some(end) = lines.iter().skip(1).position(|l| l.trim().eq_ignore_ascii_case(".end")) {
        lines.truncate(end + 1);
    }
    let mut out = lines.join("\n") + "\n";
    let added = from_library(&out, read);
    if !added.is_empty() {
        out += &format!("{LIBRARY_HEAD}\n{added}");
    }
    out + ".end\n"
}

/// The netlist of a drawing, and what in it has no line: its place in the items, and why.
pub fn netlist(s: &Sheet, title: &str) -> (String, Vec<(usize, String)>) {
    netlist_with(s, title, &|_| None)
}

/// The same, where `read` gives the text of a file that a `.include` or `.lib` line of the drawing names. A model or
/// subcircuit that stands in such a file is the maker's: the library of Voltage does not add one of its own beside it.
pub fn netlist_with(s: &Sheet, title: &str, read: &dyn Fn(&str) -> Option<String>) -> (String, Vec<(usize, String)>) {
    if let Some(text) = s.deck_text() {
        return (deck_netlist(text, read), vec![]);
    }
    let nets = nets(s);
    let mut out = format!("* {}\n", title.replace(['\n', '\r'], " "));
    let mut left = vec![];
    for (i, p) in s.parts() {
        let Some(sym) = symbol(&p.symbol) else {
            let short = p.symbol.rsplit(['\\', '/']).next().unwrap_or_default();
            left.push((i, format!("{} is a part called {short}, which Voltage does not know yet", p.name())));
            continue;
        };
        let name = p.name();
        // A part can be told to be another kind, such as a transistor whose model is a subcircuit: LTspice's Prefix.
        let own = p.get("Prefix");
        let prefix = own.get(..1).filter(|c| c.chars().all(|c| c.is_ascii_alphabetic())).unwrap_or(sym.prefix);
        // A name that begins with another letter keeps it, with the right one before it, as LTspice does.
        let name = if name.to_uppercase().starts_with(&prefix.to_uppercase()) { name.to_string() } else { format!("{prefix}§{name}") };
        let at: Vec<&str> = p.pins().iter().filter_map(|q| nets.at(*q)).map(|n| n.name.as_str()).collect();
        let mut value = p.value().to_string();
        let rest: Vec<&str> = ["Value2", "SpiceLine", "SpiceLine2"].iter().map(|k| p.get(k)).filter(|v| !v.is_empty()).collect();
        if value.is_empty() || value == sym.prefix {
            // A source with no value gives what its other lines say, and nothing else: never the value of a new part.
            let none = matches!(sym.prefix, "R" | "C" | "L") || matches!(sym.prefix, "E" | "G" | "F" | "H") && rest.is_empty();
            if none {
                left.push((i, format!("{} has no value yet", p.name())));
                continue;
            }
            value = match sym.prefix {
                "V" | "I" if rest.is_empty() => "0".into(),
                "V" | "I" | "E" | "G" | "F" | "H" => String::new(),
                _ => plain_model(sym).into(),
            };
        }
        // LTspice writes its own amplifiers' names there; ours stands in for them.
        if sym.prefix == "X" && symbol(&p.symbol).is_some_and(|x| x.name == "OpAmps\\opamp2") && value.to_lowercase().contains("universal") {
            value = "opamp_rails".into();
        }
        let body = if prefix == "M" && at.len() == 3 { format!("{} {}", at.join(" "), at[2]) } else { at.join(" ") };
        let value = if value.is_empty() { rest.join(" ") } else { format!("{value} {}", rest.join(" ")) };
        out += &format!("{name} {body} {value}\n");
    }
    for (i, item) in s.items.iter().enumerate() {
        let Item::Other(l) = item else { continue };
        let short: String = l.chars().take(60).collect();
        match l.split_whitespace().next().unwrap_or_default() {
            "BUSTAP" => left.push((i, format!("\"{short}\" is a tap of a bus. Voltage does not follow buses yet, so what it joins would be apart"))),
            // Kept in the file as it was. Left out of the circuit without a word, it is a part or a joint that is missing.
            "WIRE" | "FLAG" | "SYMBOL" | "SYMATTR" => left.push((i, format!("the line \"{short}\" of the drawing was not understood, so a part or a wire may be missing"))),
            "TEXT" if l.contains('!') => left.push((i, format!("the command \"{short}\" of the drawing was not understood"))),
            _ => {}
        }
    }
    for i in &s.items {
        if let Item::Text { text, command: true, .. } = i {
            out += text.trim();
            out.push('\n');
        }
    }
    // From the library comes only what is used and not given in the drawing, or in a file that it names.
    let added = from_library(&out, read);
    out += &added;
    (out + ".end\n", left)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Placed, Turn};

    #[test]
    fn a_drawing_becomes_a_netlist() {
        let s = Sheet::parse(crate::tests::RC).unwrap();
        let (text, left) = netlist(&s, "rc");
        assert_eq!(left, vec![]);
        assert_eq!(text, "* rc\nV1 n001 0 PULSE(0 1 0 1n 1n 1 2) \nR1 out n001 1k \nC1 out 0 1µ \n.tran 5m\n.end\n");
    }

    #[test]
    fn wires_join_at_ends_and_not_where_they_cross() {
        let mut s = Sheet::default();
        let w = |a, b| Item::Wire(a, b);
        s.items.extend([w((0, 0), (100, 0)), w((50, -50), (50, 50)), w((20, 0), (20, 80))]);
        let n = nets(&s);
        assert_eq!(n.all.len(), 2, "a cross is not a joint, an end on a wire is");
        assert_eq!(n.at((20, 80)), n.at((100, 0)));
        assert_ne!(n.at((50, 50)), n.at((100, 0)));
        s.items.extend([Item::Flag((50, 50), "a".into()), Item::Flag((0, 0), "A".into()), Item::Flag((100, 0), "b".into())]);
        let n = nets(&s);
        assert_eq!(n.all.len(), 1, "one name is one wire");
        assert_eq!(n.twice, vec![((100, 0), "a".into(), "b".into())]);
        s.items.push(Item::Flag((20, 80), "0".into()));
        assert_eq!(nets(&s).all[0].name, "0", "ground wins");
    }

    #[test]
    fn a_wire_without_a_name_never_gets_the_name_of_a_label() {
        let mut s = Sheet::default();
        s.items.extend([Item::Wire((0, 0), (100, 0)), Item::Wire((0, 50), (100, 50)), Item::Flag((0, 50), "N001".into())]);
        let n = nets(&s);
        assert_eq!((n.at((0, 0)).unwrap().name.as_str(), n.at((0, 50)).unwrap().name.as_str()), ("n002", "N001"));
    }

    /// The load of a divider with a turn that is not known was kept in the file and left out of the circuit: 5 V for 2.5 V.
    #[test]
    fn a_line_that_is_not_understood_is_said_and_not_left_out() {
        for (line, word) in [("SYMBOL res 200 0 R45", "not understood"), ("WIRE 0 0 16", "not understood"), ("TEXT 0 x Left 2 !.tran 5m", "command"), ("BUSTAP 0 0 16 16", "bus")] {
            let s = Sheet::parse(&format!("Version 4\nSYMBOL res 0 0 R0\nSYMATTR InstName R1\nSYMATTR Value 1k\n{line}\n")).unwrap();
            let left = netlist(&s, "t").1;
            assert!(left.len() == 1 && left[0].1.contains(word), "{line}: {left:?}");
        }
        // A frame, a note and the lines of the program say nothing of the circuit.
        let s = Sheet::parse("Version 4\nSHEET 1 880 680\nRECTANGLE Normal 0 0 9 9 2\nIOPIN 0 0 In\nTEXT 0 x Left 2 ;a note\n").unwrap();
        assert_eq!(netlist(&s, "t").1, vec![]);
    }

    #[test]
    fn a_transistor_with_a_subcircuit_is_called_as_one() {
        let mut s = Sheet::default();
        let mut p = Placed::new("nmos", (0, 0), Turn::default(), "M1", "IRF610h");
        s.items.push(Item::Part(p.clone()));
        assert!(netlist(&s, "t").0.contains("M1 n001 n002 n003 n003 IRF610h"));
        p.set("Prefix", "X");
        s.items[1] = Item::Part(p);
        assert!(netlist(&s, "t").0.contains("X§M1 n001 n002 n003 IRF610h"), "{}", netlist(&s, "t").0);
    }

    /// A zener straight from LTspice's list has no value in the file and is the model D, which breaks down nowhere. It became
    /// one of 5.1 V and held the output there. The common `.model D D(Ron=...)` of a drawing was not used either.
    #[test]
    fn a_part_without_a_model_of_its_own_is_the_plain_one() {
        let s = Sheet::parse("Version 4\nSHEET 1 880 680\nSYMBOL zener 0 0 R0\nSYMATTR InstName D1\nSYMBOL diode 200 0 R0\nSYMATTR InstName D2\nSYMATTR Value D\nSYMBOL npn 400 0 R0\nSYMATTR InstName Q1\n").unwrap();
        let text = netlist(&s, "t").0;
        assert!(text.contains("D1 n001 n002 D ") && text.contains("D2 n003 n004 D ") && text.contains("Q1 n005 n006 n007 NPN "), "{text}");
        assert!(text.contains(".model D D(Is=1e-14)") && text.contains(".model NPN NPN("), "{text}");
        assert!(!text.contains("Zener5V1") && !text.contains("1N4148") && !text.contains("2N3904"), "{text}");
        let mut s = s;
        s.items.push(Item::Text { at: (0, 0), text: ".model D D(Ron=0.1 Roff=1G Vfwd=0.4)".into(), command: true, look: "Left 2".into() });
        assert_eq!(netlist(&s, "t").0.matches(".model D D(").count(), 1, "the drawing's own model counts");
    }

    #[test]
    fn the_library_gives_what_is_used_and_not_given() {
        let mut s = Sheet::default();
        s.items.push(Item::Part(Placed::new("diode", (0, 0), Turn::default(), "D1", "1N4148")));
        s.items.push(Item::Part(Placed::new("Opamps\\UniversalOpamp2", (200, 0), Turn::default(), "U1", "")));
        s.items.push(Item::Part(Placed::new("LT1001", (400, 0), Turn::default(), "U2", "")));
        s.items.push(Item::Part(Placed::new("res", (600, 0), Turn::default(), "R1", "")));
        let (text, left) = netlist(&s, "t");
        assert!(text.contains(".model 1N4148 D(") && !text.contains("2N3904") && text.contains("X§U1 ") && text.contains(".subckt opamp_rails"), "{text}");
        assert_eq!(left.iter().map(|l| l.1.as_str()).collect::<Vec<_>>(), ["U2 is a part called LT1001, which Voltage does not know yet", "R1 has no value yet"]);
        s.items.push(Item::Text { at: (0, 0), text: ".model 1N4148 D(Is=1n)".into(), command: true, look: "Left 2".into() });
        assert_eq!(netlist(&s, "t").0.matches(".model 1N4148").count(), 1, "the drawing's own model counts");
    }

    /// A file keeps its lines and their numbers, and what the library adds stands before its `.end` and says so. A model that
    /// stands in a file which another file names is the maker's.
    #[test]
    fn a_netlist_from_a_file_keeps_its_lines() {
        let text = "rectifier\r\n\r\nV1 a 0 5\r\nD1 a b 1N4148\r\nR1 b 0 1k\r\n.end\r\nafter the end\r\n";
        let (out, left) = netlist(&Sheet::deck(text), "x");
        assert!(left.is_empty());
        assert_eq!(out.lines().take(5).collect::<Vec<_>>(), ["rectifier", "", "V1 a 0 5", "D1 a b 1N4148", "R1 b 0 1k"]);
        assert!(out.contains(&format!("{LIBRARY_HEAD}\n.model 1N4148 D(")) && out.ends_with(".end\n") && !out.contains("after the end"), "{out}");
        let files = |n: &str| match n { "all.lib" => Some(".include deep.lib\n".to_string()), "deep.lib" => Some(".model 1N4148 D(Is=1n)\n".to_string()), _ => None };
        for line in [".lib all.lib", ".lib \"C:\\my files\\all.lib\"", ".inc deep.lib"] {
            let (out, _) = netlist_with(&Sheet::deck(&text.replace(".end\r", &format!("{line}\r\n.end\r"))), "x", &files);
            assert!(!out.contains(LIBRARY_HEAD), "{line}: {out}");
        }
    }
}
