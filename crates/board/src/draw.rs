//! The commands that change a drawing. Each is one line of words, and the window, the command line and an agent send the
//! same ones:
//!
//! ```text
//! place R at 101.6,50.8 rotate 90 value 10k    a symbol; also: mirror x|y, reference R7, footprint LIB:NAME, unit 2
//! place Device:R at 101.6,50.8                 the same from the library of an installed KiCad
//! power +3V3 at U1.VOUT                        a power symbol; PWR_FLAG marks a net as powered
//! wire R1.2 C1.1                               straight, with one corner; more positions give more corners
//! label SDA at 63.5,50.8                       a net label
//! no-connect J1.3                              a no-connect flag
//! junction 63.5,50.8
//! move R1 C1 by 2.54,0                         wires stay connected; also: move R1 to 101.6,50.8
//! rotate R1                                    90 degrees counterclockwise; also: rotate R1 180
//! rotate R1 180 anyway                         also when that changes the netlist; for move and mirror too
//! mirror Q1 y                                  y: left to right, x: top to bottom
//! value R1 4k7
//! reference R1 R10
//! footprint R1 Resistor_SMD:R_0603_1608Metric
//! delete R1
//! annotate                                     new references for R? and duplicates; "annotate all" begins at 1
//! ```
//!
//! The words of before are still read: turn for rotate, name for reference, number for annotate.
//!
//! A place is `x,y` in millimetres with y going down, or a pin: `U1.3`, `U1.VOUT`. A thing is called by its name on the
//! board, by the number it has in the file, or by a place that it stands at.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::ops::Range;

use crate::doc::Doc;
use crate::look::{Kind, Room, Thing, around, body, definition, grow, things, under};
use crate::node::{At, MM, Node, mm, parse, quoted};
use crate::parts::{self, EIGHT, SEVEN, Symbol, effects, property};
use crate::wired::{Lie, Wired, between, plain};

/// Pins and wires of nearly every KiCad drawing stand on a grid of 1.27 mm.
pub const GRID: i64 = 12_700;

#[derive(Debug, Clone, PartialEq)]
pub enum Spot {
    At(At),
    /// "U1.3" or "U1.VOUT".
    Pin(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Go {
    By(At),
    To(At),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// `unit` is the piece of a part that is drawn in several, such as one half of a double op amp.
    Place { part: String, at: Spot, turn: u8, flip: char, value: Option<String>, name: Option<String>, footprint: Option<String>, unit: u8 },
    Power { name: String, at: Spot, turn: u8 },
    Wire(Vec<Spot>),
    Label { name: String, at: Spot, turn: u8 },
    NoConnect(Spot),
    Junction(Spot),
    /// `anyway`: the person knows that it joins or parts nets.
    Move { what: Vec<String>, go: Go, anyway: bool },
    Turn { what: Vec<String>, quarters: u8, anyway: bool },
    Mirror { what: Vec<String>, axis: char, anyway: bool },
    Delete(Vec<String>),
    Value { what: String, to: String },
    Name { what: String, to: String },
    Footprint { what: String, to: String },
    Number { all: bool },
}

/// What a command did, for the person to read, and the things that are new.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Done {
    pub said: Vec<String>,
    /// Nets that it joined or parted, and nobody asked for that.
    pub wrong: Vec<String>,
    pub made: Vec<String>,
    /// It cut a wire on purpose, and said so.
    parted: bool,
}

// ---------- words

fn words(line: &str) -> Result<Vec<String>, String> {
    let (mut out, mut c) = (vec![], line.chars().peekable());
    while let Some(&x) = c.peek() {
        if x.is_whitespace() {
            c.next();
            continue;
        }
        let mut w = String::new();
        if x == '"' {
            c.next();
            loop {
                match c.next() {
                    None => return Err("closing quote missing".into()),
                    Some('"') => break,
                    Some('\\') => w.extend(c.next()),
                    Some(x) => w.push(x),
                }
            }
        } else {
            while let Some(x) = c.next_if(|x| !x.is_whitespace()) {
                w.push(x);
            }
        }
        out.push(w);
    }
    Ok(out)
}

fn word(s: &str) -> String {
    if s.is_empty() || s.contains([' ', '"', '\\', '\t', '\n']) { quoted(s) } else { s.into() }
}

fn place(s: &str) -> Option<At> {
    let (x, y) = s.split_once(',')?;
    let one = |v: &str| v.trim().parse::<f64>().ok().filter(|v| v.abs() < 1e5).map(|v| (v * MM).round() as i64);
    Some((one(x)?, one(y)?))
}

fn spot(s: &str) -> Result<Spot, String> {
    match place(s) {
        Some(p) => Ok(Spot::At(p)),
        None if s.split_once('.').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty()) => Ok(Spot::Pin(s.into())),
        None => Err(format!("{s} is not a position. Use x,y in mm, such as 101.6,50.8, or a pin, such as R1.2")),
    }
}

fn quarters(s: &str) -> Result<u8, String> {
    match s {
        "0" => Ok(0),
        "90" => Ok(1),
        "180" => Ok(2),
        "270" | "-90" => Ok(3),
        _ => Err(format!("{s} is not a valid rotation. Use 0, 90, 180 or 270")),
    }
}

fn axis(s: &str) -> Result<char, String> {
    match s {
        "x" => Ok('x'),
        "y" => Ok('y'),
        _ => Err(format!("{s} is not a valid mirror axis. Use x (top to bottom) or y (left to right)")),
    }
}

impl std::str::FromStr for Command {
    type Err = String;

    fn from_str(line: &str) -> Result<Command, String> {
        let w = words(line)?;
        let (verb, rest) = w.split_first().ok_or("no command given")?;
        // Commands that were written with the words of before go on working.
        let today = |w: &str| match w { "turn" => "rotate", "name" => "reference", "number" => "annotate", w => w }.to_string();
        let verb = &today(verb);
        let mut rest: Vec<&str> = rest.iter().map(String::as_str).collect();
        let anyway = matches!(verb.as_str(), "move" | "rotate" | "mirror") && rest.last() == Some(&"anyway");
        if anyway {
            rest.pop();
        }
        let need = |n: usize, how: &str| if rest.len() < n { Err(format!("{verb} is incomplete. Syntax: {how}")) } else { Ok(()) };
        // "R at 10,20 turn 90": what comes before the first of these words, and then pairs.
        let pairs = |from: usize, known: &[&str]| -> Result<BTreeMap<String, String>, String> {
            let mut out = BTreeMap::new();
            for p in rest[from..].chunks(2) {
                let key = today(p[0]);
                if !known.contains(&key.as_str()) {
                    return Err(format!("{verb} has no option {:?}. Options: {}", p[0], known.join(", ")));
                }
                let v = p.get(1).ok_or(format!("{key} needs a value"))?;
                if out.insert(key.clone(), v.to_string()).is_some() {
                    return Err(format!("{key} is given twice"));
                }
            }
            Ok(out)
        };
        let what = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        Ok(match verb.as_str() {
            "place" => {
                need(3, "place SYMBOL at POSITION")?;
                let p = pairs(1, &["at", "rotate", "mirror", "value", "reference", "footprint", "unit"])?;
                let get = |k: &str| p.get(k).cloned();
                Command::Place { part: rest[0].into(), at: spot(p.get("at").ok_or("position missing. Use: at X,Y or at PIN")?)?, turn: p.get("rotate").map_or(Ok(0), |t| quarters(t))?, flip: p.get("mirror").map_or(Ok(' '), |t| axis(t))?, value: get("value"), name: get("reference"), footprint: get("footprint"), unit: p.get("unit").map_or(Ok(1), |u| u.parse().ok().filter(|u| (1..=99).contains(u)).ok_or(format!("{u} is not a unit number. Use 1, 2 and so on")))? }
            }
            "power" | "label" => {
                need(3, &format!("{verb} NAME at POSITION"))?;
                let p = pairs(1, &["at", "rotate"])?;
                let (name, at, turn) = (rest[0].to_string(), spot(p.get("at").ok_or(format!("position missing. Use: at X,Y or at PIN"))?)?, p.get("rotate").map_or(Ok(0), |t| quarters(t))?);
                if verb == "power" { Command::Power { name, at, turn } } else { Command::Label { name, at, turn } }
            }
            "wire" => {
                need(2, "wire POSITION POSITION")?;
                Command::Wire(rest.iter().map(|s| spot(s)).collect::<Result<_, _>>()?)
            }
            "no-connect" | "junction" => {
                need(1, &format!("{verb} POSITION"))?;
                if rest.len() > 1 {
                    return Err(format!("{verb} takes one position"));
                }
                let at = spot(rest[0])?;
                if verb == "junction" { Command::Junction(at) } else { Command::NoConnect(at) }
            }
            "move" => {
                need(3, "move ITEM by X,Y, or move ITEM to X,Y")?;
                let (head, tail) = rest.split_at(rest.len() - 2);
                let to = place(tail[1]).ok_or(format!("{} is not a position in mm. Use x,y", tail[1]))?;
                let go = match tail[0] { "by" => Go::By(to), "to" => Go::To(to), o => return Err(format!("move needs by or to, not {o}")) };
                Command::Move { what: what(head), go, anyway }
            }
            "rotate" => {
                need(1, "rotate ITEM, or rotate ITEM 180")?;
                let last = quarters(rest[rest.len() - 1]).ok().filter(|_| rest.len() > 1);
                Command::Turn { what: what(&rest[..rest.len() - usize::from(last.is_some())]), quarters: last.unwrap_or(1), anyway }
            }
            "mirror" => {
                need(2, "mirror ITEM x, or mirror ITEM y")?;
                Command::Mirror { axis: axis(rest[rest.len() - 1])?, what: what(&rest[..rest.len() - 1]), anyway }
            }
            "delete" => {
                need(1, "delete ITEM")?;
                Command::Delete(what(&rest))
            }
            "value" | "reference" | "footprint" => {
                need(2, &format!("{verb} ITEM TEXT"))?;
                if rest.len() > 2 {
                    return Err(format!("{verb} takes one item and one text. Put a text with spaces in quotes"));
                }
                let (what, to) = (rest[0].to_string(), rest[1].to_string());
                match verb.as_str() { "value" => Command::Value { what, to }, "reference" => Command::Name { what, to }, _ => Command::Footprint { what, to } }
            }
            "annotate" => match rest[..] {
                [] => Command::Number { all: false },
                ["all"] => Command::Number { all: true },
                _ => return Err("annotate takes no option except all".into()),
            },
            _ => return Err(format!("unknown command {verb}. Commands: place, power, wire, label, no-connect, junction, move, rotate, mirror, delete, value, reference, footprint and annotate")),
        })
    }
}

impl fmt::Display for Spot {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Spot::At(p) => write!(f, "{},{}", mm(p.0), mm(p.1)),
            Spot::Pin(p) => f.write_str(&word(p)),
        }
    }
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let turned = |t: u8| if t == 0 { String::new() } else { format!(" rotate {}", u32::from(t) * 90) };
        let all = |w: &[String]| w.iter().map(|w| word(w)).collect::<Vec<_>>().join(" ");
        let known = |a: &bool| if *a { " anyway" } else { "" };
        match self {
            Command::Place { part, at, turn, flip, value, name, footprint, unit } => {
                write!(f, "place {} at {at}{}", word(part), turned(*turn))?;
                if *flip != ' ' {
                    write!(f, " mirror {flip}")?;
                }
                for (k, v) in [("value", value), ("reference", name), ("footprint", footprint)] {
                    if let Some(v) = v {
                        write!(f, " {k} {}", word(v))?;
                    }
                }
                if *unit != 1 {
                    write!(f, " unit {unit}")?;
                }
                Ok(())
            }
            Command::Power { name, at, turn } => write!(f, "power {} at {at}{}", word(name), turned(*turn)),
            Command::Label { name, at, turn } => write!(f, "label {} at {at}{}", word(name), turned(*turn)),
            Command::Wire(p) => write!(f, "wire {}", p.iter().map(Spot::to_string).collect::<Vec<_>>().join(" ")),
            Command::NoConnect(at) => write!(f, "no-connect {at}"),
            Command::Junction(at) => write!(f, "junction {at}"),
            Command::Move { what, go: Go::By(p), anyway } => write!(f, "move {} by {},{}{}", all(what), mm(p.0), mm(p.1), known(anyway)),
            Command::Move { what, go: Go::To(p), anyway } => write!(f, "move {} to {},{}{}", all(what), mm(p.0), mm(p.1), known(anyway)),
            Command::Turn { what, quarters, anyway } => write!(f, "rotate {} {}{}", all(what), u32::from(*quarters) * 90, known(anyway)),
            Command::Mirror { what, axis, anyway } => write!(f, "mirror {} {axis}{}", all(what), known(anyway)),
            Command::Delete(what) => write!(f, "delete {}", all(what)),
            Command::Value { what, to } => write!(f, "value {} {}", word(what), word(to)),
            Command::Name { what, to } => write!(f, "reference {} {}", word(what), word(to)),
            Command::Footprint { what, to } => write!(f, "footprint {} {}", word(what), word(to)),
            Command::Number { all } => f.write_str(if *all { "annotate all" } else { "annotate" }),
        }
    }
}

// ---------- finding a way for a wire

/// What a new wire has to look out for: places that belong to a net, wires, and the bodies of parts.
#[derive(Default)]
struct Field {
    spots: Vec<(At, usize)>,
    runs: Vec<(At, At, usize)>,
    bodies: Vec<Room>,
}

fn level(a: At, b: At) -> bool {
    a.0 == b.0 || a.1 == b.1
}

fn on(p: At, a: At, b: At) -> bool {
    p == a || p == b || between(p, a, b)
}

/// Two straight pieces lie on the same line, upright or level.
fn on_one_line(a: At, b: At, p: At, q: At) -> bool {
    a.0 == b.0 && [p.0, q.0] == [a.0; 2] || a.1 == b.1 && [p.1, q.1] == [a.1; 2]
}

/// A straight piece goes through the inside of a room.
fn crosses(a: At, b: At, r: Room) -> bool {
    a.0.min(b.0) < r.1.0 - 1 && a.0.max(b.0) > r.0.0 + 1 && a.1.min(b.1) < r.1.1 - 1 && a.1.max(b.1) > r.0.1 + 1
}

impl Field {
    fn of(w: &Wired, things: &[Thing], root: &Node) -> Field {
        let mut f = Field::default();
        for u in w.units.iter().chain(&w.signs) {
            f.spots.extend(u.pins.iter().map(|p| (p.at, p.net)));
        }
        f.spots.extend(w.labels.iter().map(|l| (l.at, l.net)).chain(w.doors.iter().map(|d| (d.1, d.2))));
        f.runs = w.wires.iter().map(|x| (x.from, x.to, x.net)).collect();
        f.bodies = things.iter().filter(|t| matches!(t.kind, Kind::Part | Kind::Sign)).filter_map(|t| solid(root, &t.id)).collect();
        f.bodies.extend(things.iter().filter(|t| t.kind == Kind::Sheet).map(|t| t.room));
        f
    }

    /// How bad a way is: what it would join by mistake first, then the parts it goes through, then its corners.
    fn cost(&self, p: &[At], own: &[usize]) -> (usize, usize, usize) {
        let (first, last) = (p[0], p[p.len() - 1]);
        let alien = |n: usize| !own.contains(&n);
        let mut wrong = self.spots.iter().filter(|(q, n)| alien(*n) && *q != first && *q != last && p.windows(2).any(|s| on(*q, s[0], s[1]))).count();
        for (a, b, _) in self.runs.iter().filter(|r| alien(r.2)) {
            wrong += p[1..p.len() - 1].iter().filter(|c| on(**c, *a, *b)).count();
            wrong += [a, b].into_iter().filter(|q| **q != first && **q != last && p.windows(2).any(|s| on(**q, s[0], s[1]))).count();
        }
        let through = self.bodies.iter().map(|r| p.windows(2).filter(|s| crosses(s[0], s[1], *r)).count()).sum();
        (wrong, through, p.len())
    }

    /// From one place to another, straight where it can be and else with one corner. Only when that would touch another
    /// net or go through a part it takes one corner more.
    fn way(&self, a: At, b: At, flat_first: bool, own: &[usize]) -> Vec<At> {
        let mut all: Vec<Vec<At>> = vec![];
        if level(a, b) {
            all.push(vec![a, b]);
        } else {
            let (flat, steep) = (vec![a, (b.0, a.1), b], vec![a, (a.0, b.1), b]);
            all.extend(if flat_first { [flat, steep] } else { [steep, flat] });
        }
        let mid = |x: i64, y: i64| (x + y).div_euclid(2 * GRID) * GRID;
        let near = |x: i64, y: i64| [mid(x, y)].into_iter().chain([2, -2, 4, -4, 1, -1, 6, -6].into_iter().flat_map(move |k| [x + k * GRID, y + k * GRID])).collect::<Vec<_>>();
        for x in near(a.0, b.0) {
            all.push(vec![a, (x, a.1), (x, b.1), b]);
        }
        for y in near(a.1, b.1) {
            all.push(vec![a, (a.0, y), (b.0, y), b]);
        }
        let mut best = all.into_iter().map(|mut p| { p.dedup(); p }).filter(|p| p.len() > 1).enumerate().min_by_key(|(i, p)| (self.cost(p, own), *i)).map_or(vec![a, b], |p| p.1);
        if self.cost(&best, own).0 > 0 && let Some(p) = self.maze(a, b, own) {
            best = p;
        }
        // Three places in a row are one piece.
        let mut i = 1;
        while i + 1 < best.len() {
            if between(best[i], best[i - 1], best[i + 1]) { _ = best.remove(i) } else { i += 1 }
        }
        best
    }
}

impl Field {
    /// Looks for a way over the grid, step by step, where no simple one is free. It may cross a wire of another net, but
    /// not turn on it, run along it, or touch one of its ends.
    fn maze(&self, a: At, b: At, own: &[usize]) -> Option<Vec<At>> {
        const ROOM: i64 = 16;
        if [a.0 - b.0, a.1 - b.1].iter().any(|d| d % GRID != 0 || d.abs() > 120 * GRID) {
            return None;
        }
        let (low, high) = ((a.0.min(b.0) - ROOM * GRID, a.1.min(b.1) - ROOM * GRID), (a.0.max(b.0) + ROOM * GRID, a.1.max(b.1) + ROOM * GRID));
        let alien = |n: usize| !own.contains(&n);
        let taken: BTreeSet<At> = self.spots.iter().filter(|s| alien(s.1)).map(|s| s.0).chain(self.runs.iter().filter(|r| alien(r.2)).flat_map(|r| [r.0, r.1])).filter(|p| *p != a && *p != b).collect();
        let runs: Vec<(At, At)> = self.runs.iter().filter(|r| alien(r.2)).map(|r| (r.0, r.1)).collect();
        // The wire that goes through a place, and whether it is level there.
        let mut under: HashMap<At, [bool; 2]> = HashMap::new();
        for (p, q) in runs.iter().filter(|(p, q)| level(*p, *q) && p != q) {
            let flat = p.1 == q.1;
            let (mut x, to) = if flat { (p.0.min(q.0).max(low.0), p.0.max(q.0).min(high.0)) } else { (p.1.min(q.1).max(low.1), p.1.max(q.1).min(high.1)) };
            // From the first place that lies on the grid of this wire.
            x += (if flat { a.0 - x } else { a.1 - x }).rem_euclid(GRID);
            while x <= to {
                under.entry(if flat { (x, p.1) } else { (p.0, x) }).or_default()[usize::from(flat)] = true;
                x += GRID;
            }
        }
        let ways = [(GRID, 0), (0, GRID), (-GRID, 0), (0, -GRID)];
        let mut far: HashMap<(At, usize), (i64, Option<(At, usize)>)> = HashMap::new();
        let mut next = std::collections::BinaryHeap::new();
        for d in 0..4 {
            far.insert((a, d), (0, None));
            next.push(std::cmp::Reverse((0, a, d)));
        }
        while let Some(std::cmp::Reverse((cost, p, d))) = next.pop() {
            if p == b {
                let mut way = vec![p];
                let mut at = (p, d);
                while let Some((_, Some(from))) = far.get(&at) {
                    way.push(from.0);
                    at = *from;
                }
                way.reverse();
                way.dedup();
                return Some(way);
            }
            if far[&(p, d)].0 < cost {
                continue;
            }
            let here = if p == a { [false; 2] } else { under.get(&p).copied().unwrap_or_default() };
            for (e, by) in ways.iter().enumerate() {
                let q = (p.0 + by.0, p.1 + by.1);
                if (e + 2) % 4 == d && p != a || e != d && here != [false; 2] || taken.contains(&q) || q.0 < low.0 || q.1 < low.1 || q.0 > high.0 || q.1 > high.1 {
                    continue;
                }
                let there = if q == b { [false; 2] } else { under.get(&q).copied().unwrap_or_default() };
                if there[usize::from(e % 2 == 0)] {
                    continue;
                }
                let through = self.bodies.iter().any(|r| crosses(p, q, *r));
                let more = cost + 1 + if e != d && p != a { 6 } else { 0 } + if there != [false; 2] { 3 } else { 0 } + if through { 40 } else { 0 };
                if far.get(&(q, e)).is_none_or(|f| more < f.0) {
                    far.insert((q, e), (more, Some((p, d))));
                    next.push(std::cmp::Reverse((more, q, e)));
                }
            }
        }
        None
    }
}

/// Two rooms have something in common.
fn meet(a: Room, b: Room) -> bool {
    a.0.0 < b.1.0 && b.0.0 < a.1.0 && a.0.1 < b.1.1 && b.0.1 < a.1.1
}

/// The pins of one symbol on the sheet, each from the end that a wire meets to the body.
fn legs(root: &Node, id: &str) -> Vec<(At, At)> {
    let Some((n, (def, unit, style))) = Doc::thing(root, id).and_then(|n| Some((n, definition(root, n)?))) else { return vec![] };
    let lie = Lie::of(n);
    crate::wired::pieces(def, unit, style).flat_map(|p| p.all("pin")).map(|p| {
        let (at, long) = (p.spot(), p.one("length").map_or(0, |l| l.step(1)));
        let (x, y) = match p.one("at").map_or(0, |a| a.num(3) as i64) { 90 => (0, long), 180 => (-long, 0), 270 => (0, -long), _ => (long, 0) };
        (lie.on(at), lie.on((at.0 + x, at.1 + y)))
    }).collect()
}

/// The body of one symbol on the sheet.
fn solid(root: &Node, id: &str) -> Option<Room> {
    let n = Doc::thing(root, id)?;
    let (def, unit, style) = definition(root, n)?;
    body(def, unit, style, Lie::of(n))
}

// ---------- writing

fn at_text(p: At) -> String {
    format!("{} {}", mm(p.0), mm(p.1))
}

/// Where the name and the value of a symbol stand so that they can be read, and on which side of their place.
/// A sign shows only its value, behind its picture.
fn beside(def: &Node, unit: i64, style: i64, lie: Lie, sign: bool) -> [(At, &'static str); 2] {
    let pins: Vec<At> = crate::wired::pieces(def, unit, style).flat_map(|p| p.all("pin")).map(|p| lie.on(p.spot())).collect();
    let b = body(def, unit, style, lie).or_else(|| around(pins.iter().copied())).unwrap_or((lie.at, lie.at));
    let mid = ((b.0.0 + b.1.0) / 2, (b.0.1 + b.1.1) / 2);
    if sign {
        let away = (mid.0 - lie.at.0, mid.1 - lie.at.1);
        let to = if away.0.abs() > away.1.abs() {
            if away.0 > 0 { ((b.1.0 + 6_350, lie.at.1), "left") } else { ((b.0.0 - 6_350, lie.at.1), "right") }
        } else if away.1 > 0 {
            ((lie.at.0, b.1.1 + 15_240), "")
        } else {
            ((lie.at.0, b.0.1 - 13_970), "")
        };
        return [(lie.at, ""), to];
    }
    let (left, right) = (pins.iter().any(|p| p.0 < b.0.0), pins.iter().any(|p| p.0 > b.1.0));
    let tops = pins.iter().filter(|p| p.1 < b.0.1).map(|p| p.0).max();
    let row = (mid.1 as f64 / GRID as f64).round() as i64 * GRID;
    let above = |x: i64, side| [((x, b.0.1 - 3 * GRID), side), ((x, b.0.1 - GRID), side)];
    if !right {
        [((b.1.0 + GRID, row - GRID), "left"), ((b.1.0 + GRID, row + GRID), "left")]
    } else if !left {
        // Its pins look to the right, so the texts stand at the left.
        [((b.0.0 - GRID, row - GRID), "right"), ((b.0.0 - GRID, row + GRID), "right")]
    } else {
        // Above it, and beside the pins that go up there.
        tops.map_or_else(|| above(mid.0, ""), |x| above(x + GRID, "left"))
    }
}

/// The place and the side of a text as the file wants them: both are turned with the symbol.
fn written(lie: Lie, (at, side): (At, &'static str)) -> (String, &'static str) {
    let turned = matches!(lie.turn, 1 | 2) ^ (lie.flip == 'y');
    let side = match side { "left" if turned => "right", "right" if turned => "left", s => s };
    (format!("{} {}", at_text(at), if lie.turn % 2 == 1 { 90 } else { 0 }), side)
}

/// "R" of "R12" and of "R?".
fn letters(name: &str) -> &str {
    name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '?')
}

/// A name for a part: letters, and a number or a question mark behind them.
fn fits(n: &str) -> Result<(), String> {
    if letters(n).is_empty() || letters(n) == n || n.chars().any(|c| c.is_whitespace() || c.is_control() || "\"#".contains(c)) {
        return Err(format!("{n:?} is not a valid reference designator. Use letters and a number, such as R1"));
    }
    Ok(())
}

/// What a name of a net may not hold, and how KiCad writes a stroke in it.
fn net_name(name: &str) -> Result<String, String> {
    if name.is_empty() || name.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!("{name:?} is not a valid net name. It is empty or contains a space"));
    }
    Ok(name.replace('/', "{slash}"))
}

/// The first three changes of a netlist in words, and how many more there are.
pub fn few(all: &[String]) -> String {
    let more = match all.len().saturating_sub(3) { 0 => String::new(), 1 => " and 1 more netlist change.".into(), n => format!(" and {n} more netlist changes.") };
    all.iter().take(3).cloned().collect::<Vec<_>>().join(" ") + &more
}

/// What a command may do to the nets that are there: join these, and part some.
struct Expected {
    joins: BTreeSet<usize>,
    parts: bool,
}

impl Expected {
    /// Nothing for the commands that look after their nets themselves, and for new names of nets, which are for that.
    fn of(d: &Doc, w: &Wired, c: &Command) -> Option<Expected> {
        let here = |s: &Spot| d.spot(s).map(|p| nets_at(w, p)).unwrap_or_default();
        let first = |s: &Spot| here(s).into_iter().next();
        // By the names that stand there, for the name of a net has the path of its sheet before it, and can have strokes.
        let named = |n: &str| w.labels.iter().filter(|l| l.name == n).map(|l| l.net).chain(w.signs.iter().filter(|s| s.value == n).flat_map(|s| s.pins.iter().map(|p| p.net))).collect::<Vec<_>>();
        Some(match c {
            Command::Move { .. } | Command::Turn { .. } | Command::Mirror { .. } => return None,
            Command::Value { what, .. } | Command::Name { what, .. } if d.named(what).is_ok_and(|t| t.iter().any(|t| t.kind != Kind::Part)) => return None,
            Command::Wire(p) => Expected { joins: p.iter().filter_map(first).collect(), parts: false },
            Command::Power { name, at, .. } | Command::Label { name, at, .. } => Expected { joins: first(at).into_iter().chain(named(name)).collect(), parts: false },
            Command::Junction(at) => Expected { joins: here(at).into_iter().collect(), parts: false },
            Command::Delete(what) => Expected { joins: BTreeSet::new(), parts: d.called(what).is_ok_and(|ids| things(&d.root()).iter().any(|t| ids.contains(&t.id) && t.kind != Kind::Part)) },
            _ => Expected { joins: BTreeSet::new(), parts: false },
        })
    }
}

/// The nets at a place: that of a pin or a name first, and then those of the wires there.
fn nets_at(w: &Wired, p: At) -> Vec<usize> {
    let mut v: Vec<usize> = w.units.iter().chain(&w.signs).flat_map(|u| &u.pins).filter(|q| q.at == p).map(|q| q.net).chain(w.labels.iter().filter(|l| l.at == p).map(|l| l.net)).chain(w.doors.iter().filter(|d| d.1 == p).map(|d| d.2)).chain(w.wires.iter().filter(|x| on(p, x.from, x.to)).map(|x| x.net)).collect();
    let mut seen = BTreeSet::new();
    v.retain(|n| seen.insert(*n));
    v
}

/// One of the ways to take wires along. They are tried in turn until one joins and parts nothing.
#[derive(Debug, Clone, Copy, Default)]
struct How {
    /// A wire ends where it meets its own net.
    short: bool,
    /// The places are done in the other order.
    last: bool,
    /// A wire is led anew from the next place that holds it, and not only from its last corner.
    deep: bool,
}

impl Doc {
    /// Does one command. When it cannot, it says why, and nothing has changed.
    pub fn run(&mut self, c: &Command) -> Result<Done, String> {
        self.step(&c.to_string(), |d| {
            let before = d.wired();
            let may = Expected::of(d, &before, c);
            let mut done = d.act(c)?;
            // Whatever the command is: nets that it joined or parted beside what it is for are told.
            if done.wrong.is_empty() && let Some(may) = may {
                let parted = done.parted;
                done.wrong = changed(&before, &d.wired()).into_iter().filter(|x| if x.parted { !parted && !may.parts } else { !(may.joins.contains(&x.nets.0) && may.joins.contains(&x.nets.1)) }).map(|x| x.text).collect();
            }
            Ok(done)
        })
    }

    /// Reads a command from one line and does it.
    pub fn say(&mut self, line: &str) -> Result<Done, String> {
        self.run(&line.parse()?)
    }

    fn act(&mut self, c: &Command) -> Result<Done, String> {
        match c {
            Command::Place { part, at, turn, flip, value, name, footprint, unit } => {
                let at = self.spot(at)?;
                let symbol = parts::symbol_named(part, self.version())?;
                self.put(&symbol, Lie { at, turn: *turn, flip: *flip }, *unit, value.as_deref(), name.as_deref(), footprint.as_deref())
            }
            Command::Power { name, at, turn } => {
                let at = self.spot(at)?;
                let symbol = parts::sign(name, self.version())?;
                self.put(&symbol, Lie { at, turn: *turn, flip: ' ' }, 1, None, None, None)
            }
            Command::Wire(p) => self.wire(p),
            Command::Label { name, at, turn } => {
                let (at, name) = (self.spot(at)?, net_name(name)?);
                let side = if *turn >= 2 { "right bottom" } else { "left bottom" };
                let id = self.id();
                self.add(&[format!("(label {} (at {} {}) {} {id})", quoted(&name), at_text(at), u32::from(*turn) * 90, effects(false, side, self.version()))])?;
                Ok(Done { made: vec![number_of(&id)], said: off_grid(&[at]), ..Done::default() })
            }
            Command::NoConnect(s) | Command::Junction(s) => {
                let at = self.spot(s)?;
                let (kind, name) = if matches!(c, Command::Junction(_)) { (Kind::Dot, "junction") } else { (Kind::Cross, "no-connect flag") };
                if things(&self.root()).iter().any(|t| t.kind == kind && t.at == at) {
                    return Err(format!("{s} already has a {name}"));
                }
                let id = self.id();
                let (list, look) = if kind == Kind::Dot { ("junction", " (diameter 0) (color 0 0 0 0)") } else { ("no_connect", "") };
                self.add(&[format!("({list} (at {}){look} {id})", at_text(at))])?;
                Ok(Done { made: vec![number_of(&id)], said: off_grid(&[at]), ..Done::default() })
            }
            Command::Move { what, go, anyway } => {
                let ids = self.called(what)?;
                let by = match go {
                    Go::By(p) => *p,
                    Go::To(p) => {
                        let [id] = &ids[..] else { return Err("move to works on one item. For several, use by: move R1 R2 by 2.54,0".into()) };
                        let at = things(&self.root()).iter().find(|t| t.id == *id).map_or(*p, |t| t.at);
                        (p.0 - at.0, p.1 - at.1)
                    }
                };
                self.carry(&ids, &|p| (p.0 + by.0, p.1 + by.1), &|l| l, &|a| a, *anyway)
            }
            Command::Turn { what, quarters, anyway } => {
                // All quarters at once: what lies between begin and end must not touch anything.
                let (ids, m) = self.middle(what)?;
                let times = |n: u8| 0..n % 4;
                self.carry(&ids, &|p| times(*quarters).fold(p, |p, _| (m.0 + (p.1 - m.1), m.1 - (p.0 - m.0))), &|l| times(*quarters).fold(l, |l, _| l.turned()), &|a| (a + 90 * i64::from(*quarters)) % 360, *anyway)
            }
            Command::Mirror { what, axis, anyway } => {
                let (ids, m) = self.middle(what)?;
                let x = *axis == 'x';
                self.carry(&ids, &|p| if x { (p.0, 2 * m.1 - p.1) } else { (2 * m.0 - p.0, p.1) }, &|l| l.flipped(*axis), &|a| if x == (a % 180 == 90) { (a + 180) % 360 } else { a }, *anyway)
            }
            Command::Delete(what) => {
                let ids = self.called(what)?;
                self.delete(&ids)
            }
            Command::Value { what, to } => self.each(what, |d, t| d.revalue(t, to)),
            Command::Name { what, to } => {
                let all = self.named(what)?;
                let parts = all.iter().all(|t| t.kind == Kind::Part);
                if parts {
                    fits(to)?;
                }
                if let Some(o) = things(&self.root()).iter().find(|t| parts && t.name == *to && !to.ends_with('?') && !all.iter().any(|a| a.name == *to || a.id == t.id)) {
                    return Err(format!("reference {} is already in use ({} at {},{})", to, o.value, mm(o.at.0), mm(o.at.1)));
                }
                self.each(what, |d, t| d.rename(t, to))
            }
            Command::Footprint { what, to } => self.each(what, |d, t| {
                if t.kind != Kind::Part {
                    return Err("only a component has a footprint".into());
                }
                d.set(&t.id, "Footprint", to)
            }),
            Command::Number { all } => self.number(*all),
        }
    }

    /// Gives parts their references in one step that undo takes back whole. For annotate: the pieces of one chip share a
    /// reference, so a name that another piece has is allowed here. `new` is the id of a part and its new reference.
    pub fn number_parts(&mut self, said: &str, new: &[(String, String)]) -> Result<(), String> {
        self.step(said, |d| {
            for (id, to) in new {
                fits(to)?;
                let t = things(&d.root()).into_iter().find(|t| t.kind == Kind::Part && t.id == *id).ok_or("item not found")?;
                d.rename_symbol(&t, to)?;
            }
            Ok(())
        })
    }

    /// Runs over all pieces that a name stands for: an op amp with two halves is drawn twice.
    fn each(&mut self, what: &str, run: impl Fn(&mut Doc, &Thing) -> Result<(), String>) -> Result<Done, String> {
        for t in self.named(what)? {
            run(self, &t)?;
        }
        Ok(Done::default())
    }

    fn named(&self, what: &str) -> Result<Vec<Thing>, String> {
        let ids = self.called(&[what.to_string()])?;
        Ok(things(&self.root()).into_iter().filter(|t| ids.contains(&t.id)).collect())
    }

    /// The things that are called by these words.
    pub fn called(&self, what: &[String]) -> Result<Vec<String>, String> {
        let root = self.root();
        let all = things(&root);
        let mut out: Vec<String> = vec![];
        for w in what {
            let mut found: Vec<&Thing> = all.iter().filter(|t| t.id == *w).collect();
            if found.is_empty() {
                found = all.iter().filter(|t| matches!(t.kind, Kind::Part | Kind::Sign) && t.name == *w).collect();
            }
            if let (true, Some(p)) = (found.is_empty(), place(w)) {
                found = under(&all, p, 0).into_iter().collect();
            }
            if found.is_empty() {
                return Err(format!("{w} not found in this schematic"));
            }
            if w.ends_with('?') && found.len() > 1 {
                return Err(format!("{} components have the reference {w}. Run annotate first, or select one by its position", found.len()));
            }
            for t in found {
                if !out.contains(&t.id) {
                    out.push(t.id.clone());
                }
            }
        }
        Ok(out)
    }

    /// The place that a command means.
    pub fn spot(&self, s: &Spot) -> Result<At, String> {
        let name = match s {
            Spot::At(p) => return Ok(*p),
            Spot::Pin(p) => p,
        };
        let w = self.wired();
        let (part, pin) = name.split_once('.').ok_or("write a pin as R1.2")?;
        let units: Vec<_> = w.units.iter().chain(&w.signs).filter(|u| u.name == part).collect();
        if units.is_empty() {
            return Err(format!("{part} not found in this schematic"));
        }
        let pins = || units.iter().flat_map(|u| &u.pins);
        if let Some(p) = pins().find(|p| p.number == pin) {
            return Ok(p.at);
        }
        let by: BTreeSet<At> = pins().filter(|p| p.name.eq_ignore_ascii_case(pin)).map(|p| p.at).collect();
        match by.len() {
            1 => Ok(*by.first().expect("one")),
            0 => Err(format!("{part} has no pin {pin}. Pins: {}", pins().map(|p| if matches!(p.name.as_str(), "" | "~") { p.number.clone() } else { format!("{} ({})", p.number, p.name) }).collect::<Vec<_>>().join(", "))),
            n => Err(format!("{n} pins of {part} have the name {pin}. Use the pin number")),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, symbol: &Symbol, lie: Lie, unit: u8, value: Option<&str>, name: Option<&str>, footprint: Option<&str>) -> Result<Done, String> {
        let version = self.version();
        if self.is_old() && self.root().one("symbol_instances").is_none() {
            return Err("KiCad 6 stores reference designators in the root sheet, and this is a subsheet. Save the project in KiCad 7 or later first".into());
        }
        self.learn(&symbol.name, &symbol.text)?;
        let root = self.root();
        let def = root.one("lib_symbols").and_then(|l| l.items().iter().find(|s| s.name() == "symbol" && s.at(1) == symbol.name)).ok_or("could not add the symbol to the file")?;
        let units = def.all("symbol").filter_map(|s| s.at(1).rsplitn(3, '_').nth(1)?.parse::<u8>().ok()).max().unwrap_or(1).max(1);
        if unit > units {
            return Err(format!("{} has {units} {}. Unit {unit} does not exist", symbol.name, if units == 1 { "unit" } else { "units" }));
        }
        let sign = def.one("power").is_some();
        let letter = letters(&def.field(&["Reference"])).to_string();
        let all = things(&root);
        let lie = if sign && lie.turn == 0 { self.room_for(&root, &all, def, lie) } else { lie };
        let name = match name {
            Some(n) => {
                fits(n)?;
                // Another piece of the same part has its name.
                let piece = |t: &Thing| t.symbol == symbol.name && Doc::thing(&root, &t.id).and_then(|n| n.one("unit")).is_some_and(|u| u.at(1) != unit.to_string());
                if all.iter().any(|t| t.name == n && !piece(t)) && !n.ends_with('?') {
                    return Err(format!("reference {n} is already in use"));
                }
                n.to_string()
            }
            None => free(&letter, &all.iter().map(|t| t.name.as_str()).collect()),
        };
        // A further piece is the same part in the parts list.
        let first = all.iter().find(|t| t.name == name && t.symbol == symbol.name);
        let value = value.map_or_else(|| first.map_or_else(|| def.field(&["Value"]), |t| t.value.clone()), String::from);
        let footprint = footprint.map_or_else(|| first.map_or_else(|| def.field(&["Footprint"]), |t| t.footprint.clone()), String::from);
        let there: BTreeSet<u8> = all.iter().filter(|t| t.name == name && t.symbol == symbol.name).filter_map(|t| Doc::thing(&root, &t.id)?.one("unit")?.at(1).parse().ok()).chain([unit]).collect();
        let left: Vec<(u8, bool)> = (1..=units).filter(|u| !there.contains(u)).map(|u| (u, crate::wired::pieces(def, i64::from(u), 1).flat_map(|p| p.all("pin")).any(|p| p.at(1) == "power_in"))).collect();
        let spots = beside(def, i64::from(unit), 1, lie, sign);
        let mut t = format!("(symbol (lib_id {}) (at {} {})", quoted(&symbol.name), at_text(lie.at), u32::from(lie.turn) * 90);
        if lie.flip != ' ' {
            t += &format!(" (mirror {})", lie.flip);
        }
        let id = self.id();
        t += &format!(" (unit {unit})");
        t += if version >= EIGHT { " (exclude_from_sim no)" } else { "" };
        t += " (in_bom yes) (on_board yes)";
        t += if version >= SEVEN { " (dnp no)" } else { "" };
        t += if version >= EIGHT { " (fields_autoplaced yes)" } else { " (fields_autoplaced)" };
        t += &format!(" {id}");
        let (sheet, about) = (def.field(&["Datasheet"]), def.field(&["Description"]));
        for (k, (field, text)) in [("Reference", &name), ("Value", &value), ("Footprint", &footprint), ("Datasheet", &sheet), ("Description", &about)].into_iter().enumerate().take(if version >= EIGHT { 5 } else { 4 }) {
            let (at, side) = if k < 2 { written(lie, spots[k]) } else { (format!("{} 0", at_text(lie.at)), "") };
            t += &format!(" {}", property(k, field, text, &at, &effects(k > 1 || k == 0 && sign, side, version), version));
        }
        for p in crate::wired::pieces(def, i64::from(unit), 1).flat_map(|p| p.all("pin")) {
            t += &format!(" (pin {} {})", quoted(p.one("number").map_or("", |n| n.at(1))), self.id());
        }
        let uuid = number_of(&id);
        let mut entry = None;
        if self.is_old() {
            entry = Some(format!("(path {} (reference {}) (unit {unit}) (value {}) (footprint {}))", quoted(&format!("/{uuid}")), quoted(&name), quoted(&value), quoted(&footprint)));
        } else {
            let (project, path) = self.path()?;
            t += &format!(" (instances (project {} (path {} (reference {}) (unit {unit}))))", quoted(&project), quoted(&path), quoted(&name));
        }
        t += ")";
        self.add(&[t])?;
        if let Some(e) = entry {
            let root = self.root();
            let at = root.one("symbol_instances").ok_or("reference designators not found in the file")?.place().end - 1;
            self.splice(vec![(at..at, format!("  {e}\n  "))])?;
        }
        let pins = self.pins_of(&uuid);
        let mut said = off_grid(&pins);
        let cut = !sign && units == 1 && self.cut_between(&pins)?;
        if cut {
            said.push(format!("{name} was placed on a wire. The wire was cut between its pins."));
        }
        self.dots(&pins)?;
        // What a new part got by standing on something is told: it can be a label that was left from before.
        if !sign && !cut {
            let w = self.wired();
            for p in w.units.iter().filter(|u| u.id == uuid).flat_map(|u| &u.pins) {
                if !w.nets[p.net].name.is_empty() && !(p.hidden && p.feeds) {
                    said.push(format!("{name} pin {} is connected to {}.", p.number, net_said(&w, p.net)));
                }
            }
        }
        if let Some((next, _)) = left.first() {
            let list = left.iter().map(|(u, power)| format!("unit {u}{}", if *power { " (power pins)" } else { "" })).collect::<Vec<_>>().join(", ");
            said.push(format!("{} has {units} units. This is unit {unit}. Not placed yet: {list}. Next: place {} at POSITION reference {name} unit {next}", symbol.name, symbol.name));
        }
        Ok(Done { made: vec![uuid], said, parted: cut, ..Done::default() })
    }

    /// A sign stands as everybody draws it, ground down and supplies up. Where it would lie on a pin, a part or another
    /// sign, it looks away from the part that it is put on.
    fn room_for(&self, root: &Node, all: &[Thing], def: &Node, lie: Lie) -> Lie {
        let near = |t: &&Thing| matches!(t.kind, Kind::Part | Kind::Sign) && t.far(lie.at, 12 * GRID).is_some();
        let here = |t: &&Thing| t.kind == Kind::Sign && t.points.contains(&lie.at);
        let bodies: Vec<Room> = all.iter().filter(near).filter(|t| !here(t)).filter_map(|t| solid(root, &t.id)).collect();
        let pins: Vec<(At, At)> = all.iter().filter(near).filter(|t| t.kind == Kind::Part).flat_map(|t| legs(root, &t.id)).collect();
        let middle = |r: Room| ((r.0.0 + r.1.0) / 2, (r.0.1 + r.1.1) / 2);
        let way = |r: Room, at: At| {
            let m = middle(r);
            if (m.0 - at.0).abs() > (m.1 - at.1).abs() { ((m.0 - at.0).signum(), 0) } else { (0, (m.1 - at.1).signum()) }
        };
        // Signs on one pin always meet there. They only must not look the same way.
        let taken: Vec<At> = all.iter().filter(here).filter_map(|t| solid(root, &t.id)).map(|b| way(b, lie.at)).collect();
        // The way that the pin here looks, from the body to its end.
        let out = pins.iter().find(|l| l.0 == lie.at).map(|l| ((l.0.0 - l.1.0).signum(), (l.0.1 - l.1.1).signum()));
        let name = def.field(&["Value"]).chars().count() as i64;
        let cost = |l: &Lie| {
            let Some(b) = body(def, 1, 1, *l) else { return (0, 0) };
            let (at, side) = beside(def, 1, 1, *l, true)[1];
            let left = match side { "left" => at.0, "right" => at.0 - name * 10_500, _ => at.0 - name * 5_250 };
            let text = ((left, at.1 - 8_000), (left + name * 10_500, at.1 + 8_000));
            let legs = |r: Room| pins.iter().filter(|p| crosses(p.0, p.1, r)).count();
            let hits = |r: Room| bodies.iter().filter(|o| meet(r, **o)).count() + legs(r);
            let looks = way(b, l.at);
            let away = out.is_none_or(|o| o == looks);
            // A picture on a picture is worse than a text on one.
            (3 * hits(b) + hits(text) + 2 * legs(text) + 6 * usize::from(taken.contains(&looks)), usize::from(!away))
        };
        // A text on a pin is a reason to turn it, for the next pin gets a sign too. One on another thing is none.
        let as_always = cost(&lie).0 < 3;
        [0, 1, 3, 2].map(|turn| Lie { turn, ..lie }).into_iter().filter(|l| !as_always || l.turn == 0).min_by_key(cost).unwrap_or(lie)
    }

    /// Takes the wire away that goes straight from one leg of a part to the other, when nothing else is joined between.
    fn cut_between(&mut self, pins: &[At]) -> Result<bool, String> {
        let [a, b] = *pins else { return Ok(false) };
        if !level(a, b) || a == b {
            return Ok(false);
        }
        let root = self.root();
        let all = things(&root);
        let wires: Vec<&Thing> = all.iter().filter(|t| t.kind == Kind::Wire && t.points.len() == 2 && on_one_line(a, b, t.points[0], t.points[1])).collect();
        // From leg to leg there is wire all the way.
        let long = |p: At, q: At| (p.0 - q.0).abs() + (p.1 - q.1).abs();
        let along = |p: At| long(a, p) * if on(p, a, b) || long(b, p) < long(a, p) { 1 } else { -1 };
        let whole = long(a, b);
        let spans: Vec<(i64, i64)> = wires.iter().map(|t| (along(t.points[0]), along(t.points[1]))).map(|(p, q)| (p.min(q), p.max(q))).filter(|s| s.0 < whole && s.1 > 0).collect();
        let covered: i64 = spans.iter().map(|s| s.1.min(whole) - s.0.max(0)).sum();
        let busy = all.iter().any(|t| matches!(t.kind, Kind::Dot | Kind::Label | Kind::Cross) && between(t.at, a, b) || matches!(t.kind, Kind::Part | Kind::Sign | Kind::Sheet) && t.points.iter().any(|p| between(*p, a, b)));
        if covered < whole || busy {
            return Ok(false);
        }
        let (mut cuts, mut new) = (vec![], vec![]);
        for t in wires {
            let (p, q) = if along(t.points[0]) <= along(t.points[1]) { (t.points[0], t.points[1]) } else { (t.points[1], t.points[0]) };
            if along(p) >= whole || along(q) <= 0 {
                continue;
            }
            cuts.extend(Doc::thing(&root, &t.id).map(|n| (self.whole(n.place()), String::new())));
            new.extend((along(p) < 0).then_some([p, a]));
            new.extend((along(q) > whole).then_some([b, q]));
        }
        let lists: Vec<String> = new.iter().flat_map(|w| self.wire_list(w)).collect();
        self.splice(cuts)?;
        self.add(&lists)?;
        Ok(true)
    }

    fn pins_of(&self, id: &str) -> Vec<At> {
        things(&self.root()).into_iter().find(|t| t.id == id).map_or(vec![], |t| t.points)
    }

    fn wire_list(&self, p: &[At]) -> Vec<String> {
        p.windows(2).filter(|s| s[0] != s[1]).map(|s| format!("(wire (pts (xy {}) (xy {})) (stroke (width 0) (type default)) {})", at_text(s[0]), at_text(s[1]), self.id())).collect()
    }

    fn wire(&mut self, p: &[Spot]) -> Result<Done, String> {
        let p = p.iter().map(|s| self.spot(s)).collect::<Result<Vec<_>, _>>()?;
        if p.len() < 2 || p.windows(2).any(|s| s[0] == s[1]) {
            return Err("a wire needs two different positions".into());
        }
        let whole = self.way(&p);
        // A piece that lies there already is not drawn again.
        let there: Vec<(At, At)> = self.wired().wires.iter().map(|w| (w.from, w.to)).collect();
        let new: Vec<String> = whole.windows(2).filter(|s| !there.iter().any(|(a, b)| on(s[0], *a, *b) && on(s[1], *a, *b) && level(*a, *b))).flat_map(|s| self.wire_list(s)).collect();
        if new.is_empty() {
            return Err("these positions are already connected by a wire".into());
        }
        let made = new.iter().map(|l| parse(l).map(|n| n.uuid().to_string()).unwrap_or_default()).collect();
        self.add(&new)?;
        self.dots(&whole)?;
        Ok(Done { made, said: off_grid(&p), ..Done::default() })
    }

    /// The corners that a wire through these places gets.
    pub fn way(&self, p: &[At]) -> Vec<At> {
        let root = self.root();
        let (w, all) = (self.wired(), things(&root));
        let field = Field::of(&w, &all, &root);
        let net = |q: At| field.spots.iter().find(|s| s.0 == q).map(|s| s.1).or_else(|| field.runs.iter().find(|r| on(q, r.0, r.1)).map(|r| r.2));
        let own: Vec<usize> = p.iter().filter_map(|q| net(*q)).collect();
        let mut out = vec![p[0]];
        for s in p.windows(2) {
            // It leaves a pin the way that the pin looks.
            let flat = all.iter().filter(|t| t.points.contains(&s[0]) && matches!(t.kind, Kind::Part | Kind::Sign)).find_map(|t| solid(&root, &t.id)).map_or((s[1].0 - s[0].0).abs() >= (s[1].1 - s[0].1).abs(), |b| s[0].0 < b.0.0 || s[0].0 > b.1.0);
            out.extend(field.way(s[0], s[1], flat, &own).into_iter().skip(1));
        }
        out
    }

    /// Where three ends meet there is a dot, and where a wire was taken away its dot goes too. Two wires that only cross
    /// stay two.
    fn dots(&mut self, places: &[At]) -> Result<(), String> {
        let root = self.root();
        let all = things(&root);
        let places: BTreeSet<At> = places.iter().copied().collect();
        let (mut new, mut cuts) = (vec![], vec![]);
        for p in places {
            let wires = || all.iter().filter(|t| t.kind == Kind::Wire);
            let ends = wires().filter(|t| t.points.contains(&p)).count();
            let through = wires().filter(|t| t.points.windows(2).any(|s| between(p, s[0], s[1]))).count();
            let pins = all.iter().filter(|t| matches!(t.kind, Kind::Part | Kind::Sign | Kind::Sheet)).map(|t| t.points.iter().filter(|q| **q == p).count()).sum::<usize>();
            let dot: Vec<&Thing> = all.iter().filter(|t| t.kind == Kind::Dot && t.at == p).collect();
            let need = ends + through > 0 && (ends + pins > 0 || !dot.is_empty()) && ends + pins + 2 * through >= 3;
            if need && dot.is_empty() {
                new.push(format!("(junction (at {}) (diameter 0) (color 0 0 0 0) {})", at_text(p), self.id()));
            }
            for d in dot.iter().skip(usize::from(need)) {
                cuts.extend(Doc::thing(&root, &d.id).map(|n| (self.whole(n.place()), String::new())));
            }
        }
        self.splice(cuts)?;
        self.add(&new)
    }

    /// The things, and the place on the grid about which they turn.
    fn middle(&self, what: &[String]) -> Result<(Vec<String>, At), String> {
        let ids = self.called(what)?;
        let all = things(&self.root());
        let picked: Vec<&Thing> = all.iter().filter(|t| ids.contains(&t.id)).collect();
        if picked.iter().any(|t| matches!(t.kind, Kind::Sheet | Kind::Other)) {
            return Err("only symbols, labels, texts and wires can be rotated or mirrored".into());
        }
        if let [one] = picked[..] {
            return Ok((ids, one.at));
        }
        let mut r = (picked[0].at, picked[0].at);
        picked.iter().flat_map(|t| t.points.iter().copied().chain([t.at])).for_each(|p| grow(&mut r, p));
        let mid = |a: i64, b: i64| (a + b).div_euclid(2 * GRID) * GRID;
        Ok((ids, (mid(r.0.0, r.1.0), mid(r.0.1, r.1.1))))
    }

    /// Puts things elsewhere, and takes the wires that are joined to them along.
    fn carry(&mut self, ids: &[String], to: &dyn Fn(At) -> At, lie: &dyn Fn(Lie) -> Lie, angle: &dyn Fn(i64) -> i64, anyway: bool) -> Result<Done, String> {
        let before = self.wired();
        let root = self.root();
        let was = things(&root);
        // A power sign that sits right on a pin belongs to it, and goes and turns with the part.
        let legs: BTreeSet<At> = was.iter().filter(|t| t.kind == Kind::Part && ids.contains(&t.id)).flat_map(|t| t.points.iter().copied()).collect();
        let ids: Vec<String> = ids.iter().cloned().chain(was.iter().filter(|t| t.kind == Kind::Sign && !ids.contains(&t.id) && t.points.iter().any(|p| legs.contains(p))).map(|t| t.id.clone())).collect();
        let ids = &ids[..];
        let moved = |id: &str| ids.iter().any(|i| i == id);
        // What sits right on a pin goes with it: a label, a mark that nothing is joined there.
        let pins: BTreeSet<At> = was.iter().filter(|t| moved(&t.id) && t.kind != Kind::Other).flat_map(|t| t.points.iter().copied()).collect();
        let along: Vec<&Thing> = was.iter().filter(|t| !moved(&t.id) && matches!(t.kind, Kind::Label | Kind::Cross) && pins.contains(&t.at)).collect();
        let mut cuts: Vec<(Range<usize>, String)> = vec![];
        for id in ids {
            let n = Doc::thing(&root, id).ok_or(format!("{id} not found"))?;
            match n.name() {
                "symbol" => self.lay(&root, n, to, lie, &mut cuts),
                "wire" | "bus" => cuts.extend(n.one("pts").into_iter().flat_map(|p| p.all("xy")).map(|q| (q.place(), format!("(xy {})", at_text(to((q.step(1), q.step(2)))))))),
                _ => {
                    let at = n.one("at").ok_or("this item cannot be moved")?;
                    let a = at.num(3) as i64;
                    let new = angle(a);
                    let tail = if at.items().len() > 3 { format!(" {new}") } else { String::new() };
                    cuts.push((at.place(), format!("(at {}{tail})", at_text(to(n.spot())))));
                    // A label that looks to the other side is written from its other end.
                    if (new >= 180) != (a >= 180) && let Some(j) = n.one("effects").and_then(|e| e.one("justify")) {
                        cuts.extend(j.items().iter().filter(|w| matches!(w.text(), "left" | "right")).map(|w| (w.place(), if w.text() == "left" { "right".into() } else { "left".into() })));
                    }
                    for x in n.all("property").chain(n.all("pin")) {
                        cuts.extend(x.one("at").map(|a| (a.place(), format!("(at {}{})", at_text(to((a.step(1), a.step(2)))), a.items().get(3).map_or(String::new(), |t| format!(" {}", t.text()))))));
                    }
                }
            }
        }
        self.splice(cuts)?;
        // Each place that went elsewhere, and where to.
        let now = things(&self.root());
        let mut gone: BTreeMap<At, BTreeSet<At>> = BTreeMap::new();
        for (a, b) in was.iter().zip(&now).filter(|(a, _)| moved(&a.id) && !matches!(a.kind, Kind::Other | Kind::Words | Kind::Dot | Kind::Cross)) {
            let ends = |t: &Thing| if t.kind == Kind::Label { vec![t.at] } else { t.points.clone() };
            ends(a).into_iter().zip(ends(b)).for_each(|(p, q)| _ = gone.entry(p).or_default().insert(q));
        }
        let mut cuts = vec![];
        let root = self.root();
        for t in &along {
            if let (Some(q), Some(at)) = (gone.get(&t.at).and_then(|g| g.first()), Doc::thing(&root, &t.id).and_then(|n| n.one("at"))) {
                cuts.push((at.items()[1].place().start..at.items()[2].place().end, at_text(*q)));
            }
        }
        self.splice(cuts)?;
        // The first way that joins and parts nothing. When there is none, the pins themselves stand on something else, and
        // the person is told.
        let mark = self.mark();
        let mut best: Option<(usize, How)> = None;
        for how in (0..8).map(|k| How { short: k & 2 == 0, last: k & 1 == 1, deep: k & 4 == 4 }) {
            let touched = self.follow(&before, &was, ids, &gone, how)?;
            self.dots(&touched)?;
            let wrong = changed(&before, &self.wired()).len();
            if wrong == 0 {
                return Ok(Done::default());
            }
            if best.is_none_or(|b| wrong < b.0) {
                best = Some((wrong, how));
            }
            self.back_to(mark);
        }
        let touched = self.follow(&before, &was, ids, &gone, best.map_or(How::default(), |b| b.1))?;
        self.dots(&touched)?;
        let found = changed(&before, &self.wired());
        let words: Vec<String> = found.iter().map(|x| x.text.clone()).collect();
        if anyway {
            return Ok(Done { said: vec![few(&words)], ..Done::default() });
        }
        // A part can be put onto another pin on purpose. Nobody turns it for that, or to part two nets.
        let only_moved = was.iter().filter(|t| ids.contains(&t.id) && t.kind == Kind::Part).all(|t| now.iter().find(|n| n.id == t.id).is_some_and(|n| n.points.iter().zip(&t.points).all(|(a, b)| (a.0 - b.0, a.1 - b.1) == (n.at.0 - t.at.0, n.at.1 - t.at.1))));
        if !only_moved || found.iter().any(|x| x.parted) {
            return Err(format!("this would change the netlist: {} To do it anyway, add \"anyway\" to the command", few(&words)));
        }
        Ok(Done { wrong: words, ..Done::default() })
    }

    /// The new place of a symbol, its turn, and its texts.
    fn lay(&self, root: &Node, n: &Node, to: &dyn Fn(At) -> At, lie: &dyn Fn(Lie) -> Lie, cuts: &mut Vec<(Range<usize>, String)>) {
        let old = Lie::of(n);
        let new = Lie { at: to(old.at), ..lie(old) };
        let Some(at) = n.one("at") else { return };
        // The end of what stands before a list, so that the space between goes or comes with it.
        let bare = |from: usize| self.text()[..from].trim_end().len();
        let way = (old.turn, old.flip) != (new.turn, new.flip);
        if !way {
            cuts.push((at.items()[1].place().start..at.items()[2].place().end, at_text(new.at)));
        } else {
            let mut text = format!("(at {} {})", at_text(new.at), u32::from(new.turn) * 90);
            match n.one("mirror") {
                Some(m) if new.flip == ' ' => cuts.push((bare(m.place().start)..m.place().end, String::new())),
                Some(m) => cuts.push((m.place(), format!("(mirror {})", new.flip))),
                None if new.flip != ' ' => text += &format!("{}(mirror {})", &self.text()[bare(at.place().start)..at.place().start], new.flip),
                None => {}
            }
            cuts.push((at.place(), text));
        }
        let placed = n.one("fields_autoplaced").is_some() && way;
        let spots = definition(root, n).filter(|_| placed).map(|(def, unit, style)| beside(def, unit, style, new, def.one("power").is_some()));
        for p in n.all("property") {
            let Some(a) = p.one("at") else { continue };
            let k = match p.at(1) { "Reference" => 0, "Value" => 1, _ => 2 };
            match spots {
                Some(s) if k < 2 && !(k == 0 && p.hidden()) => {
                    let (at, side) = written(new, s[k]);
                    cuts.push((a.place(), format!("(at {at})")));
                    let Some(e) = p.one("effects") else { continue };
                    let side = if side.is_empty() { String::new() } else { format!("(justify {side})") };
                    match (e.one("justify"), e.one("font")) {
                        (Some(j), _) if side.is_empty() => cuts.push((bare(j.place().start)..j.place().end, side)),
                        (Some(j), _) => cuts.push((j.place(), side)),
                        (None, Some(f)) if !side.is_empty() => cuts.push((f.place().end..f.place().end, format!("{}{side}", &self.text()[bare(f.place().start)..f.place().start]))),
                        _ => {}
                    }
                }
                _ => cuts.push((a.items()[1].place().start..a.items()[2].place().end, at_text(to((a.step(1), a.step(2)))))),
            }
        }
    }

    /// Wires that ended where something was go to where it is now. Where something stays behind, a new wire joins the two.
    /// Gives back every place where ends may meet now. 
    fn follow(&mut self, before: &Wired, was: &[Thing], ids: &[String], gone: &BTreeMap<At, BTreeSet<At>>, how: How) -> Result<Vec<At>, String> {
        let root = self.root();
        let now = things(&root);
        let moved = |id: &str| ids.iter().any(|i| i == id);
        // The net of every place before, and with it that of every place now.
        let mut net: HashMap<At, usize> = HashMap::new();
        before.units.iter().chain(&before.signs).flat_map(|u| &u.pins).for_each(|p| _ = net.insert(p.at, p.net));
        before.labels.iter().for_each(|l| _ = net.insert(l.at, l.net));
        before.doors.iter().for_each(|d| _ = net.insert(d.1, d.2));
        before.wires.iter().for_each(|w| net.extend([(w.from, w.net), (w.to, w.net)]));
        let mut field = Field::default();
        for (a, b) in was.iter().zip(&now) {
            match b.kind {
                Kind::Part | Kind::Sign | Kind::Sheet => {
                    field.spots.extend(a.points.iter().zip(&b.points).filter_map(|(p, q)| Some((*q, *net.get(p)?))));
                    field.bodies.extend(if b.kind == Kind::Sheet { Some(b.room) } else { solid(&root, &b.id) });
                }
                Kind::Label => field.spots.extend(net.get(&a.at).map(|n| (b.at, *n))),
                _ => {}
            }
        }
        let wires: Vec<&Thing> = now.iter().filter(|t| t.kind == Kind::Wire && t.points.len() == 2).collect();
        let still: Vec<&Thing> = wires.iter().copied().filter(|t| !moved(&t.id)).collect();
        let old: HashMap<&str, &Thing> = was.iter().map(|t| (t.id.as_str(), t)).collect();
        // What stands still at a place: pins, the pins of sheets, and wires that go through.
        let holds = |p: At| now.iter().any(|t| !moved(&t.id) && matches!(t.kind, Kind::Part | Kind::Sign | Kind::Sheet) && t.points.contains(&p));
        let through = |p: At| still.iter().any(|t| between(p, t.points[0], t.points[1]));
        let mut touched: Vec<At> = gone.iter().flat_map(|(p, q)| q.iter().copied().chain([*p])).collect();
        let (mut cuts, mut new, mut used): (Vec<(Range<usize>, String)>, Vec<Vec<At>>, BTreeSet<&str>) = (vec![], vec![], BTreeSet::new());
        // First what goes: for each new way its net, its ends, whether it begins level, and the wire whose place it takes.
        struct Job<'t> {
            net: Option<usize>,
            from: At,
            to: At,
            flat: bool,
            wire: Option<&'t Thing>,
            slant: bool,
        }
        let mut jobs: Vec<Job> = vec![];
        let mut kept: Vec<(At, At, Option<usize>)> = vec![];
        let places: Vec<(&At, &BTreeSet<At>)> = if how.last { gone.iter().rev().collect() } else { gone.iter().collect() };
        for (p, all) in places {
            let (q, mine) = (*all.first().expect("at least one"), net.get(p).copied());
            let link = |from: At, to: At| Job { net: mine, from, to, flat: (from.0 - to.0).abs() > (from.1 - to.1).abs(), wire: None, slant: false };
            // Two that stood on each other and went different ways.
            jobs.extend(all.iter().skip(1).map(|r| link(q, *r)));
            if q == *p {
                continue;
            }
            // A rail that only met the pin here stays a rail, unless a pin of another net stands here now.
            let taken = field.spots.iter().any(|s| s.0 == *p && Some(s.1) != mine);
            let joint = !taken && still.iter().filter(|t| t.points.contains(p)).count() > 1;
            if holds(*p) || through(*p) || joint {
                jobs.push(link(q, *p));
                continue;
            }
            for t in still.iter().filter(|t| t.points.contains(p)) {
                if !used.insert(&t.id) {
                    continue;
                }
                let far = if t.points[0] == *p { t.points[1] } else { t.points[0] };
                let (straight, flat) = (level(far, *p), far.1 == p.1);
                let mut end = far;
                let others = || still.iter().filter(|o| o.id != t.id);
                // Places on it where something else is joined stay. The first one from here is where the new way goes.
                let mut on_it: Vec<At> = field.spots.iter().map(|s| s.0).chain(others().flat_map(|o| o.points.iter().copied())).chain(now.iter().filter(|o| o.kind == Kind::Dot).map(|o| o.at)).filter(|s| straight && between(*s, *p, far)).collect();
                on_it.sort_by_key(|s| (s.0 - p.0).abs() + (s.1 - p.1).abs());
                let other = gone.get(&far).and_then(|g| g.first()).filter(|_| !holds(far) && !through(far) && still.iter().filter(|t| t.points.contains(&far)).count() < 2);
                if let (Some(first), Some(last)) = (on_it.first(), on_it.last()) {
                    end = *first;
                    match other {
                        // Its other end goes elsewhere too, and the piece between stays.
                        Some(f) => {
                            kept.push((*first, *last, mine));
                            jobs.push(Job { net: mine, from: *f, to: *last, flat, wire: None, slant: false });
                        }
                        None => kept.push((*first, far, mine)),
                    }
                } else if let Some(f) = other {
                    end = *f;
                } else if straight {
                    // A plain corner goes too, so that a wire that is moved often does not become a staircase.
                    for _ in 0..if how.deep { 50 } else { 1 } {
                        if holds(end) || through(end) || now.iter().any(|o| o.at == end && matches!(o.kind, Kind::Dot | Kind::Label) || moved(&o.id) && o.points.contains(&end)) {
                            break;
                        }
                        let here: Vec<&&Thing> = others().filter(|o| o.points.contains(&end) && !used.contains(o.id.as_str())).collect();
                        let [o] = here[..] else { break };
                        let next = if o.points[0] == end { o.points[1] } else { o.points[0] };
                        let busy = still.iter().filter(|x| x.id != o.id).flat_map(|x| x.points.iter().copied()).chain(now.iter().filter(|x| !moved(&x.id) && matches!(x.kind, Kind::Part | Kind::Sign | Kind::Sheet)).flat_map(|x| x.points.iter().copied())).chain(now.iter().filter(|x| matches!(x.kind, Kind::Dot | Kind::Label)).map(|x| x.at)).any(|s| between(s, end, next));
                        if !level(end, next) || busy || gone.contains_key(&next) {
                            break;
                        }
                        used.insert(&o.id);
                        touched.push(end);
                        cuts.extend(Doc::thing(&root, &o.id).map(|n| (self.whole(n.place()), String::new())));
                        end = next;
                    }
                }
                touched.extend([far, end]);
                jobs.push(Job { net: mine, from: q, to: end, flat, wire: Some(t), slant: !straight });
            }
        }
        // Then the ways, around everything that stays.
        for t in wires.iter().filter(|t| !used.contains(t.id.as_str())) {
            field.runs.extend(net.get(&old[t.id.as_str()].points[0]).map(|n| (t.points[0], t.points[1], *n)));
        }
        for (a, b, n) in kept {
            field.runs.extend(n.map(|n| (a, b, n)));
            new.push(vec![a, b]);
        }
        let stay = field.runs.clone();
        for j in jobs {
            let own: Vec<usize> = j.net.into_iter().collect();
            let mut way = if j.slant || j.from == j.to { vec![j.from, j.to] } else { field.way(j.from, j.to, j.flat, &own) };
            // Where it meets a wire of its own net that stays, it can end.
            if let Some(i) = way.iter().position(|q| how.short && !j.slant && stay.iter().any(|r| own.contains(&r.2) && on(*q, r.0, r.1))) {
                way.truncate(i + 1);
            }
            way.dedup();
            field.runs.extend(own.iter().flat_map(|n| way.windows(2).map(|s| (s[0], s[1], *n)).collect::<Vec<_>>()));
            let mut rest = &way[..];
            if let Some(n) = j.wire.and_then(|t| Doc::thing(&root, &t.id)) {
                let xy: Vec<&Node> = n.one("pts").into_iter().flat_map(|p| p.all("xy")).collect();
                if way.len() < 2 {
                    cuts.push((self.whole(n.place()), String::new()));
                } else {
                    cuts.extend([0, 1].map(|k| (xy[k].place(), format!("(xy {})", at_text(way[k])))));
                    rest = &way[1..];
                }
            }
            new.push(rest.to_vec());
        }
        touched.extend(new.iter().flatten());
        let lists: Vec<String> = new.iter().flat_map(|w| self.wire_list(w)).collect();
        self.splice(cuts)?;
        self.add(&lists)?;
        Ok(touched)
    }

    fn delete(&mut self, ids: &[String]) -> Result<Done, String> {
        let root = self.root();
        let all = things(&root);
        let mut gone: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
        let of = |k: &[Kind]| all.iter().filter(|t| ids.contains(&t.id) && k.contains(&t.kind)).flat_map(|t| t.points.iter().copied()).collect::<Vec<At>>();
        let (pins, ends) = (of(&[Kind::Part, Kind::Sign]), of(&[Kind::Wire]));
        // A mark that nothing is joined to a pin has no sense without the pin.
        gone.extend(all.iter().filter(|t| t.kind == Kind::Cross && pins.contains(&t.at)).map(|t| t.id.as_str()));
        // Nor has a power sign that stood only there.
        let legs = of(&[Kind::Part]);
        let held = |p: At| all.iter().any(|t| !ids.contains(&t.id) && match t.kind { Kind::Part | Kind::Sheet => t.points.contains(&p), Kind::Wire => t.points.windows(2).any(|s| on(p, s[0], s[1])), Kind::Label => t.at == p, _ => false });
        let signs: Vec<&Thing> = all.iter().filter(|t| t.kind == Kind::Sign && !ids.contains(&t.id) && t.points.iter().any(|p| legs.contains(p) && !held(*p))).collect();
        gone.extend(signs.iter().map(|t| t.id.as_str()));
        // Nor has a label. Left in the air it would join the next part that comes there to its net.
        let labels: Vec<&Thing> = all.iter().filter(|t| t.kind == Kind::Label && !ids.contains(&t.id) && legs.contains(&t.at) && !all.iter().any(|o| !ids.contains(&o.id) && match o.kind { Kind::Part | Kind::Sheet => o.points.contains(&t.at), Kind::Wire | Kind::Other => o.points.windows(2).any(|s| on(t.at, s[0], s[1])), _ => false })).collect();
        gone.extend(labels.iter().map(|t| t.id.as_str()));
        let list = |t: &[&Thing], name: fn(&Thing) -> &str| t.iter().map(|t| name(t)).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(", ");
        let mut said = vec![];
        if !signs.is_empty() {
            said.push(format!("Power symbols removed with it: {}.", list(&signs, |t| &t.value)));
        }
        if !labels.is_empty() {
            said.push(format!("Net labels removed with it: {}.", list(&labels, |t| &t.name)));
        }
        let mut cuts: Vec<(Range<usize>, String)> = vec![];
        for id in &gone {
            let n = Doc::thing(&root, id).ok_or(format!("{id} not found"))?;
            cuts.push((self.whole(n.place()), String::new()));
            if let Some(old) = root.one("symbol_instances").filter(|_| n.name() == "symbol") {
                cuts.extend(old.all("path").filter(|p| p.at(1).ends_with(&format!("/{}", n.uuid()))).map(|p| (self.whole(p.place()), String::new())));
            }
        }
        self.splice(cuts)?;
        self.dots(&pins.into_iter().chain(ends).collect::<Vec<_>>())?;
        Ok(Done { said, ..Done::default() })
    }

    /// Changes a field of a symbol, and adds it when it is not there.
    fn set(&mut self, id: &str, field: &str, to: &str) -> Result<(), String> {
        if to.chars().any(char::is_control) {
            return Err("line breaks are not allowed here".into());
        }
        let root = self.root();
        let n = Doc::thing(&root, id).ok_or("item not found")?;
        let key = field.to_lowercase();
        let mut cuts = vec![];
        match n.property(&[field]) {
            Some(p) => cuts.extend(p.items().get(2).map(|v| (v.place(), quoted(to)))),
            None => {
                let last = n.all("property").last().ok_or("the symbol has no fields")?;
                let new = property(n.all("property").count(), field, to, &format!("{} 0", at_text(n.spot())), &effects(true, "", self.version()), self.version());
                cuts.push((last.place().end..last.place().end, format!("\n\t\t{new}")));
            }
        }
        for p in told(&root, n) {
            cuts.extend(p.one(&key).and_then(|r| r.items().get(1)).map(|r| (r.place(), quoted(to))));
        }
        self.splice(cuts)
    }

    fn rename(&mut self, t: &Thing, to: &str) -> Result<(), String> {
        match t.kind {
            Kind::Part => self.rename_symbol(t, to),
            Kind::Label => {
                let name = net_name(to)?;
                let root = self.root();
                let cut = Doc::thing(&root, &t.id).and_then(|n| n.items().get(1)).map(|v| (v.place(), quoted(&name)));
                self.splice(cut.into_iter().collect())
            }
            Kind::Sign => self.revalue(t, to),
            _ => Err("only components, labels and power symbols have a name".into()),
        }
    }

    fn rename_symbol(&mut self, t: &Thing, to: &str) -> Result<(), String> {
        let root = self.root();
        let n = Doc::thing(&root, &t.id).ok_or("item not found")?;
        let mut told = told(&root, n);
        if !self.is_old() {
            let home = self.path()?.1;
            told.retain(|p| p.at(1) == home);
        } else if told.len() > 1 {
            return Err(format!("{} is on a sheet that is used {} times, with its own reference each time. Change it in KiCad", t.name, told.len()));
        }
        if told.is_empty() && self.is_old() {
            return Err("KiCad 6 stores reference designators in the root sheet, and this is a subsheet. Save the project in KiCad 7 or later first".into());
        }
        let mut cuts: Vec<_> = told.iter().filter_map(|p| p.one("reference")?.items().get(1)).map(|r| (r.place(), quoted(to))).collect();
        cuts.extend(n.property(&["Reference"]).and_then(|p| p.items().get(2)).map(|v| (v.place(), quoted(to))));
        self.splice(cuts)
    }

    fn revalue(&mut self, t: &Thing, to: &str) -> Result<(), String> {
        match t.kind {
            Kind::Part => self.set(&t.id, "Value", to),
            Kind::Label => self.rename(t, to),
            // Its name is in its symbol too, so it gets another symbol.
            Kind::Sign if t.symbol.starts_with("Quarter:") => {
                let s = parts::sign(to, self.version())?;
                self.learn(&s.name, &s.text)?;
                let root = self.root();
                let cut = Doc::thing(&root, &t.id).and_then(|n| n.one("lib_id")).and_then(|l| l.items().get(1)).map(|v| (v.place(), quoted(&s.name)));
                self.splice(cut.into_iter().collect())?;
                self.set(&t.id, "Value", to)
            }
            Kind::Sign => Err("this power symbol comes from a different library. Delete it and place a new one".into()),
            _ => Err("only components, labels and power symbols have a value".into()),
        }
    }

    fn number(&mut self, all: bool) -> Result<Done, String> {
        let mut parts: Vec<Thing> = things(&self.root()).into_iter().filter(|t| matches!(t.kind, Kind::Part | Kind::Sign) && !letters(&t.name).is_empty()).collect();
        parts.sort_by_key(|t| (t.at.0, t.at.1));
        let open = |t: &Thing| t.name.ends_with('?') || letters(&t.name) == t.name;
        let root = self.root();
        let unit = |t: &Thing| Doc::thing(&root, &t.id).and_then(|n| n.one("unit")).map_or(String::new(), |u| u.at(1).to_string());
        // Who has a name by right: the first with it, and the other pieces of the same part.
        let mut owners: BTreeMap<&str, Vec<(&str, String)>> = BTreeMap::new();
        let mut doubles: BTreeSet<&str> = BTreeSet::new();
        for t in parts.iter().filter(|t| !open(t)) {
            let own = owners.entry(&t.name).or_default();
            let u = unit(t);
            if own.iter().any(|o| o.0 != t.symbol || o.1 == u) {
                doubles.insert(&t.id);
            } else {
                own.push((&t.symbol, u));
            }
        }
        let alone = |t: &Thing| open(t) || doubles.contains(t.id.as_str());
        let again = |t: &Thing| alone(t) || all && t.kind == Kind::Part;
        let mut taken: BTreeSet<String> = parts.iter().filter(|t| !again(t)).map(|t| t.name.clone()).collect();
        // The halves of one op amp keep one name.
        let mut same: HashMap<String, String> = HashMap::new();
        let mut plan = vec![];
        for t in parts.iter().filter(|t| again(t)) {
            let new = match same.get(&t.name).filter(|_| !alone(t)) {
                Some(n) => n.clone(),
                None => free(letters(&t.name), &taken.iter().map(String::as_str).collect()),
            };
            taken.insert(new.clone());
            if !alone(t) {
                same.insert(t.name.clone(), new.clone());
            }
            if new != t.name {
                plan.push((t, new));
            }
        }
        let said = match plan.len() { 0 => "All reference designators are unique.".into(), 1 => "1 symbol annotated.".into(), n => format!("{n} symbols annotated.") };
        for (t, new) in plan {
            self.rename_symbol(t, &new)?;
        }
        Ok(Done { said: vec![said], ..Done::default() })
    }
}

/// Where the project keeps the name of a symbol: in the symbol since KiCad 7, at the end of the file before.
fn told<'b, 'a>(root: &'b Node<'a>, n: &'b Node<'a>) -> Vec<&'b Node<'a>> {
    let named = |n: &'b Node<'a>, name: &'static str| n.items().iter().filter(move |x| x.name() == name);
    let mut v: Vec<&Node> = named(n, "instances").flat_map(|i| named(i, "project")).flat_map(|p| named(p, "path")).collect();
    let end = format!("/{}", n.uuid());
    v.extend(named(root, "symbol_instances").flat_map(|s| named(s, "path")).filter(|p| p.at(1).ends_with(&end)));
    v
}

/// The number in "(uuid ...)".
fn number_of(id: &str) -> String {
    parse(id).map(|n| n.at(1).to_string()).unwrap_or_default()
}

/// The first name that nobody has. Power signs are counted with a nought before: "#PWR01".
fn free(letter: &str, taken: &BTreeSet<&str>) -> String {
    (1..).map(|k| if letter.starts_with('#') { format!("{letter}0{k}") } else { format!("{letter}{k}") }).find(|n| !taken.contains(n.as_str())).expect("numbers do not end")
}

fn off_grid(p: &[At]) -> Vec<String> {
    p.iter().filter(|p| p.0 % GRID != 0 || p.1 % GRID != 0).take(1).map(|p| format!("{},{} is off the 1.27 mm grid. Wires may miss it.", mm(p.0), mm(p.1))).collect()
}

/// Two nets that became one, or one that became two.
struct Change {
    text: String,
    parted: bool,
    /// Of before.
    nets: (usize, usize),
}

/// What a command joined or took apart among the pins that were there before and still are.
fn changed(before: &Wired, now: &Wired) -> Vec<Change> {
    type Pin<'a> = (&'a str, &'a str, usize);
    fn pins(w: &Wired) -> Vec<(Pin<'_>, String, usize)> {
        let mut times: HashMap<(&str, &str), usize> = HashMap::new();
        w.units.iter().chain(&w.signs).flat_map(|u| u.pins.iter().map(move |p| (u, p))).map(|(u, p)| {
            let k = times.entry((&u.id, &p.number)).or_default();
            *k += 1;
            let name = if u.name.starts_with('#') { format!("power symbol {}", u.value) } else { format!("{} pin {}", u.name, p.number) };
            ((u.id.as_str(), p.number.as_str(), *k), name, p.net)
        }).collect()
    }
    let there: HashMap<Pin, usize> = pins(now).into_iter().map(|(k, _, net)| (k, net)).collect();
    // Net of before: that of now and a pin. And the other way round.
    let mut to: HashMap<usize, (usize, String)> = HashMap::new();
    let mut from: HashMap<usize, (usize, String)> = HashMap::new();
    let mut out = vec![];
    for (key, name, old) in pins(before) {
        let Some(new) = there.get(&key).copied() else { continue };
        let t = to.entry(old).or_insert_with(|| (new, name.clone()));
        if t.0 != new {
            out.push(Change { text: format!("{name} is no longer connected to {}.", t.1), parted: true, nets: (old, old) });
        }
        let f = from.entry(new).or_insert_with(|| (old, name.clone()));
        if f.0 != old {
            out.push(Change { text: format!("{name} is now connected to {}.", f.1), parted: false, nets: (f.0, old) });
        }
    }
    out
}

/// A net in a sentence: "net GND", or "unnamed net (R1 pin 2)".
pub fn net_said(w: &Wired, net: usize) -> String {
    let name = net_called(w, net);
    if name.starts_with("unnamed net") { name } else { format!("net {name}") }
}

/// What a net is called.
pub fn net_called(w: &Wired, net: usize) -> String {
    match w.nets.get(net).map(|n| plain(n.name.trim_start_matches('/'))) {
        Some(n) if !n.is_empty() => n,
        _ => w.units.iter().flat_map(|u| u.pins.iter().map(move |p| (u, p))).find(|(_, p)| p.net == net).map_or("unnamed net".into(), |(u, p)| format!("unnamed net ({} pin {})", u.name, p.number)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Signs on the pins of a connector, which are close together, and a ground on the upper leg of a part.
    #[test]
    fn signs_do_not_lie_on_pins_or_on_each_other() {
        let mut d = Doc::new();
        for l in ["place Conn_4 at 50.8,50.8 turn 180", "power +12V at J1.1", "power GND at J1.2", "power -12V at J1.3", "power VCC at J1.4", "place C at 101.6,50.8", "power GND at C1.1", "power -12V at C1.2", "place R at 127,50.8", "power +5V at R1.1", "power GND at R1.2"] {
            d.say(l).unwrap();
        }
        let root = d.root();
        let all = things(&root);
        let signs: Vec<(&Thing, Room)> = all.iter().filter(|t| t.kind == Kind::Sign).map(|t| (t, solid(&root, &t.id).unwrap())).collect();
        for (k, (t, b)) in signs.iter().enumerate() {
            for (o, c) in &signs[..k] {
                assert!(!meet(*b, *c), "{} on {}", t.value, o.value);
            }
            for part in all.iter().filter(|o| o.kind == Kind::Part) {
                assert!(!meet(*b, solid(&root, &part.id).unwrap()), "{} lies on {}", t.value, part.name);
                assert!(!legs(&root, &part.id).iter().any(|l| crosses(l.0, l.1, *b)), "{} lies on a pin of {}", t.value, part.name);
            }
        }
        // Where there is room a sign stands as everybody draws it.
        let turn = |value: &str, x: i64| Lie::of(Doc::thing(&root, &signs.iter().find(|s| s.0.value == value && s.0.at.0 == x).unwrap().0.id).unwrap()).turn;
        assert_eq!((turn("+5V", 1_270_000), turn("GND", 1_270_000)), (0, 0));
    }

    /// The name and the value of each part can be read in every position: not over its body, its pins, or each other.
    #[test]
    fn the_texts_of_a_part_lie_beside_it() {
        let mut bad = vec![];
        // A chip with pins on all four sides, as large ones have them.
        let mut symbols: Vec<(String, String, bool)> = parts::PARTS.iter().map(|p| (p.name.to_string(), p.symbol(EIGHT).text, false)).collect();
        symbols.push(("chip".into(), r#"(symbol "chip" (symbol "chip_0_1" (rectangle (start -10.16 10.16) (end 10.16 -10.16))) (symbol "chip_1_1" (pin input line (at 0 12.7 270) (length 2.54) (number "1")) (pin input line (at 0 -12.7 90) (length 2.54) (number "2")) (pin input line (at 12.7 0 180) (length 2.54) (number "3")) (pin input line (at -12.7 0 0) (length 2.54) (number "4"))))"#.into(), false));
        symbols.extend(["GND", "+5V", parts::FLAG].map(|s| (s.to_string(), parts::sign(s, EIGHT).unwrap().text, true)));
        for (name, text, sign) in &symbols {
            let def = parse(text).unwrap();
            for (turn, flip) in (0..4).flat_map(|t| [' ', 'x', 'y'].map(|f| (t, f))) {
                let lie = Lie { at: (0, 0), turn, flip };
                let b = body(&def, 1, 1, lie).unwrap();
                let pins: Vec<(At, At)> = crate::wired::pieces(&def, 1, 1).flat_map(|p| p.all("pin")).map(|p| {
                    let (a, long) = (p.one("at").unwrap(), p.one("length").unwrap().step(1));
                    let (x, y) = match a.num(3) as i64 { 0 => (long, 0), 90 => (0, long), 180 => (-long, 0), _ => (0, -long) };
                    (lie.on(p.spot()), lie.on((p.spot().0 + x, p.spot().1 + y)))
                }).collect();
                // "AMS1117-3.3" is eleven letters, each about a millimetre wide.
                let room = |(at, side): (At, &str), letters: i64| {
                    let wide = letters * 10_500;
                    let left = match side { "left" => at.0, "right" => at.0 - wide, _ => at.0 - wide / 2 };
                    ((left, at.1 - 8_000), (left + wide, at.1 + 8_000))
                };
                let s = beside(&def, 1, 1, lie, *sign);
                let rooms = if *sign { vec![room(s[1], name.len() as i64)] } else { vec![room(s[0], 3), room(s[1], 11)] };
                let meets = |a: Room, b: Room| a.0.0 < b.1.0 && b.0.0 < a.1.0 && a.0.1 < b.1.1 && b.0.1 < a.1.1;
                if rooms.iter().any(|r| meets(*r, b) || pins.iter().any(|p| crosses(p.0, p.1, *r))) || rooms.len() > 1 && meets(rooms[0], rooms[1]) {
                    bad.push(format!("{name} turn {} mirror {flip:?}", u32::from(turn) * 90));
                }
            }
        }
        assert!(bad.is_empty(), "{} of {}: {}", bad.len(), symbols.len() * 12, bad.join(", "));
    }
}
