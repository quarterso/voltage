//! A KiCad board as its parts with their places, its pads, tracks, vias and outline, for the commands that work on a board
//! file. Read only. A number that is not a number is refused, and is never read as 0. A file that was cut off has brackets
//! that do not close, and is refused.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use quarter_board::node::{parse, Node};

/// Millimetres, x to the right and y down, as in the file.
pub type P = (f64, f64);

#[derive(Debug, Clone, Default)]
pub struct Pad {
    pub number: String,
    /// The name of the pin, where the board has it.
    pub function: String,
    pub pin_type: String,
    /// Empty when the pad is on no net.
    pub net: String,
    /// The middle of its copper.
    pub mid: P,
    pub size: P,
    /// Degrees, counter clockwise on the screen.
    pub turn: f64,
    pub shape: String,
    /// The radius of the corners of a rounded rectangle, as a part of its shorter side.
    pub round: f64,
    /// It is open in the solder mask of the front and of the back, and by how much the opening is larger on every side.
    pub mask: (bool, bool),
    pub mask_margin: Option<f64>,
    /// Width and height of the hole, and where its middle is.
    pub drill: Option<(P, P)>,
    pub front: bool,
    pub back: bool,
    pub through: bool,
    /// The inner copper layers that the file lists for it. "*.Cu" is all of them.
    pub inner: Vec<String>,
    pub unplated: bool,
    /// The polygons of a custom pad, with the width of their line.
    pub polys: Vec<(Vec<P>, f64)>,
    /// A custom pad whose anchor is a circle.
    pub round_anchor: bool,
    /// Some of its copper is not understood: it may reach further than `size` and `polys` say.
    pub more: bool,
    /// How far from `mid` the copper that is not understood can reach.
    pub reach: f64,
    /// Its copper can be less than is read: corners are cut off, or it leaves out layers that nothing connects to it on.
    pub less: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Foot {
    pub reference: String,
    pub value: String,
    /// The footprint without its library.
    pub package: String,
    pub at: P,
    pub turn: f64,
    pub back: bool,
    pub attrs: Vec<String>,
    pub mask_margin: Option<f64>,
    pub pads: Vec<Pad>,
    /// The lines of its courtyard on the front and on the back, at their places on the board.
    pub court: (Vec<Edge>, Vec<Edge>),
    /// Lines of a courtyard that are not understood.
    pub odd_court: usize,
}

/// A hole of a footprint at its place on the board.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bore {
    pub at: P,
    /// Width and height, which are not the same in a slot.
    pub size: P,
    pub turn: f64,
    pub plated: bool,
}

/// The holes of some pads, each place once and with its largest size.
fn bores<'a>(pads: impl Iterator<Item = &'a Pad>) -> Vec<Bore> {
    let mut out: Vec<Bore> = vec![];
    for p in pads {
        let Some((size, at)) = p.drill else { continue };
        let b = Bore { at, size, turn: p.turn, plated: !p.unplated };
        match out.iter_mut().find(|o| dist(o.at, at) < 1e-6) {
            Some(o) if o.size.0 * o.size.1 < size.0 * size.1 => *o = b,
            Some(_) => {}
            None => out.push(b),
        }
    }
    out
}

impl Foot {
    pub fn has(&self, attr: &str) -> bool {
        self.attrs.iter().any(|a| a == attr)
    }

    /// Its holes without a pad number, in the order of the file.
    pub fn bare_holes(&self) -> Vec<Bore> {
        bores(self.pads.iter().filter(|p| p.number.is_empty()))
    }

    /// The hole that the reference alone names: the only one without a pad number, or the largest one where all pads have one
    /// number, as in a mounting hole with a ring of vias. None when it could be more than one.
    pub fn main_hole(&self) -> Option<Bore> {
        let bare = self.bare_holes();
        if let [one] = bare.as_slice() {
            return Some(*one);
        }
        if !bare.is_empty() || self.pads.windows(2).any(|w| w[0].number != w[1].number) {
            return None;
        }
        let area = |b: &Bore| b.size.0 * b.size.1;
        let mut all = bores(self.pads.iter());
        all.sort_by(|a, b| area(b).total_cmp(&area(a)));
        match all.as_slice() {
            [one] => Some(*one),
            [large, next, ..] if area(large) > area(next) * 1.01 => Some(*large),
            _ => None,
        }
    }

    /// Whether it is there for a screw: by the name of its footprint, by a reference such as H1, or because it has holes without a
    /// number and nothing else.
    pub fn is_mounting_hole(&self) -> bool {
        let package = self.package.to_lowercase().replace(['_', '-'], "");
        let letters = self.reference.trim_end_matches(|c: char| c.is_ascii_digit());
        let named = package.contains("mountinghole") || matches!(letters, "H" | "MH");
        named && self.main_hole().is_some() || !self.pads.is_empty() && self.pads.iter().all(|p| p.number.is_empty() && p.drill.is_some())
    }

    /// Its holes with the names that `voltage measure --between` reads: H1, or J1.hole1 and J1.hole2.
    pub fn named_holes(&self) -> Vec<(String, Bore)> {
        match self.main_hole() {
            Some(b) => vec![(self.reference.clone(), b)],
            None => self.bare_holes().into_iter().enumerate().map(|(i, b)| (format!("{}.hole{}", self.reference, i + 1), b)).collect(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Track {
    pub net: String,
    pub layer: String,
    pub width: f64,
    pub from: P,
    /// The point in the middle of an arc.
    pub mid: Option<P>,
    pub to: P,
}

impl Track {
    pub fn length(&self) -> f64 {
        match self.mid {
            None => dist(self.from, self.to),
            Some(m) => match arc(self.from, m, self.to) {
                Some((_, r, _, sweep)) => r * sweep.abs(),
                None => dist(self.from, m) + dist(m, self.to),
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Edge {
    Line(P, P),
    Arc(P, P, P),
    Circle(P, f64),
}

#[derive(Debug, Clone, Default)]
pub struct Pcb {
    pub name: String,
    pub feet: Vec<Foot>,
    pub tracks: Vec<Track>,
    /// Net and place.
    pub vias: Vec<(String, P)>,
    /// The copper of each via: net, middle, diameter, and whether it goes through all layers.
    pub rings: Vec<(String, P, f64, bool)>,
    /// The hole of each via, in the order of `rings`. 0 when the file does not say.
    pub via_holes: Vec<f64>,
    /// Whether the copper of each via can be less than is read, in the same order.
    pub via_less: Vec<bool>,
    /// Nets that a copper zone is on.
    pub zoned: BTreeSet<String>,
    /// The filled copper of the zones: net, layer, outline, and the width of the line around it in files of KiCad 5.
    pub fills: Vec<(String, String, Vec<P>, f64)>,
    /// Tracks and vias that the file gives no width.
    pub no_width: usize,
    /// Nets with a zone that has no filled copper in the file.
    pub unfilled: BTreeSet<String>,
    /// Lines, shapes and text that are drawn on a copper layer, and on a solder mask layer, where a track can be too.
    pub copper_art: usize,
    pub mask_art: usize,
    /// How much larger than its pad an opening of the solder mask is, where nothing else is said.
    pub mask_margin: f64,
    /// The board, or a via on it, may leave vias open in the solder mask.
    pub open_vias: bool,
    pub edges: Vec<Edge>,
    /// Shapes of the outline that are not understood.
    pub unknown_edges: usize,
    pub copper: usize,
    /// How thick the board is in mm, 0 when the file does not say.
    pub thickness: f64,
    /// The drill and place file origin.
    pub aux: P,
    pub bytes: Vec<u8>,
}

pub fn dist(a: P, b: P) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// From a point to the inside of a polygon; 0 inside it.
pub fn to_polygon(at: P, points: &[P]) -> f64 {
    let (mut inside, mut near) = (false, f64::INFINITY);
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        if (a.1 > at.1) != (b.1 > at.1) && at.0 < a.0 + (at.1 - a.1) / (b.1 - a.1) * (b.0 - a.0) {
            inside = !inside;
        }
        let v = (b.0 - a.0, b.1 - a.1);
        let long = v.0 * v.0 + v.1 * v.1;
        let t = if long > 0. { (((at.0 - a.0) * v.0 + (at.1 - a.1) * v.1) / long).clamp(0., 1.) } else { 0. };
        near = near.min(dist(at, (a.0 + t * v.0, a.1 + t * v.1)));
    }
    if inside { 0. } else { near }
}

/// Turned about the origin, the way KiCad does: counter clockwise, with y going down.
pub fn turned(p: P, deg: f64) -> P {
    let (s, c) = deg.to_radians().sin_cos();
    (p.0 * c + p.1 * s, p.1 * c - p.0 * s)
}

/// The arc through three points: its middle, its radius, the angle of the first point and how far it turns from there.
/// None when the three points are on one line.
pub fn arc(a: P, m: P, b: P) -> Option<(P, f64, f64, f64)> {
    let d = 2. * (a.0 * (m.1 - b.1) + m.0 * (b.1 - a.1) + b.0 * (a.1 - m.1));
    if d.abs() < 1e-9 {
        return None;
    }
    let sq = |p: P| p.0 * p.0 + p.1 * p.1;
    let c = ((sq(a) * (m.1 - b.1) + sq(m) * (b.1 - a.1) + sq(b) * (a.1 - m.1)) / d, (sq(a) * (b.0 - m.0) + sq(m) * (a.0 - b.0) + sq(b) * (m.0 - a.0)) / d);
    let angle = |p: P| (p.1 - c.1).atan2(p.0 - c.0);
    let full = std::f64::consts::TAU;
    let (from, mid, to) = (angle(a), angle(m), angle(b));
    let (to_mid, to_end) = ((mid - from).rem_euclid(full), (to - from).rem_euclid(full));
    let sweep = if to_mid <= to_end { to_end } else { to_end - full };
    Some((c, dist(c, a), from, sweep))
}

/// Lines of an outline as straight pieces, a curve in steps of at most 3 degrees.
pub fn pieces(edges: &[Edge]) -> Vec<(P, P)> {
    let mut out = vec![];
    let mut bend = |c: P, r: f64, from: f64, sweep: f64| {
        let n = (sweep.abs() / 3f64.to_radians()).ceil().max(1.) as usize;
        let at = |i: usize| {
            let a = from + sweep * i as f64 / n as f64;
            (c.0 + r * a.cos(), c.1 + r * a.sin())
        };
        out.extend((0..n).map(|i| (at(i), at(i + 1))));
    };
    let mut straight = vec![];
    for e in edges {
        match *e {
            Edge::Line(a, b) => straight.push((a, b)),
            Edge::Circle(c, r) => bend(c, r, 0., std::f64::consts::TAU),
            Edge::Arc(a, m, b) => match arc(a, m, b) {
                Some((c, r, from, sweep)) => bend(c, r, from, sweep),
                None => straight.extend([(a, m), (m, b)]),
            },
        }
    }
    out.extend(straight);
    out
}

/// Whether a point is inside of what these lines close, by how often a way to the right crosses them. A slot in a board is outside.
pub fn within(p: P, lines: &[(P, P)]) -> bool {
    lines.iter().filter(|(a, b)| (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0)).count() % 2 == 1
}

/// Whether the lines close: every end meets another one.
pub fn closes(lines: &[(P, P)]) -> bool {
    let ends: Vec<P> = lines.iter().flat_map(|l| [l.0, l.1]).collect();
    !lines.is_empty() && ends.iter().enumerate().all(|(i, p)| ends.iter().enumerate().any(|(k, q)| k / 2 != i / 2 && dist(*p, *q) < 1e-2))
}

fn num(n: &Node, i: usize, what: &str) -> Result<f64, String> {
    n.at(i).parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("a {what} of the board is not a number: {}", n.at(i)))
}

fn xy(n: &Node, name: &str) -> Result<P, String> {
    let c = n.one(name).ok_or_else(|| format!("a {} of the board has no {name}", n.name()))?;
    Ok((num(c, 1, name)?, num(c, 2, name)?))
}

/// How far from the middle of its pad a primitive of a custom pad can reach; infinite when that cannot be told.
fn reach(g: &Node) -> f64 {
    let point = |n: Option<&Node>| -> Option<P> {
        let n = n?;
        Some((n.at(1).parse::<f64>().ok()?, n.at(2).parse::<f64>().ok()?))
    };
    let far = |p: P| p.0.hypot(p.1);
    // An arc can bulge beyond its three points, and never beyond its circle.
    let curve = |n: &Node| -> Option<f64> {
        let (a, m, b) = (point(n.one("start"))?, point(n.one("mid"))?, point(n.one("end"))?);
        Some(match arc(a, m, b) {
            Some((c, r, _, _)) => far(c) + r,
            None => far(a).max(far(m)).max(far(b)),
        })
    };
    let points = || -> Option<f64> {
        let mut most: f64 = 0.;
        for p in g.one("pts")?.items().iter().skip(1) {
            most = most.max(match p.name() {
                "xy" => far(point(Some(p))?),
                "arc" => curve(p)?,
                _ => return None,
            });
        }
        Some(most)
    };
    let body = match g.name() {
        "gr_line" | "gr_rect" => point(g.one("start")).zip(point(g.one("end"))).map(|(a, b)| a.0.abs().max(b.0.abs()).hypot(a.1.abs().max(b.1.abs()))),
        "gr_circle" => point(g.one("center")).zip(point(g.one("end"))).map(|(c, e)| far(c) + dist(c, e)),
        "gr_arc" => curve(g),
        "gr_poly" | "gr_curve" => points(),
        _ => None,
    };
    let wide = g.one("width").or_else(|| g.one("stroke").and_then(|s| s.one("width"))).and_then(|x| x.at(1).parse::<f64>().ok()).unwrap_or(0.);
    body.map(|d| d + wide).filter(|d| d.is_finite()).unwrap_or(f64::INFINITY)
}

/// The place and the angle of "(at x y [angle])".
fn placed(n: &Node) -> Result<(P, f64), String> {
    let c = n.one("at").ok_or_else(|| format!("a {} of the board has no place", n.name()))?;
    let turn = if c.at(3).is_empty() || c.at(3) == "unlocked" { 0. } else { num(c, 3, "angle")? };
    Ok(((num(c, 1, "place")?, num(c, 2, "place")?), turn))
}

/// The name of a net. A number that the list of the board does not have is refused; a board without a list has the names in place.
fn net_of(n: &Node, numbers: &BTreeMap<String, String>) -> Result<String, String> {
    let Some(net) = n.one("net") else { return Ok(String::new()) };
    let name = match net.items().len() {
        0 | 1 => String::new(),
        2 if !numbers.is_empty() && !numbers.contains_key(net.at(1)) && net.at(1) != "0" && net.at(1).parse::<u32>().is_ok() => {
            return Err(format!("a {} of the board is on net {}, which is not in its list of nets", n.name(), net.at(1)));
        }
        2 => numbers.get(net.at(1)).cloned().unwrap_or_else(|| net.at(1).to_string()),
        _ => net.at(2).to_string(),
    };
    Ok(if name.starts_with("unconnected-(") { String::new() } else { name })
}

/// A drawing item of the board or of a footprint, when it is on the layer `on`.
fn edge(n: &Node, on: &str, place: &dyn Fn(P) -> P, edges: &mut Vec<Edge>, unknown: &mut usize) -> Result<(), String> {
    if n.one("layer").map_or(true, |l| l.at(1) != on) {
        return Ok(());
    }
    match n.name().trim_start_matches("gr_").trim_start_matches("fp_") {
        "line" => edges.push(Edge::Line(place(xy(n, "start")?), place(xy(n, "end")?))),
        "rect" => {
            let (a, b) = (xy(n, "start")?, xy(n, "end")?);
            let c = [a, (b.0, a.1), b, (a.0, b.1)].map(place);
            edges.extend((0..4).map(|i| Edge::Line(c[i], c[(i + 1) % 4])));
        }
        "arc" if n.one("mid").is_some() => edges.push(Edge::Arc(place(xy(n, "start")?), place(xy(n, "mid")?), place(xy(n, "end")?))),
        "circle" => {
            let (c, e) = (xy(n, "center")?, xy(n, "end")?);
            edges.push(Edge::Circle(place(c), dist(c, e)));
        }
        "poly" => {
            let mut points = vec![];
            for p in n.one("pts").map_or(&[][..], |p| p.items()).iter().skip(1) {
                if p.name() == "xy" {
                    points.push(place((num(p, 1, "point")?, num(p, 2, "point")?)));
                } else {
                    *unknown += 1;
                }
            }
            for i in 0..points.len() {
                edges.push(Edge::Line(points[i], points[(i + 1) % points.len()]));
            }
        }
        "text" | "text_box" => {}
        _ => *unknown += 1,
    }
    Ok(())
}

/// "(solder_mask_margin 0.05)" of a pad, a footprint or the setup of the board.
fn margin(n: &Node, name: &str) -> Result<Option<f64>, String> {
    n.one(name).map(|m| num(m, 1, name)).transpose()
}

/// Whether "(tenting ...)" leaves a side open: "(tenting front)" and "(tenting none)" do, "(tenting front back)" does not. KiCad
/// 10 writes "(tenting (front yes) (back yes))".
fn untented(n: &Node) -> bool {
    n.one("tenting").is_some_and(|t| ["front", "back"].iter().any(|side| !t.items().iter().any(|x| x.is_word(side)) && !t.one(side).is_some_and(|s| s.at(1) == "yes")))
}

/// Whether a pad or a via can have less copper than is read: corners that are cut off, or layers that it leaves out because nothing
/// connects to it there.
fn less(n: &Node) -> bool {
    ["chamfer", "chamfer_ratio", "remove_unused_layers"].iter().any(|k| n.one(k).is_some_and(|x| x.at(1) != "no"))
}

/// The layers that a drawing is on.
fn drawn_on<'b>(n: &'b Node) -> Vec<&'b str> {
    n.all("layer").chain(n.all("layers")).flat_map(|l| l.items().iter().skip(1).map(|x| x.text())).collect()
}

fn foot(f: &Node, numbers: &BTreeMap<String, String>) -> Result<Foot, String> {
    let property = |name: &str| f.all("property").find(|p| p.at(1) == name).map(|p| p.at(2).to_string());
    let old = |kind: &str| f.all("fp_text").find(|t| t.at(1) == kind).map(|t| t.at(2).to_string());
    let (at, turn) = placed(f)?;
    let mut out = Foot {
        reference: property("Reference").or_else(|| old("reference")).unwrap_or_default(),
        value: property("Value").or_else(|| old("value")).unwrap_or_default(),
        package: f.at(1).rsplit(':').next().unwrap_or("").to_string(),
        at,
        turn,
        back: f.one("layer").is_some_and(|l| l.at(1) == "B.Cu"),
        attrs: f.all("attr").flat_map(|a| a.items().iter().skip(1).map(|x| x.text().to_string())).collect(),
        mask_margin: margin(f, "solder_mask_margin")?,
        pads: vec![],
        court: (vec![], vec![]),
        odd_court: 0,
    };
    let stands = |p: P| {
        let r = turned(p, turn);
        (at.0 + r.0, at.1 + r.1)
    };
    for s in f.items().iter().filter(|s| s.name().starts_with("fp_")) {
        edge(s, "F.CrtYd", &stands, &mut out.court.0, &mut out.odd_court)?;
        edge(s, "B.CrtYd", &stands, &mut out.court.1, &mut out.odd_court)?;
    }
    for p in f.all("pad") {
        let (rel, angle) = placed(p)?;
        let r = turned(rel, turn);
        let place = (at.0 + r.0, at.1 + r.1);
        let size = xy(p, "size")?;
        let drill = p.one("drill");
        let offset = match drill.and_then(|d| d.one("offset")) {
            Some(o) => turned((num(o, 1, "offset")?, num(o, 2, "offset")?), angle),
            None => (0., 0.),
        };
        let hole = match drill {
            Some(d) if d.at(1) == "oval" => Some((num(d, 2, "drill")?, num(d, 3, "drill")?)),
            Some(d) if !d.at(1).is_empty() => {
                let w = num(d, 1, "drill")?;
                Some((w, w))
            }
            _ => None,
        };
        let layers = p.one("layers").ok_or_else(|| format!("{} pad {} of the board has no layers", out.reference, p.at(1)))?;
        let layers: Vec<&str> = layers.items().iter().skip(1).map(|x| x.text()).collect();
        let on = |name: &str| layers.iter().any(|l| *l == name || *l == "*.Cu" || *l == "F&B.Cu");
        let mid = (place.0 + offset.0, place.1 + offset.1);
        let custom = p.at(3) == "custom";
        let (mut polys, mut more) = (vec![], p.at(3) == "trapezoid");
        let mut far: f64 = 0.;
        if more {
            let delta = p.one("rect_delta").map_or(0., |d| d.at(1).parse::<f64>().unwrap_or(f64::INFINITY).abs() + d.at(2).parse::<f64>().unwrap_or(f64::INFINITY).abs());
            far = (size.0 + delta).hypot(size.1 + delta) / 2.;
        }
        for g in p.one("primitives").filter(|_| custom).map_or(&[][..], |x| x.items()).iter().skip(1) {
            if g.name() != "gr_poly" {
                more = true;
                far = far.max(reach(g));
                continue;
            }
            let mut points = vec![];
            for x in g.one("pts").map_or(&[][..], |x| x.items()).iter().skip(1) {
                if x.name() == "xy" {
                    let r = turned((num(x, 1, "point")?, num(x, 2, "point")?), angle);
                    points.push((mid.0 + r.0, mid.1 + r.1));
                } else {
                    more = true;
                    far = far.max(reach(g));
                }
            }
            let wide = match g.one("width").or_else(|| g.one("stroke").and_then(|s| s.one("width"))) {
                Some(x) => num(x, 1, "width")?,
                None => 0.,
            };
            if points.len() > 2 {
                polys.push((points, wide));
            }
        }
        // A pad with another shape on each layer: only the first shape is read.
        if p.one("padstack").is_some() {
            more = true;
            far = f64::INFINITY;
        }
        let masked = |name: &str| layers.iter().any(|l| *l == name || *l == "*.Mask" || *l == "F&B.Mask");
        let round_anchor = custom && !p.one("options").is_some_and(|o| o.one("anchor").is_some_and(|a| a.at(1) == "rect"));
        out.pads.push(Pad {
            number: p.at(1).to_string(),
            function: p.one("pinfunction").map(|n| n.at(1).to_string()).unwrap_or_default(),
            pin_type: p.one("pintype").map(|n| n.at(1).to_string()).unwrap_or_default(),
            net: net_of(p, numbers)?,
            mid,
            polys,
            round_anchor,
            more,
            reach: far,
            less: less(p),
            size,
            turn: angle,
            shape: p.at(3).to_string(),
            // A corner that is cut off lies inside one that is rounded by as much.
            round: margin(p, "roundrect_rratio")?.unwrap_or(0.).min(margin(p, "chamfer_ratio")?.unwrap_or(0.5)).clamp(0., 0.5),
            mask: (masked("F.Mask"), masked("B.Mask")),
            mask_margin: margin(p, "solder_mask_margin")?,
            drill: hole.map(|h| (h, place)),
            front: on("F.Cu"),
            back: on("B.Cu"),
            through: p.at(2) == "thru_hole",
            inner: layers.iter().filter(|l| **l == "*.Cu" || l.starts_with("In") && l.ends_with(".Cu")).map(|l| l.to_string()).collect(),
            unplated: p.at(2) == "np_thru_hole",
        });
    }
    Ok(out)
}

pub fn read(text: &str) -> Result<Pcb, String> {
    let root = parse(text)?;
    if root.name() != "kicad_pcb" {
        return Err("it is not a KiCad board (.kicad_pcb) of version 6 or later".into());
    }
    let mut numbers = BTreeMap::new();
    for n in root.all("net") {
        numbers.insert(n.at(1).to_string(), n.at(2).to_string());
    }
    let mut out = Pcb::default();
    out.copper = root.one("layers").map_or(0, |l| l.items().iter().skip(1).filter(|n| n.at(1).ends_with(".Cu")).count());
    if let Some(o) = root.one("setup").and_then(|s| s.one("aux_axis_origin")) {
        out.aux = (num(o, 1, "origin")?, num(o, 2, "origin")?);
    }
    if let Some(g) = root.one("general") {
        out.thickness = margin(g, "thickness")?.unwrap_or(0.).max(0.);
    }
    if let Some(s) = root.one("setup") {
        out.mask_margin = margin(s, "pad_to_mask_clearance")?.unwrap_or(0.);
        out.open_vias = s.one("pcbplotparams").and_then(|p| p.one("viasonmask")).is_some_and(|v| v.at(1) == "yes" || v.at(1) == "true") || untented(s);
    }
    // Drawings of the board and of its footprints that are copper, or that open the solder mask.
    let drawings = root.items().iter().chain(root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module")).flat_map(|f| f.items()));
    for n in drawings.filter(|n| n.name().starts_with("gr_") || n.name().starts_with("fp_") || n.name() == "property" && !n.hidden()) {
        let on = drawn_on(n);
        out.copper_art += usize::from(on.iter().any(|l| l.ends_with(".Cu")));
        out.mask_art += usize::from(on.iter().any(|l| l.ends_with(".Mask")));
    }
    let same = |p: P| p;
    for n in root.items() {
        match n.name() {
            "footprint" | "module" => {
                let f = foot(n, &numbers)?;
                let (at, turn) = (f.at, f.turn);
                let place = move |p: P| {
                    let r = turned(p, turn);
                    (at.0 + r.0, at.1 + r.1)
                };
                for s in n.items().iter().filter(|s| s.name().starts_with("fp_")) {
                    edge(s, "Edge.Cuts", &place, &mut out.edges, &mut out.unknown_edges)?;
                }
                out.feet.push(f);
            }
            "segment" | "arc" => {
                let width = margin(n, "width")?.unwrap_or(0.);
                out.no_width += usize::from(width <= 0.);
                // A track that is open in the solder mask has (layers "F.Cu" "F.Mask").
                let on = drawn_on(n);
                out.mask_art += usize::from(on.iter().any(|l| l.ends_with(".Mask")));
                out.tracks.push(Track {
                    net: net_of(n, &numbers)?,
                    layer: on.iter().find(|l| l.ends_with(".Cu")).or(on.first()).ok_or("a track of the board has no layer")?.to_string(),
                    width,
                    from: xy(n, "start")?,
                    mid: if n.name() == "arc" { Some(xy(n, "mid")?) } else { None },
                    to: xy(n, "end")?,
                });
            }
            "via" => {
                out.vias.push((net_of(n, &numbers)?, xy(n, "at")?));
                let whole = !n.items().iter().any(|x| x.is_word("blind") || x.is_word("micro") || x.is_word("buried"));
                // A via can be larger on another layer: the largest counts on all of them.
                let mut size = margin(n, "size")?.unwrap_or(0.);
                for l in n.one("padstack").map_or(&[][..], |x| x.items()) {
                    size = size.max(margin(l, "size")?.unwrap_or(0.));
                }
                out.no_width += usize::from(size <= 0.);
                out.open_vias |= untented(n);
                out.via_holes.push(margin(n, "drill")?.unwrap_or(0.));
                out.via_less.push(less(n) || n.one("padstack").is_some());
                out.rings.push((net_of(n, &numbers)?, xy(n, "at")?, size, whole));
            }
            "zone" => {
                let name = n.one("net_name").map_or_else(|| net_of(n, &numbers), |x| Ok(x.at(1).to_string()))?;
                // Up to KiCad 5 the outline of the copper was drawn with a line of the least width, half of it outside.
                let old = root.one("version").and_then(|v| v.at(1).parse::<u32>().ok()).is_some_and(|v| v < 20_250_210);
                let thin = n.one("filled_areas_thickness").is_some_and(|t| t.at(1) == "no");
                let line = if old && !thin { margin(n, "min_thickness")?.unwrap_or(0.) } else { 0. };
                let mut filled = false;
                for f in n.all("filled_polygon") {
                    let mut points = vec![];
                    for x in f.one("pts").map_or(&[][..], |x| x.items()).iter().skip(1) {
                        if x.name() == "xy" {
                            points.push((num(x, 1, "point")?, num(x, 2, "point")?));
                        } else {
                            let bend = ["start", "mid", "end"].map(|k| xy(x, k));
                            for p in bend {
                                points.push(p?);
                            }
                        }
                    }
                    filled = true;
                    // KiCad 5 writes the layer on the zone only.
                    let on = f.one("layer").or_else(|| n.one("layer")).ok_or("a filled zone of the board has no layer")?;
                    out.fills.push((name.clone(), on.at(1).to_string(), points, line));
                }
                // A rule area has no copper of its own.
                if !filled && n.one("keepout").is_none() {
                    out.unfilled.insert(name.clone());
                }
                if !name.is_empty() {
                    out.zoned.insert(name);
                }
            }
            g if g.starts_with("gr_") => edge(n, "Edge.Cuts", &same, &mut out.edges, &mut out.unknown_edges)?,
            _ => {}
        }
    }
    Ok(out)
}

/// The most a board file may hold.
const MOST: u64 = 200_000_000;

pub fn load(path: &Path) -> Result<Pcb, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{} was not opened: {e}", path.display()))?;
    if !meta.is_file() || meta.len() > MOST {
        return Err(format!("{} is not a file of at most {} MB", path.display(), MOST / 1_000_000));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{} was not opened: {e}", path.display()))?;
    let mut out = read(&String::from_utf8_lossy(&bytes)).map_err(|e| format!("{}: {e}", path.display()))?;
    out.name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    out.bytes = bytes;
    Ok(out)
}

impl Pcb {
    /// The box around everything on the outline layer, whether or not all of it is understood.
    pub fn bounds(&self) -> Option<(P, P)> {
        let mut points = vec![];
        for e in &self.edges {
            match *e {
                Edge::Line(a, b) => points.extend([a, b]),
                Edge::Circle(c, r) => points.extend([(c.0 - r, c.1 - r), (c.0 + r, c.1 + r)]),
                Edge::Arc(a, m, b) => {
                    points.extend([a, m, b]);
                    if let Some((c, r, from, sweep)) = arc(a, m, b) {
                        let full = std::f64::consts::TAU;
                        for k in 0..4 {
                            let angle = f64::from(k) * std::f64::consts::FRAC_PI_2;
                            let d = (angle - from).rem_euclid(full);
                            let inside = if sweep > 0. { d <= sweep } else { d - full >= sweep };
                            if inside {
                                points.push((c.0 + r * angle.cos(), c.1 + r * angle.sin()));
                            }
                        }
                    }
                }
            }
        }
        let first = *points.first()?;
        Some(points.iter().fold((first, first), |b, p| ((b.0 .0.min(p.0), b.0 .1.min(p.1)), (b.1 .0.max(p.0), b.1 .1.max(p.1)))))
    }

    /// Width and height of the board, when all of its outline is understood.
    pub fn size(&self) -> Option<P> {
        if self.unknown_edges > 0 {
            return None;
        }
        self.bounds().map(|b| (b.1 .0 - b.0 .0, b.1 .1 - b.0 .1))
    }

    /// References that more than one footprint has.
    pub fn twice(&self) -> Vec<String> {
        let mut n: BTreeMap<&str, usize> = BTreeMap::new();
        self.feet.iter().filter(|f| !f.reference.is_empty() && !f.reference.contains('*')).for_each(|f| *n.entry(f.reference.as_str()).or_default() += 1);
        crate::board_check::sorted(n.into_iter().filter(|x| x.1 > 1).map(|x| x.0.to_string()))
    }
}

/// The net that a person means: by its whole name, or by what follows the last "/" when that is one net only.
pub fn net_named<'a>(names: impl IntoIterator<Item = &'a String>, written: &str) -> Result<&'a String, String> {
    let all: BTreeSet<&String> = names.into_iter().collect();
    let want = written.trim().trim_start_matches('/');
    if let Some(n) = all.iter().find(|n| n.trim_start_matches('/') == want) {
        return Ok(*n);
    }
    let by_end: Vec<&&String> = all.iter().filter(|n| n.rsplit('/').next() == Some(want)).collect();
    match by_end.as_slice() {
        [one] => Ok(**one),
        [] => Err(format!("there is no net {written}")),
        many => Err(format!("{written} is the end of more than one net: {}. Write the whole name", many.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", "))),
    }
}
