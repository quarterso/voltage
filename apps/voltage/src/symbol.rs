//! `voltage symbol LIBRARY.kicad_sym NAME --pins PINS.csv` (row 35): a schematic symbol from a table of its pins, new or in the
//! place of an old one, and `--read PINS.csv` for the way back: the pins of a symbol as such a table, to change and write again.
//!
//! The symbol is a box with its pins on a grid of 2.54 mm, as KiCad asks for its own. The library is read back before it is
//! written, and what a box cannot keep of an old symbol (hidden pins, other names of a pin, a second body) is refused, not lost.
//! A part of several units, such as a double op-amp, has a column Unit in its table and a box for each.
//!
//! `--change CHANGES.csv` changes the pins and the fields of any symbol where they stand: its drawing, its hidden pins and
//! everything else in the library stay as they are, letter by letter.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use quarter_board::node::{mm, parse, quoted, tidy, Node};

use crate::answers::line;

pub const USAGE: &str = "usage: voltage symbol LIBRARY.kicad_sym NAME --pins PINS.csv [--reference U] [--footprint LIB:NAME] [--datasheet LINK] [--description TEXT] [--force]\n       voltage symbol LIBRARY.kicad_sym NAME --change CHANGES.csv [--reference U] [--footprint LIB:NAME] [--datasheet LINK] [--description TEXT]\n       voltage symbol LIBRARY.kicad_sym NAME --read PINS.csv\n         makes a schematic symbol from a table of its pins, in a new library or one that is there; or writes the pins of a symbol as that table, to change them and make it again. PINS.csv: Pin,Name,Type,Side,Shape, and Unit (1, 2, 3 and so on) for a part of several units. Type is input, output, bidirectional, tri_state, passive, free, unspecified, power_in, power_out, open_collector, open_emitter or no_connect; Side is left, right, top or bottom, in the order of the table; Shape may be empty (line), or inverted, clock, inverted_clock, input_low, clock_low, output_low, edge_clock_high or non_logic. A symbol that is there is replaced with --force only: it is drawn as a box, its fields stay, and the library as it was is kept as LIBRARY.kicad_sym.before. --change keeps the drawing: CHANGES.csv has Pin and any of New pin,Name,Type,Shape, and an empty cell stays as it is; exit codes: 0 written and read back, 2 not done, and no file was changed";

const TYPES: [&str; 12] = ["input", "output", "bidirectional", "tri_state", "passive", "free", "unspecified", "power_in", "power_out", "open_collector", "open_emitter", "no_connect"];
const SHAPES: [&str; 9] = ["line", "inverted", "clock", "inverted_clock", "input_low", "clock_low", "output_low", "edge_clock_high", "non_logic"];
const SIDES: [&str; 4] = ["left", "right", "top", "bottom"];
const HEAD: [&str; 5] = ["Pin", "Name", "Type", "Side", "Shape"];
/// The grid, in KiCad's steps of 100 nm.
const STEP: i64 = 25_400;

#[derive(Debug, Clone, PartialEq)]
pub struct SymbolPin {
    pub number: String,
    pub name: String,
    pub kind: String,
    pub side: String,
    pub shape: String,
    /// From 1 on.
    pub unit: u32,
}

/// What a symbol has besides its pins: the name and the value of each field.
type Fields = Vec<(String, String)>;

/// How many units a symbol has.
fn units(symbol: &Node) -> u32 {
    symbol.all("symbol").filter_map(|u| u.at(1).rsplitn(3, '_').nth(1).and_then(|s| s.parse::<u32>().ok())).max().unwrap_or(1).max(1)
}

/// The pins of a symbol, unit by unit, side by side and each side from the top or the left.
fn pins(symbol: &Node) -> Result<Vec<SymbolPin>, String> {
    let name = symbol.at(1).to_string();
    if symbol.one("extends").is_some() {
        return Err(format!("{name} is derived from another symbol. Change that one"));
    }
    let mut out: Vec<(u32, usize, i64, SymbolPin)> = vec![];
    for unit in symbol.all("symbol") {
        // "NAME_1_1": the unit, and the body style.
        let tail: Vec<&str> = unit.at(1).rsplitn(3, '_').collect();
        if !tail.first().is_some_and(|s| *s == "0" || *s == "1") {
            return Err(format!("{name} has more than one body style, which a table of pins does not hold"));
        }
        let of = tail.get(1).and_then(|s| s.parse::<u32>().ok()).ok_or_else(|| format!("{name} has a unit without a number: {}", unit.at(1)))?;
        for p in unit.all("pin") {
            let number = p.one("number").map_or("", |n| n.at(1)).to_string();
            if p.hidden() || p.one("alternate").is_some() {
                return Err(format!("pin {number} of {name} is hidden or has other names, which a table of pins does not hold"));
            }
            let at = p.one("at").ok_or_else(|| format!("pin {number} of {name} has no place"))?;
            let (x, y) = (at.step(1), at.step(2));
            let (side, along) = match at.at(3) {
                "0" | "" => (0, -y),
                "180" => (1, -y),
                "270" => (2, x),
                "90" => (3, x),
                a => return Err(format!("pin {number} of {name} is turned by {a} degrees")),
            };
            out.push((of, side, along, SymbolPin { number, name: p.one("name").map_or("", |n| n.at(1)).to_string(), kind: p.at(1).into(), side: SIDES[side].into(), shape: p.at(2).into(), unit: of.max(1) }));
        }
    }
    // Unit 0 is what all units share. With one unit only it is the same as that one.
    if units(symbol) > 1 && out.iter().any(|p| p.0 == 0) {
        return Err(format!("{name} has pins that all its units share, which a table of pins does not hold"));
    }
    out.sort_by_key(|p| (p.3.unit, p.1, p.2));
    Ok(out.into_iter().map(|p| p.3).collect())
}

/// The symbol as KiCad writes one, on one line.
/// `flags` is what the symbol says of itself: whether it is in the BOM, on the board, and how its pins are labelled.
pub fn text(name: &str, flags: &str, fields: &[(String, String)], pins: &[SymbolPin]) -> String {
    let units: BTreeSet<u32> = pins.iter().map(|p| p.unit).collect();
    let boxes: Vec<Drawn> = units.iter().map(|u| drawn(&pins.iter().filter(|p| p.unit == *u).collect::<Vec<_>>())).collect();
    let font = "(effects (font (size 1.27 1.27)))";
    let mut o = format!("(symbol {} {flags}", quoted(name));
    // Above and below the tallest box.
    let far = boxes.iter().map(|b| b.far).max().unwrap_or(STEP);
    for (k, v) in fields {
        let (y, look) = match k.as_str() {
            "Reference" => (far, font),
            "Value" => (-far, font),
            _ => (0, "(effects (font (size 1.27 1.27)) hide)"),
        };
        o += &format!(" (property {} {} (at 0 {} 0) {look})", quoted(k), quoted(v), mm(y));
    }
    for (u, b) in units.iter().zip(&boxes) {
        // The box of a part of one unit stands in the part that all units share, as KiCad has it.
        if units.len() == 1 {
            o += &format!(" (symbol {} {}) (symbol {} {})", quoted(&format!("{name}_0_1")), b.frame, quoted(&format!("{name}_1_1")), b.pins);
        } else {
            o += &format!(" (symbol {} {} {})", quoted(&format!("{name}_{u}_1")), b.frame, b.pins);
        }
    }
    o + ")"
}

/// One unit as a box: its frame, its pins, and how far from the middle the words above and below stand.
struct Drawn {
    frame: String,
    pins: String,
    far: i64,
}

fn drawn(pins: &[&SymbolPin]) -> Drawn {
    let on = |side: &str| pins.iter().copied().filter(|p| p.side == side).collect::<Vec<_>>();
    let sides = SIDES.map(on);
    let long = |k: usize| sides[k].iter().map(|p| p.name.chars().count()).max().unwrap_or(0) as i64;
    let rows = sides[0].len().max(sides[1].len()) as i64;
    let columns = sides[2].len().max(sides[3].len()) as i64;
    // A letter is about 1.2 mm wide. Names at the top and the bottom stand upright and reach into the box.
    let wide = ((long(0) + long(1)) * 12_000 + 2 * STEP).div_euclid(2 * STEP) + 1;
    let tall = (long(2) + long(3)) * 12_000 / STEP + if columns > 0 { 1 } else { 0 };
    let half_w = wide.max(columns / 2 + 1);
    let half_h = rows / 2 + 1 + tall;
    let font = "(effects (font (size 1.27 1.27)))";
    let (w, h) = (half_w * STEP, half_h * STEP);
    let mut all_pins: Vec<String> = vec![];
    for (k, all) in sides.iter().enumerate() {
        for (i, p) in all.iter().enumerate() {
            // Every pin is on the grid, one step apart, its end one step outside the box.
            let row = (rows / 2 - i as i64) * STEP;
            let column = (i as i64 - columns / 2) * STEP;
            let (x, y, turn) = match k {
                0 => (-w - STEP, row, 0),
                1 => (w + STEP, row, 180),
                2 => (column, h + STEP, 270),
                _ => (column, -h - STEP, 90),
            };
            all_pins.push(format!("(pin {} {} (at {} {} {turn}) (length 2.54) (name {} {font}) (number {} {font}))", p.kind, p.shape, mm(x), mm(y), quoted(&p.name), quoted(&p.number)));
        }
    }
    Drawn {
        frame: format!("(rectangle (start {} {}) (end {} {}) (stroke (width 0.254) (type default)) (fill (type background)))", mm(-w), mm(h), mm(w), mm(-h)),
        pins: all_pins.join(" "),
        far: (half_h + 1) * STEP + if columns > 0 { STEP } else { 0 },
    }
}

fn table(path: &str) -> Result<Vec<SymbolPin>, String> {
    let known = ["pin", "name", "type", "side", "shape", "unit"];
    let t = crate::table::read(path, &known, &known[..4])?;
    let mut out: Vec<SymbolPin> = vec![];
    for row in &t.rows {
        let get = |c: &str| t.get(row, c);
        let number = get("pin");
        if number.is_empty() || number.contains(char::is_whitespace) || out.iter().any(|p| p.number == number) {
            return Err(format!("{path}: a row has no Pin, or \"{number}\" has a space in it or two rows"));
        }
        let (kind, side) = (get("type").to_lowercase(), get("side").to_lowercase());
        let shape = if get("shape").is_empty() { "line".to_string() } else { get("shape").to_lowercase() };
        for (what, is, all) in [("Type", &kind, &TYPES[..]), ("Side", &side, &SIDES[..]), ("Shape", &shape, &SHAPES[..])] {
            if !all.contains(&is.as_str()) {
                return Err(format!("{path}: pin {number}: {what} is \"{is}\", and has to be one of {}", all.join(", ")));
            }
        }
        let unit = match get("unit") {
            "" => 1,
            u => u.parse::<u32>().ok().filter(|u| (1..=100).contains(u)).ok_or_else(|| format!("{path}: pin {number}: Unit is \"{u}\", and has to be 1, 2, 3 and so on"))?,
        };
        // KiCad writes a pin without a name as "~".
        out.push(SymbolPin { number: number.into(), name: if get("name").is_empty() { "~".into() } else { get("name").into() }, kind, side, shape, unit });
    }
    let units: BTreeSet<u32> = out.iter().map(|p| p.unit).collect();
    if units.iter().max().is_some_and(|m| *m as usize != units.len()) {
        return Err(format!("{path}: the units have to be 1, 2, 3 and so on, and none left out"));
    }
    // In the order in which they are read back.
    out.sort_by_key(|p| (p.unit, SIDES.iter().position(|s| *s == p.side)));
    Ok(out)
}

/// New words at places of a text, everything else as it was.
fn patched(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|e| e.0.start);
    let (mut out, mut from) = (String::new(), 0);
    for (at, new) in &edits {
        out += &text[from..at.start];
        out += new;
        from = at.end;
    }
    out + &text[from..]
}

/// Every pin of a symbol as it stands: the unit it is in, its number, name, type and shape.
fn every(symbol: &Node) -> Vec<[String; 5]> {
    symbol.all("symbol").flat_map(|u| u.all("pin").map(move |p| [u.at(1), p.one("number").map_or("", |n| n.at(1)), p.one("name").map_or("", |n| n.at(1)), p.at(1), p.at(2)].map(String::from))).collect()
}

/// `--change`: the text of the library with the pins and the fields of one symbol changed where they stand, and what was done.
fn change(text: &str, symbol: &Node, path: &str, fields: &[(&str, &String)]) -> Result<(String, Vec<String>), String> {
    let name = symbol.at(1);
    if symbol.one("extends").is_some() {
        return Err(format!("{name} is derived from another symbol. Change that one"));
    }
    let known = ["pin", "new pin", "name", "type", "shape"];
    let t = crate::table::read(path, &known, &known[..1])?;
    let mut wanted = every(symbol);
    let was = wanted.clone();
    let mut edits: Vec<(Range<usize>, String)> = vec![];
    let mut done = vec![];
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for row in &t.rows {
        let number = t.get(row, "pin");
        if number.is_empty() || !seen.insert(number) {
            return Err(format!("{path}: a row has no Pin, or \"{number}\" has two rows"));
        }
        let (new, called) = (t.get(row, "new pin"), t.get(row, "name"));
        let (kind, shape) = (t.get(row, "type").to_lowercase(), t.get(row, "shape").to_lowercase());
        if new.contains(char::is_whitespace) {
            return Err(format!("{path}: pin {number}: New pin has a space in it"));
        }
        for (what, is, all) in [("Type", &kind, &TYPES[..]), ("Shape", &shape, &SHAPES[..])] {
            if !is.is_empty() && !all.contains(&is.as_str()) {
                return Err(format!("{path}: pin {number}: {what} is \"{is}\", and has to be one of {}", all.join(", ")));
            }
        }
        // The same pin can stand in more than one body or unit: it is changed in all of them.
        let mut found = false;
        for p in symbol.all("symbol").flat_map(|u| u.all("pin")).filter(|p| p.one("number").is_some_and(|n| n.at(1) == number)) {
            found = true;
            for (to, is_text, place) in [
                (new, true, p.one("number").and_then(|n| n.items().get(1))),
                (called, true, p.one("name").and_then(|n| n.items().get(1))),
                (kind.as_str(), false, p.items().get(1)),
                (shape.as_str(), false, p.items().get(2)),
            ] {
                if to.is_empty() {
                    continue;
                }
                let place = place.ok_or_else(|| format!("pin {number} of {name} is not whole"))?;
                edits.push((place.place(), if is_text { quoted(to) } else { to.to_string() }));
            }
        }
        if !found {
            return Err(format!("{name} has no pin {number}"));
        }
        for (i, w) in wanted.iter_mut().enumerate().filter(|(i, _)| was[*i][1] == number) {
            for (k, to) in [(1, new), (2, called), (3, kind.as_str()), (4, shape.as_str())] {
                if !to.is_empty() {
                    w[k] = to.to_string();
                }
            }
            if was[i] != *w {
                done.push(format!("pin {number}: {} is now {}", was[i][1..].join(" "), w[1..].join(" ")));
            }
        }
    }
    // One pin may stand in more units or bodies with its number. Two pins that had two numbers may not get one, in no unit.
    let joined = |i: usize| (0..i).any(|k| wanted[k][1] == wanted[i][1] && was[k][1] != was[i][1]);
    if (0..wanted.len()).any(joined) {
        return Err(format!("{path}: two pins of {name} would have the same number"));
    }
    for (key, value) in fields {
        let place = symbol.property(&[*key]).and_then(|p| p.items().get(2)).ok_or_else(|| format!("{name} has no field {key} to change"))?;
        edits.push((place.place(), quoted(value)));
        done.push(format!("{key} is now {value}"));
    }
    let all = patched(text, edits);
    let back = parse(&all).map_err(|e| format!("The library would not be read again, so nothing was written: {e}"))?;
    let made = find(&back, name).ok_or("The symbol would not be found again, so nothing was written")?;
    if every(made) != wanted || fields.iter().any(|(k, v)| made.field(&[*k]) != **v) {
        return Err("The symbol would not be read back as it was asked for, so nothing was written".into());
    }
    Ok((all, done))
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

/// The symbol of this name in a library.
fn find<'b, 'a>(root: &'b Node<'a>, name: &str) -> Option<&'b Node<'a>> {
    root.items().iter().find(|s| s.name() == "symbol" && s.at(1) == name)
}

fn reference(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphabetic())
}

/// Writes a file as a whole or not at all.
fn put(path: &Path, text: &str) -> Result<(), String> {
    quarter_link::whole(path, text).map_err(|e| format!("{} was not written: {e}", path.display()))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--pins", "--read", "--change", "--reference", "--footprint", "--datasheet", "--description"])?;
    let [library, name] = files.as_slice() else { return Err(USAGE.into()) };
    if opts.json || !opts.to.is_empty() || !opts.company.is_empty() || !library.ends_with(".kicad_sym") {
        return Err(USAGE.into());
    }
    if name.is_empty() || name.contains(['/', ':', '"', '\\']) || name.contains(char::is_control) {
        return Err(format!("\"{name}\" is no name of a symbol: it may not hold / : \" or \\"));
    }
    let old = match quarter_report::read_text(library, crate::csv::LARGEST_CAPTURE) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{library} was not opened: {e}")),
    };
    let root = old.as_deref().map(|t| parse(t).map_err(|e| format!("{library} was not read: {e}"))).transpose()?;
    if let Some(r) = &root {
        if r.name() != "kicad_symbol_lib" {
            return Err(format!("{library} is no KiCad symbol library"));
        }
        // Version 7 of KiCad. Before that the fields had numbers.
        if !r.one("version").and_then(|v| v.at(1).parse::<u32>().ok()).is_some_and(|v| v >= 20_220_914) {
            return Err(format!("{library} is of KiCad 6 or older. Open and save it in KiCad 7 or later first"));
        }
    }
    let there = root.as_ref().and_then(|r| find(r, name));
    if let Some(to) = own.get("--read") {
        if own.len() > 1 {
            return Err(USAGE.into());
        }
        let s = there.ok_or_else(|| format!("{library} has no symbol {name}"))?;
        let all = pins(s)?;
        let more = all.iter().any(|p| p.unit > 1);
        let mut out = if more { line(&["Pin", "Name", "Type", "Side", "Shape", "Unit"]) } else { line(&HEAD) };
        for p in &all {
            let unit = p.unit.to_string();
            let cells = [p.number.as_str(), &p.name, &p.kind, &p.side, &p.shape, &unit];
            out += &line(&cells[..if more { 6 } else { 5 }]);
        }
        let made = std::fs::OpenOptions::new().write(true).create_new(true).open(to).and_then(|mut f| std::io::Write::write_all(&mut f, out.as_bytes()));
        made.map_err(|e| format!("{to} was not written: {e}"))?;
        println!("{} pins of {name} are in {to}.", all.len());
        return Ok(0);
    }
    if let Some(changes) = own.get("--change") {
        if own.contains_key("--pins") {
            return Err(USAGE.into());
        }
        let (s, t) = there.zip(old.as_deref()).ok_or_else(|| format!("{library} has no symbol {name}"))?;
        let mut fields: Vec<(&str, &String)> = vec![];
        for (key, option) in [("Reference", "--reference"), ("Footprint", "--footprint"), ("Datasheet", "--datasheet"), ("Description", "--description")] {
            fields.extend(own.get(option).map(|v| (key, v)));
        }
        if fields.iter().any(|f| f.0 == "Reference" && !reference(f.1)) {
            return Err("--reference is one or more letters, such as U or J".into());
        }
        let (all, done) = change(t, s, changes, &fields)?;
        if done.is_empty() {
            println!("{library}: {name} is so already. Nothing was written.");
            return Ok(0);
        }
        put(&PathBuf::from(format!("{library}.before")), t)?;
        put(Path::new(library), &all)?;
        println!("{library}: {name} changed, read back. {}.", done.join("; "));
        println!("Hold every change against the data sheet: the table is where a wrong number comes from.");
        return Ok(0);
    }
    let wanted = table(own.get("--pins").ok_or(USAGE)?)?;
    // The fields of the old symbol stay, unless a new value is given.
    let mut fields: Fields = there.map_or(vec![], |s| s.all("property").map(|p| (p.at(1).to_string(), p.at(2).to_string())).collect());
    for (key, value, option) in [("Reference", "U", "--reference"), ("Value", name.as_str(), ""), ("Footprint", "", "--footprint"), ("Datasheet", "", "--datasheet"), ("Description", "", "--description")] {
        let given = own.get(option);
        match fields.iter_mut().find(|f| f.0 == key) {
            Some(f) => f.1 = given.cloned().unwrap_or_else(|| f.1.clone()),
            None => fields.push((key.into(), given.map_or(value, String::as_str).to_string())),
        }
    }
    if fields.iter().any(|f| f.0 == "Reference" && !reference(&f.1)) {
        return Err("--reference is one or more letters, such as U or J".into());
    }
    if let Some(s) = there {
        if !opts.force {
            return Err(format!("{library} has a symbol {name} already. Use --force to replace it; it is drawn as a box then"));
        }
        pins(s)?;
        if units(s) > wanted.iter().map(|p| p.unit).max().unwrap_or(1) {
            return Err(format!("{name} has more than one unit, and the table has fewer than the symbol. Give them in the column Unit"));
        }
    }
    // What the old symbol says of itself stays as it was written.
    let mut flags: Vec<&str> = vec![];
    for (word, usual) in [("power", ""), ("pin_numbers", ""), ("pin_names", ""), ("exclude_from_sim", ""), ("in_bom", "(in_bom yes)"), ("on_board", "(on_board yes)")] {
        let was = there.and_then(|s| s.one(word)).zip(old.as_deref()).map(|(n, t)| &t[n.place()]);
        flags.push(was.unwrap_or(usual));
    }
    flags.retain(|f| !f.is_empty());
    let new = tidy(&text(name, &flags.join(" "), &fields, &wanted), 1);
    let all = match (&old, there) {
        (None, _) => format!("(kicad_symbol_lib\n\t(version 20231120)\n\t(generator \"voltage\")\n{new}\n)\n"),
        (Some(t), Some(s)) => format!("{}{}{}", &t[..s.place().start], new.trim_start(), &t[s.place().end..]),
        (Some(t), None) => {
            let end = t.rfind(')').ok_or_else(|| format!("{library} has no end"))?;
            format!("{}\n{new}\n{}", t[..end].trim_end(), &t[end..])
        }
    };
    // Read back: this symbol as it was asked for, and as many symbols as there should be.
    let back = parse(&all).map_err(|e| format!("The library would not be read again, so nothing was written: {e}"))?;
    let count = |r: &Node| r.all("symbol").count();
    let before = root.as_ref().map_or(0, count);
    let made = find(&back, name).ok_or("The symbol would not be found again, so nothing was written")?;
    if pins(made)? != wanted || count(&back) != before + usize::from(there.is_none()) {
        return Err("The symbol would not be read back as it was asked for, so nothing was written".into());
    }
    let path = Path::new(library);
    if let Some(t) = &old {
        put(&PathBuf::from(format!("{library}.before")), t)?;
    }
    put(path, &all)?;
    println!("{}: {name} with {} pins, read back.", library, wanted.len());
    println!("Hold every pin against the data sheet: the table is where a wrong number comes from.");
    Ok(0)
}
