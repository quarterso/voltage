//! `voltage land LIBRARY.pretty NAME DRAWING.csv` (row 36): a footprint from the land pattern that a data sheet recommends, as a table of
//! its dimensions; with `--symbol` its pad numbers are held against the pins of the symbol that `voltage symbol` made from the same data
//! sheet.
//!
//! The file is read back before it is written, and the dimensions that a drawing gives are measured on it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use quarter_board::node::{parse, quoted, tidy};

use crate::cmd::number;

pub const USAGE: &str = "usage: voltage land LIBRARY.pretty NAME DRAWING.csv [--symbol LIBRARY.kicad_sym:NAME] [--force]\n         makes a KiCad footprint from the recommended land pattern of a data sheet. DRAWING.csv: Item,Value, with values in mm. Kind is dual (pins on two sides, as SOIC and two-pad parts), quad (on four sides, as QFN and QFP), sot (SOT-23 and parts like it, with 3, 5 or 6 pins), bga (balls in rows and columns) or row (one row of holes, as a header). For all of them: Pins, Pitch (not for one pad a side), Body length (along the pins of side 1) and Body width, Courtyard (the room around everything). For all but bga: Pad length and Pad width (length goes away from the body). For dual, quad and sot: Span, from the middle of a row of pads to the middle of the row opposite, and Span 2 for the other two rows of a quad that is not square. A sot has three places on each side, a Pitch apart: with 3 pins the middle one of side 1 is empty, so its two pads are two pitches apart, and pin 3 is in the middle of the other side; with 5 pins the middle one of side 2 is empty. For bga: Rows (down, along the body length) and Columns (across), Pad diameter, and Without, the places that have no ball: names and blocks with spaces between them, such as A1 D4..F6. Pins is then the number of balls, and has to be right. The rows have letters without I, O, Q, S, X and Z, and after Y comes AA. For row: Hole. Optional, not for bga and row: Exposed length, Exposed width and Exposed pin, the pad under the body, and Corner, the radius of the pad corners as a part of the pad width. Pin 1 or ball A1 is at the upper left; pins are numbered counterclockwise, as seen from above; exit codes: 0 written and read back, 2 not done, 3 written, and the pads are not those of the symbol";

const ITEMS: [&str; 20] = ["kind", "pins", "pitch", "pad length", "pad width", "span", "span 2", "body length", "body width", "courtyard", "hole", "exposed length", "exposed width", "exposed pin", "corner", "source", "rows", "columns", "pad diameter", "without"];
const KINDS: [&str; 5] = ["dual", "quad", "sot", "bga", "row"];
/// The items that not every kind has, and the kinds that have them.
const ONLY: [(&str, &[&str]); 13] = [
    ("pad length", &["dual", "quad", "sot", "row"]),
    ("pad width", &["dual", "quad", "sot", "row"]),
    ("corner", &["dual", "quad", "sot"]),
    ("span", &["dual", "quad", "sot"]),
    ("span 2", &["quad"]),
    ("exposed length", &["dual", "quad", "sot"]),
    ("exposed width", &["dual", "quad", "sot"]),
    ("exposed pin", &["dual", "quad", "sot"]),
    ("hole", &["row"]),
    ("rows", &["bga"]),
    ("columns", &["bga"]),
    ("pad diameter", &["bga"]),
    ("without", &["bga"]),
];
/// The letters of the rows of balls: those that are easily read as another sign are left out.
const LETTERS: &[u8; 20] = b"ABCDEFGHJKLMNPRTUVWY";
/// More rows or columns of balls than this are a wrong number in the table.
const GRID: usize = 60;

/// A pad: its number, its middle, and its size across and down.
struct Land {
    number: String,
    at: (f64, f64),
    size: (f64, f64),
}

struct Drawing {
    file: String,
    items: BTreeMap<String, String>,
}

impl Drawing {
    fn read(file: &str) -> Result<Drawing, String> {
        let table = crate::table::read(file, &["item", "value"], &["item", "value"])?;
        let mut items = BTreeMap::new();
        for r in &table.rows {
            let item = table.get(r, "item").to_lowercase();
            if !ITEMS.contains(&item.as_str()) {
                return Err(format!("{file}: \"{item}\" is not one of {}", ITEMS.join(", ")));
            }
            if items.insert(item.clone(), table.get(r, "value").to_string()).is_some() {
                return Err(format!("{file}: {item} is there twice"));
            }
        }
        Ok(Drawing { file: file.into(), items })
    }

    fn text(&self, item: &str) -> &str {
        self.items.get(item).map_or("", String::as_str)
    }

    fn some(&self, item: &str) -> Result<Option<f64>, String> {
        let v = number(&self.file, item, "Value", self.text(item))?;
        if v.is_some_and(|v| v <= 0. || v > 500.) {
            return Err(format!("{}: {item} has to be above 0 and at most 500 mm", self.file));
        }
        Ok(v)
    }

    fn mm(&self, item: &str) -> Result<f64, String> {
        self.some(item)?.ok_or_else(|| format!("{}: {item} is missing", self.file))
    }

    fn count(&self, item: &str, most: usize) -> Result<usize, String> {
        let v = number(&self.file, item, "Value", self.text(item))?.ok_or_else(|| format!("{}: {item} is missing", self.file))?;
        if v.fract() != 0. || !(1. ..=most as f64).contains(&v) {
            return Err(format!("{}: {item} is a whole number from 1 to {most}", self.file));
        }
        Ok(v as usize)
    }
}

/// The pads of the drawing.
fn lands(d: &Drawing) -> Result<Vec<Land>, String> {
    let kind = d.text("kind").to_lowercase();
    if !KINDS.contains(&kind.as_str()) {
        return Err(format!("{}: Kind is dual, quad, sot, bga or row, not \"{kind}\"", d.file));
    }
    if let Some((item, _)) = ONLY.iter().find(|(item, kinds)| !d.text(item).is_empty() && !kinds.contains(&kind.as_str())) {
        return Err(format!("{}: {item} is not for this kind", d.file));
    }
    let n = d.count("pins", GRID * GRID)?;
    let mut out = match kind.as_str() {
        "bga" => balls(d, n)?,
        "sot" => sot(d, n)?,
        "row" => even(d, n, 1)?,
        "dual" => even(d, n, 2)?,
        _ => even(d, n, 4)?,
    };
    match (d.some("exposed length")?, d.some("exposed width")?) {
        (None, None) if d.text("exposed pin").is_empty() => {}
        (Some(l), Some(w)) => {
            let number = if d.text("exposed pin").is_empty() { (n + 1).to_string() } else { d.text("exposed pin").to_string() };
            out.push(Land { number, at: (0., 0.), size: (w, l) });
        }
        _ => return Err(format!("{}: Exposed length and Exposed width go together", d.file)),
    }
    // Pads that lie on each other are a wrong number in the table.
    for (i, a) in out.iter().enumerate() {
        for b in &out[i + 1..] {
            if (a.at.0 - b.at.0).abs() < (a.size.0 + b.size.0) / 2. + 1e-9 && (a.at.1 - b.at.1).abs() < (a.size.1 + b.size.1) / 2. + 1e-9 {
                return Err(format!("{}: pads {} and {} would touch", d.file, a.number, b.number));
            }
        }
    }
    Ok(out)
}

/// The same number of pads on one, two or four sides.
fn even(d: &Drawing, n: usize, sides: usize) -> Result<Vec<Land>, String> {
    let (long, wide) = (d.mm("pad length")?, d.mm("pad width")?);
    if n % sides != 0 {
        return Err(format!("{}: {n} pins do not go evenly on {sides} sides", d.file));
    }
    let each = n / sides;
    let pitch = if each > 1 { d.mm("pitch")? } else { 0. };
    if each > 1 && pitch <= wide {
        return Err(format!("{}: with a pitch of {pitch} mm pads {wide} mm wide touch", d.file));
    }
    // Along its side, from the first pin on.
    let along = |k: usize| (k as f64 - (each as f64 - 1.) / 2.) * pitch;
    if sides == 1 {
        return Ok((0..each).map(|k| Land { number: (k + 1).to_string(), at: (0., along(k)), size: (long, wide) }).collect());
    }
    let span = d.mm("span")?;
    let other = d.some("span 2")?.unwrap_or(span);
    if span <= long || other <= long {
        return Err(format!("{}: with a span of {} mm pads {long} mm long touch", d.file, span.min(other)));
    }
    let mut out = vec![];
    for side in 0..sides {
        for k in 0..each {
            let a = along(k);
            // Down the left, along the bottom, up the right, back along the top.
            let (at, size) = match (sides, side) {
                (_, 0) => ((-span / 2., a), (long, wide)),
                (2, _) | (4, 2) => ((span / 2., -a), (long, wide)),
                (_, 1) => ((a, other / 2.), (wide, long)),
                _ => ((-a, -other / 2.), (wide, long)),
            };
            out.push(Land { number: (side * each + k + 1).to_string(), at, size });
        }
    }
    Ok(out)
}

/// SOT-23 and parts like it: three places on each side, a pitch apart, and not all of them have a pad.
fn sot(d: &Drawing, n: usize) -> Result<Vec<Land>, String> {
    // In pitches from the middle, down the left and up the right.
    let (left, right): (&[f64], &[f64]) = match n {
        3 => (&[-1., 1.], &[0.]),
        5 => (&[-1., 0., 1.], &[1., -1.]),
        6 => (&[-1., 0., 1.], &[1., 0., -1.]),
        _ => return Err(format!("{}: a sot has 3, 5 or 6 pins, not {n}. For the same number of pins on both sides take dual", d.file)),
    };
    let (long, wide, pitch, span) = (d.mm("pad length")?, d.mm("pad width")?, d.mm("pitch")?, d.mm("span")?);
    if span <= long {
        return Err(format!("{}: with a span of {span} mm pads {long} mm long touch", d.file));
    }
    let places = left.iter().map(|k| (-span / 2., k * pitch)).chain(right.iter().map(|k| (span / 2., k * pitch)));
    Ok(places.enumerate().map(|(k, at)| Land { number: (k + 1).to_string(), at, size: (long, wide) }).collect())
}

/// The letters of a row of balls, from 0 on: A to Y, then AA.
fn row_name(k: usize) -> String {
    let one = |i: usize| char::from(LETTERS[i % LETTERS.len()]).to_string();
    if k < LETTERS.len() { one(k) } else { one(k / LETTERS.len() - 1) + &one(k) }
}

/// The row and the column of a ball, both from 0 on: (1, 11) of "B12". None when the grid has no such place.
fn place(name: &str, rows: usize, columns: usize) -> Option<(usize, usize)> {
    let (row, column) = name.split_at(name.find(|c: char| c.is_ascii_digit())?);
    let row = (0..rows).find(|r| row_name(*r).eq_ignore_ascii_case(row))?;
    let column = column.parse::<usize>().ok().filter(|c| (1..=columns).contains(c))?;
    Some((row, column - 1))
}

/// Balls in rows and columns, without the places that have none.
fn balls(d: &Drawing, n: usize) -> Result<Vec<Land>, String> {
    let (rows, columns) = (d.count("rows", GRID)?, d.count("columns", GRID)?);
    let (pitch, wide) = (d.mm("pitch")?, d.mm("pad diameter")?);
    let find = |name: &str| place(name, rows, columns).ok_or_else(|| format!("{}: Without: \"{name}\" is not a place in a grid of {rows} rows and {columns} columns, A1 to {}{columns}. The letters I, O, Q, S, X and Z are not used", d.file, row_name(rows - 1)));
    let mut empty = BTreeSet::new();
    for given in d.text("without").split([' ', ';']).filter(|s| !s.is_empty()) {
        let (a, b) = given.split_once("..").unwrap_or((given, given));
        let (a, b) = (find(a)?, find(b)?);
        if a.0 > b.0 || a.1 > b.1 {
            return Err(format!("{}: Without: {given} has to go from the upper left place of a block to the lower right one", d.file));
        }
        empty.extend((a.0..=b.0).flat_map(|r| (a.1..=b.1).map(move |c| (r, c))));
    }
    // Both numbers are in the data sheet, so one that was read wrong is seen here.
    if rows * columns - empty.len() != n {
        return Err(format!("{}: {rows} rows and {columns} columns with {} empty places are {} balls, and Pins says {n}", d.file, empty.len(), rows * columns - empty.len()));
    }
    let (across, down) = ((columns - 1) as f64 * pitch, (rows - 1) as f64 * pitch);
    if across >= d.mm("body width")? || down >= d.mm("body length")? {
        return Err(format!("{}: the outer balls are {} mm apart across and {} mm down, and the body is not larger. Body width goes with Columns, Body length with Rows", d.file, mm(across), mm(down)));
    }
    let all = (0..rows).flat_map(|r| (0..columns).map(move |c| (r, c))).filter(|p| !empty.contains(p));
    Ok(all.map(|(r, c)| Land { number: format!("{}{}", row_name(r), c + 1), at: (c as f64 * pitch - across / 2., r as f64 * pitch - down / 2.), size: (wide, wide) }).collect())
}

/// A number of the file, in steps of 0.0001 mm.
fn mm(v: f64) -> String {
    let r = (v * 1e4).round() / 1e4;
    if r == 0. { "0".into() } else { r.to_string() }
}

fn text(name: &str, d: &Drawing, pads: &[Land]) -> Result<String, String> {
    let (body_l, body_w, room) = (d.mm("body length")?, d.mm("body width")?, d.mm("courtyard")?);
    let grid = d.text("kind").eq_ignore_ascii_case("bga");
    let hole = if d.text("kind").eq_ignore_ascii_case("row") { Some(d.mm("hole")?) } else { None };
    if hole.is_some_and(|h| pads.iter().any(|p| h >= p.size.0.min(p.size.1))) {
        return Err(format!("{}: the hole leaves no copper around it", d.file));
    }
    let corner = d.some("corner")?.unwrap_or(0.);
    if corner > 0.5 {
        return Err(format!("{}: Corner is at most 0.5 of the pad width", d.file));
    }
    let (bx, by) = (body_w / 2., body_l / 2.);
    let far = |of: &dyn Fn(&Land) -> f64, body: f64| pads.iter().map(of).fold(body, f64::max);
    let (px, py) = (far(&|p| p.at.0.abs() + p.size.0 / 2., bx), far(&|p| p.at.1.abs() + p.size.1 / 2., by));
    // Up to the next 0.01 mm, as KiCad's own library has it.
    let up = |v: f64| ((v + room) * 100. - 1e-6).ceil() / 100.;
    let (cx, cy) = (up(px), up(py));
    let line = |a: (f64, f64), b: (f64, f64), layer: &str, wide: f64| format!(" (fp_line (start {} {}) (end {} {}) (stroke (width {wide}) (type solid)) (layer \"{layer}\"))", mm(a.0), mm(a.1), mm(b.0), mm(b.1));
    let font = "(effects (font (size 1 1) (thickness 0.15)))";
    let source = d.text("source");
    let mut o = format!("(footprint {} (version 20240108) (generator \"voltage\") (layer \"F.Cu\")", quoted(name));
    if !source.is_empty() {
        o += &format!(" (descr {})", quoted(source));
    }
    o += &format!(" (property \"Reference\" \"REF**\" (at 0 {} 0) (layer \"F.SilkS\") {font}) (property \"Value\" {} (at 0 {} 0) (layer \"F.Fab\") {font})", mm(-cy - 1.), quoted(name), mm(cy + 1.));
    o += &format!(" (attr {})", if hole.is_some() { "through_hole" } else { "smd" });
    // The body, with its corner at pin 1 cut off.
    let cut = (body_l.min(body_w) / 4.).min(1.);
    let outline = [(-bx + cut, -by), (bx, -by), (bx, by), (-bx, by), (-bx, -by + cut)];
    for i in 0..5 {
        o += &line(outline[i], outline[(i + 1) % 5], "F.Fab", 0.1);
    }
    o += &format!(" (fp_rect (start {} {}) (end {} {}) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\"))", mm(-cx), mm(-cy), mm(cx), mm(cy));
    // A dot on the silkscreen beside pin 1, outside of every pad. Balls are under the body, so there it is beside the corner of A1.
    let first = &pads[0];
    let dot = if grid { (-bx - 0.3, -by) } else { (first.at.0 - first.size.0 / 2. - 0.3, first.at.1) };
    o += &format!(" (fp_circle (center {} {}) (end {} {}) (stroke (width 0.12) (type solid)) (fill solid) (layer \"F.SilkS\"))", mm(dot.0), mm(dot.1), mm(dot.0 + 0.1), mm(dot.1));
    for p in pads {
        let (kind, layers, drill) = match hole {
            Some(h) => ("thru_hole", "\"*.Cu\" \"*.Mask\"", format!(" (drill {})", mm(h))),
            None => ("smd", "\"F.Cu\" \"F.Paste\" \"F.Mask\"", String::new()),
        };
        let shape = match hole {
            Some(_) if p.number == "1" => "rect".to_string(),
            Some(_) if p.size.0 == p.size.1 => "circle".to_string(),
            Some(_) => "oval".to_string(),
            None if grid => "circle".to_string(),
            None if corner > 0. => "roundrect".to_string(),
            None => "rect".to_string(),
        };
        let round = if shape == "roundrect" { format!(" (roundrect_rratio {corner})") } else { String::new() };
        o += &format!(" (pad {} {kind} {shape} (at {} {}) (size {} {}){drill} (layers {layers}){round})", quoted(&p.number), mm(p.at.0), mm(p.at.1), mm(p.size.0), mm(p.size.1));
    }
    Ok(tidy(&(o + ")"), 0) + "\n")
}

/// The numbers of the pins of "LIBRARY.kicad_sym:NAME".
fn symbol_pins(given: &str) -> Result<BTreeSet<String>, String> {
    let (file, name) = given.rsplit_once(':').filter(|(f, _)| f.ends_with(".kicad_sym")).ok_or("--symbol is written LIBRARY.kicad_sym:NAME")?;
    let text = quarter_report::read_text(file, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{file} was not opened: {e}"))?;
    let root = parse(&text).map_err(|e| format!("{file} was not read: {e}"))?;
    let s = root.items().iter().find(|s| s.name() == "symbol" && s.at(1) == name).ok_or_else(|| format!("{file} has no symbol {name}"))?;
    if s.one("extends").is_some() {
        return Err(format!("{name} is derived from another symbol. Name that one"));
    }
    Ok(s.all("symbol").flat_map(|u| u.all("pin")).filter_map(|p| p.one("number")).flat_map(|n| crate::netlist::numbers(n.at(1))).collect())
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--symbol"])?;
    let [library, name, drawing] = files.as_slice() else { return Err(USAGE.into()) };
    if opts.json || !opts.to.is_empty() || !opts.company.is_empty() || !library.trim_end_matches('/').ends_with(".pretty") {
        return Err(USAGE.into());
    }
    if name.is_empty() || name.starts_with('.') || name.contains(['/', ':', '"', '\\', '*', '?', '<', '>', '|']) || name.contains(char::is_control) {
        return Err(format!("\"{name}\" is no name of a footprint"));
    }
    let d = Drawing::read(drawing)?;
    let pads = lands(&d)?;
    let made = text(name, &d, &pads)?;
    let pins = own.get("--symbol").map(|s| symbol_pins(s)).transpose()?;
    // Read back as a board would have it: every pad where the drawing has it.
    let board = crate::pcb::read(&format!("(kicad_pcb (version 20240108) {})", made.replacen("(layer \"F.Cu\")", "(layer \"F.Cu\") (at 0 0)", 1))).map_err(|e| format!("the footprint would not be read again, so nothing was written: {e}"))?;
    let back = &board.feet.first().ok_or("the footprint would not be read again, so nothing was written")?.pads;
    let near = |a: f64, b: f64| (a - b).abs() < 1e-4;
    let grid = d.text("kind").eq_ignore_ascii_case("bga");
    let same = back.len() == pads.len() && back.iter().zip(&pads).all(|(b, p)| b.number == p.number && near(b.mid.0, p.at.0) && near(b.mid.1, p.at.1) && near(b.size.0, p.size.0) && near(b.size.1, p.size.1) && (!grid || b.shape == "circle"));
    if !same {
        return Err("the footprint would not be read back as it was asked for, so nothing was written".into());
    }
    std::fs::create_dir_all(library).map_err(|e| format!("{library} was not made: {e}"))?;
    let to = Path::new(library).join(format!("{name}.kicad_mod"));
    let mut open = std::fs::OpenOptions::new();
    if opts.force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
    open.open(&to).and_then(|mut o| std::io::Write::write_all(&mut o, made.as_bytes())).map_err(|e| format!("{} was not written: {e}. A file that is there is replaced with --force only", to.display()))?;
    println!("Written: {}, {} pads, read back.", to.display(), pads.len());
    // What a person measures on the drawing.
    let x = |f: fn(f64, f64) -> f64, from: f64, s: f64| pads.iter().map(|p| p.at.0 + s * p.size.0 / 2.).fold(from, f);
    let y = |f: fn(f64, f64) -> f64, from: f64, s: f64| pads.iter().map(|p| p.at.1 + s * p.size.1 / 2.).fold(from, f);
    let (inf, low) = (f64::INFINITY, f64::NEG_INFINITY);
    println!("Copper from edge to edge: {} mm across, {} mm down. Compare it, the pitch and the numbers of the pads with the drawing in the data sheet.", mm(x(f64::max, low, 1.) - x(f64::min, inf, -1.)), mm(y(f64::max, low, 1.) - y(f64::min, inf, -1.)));
    if grid {
        println!("Seen from above, ball A1 is at the upper left. A drawing of the underside has it at the upper right.");
    }
    let Some(pins) = pins else { return Ok(0) };
    let numbers: BTreeSet<String> = pads.iter().map(|p| p.number.clone()).collect();
    let list = |v: Vec<&String>| crate::board_check::sorted(v.into_iter().cloned()).join(", ");
    let (without, spare): (Vec<&String>, Vec<&String>) = (pins.difference(&numbers).collect(), numbers.difference(&pins).collect());
    if without.is_empty() && spare.is_empty() {
        println!("[PASS]        Its pads have the numbers of the pins of {}.", own["--symbol"]);
        return Ok(0);
    }
    if !without.is_empty() {
        println!("[FAIL]        No pad for pin {} of {}.", list(without), own["--symbol"]);
    }
    if !spare.is_empty() {
        println!("[FAIL]        No pin of {} for pad {}.", own["--symbol"], list(spare));
    }
    Ok(3)
}
