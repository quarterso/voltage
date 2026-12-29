//! Where everything stands on the sheet, and how much room it takes: to point at it, and to lead wires around it.

use std::collections::HashMap;

use crate::doc::Doc;
use crate::node::{At, Node};
use crate::wired::{Lie, between, pieces, plain};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Part,
    /// A power sign, or the flag that says where power comes in.
    Sign,
    Wire,
    Dot,
    Cross,
    Label,
    Words,
    Sheet,
    /// Lines, pictures and buses. They stay, and can be moved or taken away in KiCad.
    Other,
}

/// Left and top, right and bottom.
pub type Room = (At, At);

#[derive(Debug, Clone)]
pub struct Thing {
    pub id: String,
    pub kind: Kind,
    pub at: At,
    pub room: Room,
    pub name: String,
    pub value: String,
    pub footprint: String,
    /// "Quarter:R".
    pub symbol: String,
    /// The ends of a wire, or the pins of a part with number and name.
    pub points: Vec<At>,
    pub pins: Vec<(String, String)>,
}

pub fn grow(r: &mut Room, p: At) {
    *r = ((r.0.0.min(p.0), r.0.1.min(p.1)), (r.1.0.max(p.0), r.1.1.max(p.1)));
}

pub fn around(points: impl IntoIterator<Item = At>) -> Option<Room> {
    let mut i = points.into_iter();
    let first = i.next()?;
    let mut r = (first, first);
    i.for_each(|p| grow(&mut r, p));
    Some(r)
}

fn xy(n: &Node, name: &str) -> Option<At> {
    n.one(name).map(|p| (p.step(1), p.step(2)))
}

/// The definition of a symbol that stands on the sheet, its unit, and the way it is drawn.
pub fn definition<'b, 'a>(root: &'b Node<'a>, n: &Node) -> Option<(&'b Node<'a>, i64, i64)> {
    let id = n.one("lib_name").or_else(|| n.one("lib_id"))?.at(1).to_string();
    let def = root.one("lib_symbols")?.items().iter().find(|s| s.name() == "symbol" && s.at(1) == id)?;
    let number = |names: [&str; 2]| names.iter().find_map(|k| n.one(k)).and_then(|u| u.at(1).parse().ok()).unwrap_or(1);
    Some((def, number(["unit", "unit"]), number(["convert", "body_style"])))
}

/// The body of a symbol without its pins, on the sheet.
pub fn body(def: &Node, unit: i64, style: i64, lie: Lie) -> Option<Room> {
    let mut points = vec![];
    for g in pieces(def, unit, style).flat_map(|p| p.items()) {
        match g.name() {
            "polyline" | "bezier" => points.extend(g.one("pts").into_iter().flat_map(|p| p.all("xy")).map(|q| (q.step(1), q.step(2)))),
            "rectangle" | "arc" => points.extend(["start", "mid", "end"].iter().filter_map(|k| xy(g, k))),
            "circle" => if let Some(m) = xy(g, "center") {
                let r = g.one("radius").map_or(0, |r| r.step(1));
                points.extend([(m.0 - r, m.1 - r), (m.0 + r, m.1 + r)]);
            },
            _ => {}
        }
    }
    around(points.into_iter().map(|p| lie.on(p)))
}

pub fn things(root: &Node) -> Vec<Thing> {
    let lib: HashMap<&str, &Node> = root.one("lib_symbols").map_or(HashMap::new(), |l| l.all("symbol").map(|s| (s.at(1), s)).collect());
    let ids = Doc::ids(root);
    root.items().iter().zip(ids).filter_map(|(n, id)| {
        let at = n.spot();
        let mut t = Thing { id, kind: Kind::Other, at, room: (at, at), name: String::new(), value: String::new(), footprint: String::new(), symbol: String::new(), points: vec![], pins: vec![] };
        let wide = |p: At, by: i64| ((p.0 - by, p.1 - by), (p.0 + by, p.1 + by));
        match n.name() {
            "symbol" => {
                t.symbol = n.one("lib_id").map_or("", |l| l.at(1)).into();
                t.name = n.field(&["Reference"]);
                t.value = plain(&n.field(&["Value"]));
                t.footprint = n.field(&["Footprint"]);
                t.kind = if t.name.starts_with('#') { Kind::Sign } else { Kind::Part };
                let id = n.one("lib_name").map_or(t.symbol.as_str(), |l| l.at(1));
                if let Some(def) = lib.get(id) {
                    if def.one("power").is_some() {
                        t.kind = Kind::Sign;
                    }
                    let number = |k: &str| n.one(k).and_then(|u| u.at(1).parse().ok());
                    let (unit, style, lie) = (number("unit").unwrap_or(1), number("convert").or_else(|| number("body_style")).unwrap_or(1), Lie::of(n));
                    for p in pieces(def, unit, style).flat_map(|p| p.all("pin")) {
                        let text = |k: &str| p.one(k).map_or(String::new(), |t| t.at(1).to_string());
                        t.points.push(lie.on(p.spot()));
                        t.pins.push((text("number"), text("name")));
                    }
                    t.room = around(body(def, unit, style, lie).into_iter().flat_map(|r| [r.0, r.1]).chain(t.points.iter().copied())).unwrap_or(t.room);
                }
            }
            "wire" | "bus" => {
                t.kind = if n.name() == "wire" { Kind::Wire } else { Kind::Other };
                t.points = n.one("pts").into_iter().flat_map(|p| p.all("xy")).map(|q| (q.step(1), q.step(2))).collect();
                t.room = around(t.points.iter().copied())?;
                t.at = t.points[0];
            }
            "junction" => (t.kind, t.room) = (Kind::Dot, wide(at, 5_000)),
            "no_connect" => (t.kind, t.room) = (Kind::Cross, wide(at, 6_400)),
            "label" | "global_label" | "hierarchical_label" | "text" => {
                t.name = plain(n.at(1));
                t.kind = if n.name() == "text" { Kind::Words } else { Kind::Label };
                // Roughly: a letter is nine tenths of a millimetre wide.
                let long = t.name.lines().map(|l| l.chars().count()).max().unwrap_or(1) as i64 * 9_500 + 8_000;
                let end = match n.one("at").map_or(0, |a| a.num(3) as i64).rem_euclid(360) { 90 => (at.0, at.1 - long), 180 => (at.0 - long, at.1), 270 => (at.0, at.1 + long), _ => (at.0 + long, at.1) };
                let r = around([at, end])?;
                t.room = ((r.0.0 - 8_000, r.0.1 - 16_000), (r.1.0 + 8_000, r.1.1 + 8_000));
            }
            "sheet" => {
                t.kind = Kind::Sheet;
                t.name = n.field(&["Sheetname", "Sheet name"]);
                t.value = n.field(&["Sheetfile", "Sheet file"]);
                t.room = (at, n.one("size").map_or(at, |s| (at.0 + s.step(1), at.1 + s.step(2))));
                t.points = n.all("pin").map(|p| p.spot()).collect();
            }
            _ => return None,
        }
        Some(t)
    }).collect()
}

impl Thing {
    /// How far a place is from it, in steps. Nothing when it is farther than `reach`.
    pub fn far(&self, p: At, reach: i64) -> Option<i64> {
        if matches!(self.kind, Kind::Wire | Kind::Other) {
            return self.points.windows(2).map(|s| off(p, s[0], s[1])).min().filter(|d| *d <= reach);
        }
        let r = self.room;
        let d = (r.0.0 - p.0).max(p.0 - r.1.0).max(0).max((r.0.1 - p.1).max(p.1 - r.1.1).max(0));
        (d <= reach).then_some(d)
    }
}

/// From a place to a straight piece of wire.
fn off(p: At, a: At, b: At) -> i64 {
    if p == a || p == b || between(p, a, b) {
        return 0;
    }
    let f = |v: i64| v as f64;
    let (dx, dy) = (f(b.0 - a.0), f(b.1 - a.1));
    let long = dx * dx + dy * dy;
    let k = if long == 0. { 0. } else { ((f(p.0 - a.0) * dx + f(p.1 - a.1) * dy) / long).clamp(0., 1.) };
    (f(p.0 - a.0) - k * dx).hypot(f(p.1 - a.1) - k * dy).round() as i64
}

/// What lies under a place: a small thing before a large one, and a part before the wire behind it.
pub fn under(things: &[Thing], p: At, reach: i64) -> Option<&Thing> {
    let size = |t: &Thing| match t.kind { Kind::Dot | Kind::Cross => 0, Kind::Label => 1, Kind::Part | Kind::Sign => 2, Kind::Wire => 3, Kind::Words => 4, Kind::Sheet => 5, Kind::Other => 6 };
    things.iter().filter_map(|t| t.far(p, reach).map(|d| (d > 0, size(t), d, t))).min_by_key(|x| (x.0, x.1, x.2)).map(|x| x.3)
}

/// The place on the grid that is next to this one.
pub fn snap(p: At) -> At {
    let g = crate::draw::GRID;
    ((p.0 + g / 2).div_euclid(g) * g, (p.1 + g / 2).div_euclid(g) * g)
}

/// What a wire would meet at this place, and what that is called: a pin before a label, before a wire. Nothing near it:
/// the next place on the grid.
pub fn catch(things: &[Thing], p: At, reach: i64) -> (At, Option<String>) {
    let far = |q: At| ((q.0 - p.0) as f64).hypot((q.1 - p.1) as f64);
    let near = |q: At| far(q) <= reach as f64;
    let pins = things.iter().filter(|t| matches!(t.kind, Kind::Part | Kind::Sign | Kind::Sheet)).flat_map(|t| t.points.iter().enumerate().map(move |(k, q)| (*q, t, k)));
    if let Some((q, t, k)) = pins.filter(|x| near(x.0)).min_by(|a, b| far(a.0).total_cmp(&far(b.0))) {
        let name = match (t.kind, t.pins.get(k)) {
            (Kind::Sign, _) => t.value.clone(),
            (_, Some((number, name))) if name.is_empty() || name == "~" || name.starts_with("Pin_") => format!("{} pin {number}", t.name),
            (_, Some((number, name))) => format!("{} pin {number} ({name})", t.name),
            _ => t.name.clone(),
        };
        return (q, Some(name));
    }
    if let Some(t) = things.iter().filter(|t| t.kind == Kind::Label && near(t.at)).min_by(|a, b| far(a.at).total_cmp(&far(b.at))) {
        return (t.at, Some(format!("label {}", t.name)));
    }
    let wires = || things.iter().filter(|t| t.kind == Kind::Wire);
    if let Some(q) = wires().flat_map(|t| t.points.iter().copied()).filter(|q| near(*q)).min_by(|a, b| far(*a).total_cmp(&far(*b))) {
        return (q, Some("end of a wire".into()));
    }
    let g = snap(p);
    for s in wires().flat_map(|t| t.points.windows(2)) {
        let q = if s[0].1 == s[1].1 { (g.0, s[0].1) } else if s[0].0 == s[1].0 { (s[0].0, g.1) } else { continue };
        if between(q, s[0], s[1]) && off(p, s[0], s[1]) <= reach {
            return (q, Some("wire".into()));
        }
    }
    (g, None)
}
