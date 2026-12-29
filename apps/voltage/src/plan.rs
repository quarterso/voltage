//! KiCad's boards and schematics as drawings to look at. Read only: nothing here writes a file of KiCad's.

use std::collections::HashMap;

use quarter_plan::{Layer, P, Part, Plan, Shape, Side, arc, circle};

use crate::kicad::{Node, parse};

/// The drawing of a schematic with a voltage written at each of these places. The drawing that is given is left as it is.
pub fn with_voltages(plan: &Plan, at: &[((f32, f32), String)]) -> Plan {
    let mut p = plan.clone();
    if at.is_empty() {
        return p;
    }
    let layer = p.layers.len() as u16;
    p.layers.push(Layer { name: "Voltages".into(), ink: [176, 0, 112], cover: 1., on: true });
    for (at, text) in at {
        p.add(Shape::Text { at: (at.0, at.1 - 0.4), text: text.clone(), high: 1.27, turn: 0., across: Side::Middle, up: Side::End }, layer, 0, 0);
    }
    p
}

/// A board or a schematic as a drawing.
#[derive(Debug, Clone, Default)]
pub struct Board {
    pub plan: Plan,
    pub board: bool,
    /// Millimetres from side to side, for a board with an outline.
    pub size: Option<P>,
    /// Layers of copper, holes, and the thinnest track.
    pub copper: usize,
    pub holes: usize,
    pub thinnest: Option<f32>,
    /// Other sheets that a schematic shows as a box.
    pub sheets: Vec<String>,
}

pub fn read(text: &str) -> Result<Board, String> {
    let root = parse(text)?;
    match root.name() {
        "kicad_pcb" => Ok(board(&root)),
        "kicad_sch" => Ok(schematic(&root)),
        _ => Err("it is not a KiCad schematic or board of version 6 or later".into()),
    }
}

/// What a drawing needs of a list, over what every reader does.
trait Drawn {
    fn points(&self) -> Vec<P>;
    /// How a text is written: its height, and which side of it its place is at.
    fn letters(&self) -> (f32, Side, Side, bool);
}

impl Drawn for Node<'_> {
    fn points(&self) -> Vec<P> {
        // Curved corners of a zone are arcs between the points.
        self.one("pts").map_or(vec![], |p| p.items().iter().flat_map(|n| match n.name() {
            "xy" => vec![(n.num(1), n.num(2))],
            "arc" => match (n.pair("start"), n.pair("mid"), n.pair("end")) { (Some(a), Some(m), Some(b)) => arc(a, m, b), _ => vec![] },
            _ => vec![],
        }).collect())
    }

    fn letters(&self) -> (f32, Side, Side, bool) {
        let e = self.one("effects");
        let high = e.and_then(|e| e.one("font")).and_then(|f| f.pair("size")).map_or(1.27, |s| s.0);
        let just = e.and_then(|e| e.one("justify"));
        let has = |w: &str| just.is_some_and(|j| j.items().iter().any(|n| n.text() == w));
        (high, if has("left") { Side::Start } else if has("right") { Side::End } else { Side::Middle }, if has("top") { Side::Start } else if has("bottom") { Side::End } else { Side::Middle }, has("mirror"))
    }
}

/// Turned about the origin, the way KiCad does: against the clock, with y going down.
fn turned(p: P, deg: f32) -> P {
    let (s, c) = deg.to_radians().sin_cos();
    (p.0 * c + p.1 * s, p.1 * c - p.0 * s)
}

/// How wide a letter is at most, for a capital that is 1 high. Measured on the font of the window.
pub fn letter(c: char) -> f32 {
    match c {
        'W' | 'M' | 'm' | 'w' | '@' | '%' => 1.45,
        '…' | '—' => 1.35,
        'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '|' | '!' | '\'' | '(' | ')' | '[' | ']' | ' ' | 'f' | 't' | 'r' | '/' | '\\' | '`' | '-' => 0.7,
        '"' | '1' | '*' | '°' => 0.8,
        c if c.is_ascii_uppercase() || c.is_ascii_digit() => 1.1,
        c if c.is_ascii() => 1.,
        _ => 1.2,
    }
}

/// The room that a text takes, as it is painted: turned about its place.
pub fn text_room(s: &Shape) -> Option<(P, P)> {
    let Shape::Text { at, text, high, turn, across, up } = s else { return None };
    let wide = text.lines().map(|l| l.chars().map(letter).sum::<f32>()).fold(0., f32::max) * high;
    if wide == 0. {
        return None;
    }
    let tall = high * (1. + 1.6 * (text.lines().count().max(1) - 1) as f32);
    let left = match across { Side::Start => 0., Side::Middle => -wide / 2., Side::End => -wide };
    // Letters such as g and p hang below the line.
    let top = match up { Side::Start => 0., Side::Middle => -tall / 2., Side::End => -tall };
    let (low, (sin, cos)) = (top + tall + 0.35 * high, turn.to_radians().sin_cos());
    let corners = [(left, top), (left + wide, top), (left, low), (left + wide, low)].map(|(x, y)| (at.0 + x * cos + y * sin, at.1 + y * cos - x * sin));
    Some(corners.iter().fold((corners[0], corners[0]), |r, p| ((r.0.0.min(p.0), r.0.1.min(p.1)), (r.1.0.max(p.0), r.1.1.max(p.1)))))
}

/// Left and top, right and bottom of everything that is painted, the texts too. `level` is for a page that writes turned
/// texts level.
pub fn whole(p: &Plan, level: bool) -> Option<(P, P)> {
    let room = |i: &quarter_plan::Item| match &i.shape {
        Shape::Text { at, text, high, across, up, .. } if level => text_room(&i.shape).into_iter().chain(text_room(&Shape::Text { at: *at, text: text.clone(), high: *high, turn: 0., across: *across, up: *up })).collect(),
        Shape::Text { .. } => text_room(&i.shape).into_iter().collect::<Vec<_>>(),
        _ => vec![i.room],
    };
    p.items.iter().flat_map(room).reduce(|a, b| ((a.0.0.min(b.0.0), a.0.1.min(b.0.1)), (a.1.0.max(b.1.0), a.1.1.max(b.1.1))))
}

/// Where the voltages of the nets go: as small as the names, beside their wire, and never on a name, a symbol or each
/// other. `marks` are places on the nets, `high` is the height of a capital. One without room gets no place, for a name
/// is worth more than a number that a larger view shows.
pub fn aside(p: &Plan, marks: &[(P, String)], high: f32) -> Vec<Option<(P, P)>> {
    const WIRES: u16 = 1;
    let gap = 0.3 * high;
    let near = |r: &(P, P), s: &(P, P), by: f32| r.0.0 < s.1.0 + by && s.0.0 < r.1.0 + by && r.0.1 < s.1.1 + by && s.0.1 < r.1.1 + by;
    let (mut wires, mut solid) = (vec![], vec![]);
    for i in &p.items {
        match &i.shape {
            // The window writes them level, whichever way they stand in the file.
            Shape::Text { at, text, high, across, up, .. } => {
                solid.extend(text_room(&i.shape));
                solid.extend(text_room(&Shape::Text { at: *at, text: text.clone(), high: *high, turn: 0., across: *across, up: *up }));
            }
            _ if i.layer == WIRES => wires.push(i.room),
            _ => solid.push(i.room),
        }
    }
    let mut out: Vec<Option<(P, P)>> = vec![];
    for (at, text) in marks {
        let (wide, tall) = (text.chars().map(letter).sum::<f32>() * high + 1.1 * high, 1.9 * high);
        // Its wire, level or upright: the number may stand anywhere along it.
        let on = |w: &&(P, P)| w.0.0 <= at.0 + 0.1 && at.0 <= w.1.0 + 0.1 && w.0.1 <= at.1 + 0.1 && at.1 <= w.1.1 + 0.1;
        let mut tries: Vec<(f32, (P, P))> = vec![];
        for w in wires.iter().filter(on).chain([&(*at, *at)]) {
            let level = w.1.0 - w.0.0 >= w.1.1 - w.0.1;
            for k in -40..=40 {
                let by = k as f32 * 0.635;
                let (x, y) = if level { (at.0 + by, at.1) } else { (at.0, at.1 + by) };
                if x < w.0.0 - 0.1 || x > w.1.0 + 0.1 || y < w.0.1 - 0.1 || y > w.1.1 + 0.1 {
                    continue;
                }
                for (worse, left, top) in [(0., x - wide / 2., y + gap), (0.1, x - wide / 2., y - gap - tall), (0.2, x + gap, y - tall / 2.), (0.3, x - gap - wide, y - tall / 2.)] {
                    tries.push((by.abs() + worse, ((left, top), (left + wide, top + tall))));
                }
            }
        }
        tries.sort_by(|a, b| a.0.total_cmp(&b.0));
        let free = |r: &(P, P)| !solid.iter().any(|s| near(r, s, 0.1)) && !out.iter().flatten().any(|s| near(r, s, 0.2));
        // Best beside all wires. On one of them it can still be read.
        let place = tries.iter().find(|t| free(&t.1) && !wires.iter().any(|w| near(&t.1, w, 0.))).or_else(|| tries.iter().find(|t| free(&t.1)));
        out.push(place.map(|t| t.1));
    }
    out
}

/// The numbers above a schematic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Count {
    pub components: usize,
    /// Of these, the ones that are marked as not on the board. A netlist does not list them.
    pub off_board: usize,
    pub nets: usize,
    /// With more than one, the numbers are those of all of them.
    pub sheets: usize,
}

/// Components and nets of a schematic with the sheets below it, as a netlist has them. When the nets cannot be followed
/// it says why, and there is no number.
pub fn count(text: &str, open: &dyn Fn(&str) -> Option<String>) -> Result<Count, String> {
    let doc = quarter_board::Doc::read(text.as_bytes())?;
    if !doc.alone() {
        return Err("This is a sheet of a larger project, and its nets continue on other sheets. Open the root schematic to see the number".into());
    }
    let w = crate::wired::read(text, open).map_err(|e| e.replacen("its sheet ", "Sheet ", 1).replacen(" is not there", " was not found", 1))?;
    let nets = w.count().ok_or("Some nets are connected through a bus, and Voltage does not follow buses")?;
    let many = |off: bool| {
        let all = || w.units.iter().filter(|u| !u.name.starts_with('#') && (!off || u.off_board));
        // The units of one chip are one component. Those without a number are each their own.
        let named: std::collections::BTreeSet<&str> = all().map(|u| u.name.as_str()).filter(|n| !n.ends_with('?')).collect();
        named.len() + all().filter(|u| u.name.ends_with('?')).count()
    };
    Ok(Count { components: many(false), off_board: many(true), nets, sheets: w.sheets.len() })
}

fn plus(a: P, b: P) -> P {
    (a.0 + b.0, a.1 + b.1)
}

/// A line or an area with a border, from one of KiCad's drawing items.
fn drawn(n: &Node, on: &dyn Fn(P) -> P) -> Vec<Shape> {
    let wide = n.one("stroke").and_then(|s| s.one("width")).or_else(|| n.one("width")).map_or(0.12, |w| w.num(1));
    let fill = n.one("fill").is_some_and(|f| matches!(f.at(1), "solid" | "yes") || f.one("type").is_some_and(|t| matches!(t.at(1), "solid" | "outline" | "background")));
    let line = |p: Vec<P>| Shape::Line { points: p.into_iter().map(on).collect(), wide: wide.max(0.01) };
    let kind = n.name().trim_start_matches("gr_").trim_start_matches("fp_");
    let closed = |mut l: Vec<P>| {
        let mut out = vec![];
        if fill {
            out.push(Shape::Area(vec![l.iter().copied().map(on).collect()]));
        }
        l.push(l[0]);
        out.push(line(l));
        out
    };
    match (kind, n.pair("start"), n.pair("end")) {
        ("line", Some(a), Some(b)) => vec![line(vec![a, b])],
        ("arc", Some(a), Some(b)) => match n.pair("mid") {
            Some(m) => vec![line(arc(a, m, b))],
            // Before version 6: the middle of the circle, a point on it, and how far around.
            None => {
                let deg = n.one("angle").map_or(90., |x| x.num(1));
                let r = (b.0 - a.0, b.1 - a.1);
                let k = (deg.abs() / 6.).ceil().max(2.) as usize;
                vec![line((0..=k).map(|i| plus(a, turned(r, -deg * i as f32 / k as f32))).collect())]
            }
        },
        ("rect" | "rectangle", Some(a), Some(b)) => closed(vec![a, (b.0, a.1), b, (a.0, b.1)]),
        ("circle", ..) => match (n.pair("center"), n.pair("end"), n.one("radius")) {
            (Some(m), Some(e), _) => closed(circle(m, (e.0 - m.0).hypot(e.1 - m.1))),
            (Some(m), _, Some(r)) => closed(circle(m, r.num(1))),
            _ => vec![],
        },
        ("poly" | "polyline" | "bezier" | "curve", ..) => {
            let p = n.points();
            if p.len() < 2 { vec![] } else if kind == "poly" || fill { closed(p) } else { vec![line(p)] }
        }
        _ => vec![],
    }
}

const FRONT: [u8; 3] = [200, 52, 52];
const BACK: [u8; 3] = [62, 112, 206];

fn board(root: &Node) -> Board {
    // The order of painting: the back first, as if one looked through the board from above.
    let named: Vec<&str> = root.one("layers").map_or(vec![], |l| l.items().iter().skip(1).map(|n| n.at(0 + 1)).collect());
    let copper: Vec<&str> = named.iter().copied().filter(|n| n.ends_with(".Cu")).collect();
    let mut order: Vec<String> = ["B.Fab", "B.CrtYd", "B.Paste", "B.Mask", "B.SilkS", "B.Cu"].map(String::from).to_vec();
    order.extend(copper.iter().rev().filter(|n| **n != "F.Cu" && **n != "B.Cu").map(|n| n.to_string()));
    order.extend(["F.Cu", "F.Mask", "F.Paste", "F.SilkS", "F.Fab", "F.CrtYd", "Edge.Cuts", "Dwgs.User", "Cmts.User", "Holes", "Words"].map(String::from));
    let inner = [[194, 154, 40], [60, 150, 100], [150, 90, 190], [60, 160, 180], [200, 110, 60], [120, 140, 60]];
    let mut next = 0;
    let layers = order.iter().map(|n| {
        let (ink, cover, on) = match n.as_str() {
            "F.Cu" => (FRONT, 0.8, true),
            "B.Cu" => (BACK, 0.8, true),
            "F.SilkS" => ([120, 112, 60], 0.95, true),
            "B.SilkS" => ([140, 90, 150], 0.8, false),
            "Edge.Cuts" => ([40, 44, 52], 1., true),
            "Holes" => ([246, 241, 234], 1., true),
            "Words" => ([255, 255, 255], 0.95, true),
            n if n.ends_with(".Cu") => { next += 1; (inner[(next - 1) % inner.len()], 0.7, false) }
            _ => ([130, 134, 142], 0.7, false),
        };
        Layer { name: n.clone(), ink, cover, on }
    }).collect();
    let mut p = Plan::new(layers);
    let place: HashMap<String, u16> = order.iter().enumerate().map(|(i, n)| (n.clone(), i as u16)).collect();
    // Version 5 and later wrote some names longer.
    let layer = |n: &str| place.get(match n { "F.Silkscreen" => "F.SilkS", "B.Silkscreen" => "B.SilkS", "F.Courtyard" => "F.CrtYd", "B.Courtyard" => "B.CrtYd", n => n }).copied();
    let (holes, words) = (place["Holes"], place["Words"]);
    let all_copper = || copper.iter().filter_map(|c| place.get(*c).copied()).collect::<Vec<_>>();
    // Nets have numbers in older files, and only their names in newer ones.
    let mut numbers: HashMap<&str, u32> = HashMap::new();
    for n in root.all("net") {
        let at = p.net(n.at(2));
        numbers.insert(n.at(1), at);
    }
    let net_of = |p: &mut Plan, n: &Node| -> u32 {
        let Some(n) = n.one("net") else { return 0 };
        match n.items().len() {
            0 | 1 => 0,
            2 => numbers.get(n.at(1)).copied().unwrap_or_else(|| p.net(n.at(1))),
            _ => p.net(n.at(2)),
        }
    };
    let mut out = Board { board: true, copper: copper.len(), ..Board::default() };
    let same = |q: P| q;
    let mut zones = 0;
    for n in root.items() {
        match n.name() {
            "segment" | "arc" => if let (Some(a), Some(b), Some(l)) = (n.pair("start"), n.pair("end"), n.one("layer").and_then(|l| layer(l.at(1)))) {
                let (wide, net) = (n.one("width").map_or(0.2, |w| w.num(1)), net_of(&mut p, n));
                out.thinnest = Some(out.thinnest.map_or(wide, |t| t.min(wide)));
                p.add(Shape::Line { points: n.pair("mid").map_or(vec![a, b], |m| arc(a, m, b)), wide }, l, net, 0);
            },
            "via" => if let Some(at) = n.pair("at") {
                let (size, drill, net) = (n.one("size").map_or(0.6, |s| s.num(1)), n.one("drill").map_or(0.3, |s| s.num(1)), net_of(&mut p, n));
                for l in all_copper() {
                    p.add(Shape::Area(vec![circle(at, size / 2.)]), l, net, 0);
                }
                p.add(Shape::Area(vec![circle(at, drill / 2.)]), holes, net, 0);
                out.holes += 1;
            },
            "zone" => {
                let net = net_of(&mut p, n);
                for f in n.all("filled_polygon") {
                    let l = f.one("layer").or_else(|| n.one("layer")).and_then(|l| layer(l.at(1)));
                    let points = f.points();
                    if let Some(l) = l.filter(|_| points.len() > 2) {
                        zones += 1;
                        p.add(Shape::Area(vec![points]), l, net, 0);
                    }
                }
                if n.one("filled_polygon").is_none() && n.one("keepout").is_none() && !p.left_out.iter().any(|l| l.starts_with("Copper areas")) {
                    p.left_out.push("Copper zones that are not filled. To fill them, press B in KiCad and save.".into());
                }
            }
            "gr_text" => if let (Some(at), Some(l)) = (n.one("at"), n.one("layer").and_then(|l| layer(l.at(1)))) {
                let (high, across, up, _) = n.letters();
                p.add(Shape::Text { at: (at.num(1), at.num(2)), text: n.at(1).into(), high, turn: at.num(3), across, up }, l, 0, 0);
            },
            g if g.starts_with("gr_") => if let Some(l) = n.one("layer").and_then(|l| layer(l.at(1))) {
                drawn(n, &same).into_iter().for_each(|s| p.add(s, l, 0, 0));
            },
            "footprint" | "module" => footprint(n, &mut p, &mut out, &layer, &all_copper(), &net_of, (holes, words)),
            "dimension" if !p.left_out.iter().any(|l| l.starts_with("Dimen")) => p.left_out.push("Dimensions.".into()),
            _ => {}
        }
    }
    let _ = zones;
    // The board itself is as large as its outline.
    let edge = place["Edge.Cuts"];
    let mut room = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    for i in p.items.iter().filter(|i| i.layer == edge) {
        room = ((room.0.0.min(i.room.0.0), room.0.1.min(i.room.0.1)), (room.1.0.max(i.room.1.0), room.1.1.max(i.room.1.1)));
    }
    if room.0.0 < room.1.0 {
        out.size = Some((room.1.0 - room.0.0, room.1.1 - room.0.1));
        p.room = room;
    }
    // Layers with nothing on them are not worth a line in a list, and the colours keep their places.
    out.plan = p;
    out
}

#[allow(clippy::type_complexity)]
fn footprint(n: &Node, p: &mut Plan, out: &mut Board, layer: &dyn Fn(&str) -> Option<u16>, copper: &[u16], net_of: &dyn Fn(&mut Plan, &Node) -> u32, (holes, words): (u16, u16)) {
    let at = n.one("at");
    let (mid, turn) = at.map_or(((0., 0.), 0.), |a| ((a.num(1), a.num(2)), a.num(3)));
    let on = |q: P| plus(mid, turned(q, turn));
    let property = |name: &str| n.all("property").find(|x| x.at(1) == name).map(|x| x.at(2).to_string());
    let old = |kind: &str| n.all("fp_text").find(|t| t.at(1) == kind).map(|t| t.at(2).to_string());
    let name = property("Reference").or_else(|| old("reference")).unwrap_or_default();
    let back = n.one("layer").is_some_and(|l| l.at(1) == "B.Cu");
    p.parts.push(Part { name: name.clone(), value: property("Value").or_else(|| old("value")).unwrap_or_default(), form: n.at(1).rsplit(':').next().unwrap_or("").into(), at: mid, back, ..Part::default() });
    let me = p.parts.len() as u32;
    for s in n.items() {
        match s.name() {
            "pad" => {
                let a = s.one("at");
                let (pm, pt) = a.map_or(((0., 0.), 0.), |a| ((a.num(1), a.num(2)), a.num(3)));
                let (w, h) = s.pair("size").unwrap_or((1., 1.));
                let (w2, h2) = (w / 2., h / 2.);
                let middle = on(pm);
                let net = net_of(p, s);
                let off = s.one("drill").and_then(|d| d.pair("offset")).unwrap_or_default();
                let put = |q: P| plus(middle, turned(plus(q, off), pt));
                let round = |r: f32| -> Vec<P> {
                    let r = r.min(w2).min(h2);
                    [(1., -1., 270.), (1., 1., 0.), (-1., 1., 90.), (-1., -1., 180.)].iter().flat_map(|(x, y, from)| (0..=6).map(move |k| { let a = (from + 15. * k as f32).to_radians(); (x * (w2 - r) + r * a.cos(), y * (h2 - r) + r * a.sin()) })).collect()
                };
                let shape: Vec<Vec<P>> = match s.at(3) {
                    "circle" => vec![circle((0., 0.), w2)],
                    "oval" => vec![round(w2.min(h2))],
                    "roundrect" => vec![round(s.one("roundrect_rratio").map_or(0.25, |r| r.num(1)) * w.min(h))],
                    "trapezoid" => { let d = s.pair("rect_delta").unwrap_or_default(); vec![vec![(-w2 - d.1 / 2., h2 + d.0 / 2.), (-w2 + d.1 / 2., -h2 - d.0 / 2.), (w2 - d.1 / 2., -h2 + d.0 / 2.), (w2 + d.1 / 2., h2 - d.0 / 2.)]] }
                    "custom" => {
                        let mut v = vec![if s.one("options").is_some_and(|o| o.says("anchor", "rect")) { vec![(-w2, -h2), (w2, -h2), (w2, h2), (-w2, h2)] } else { circle((0., 0.), w2) }];
                        v.extend(s.one("primitives").iter().flat_map(|g| g.items()).filter(|g| g.name() == "gr_poly").map(|g| g.points()).filter(|g| g.len() > 2));
                        v
                    }
                    _ => vec![vec![(-w2, -h2), (w2, -h2), (w2, h2), (-w2, h2)]],
                };
                let shape: Vec<Vec<P>> = shape.into_iter().map(|l| l.into_iter().map(put).collect()).collect();
                let mut to: Vec<u16> = vec![];
                for l in s.one("layers").map_or(vec![], |l| l.items().iter().skip(1).map(|l| l.text().to_string()).collect::<Vec<_>>()) {
                    match l.as_str() {
                        "*.Cu" => to.extend(copper),
                        "F&B.Cu" => to.extend(["F.Cu", "B.Cu"].iter().filter_map(|l| layer(l))),
                        l if l.ends_with(".Cu") || l.ends_with(".Paste") && !l.starts_with('*') => to.extend(layer(l)),
                        _ => {}
                    }
                }
                let bare = s.at(2) == "np_thru_hole";
                for l in to.iter().filter(|_| !bare) {
                    shape.iter().for_each(|x| p.add(Shape::Area(vec![x.clone()]), *l, net, me));
                }
                if let Some(d) = s.one("drill") {
                    out.holes += 1;
                    let long = d.at(1) == "oval";
                    let (a, b) = if long { (d.num(2), if d.at(3).is_empty() || d.at(3).starts_with('(') { d.num(2) } else { d.num(3) }) } else { (d.num(1), d.num(1)) };
                    if a > 0. {
                        let (r, half) = (a.min(b) / 2., ((a - b).max(0.) / 2., (b - a).max(0.) / 2.));
                        let loops = if long { let (w2, h2) = (half.0 + r, half.1 + r); vec![[(1., -1., 270.), (1., 1., 0.), (-1., 1., 90.), (-1., -1., 180.)].iter().flat_map(|(x, y, from)| (0..=6).map(move |k| { let t = (from + 15. * k as f32).to_radians(); (x * (w2 - r) + r * t.cos(), y * (h2 - r) + r * t.sin()) })).map(|q: P| plus(middle, turned(q, pt))).collect()] } else { vec![circle(middle, r)] };
                        p.add(Shape::Area(loops), holes, net, me);
                    }
                }
                // The pad's number, as large as the pad allows.
                if !s.at(1).is_empty() && !bare {
                    let high = (w.min(h) * 0.55).min(1.2).min(w.max(h) / (s.at(1).len() as f32 * 0.8));
                    p.add(Shape::Text { at: middle, text: s.at(1).into(), high, turn: 0., across: Side::Middle, up: Side::Middle }, words, net, me);
                }
            }
            "fp_text" | "property" | "fp_text_box" => {
                let reference = s.at(1) == "reference" || s.at(1) == "Reference";
                let text = s.at(2).replace("${REFERENCE}", &name).replace("%R", &name);
                if s.hidden() || text.is_empty() || s.name() == "property" && !reference && s.at(1) != "Value" {
                    continue;
                }
                if let (Some(a), Some(l)) = (s.one("at"), s.one("layer").and_then(|l| layer(l.at(1)))) {
                    let (high, across, up, _) = s.letters();
                    // Upside down is hard to read, so KiCad turns such texts by half.
                    let deg = { let d = a.num(3).rem_euclid(360.); if d > 90.5 && d < 270.5 { d - 180. } else { d } };
                    p.add(Shape::Text { at: on((a.num(1), a.num(2))), text, high, turn: deg, across, up }, l, 0, me);
                }
            }
            g if g.starts_with("fp_") => if let Some(l) = s.one("layer").and_then(|l| layer(l.at(1))) {
                drawn(s, &on).into_iter().for_each(|x| p.add(x, l, 0, me));
            },
            _ => {}
        }
    }
}

// ---------- schematics

const BODY: u16 = 0;
const WIRE: u16 = 1;
const PART: u16 = 2;
const PIN: u16 = 3;
const TEXT: u16 = 4;
const LABEL: u16 = 5;
const DOT: u16 = 6;

fn schematic(root: &Node) -> Board {
    let layer = |name: &str, ink| Layer { name: name.into(), ink, cover: 1., on: true };
    let mut p = Plan::new(vec![layer("Bodies", [253, 246, 214]), layer("Wires", [30, 130, 80]), layer("Parts", [160, 52, 52]), layer("Pins", [160, 52, 52]), layer("Texts", [60, 66, 78]), layer("Labels", [44, 92, 190]), layer("Junctions", [30, 130, 80])]);
    let mut out = Board::default();
    let lib: HashMap<&str, &Node> = root.one("lib_symbols").map_or(HashMap::new(), |l| l.all("symbol").map(|s| (s.at(1), s)).collect());
    let same = |q: P| q;
    for n in root.items() {
        match n.name() {
            "wire" | "bus" | "bus_entry" => {
                let points = if n.name() == "bus_entry" { n.pair("at").zip(n.pair("size")).map_or(vec![], |(a, s)| vec![a, plus(a, s)]) } else { n.points() };
                if points.len() > 1 {
                    p.add(Shape::Line { points, wide: if n.name() == "bus" { 0.4 } else { 0.16 } }, WIRE, 0, 0);
                }
            }
            "junction" => if let Some(at) = n.pair("at") {
                p.add(Shape::Area(vec![circle(at, 0.46)]), DOT, 0, 0);
            },
            "no_connect" => if let Some((x, y)) = n.pair("at") {
                for s in [1., -1.] {
                    p.add(Shape::Line { points: vec![(x - 0.64, y - 0.64 * s), (x + 0.64, y + 0.64 * s)], wide: 0.16 }, LABEL, 0, 0);
                }
            },
            "label" | "global_label" | "hierarchical_label" | "text" | "netclass_flag" => if let Some(a) = n.one("at") {
                let (high, across, up, _) = n.letters();
                let (at, turn) = ((a.num(1), a.num(2)), a.num(3));
                let net = if n.name() == "text" { 0 } else { p.net(n.at(1)) };
                // A label sits on its wire; the others begin a little away from it.
                let up = if n.name() == "label" { Side::End } else if n.name() == "text" { up } else { Side::Middle };
                let away = if matches!(n.name(), "label" | "text") { (0., if n.name() == "label" { -0.3 } else { 0. }) } else { turned((1.2, 0.), turn) };
                let (across, turn) = match turn.rem_euclid(360.) as i32 { 180 => (Side::End, 0.), 270 => (Side::End, 90.), d => (if n.name() == "text" { across } else { Side::Start }, d as f32) };
                p.add(Shape::Text { at: plus(at, away), text: n.at(1).replace("\\n", "\n"), high, turn, across, up }, if n.name() == "text" { TEXT } else { LABEL }, net, 0);
                if net != 0 && n.name() != "label" {
                    let d = turned((1., 0.), a.num(3));
                    let side = (d.1, -d.0);
                    p.add(Shape::Line { points: vec![at, (at.0 + d.0 * 0.8 + side.0 * 0.7, at.1 + d.1 * 0.8 + side.1 * 0.7), (at.0 + d.0 * 0.8 - side.0 * 0.7, at.1 + d.1 * 0.8 - side.1 * 0.7), at], wide: 0.15 }, LABEL, net, 0);
                }
            },
            "symbol" => symbol(n, &lib, &mut p),
            "sheet" => if let (Some(at), Some(size)) = (n.pair("at"), n.pair("size")) {
                let b = plus(at, size);
                p.add(Shape::Line { points: vec![at, (b.0, at.1), b, (at.0, b.1), at], wide: 0.2 }, LABEL, 0, 0);
                for x in n.all("property") {
                    if let Some(a) = x.one("at").filter(|_| !x.hidden()) {
                        let (high, across, up, _) = x.letters();
                        p.add(Shape::Text { at: (a.num(1), a.num(2)), text: x.at(2).into(), high, turn: 0., across, up }, TEXT, 0, 0);
                    }
                    if matches!(x.at(1), "Sheetfile" | "Sheet file") {
                        out.sheets.push(x.at(2).into());
                    }
                }
                for x in n.all("pin") {
                    if let Some(a) = x.one("at") {
                        let left = a.num(3).rem_euclid(360.) as i32 == 180;
                        p.add(Shape::Text { at: (a.num(1) + if left { 1. } else { -1. }, a.num(2)), text: x.at(1).into(), high: 1.27, turn: 0., across: if left { Side::Start } else { Side::End }, up: Side::Middle }, LABEL, 0, 0);
                    }
                }
            },
            "image" if !p.left_out.iter().any(|l| l.starts_with("Imag")) => p.left_out.push("Images.".into()),
            "polyline" | "rectangle" | "circle" | "arc" => drawn(n, &same).into_iter().for_each(|s| p.add(s, TEXT, 0, 0)),
            _ => {}
        }
    }
    // A schematic is shown whole with its texts. The outline of a board is enough for a board.
    p.room = whole(&p, false).unwrap_or(p.room);
    out.plan = p;
    out
}

/// How a symbol lies: a point of the library, where y goes up, on the sheet.
fn lies(n: &Node) -> (P, impl Fn(P) -> P + use<>) {
    let a = n.one("at");
    let (at, turn) = a.map_or(((0., 0.), 0.), |a| ((a.num(1), a.num(2)), a.num(3)));
    let flip = n.one("mirror").map_or("", |m| m.at(1)).to_string();
    (at, move |q: P| {
        let (x, y) = turned((q.0, -q.1), turn);
        let (x, y) = match flip.as_str() { "x" => (x, -y), "y" => (-x, y), _ => (x, y) };
        (at.0 + x, at.1 + y)
    })
}

fn symbol(n: &Node, lib: &HashMap<&str, &Node>, p: &mut Plan) {
    let property = |name: &str| n.all("property").find(|x| x.at(1) == name);
    let name = property("Reference").map(|x| x.at(2).to_string()).unwrap_or_default();
    let (at, on) = lies(n);
    let part = if name.starts_with('#') { 0 } else {
        p.parts.push(Part { name, value: property("Value").map(|x| x.at(2).to_string()).unwrap_or_default(), form: property("Footprint").map(|x| x.at(2).rsplit(':').next().unwrap_or("").to_string()).unwrap_or_default(), at, ..Part::default() });
        p.parts.len() as u32
    };
    let id = n.one("lib_name").map_or_else(|| n.one("lib_id").map_or("", |l| l.at(1)), |l| l.at(1));
    let (unit, style) = (n.one("unit").map_or(1, |u| u.num(1) as i32), n.one("convert").or_else(|| n.one("body_style")).map_or(1, |u| u.num(1) as i32));
    let Some(def) = lib.get(id) else {
        if !p.left_out.iter().any(|l| l.starts_with("Symbols")) {
            p.left_out.push("Symbols without graphics in this file.".into());
        }
        return;
    };
    let quiet = |what: &str| def.one(what).is_some_and(|x| x.hidden());
    let (no_numbers, no_names) = (quiet("pin_numbers"), quiet("pin_names"));
    let gap = def.one("pin_names").and_then(|x| x.one("offset")).map_or(0.508, |x| x.num(1));
    for u in def.all("symbol") {
        // "R_0_1": the unit, where 0 is all of them, and the way it is drawn.
        let mut tail = u.at(1).rsplitn(3, '_');
        let (s, k) = (tail.next().and_then(|x| x.parse::<i32>().ok()).unwrap_or(0), tail.next().and_then(|x| x.parse::<i32>().ok()).unwrap_or(0));
        if (k != 0 && k != unit) || (s != 0 && s != style) {
            continue;
        }
        for g in u.items() {
            match g.name() {
                "pin" => {
                    if g.hidden() {
                        continue;
                    }
                    let Some(a) = g.one("at") else { continue };
                    let (tip, long, deg) = ((a.num(1), a.num(2)), g.one("length").map_or(2.54, |l| l.num(1)), a.num(3));
                    let (s, c) = deg.to_radians().sin_cos();
                    let inner = (tip.0 + long * c, tip.1 + long * s);
                    let (from, to) = (on(tip), on(inner));
                    p.add(Shape::Line { points: vec![from, to], wide: 0.15 }, PIN, 0, part);
                    let d = ((to.0 - from.0) / long.max(1e-6), (to.1 - from.1) / long.max(1e-6));
                    let flat = d.0.abs() > 0.5;
                    let text = |x: &Node| x.at(1).to_string();
                    let label = g.one("name").map(text).filter(|t| !t.is_empty() && t != "~" && !no_names).map(|t| t.replace("~{", "").replace('}', ""));
                    if let Some(t) = label {
                        let q = (to.0 + d.0 * gap.max(0.3), to.1 + d.1 * gap.max(0.3));
                        let first = d.0 > 0.5 || d.1 < -0.5;
                        p.add(Shape::Text { at: q, text: t, high: 1.1, turn: if flat { 0. } else { 90. }, across: if first { Side::Start } else { Side::End }, up: Side::Middle }, TEXT, 0, part);
                    }
                    if let Some(t) = g.one("number").map(text).filter(|t| !t.is_empty() && !no_numbers) {
                        let m = ((from.0 + to.0) / 2., (from.1 + to.1) / 2.);
                        p.add(Shape::Text { at: if flat { (m.0, m.1 - 0.25) } else { (m.0 - 0.25, m.1) }, text: t, high: 0.95, turn: if flat { 0. } else { 90. }, across: Side::Middle, up: Side::End }, PIN, 0, part);
                    }
                }
                "text" => if let Some(a) = g.one("at") {
                    let (high, across, up, _) = g.letters();
                    p.add(Shape::Text { at: on((a.num(1), a.num(2))), text: g.at(1).into(), high, turn: 0., across, up }, PART, 0, part);
                },
                _ => for s in drawn(g, &on) {
                    // The yellow of a body lies under everything; a filled arrow or plate has the colour of its lines.
                    let under = matches!(s, Shape::Area(_)) && g.one("fill").and_then(|f| f.one("type")).is_some_and(|t| t.at(1) == "background");
                    let s = match s { Shape::Line { points, wide } => Shape::Line { points, wide: if wide <= 0.02 { 0.15 } else { wide } }, s => s };
                    p.add(s, if under { BODY } else { PART }, 0, part);
                },
            }
        }
    }
    // What stands beside it: its name and value, and what else a person left visible.
    let turned_by = n.one("at").map_or(0., |a| a.num(3));
    for x in n.all("property").filter(|x| !x.hidden() && !x.at(2).is_empty()) {
        if let Some(a) = x.one("at") {
            let (high, mut across, up, _) = x.letters();
            // The place of a text is on the sheet, and its turn goes with the symbol.
            let deg = (a.num(3) + turned_by).rem_euclid(180.);
            let half = (a.num(3) + turned_by).rem_euclid(360.) >= 180.;
            if half ^ (n.one("mirror").is_some_and(|m| m.at(1) == "y")) {
                across = match across { Side::Start => Side::End, Side::End => Side::Start, s => s };
            }
            p.add(Shape::Text { at: (a.num(1), a.num(2)), text: x.at(2).into(), high, turn: deg, across, up }, TEXT, 0, part);
        }
    }
}

/// How many ends of pins lie on a wire, a label, a junction or another pin, and how many there are. It says whether
/// symbols were laid down the right way around. For tests.
pub fn pins_on_wires(text: &str) -> Result<(usize, usize), String> {
    let root = parse(text)?;
    let lib: HashMap<&str, &Node> = root.one("lib_symbols").map_or(HashMap::new(), |l| l.all("symbol").map(|s| (s.at(1), s)).collect());
    let mut tips: Vec<P> = vec![];
    for n in root.all("symbol") {
        let (_, on) = lies(n);
        let id = n.one("lib_name").map_or_else(|| n.one("lib_id").map_or("", |l| l.at(1)), |l| l.at(1));
        let unit = n.one("unit").map_or(1, |u| u.num(1) as i32);
        for u in lib.get(id).iter().flat_map(|d| d.all("symbol")) {
            let mut tail = u.at(1).rsplitn(3, '_');
            let (s, k) = (tail.next().and_then(|x| x.parse::<i32>().ok()).unwrap_or(0), tail.next().and_then(|x| x.parse::<i32>().ok()).unwrap_or(0));
            if (k == 0 || k == unit) && s <= 1 {
                tips.extend(u.all("pin").filter(|g| g.at(1) != "no_connect").filter_map(|g| g.one("at")).map(|a| on((a.num(1), a.num(2)))));
            }
        }
    }
    let near = |a: P, b: P| (a.0 - b.0).abs() < 0.02 && (a.1 - b.1).abs() < 0.02;
    let mut ends: Vec<P> = root.all("wire").flat_map(|w| w.points()).collect();
    for k in ["label", "global_label", "hierarchical_label", "no_connect", "junction"] {
        ends.extend(root.all(k).filter_map(|n| n.pair("at")));
    }
    for s in root.all("sheet") {
        ends.extend(s.all("pin").filter_map(|n| n.pair("at")));
    }
    let hit = tips.iter().enumerate().filter(|(i, t)| ends.iter().any(|e| near(**t, *e)) || tips.iter().enumerate().any(|(j, o)| j != *i && near(**t, *o))).count();
    Ok((hit, tips.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOARD: &str = r#"(kicad_pcb (version 20240108) (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user) (44 "Edge.Cuts" user))
      (net 0 "") (net 1 "GND") (net 2 "/CS")
      (footprint "Lib:R_0402" (layer "F.Cu") (at 10 10 90) (property "Reference" "R1" (at 0 -1 90) (layer "F.SilkS") (effects (font (size 1 1)))) (property "Value" "10k" (at 0 1 90) (layer "F.Fab"))
        (fp_line (start -0.5 0.4) (end 0.5 0.4) (stroke (width 0.1) (type solid)) (layer "F.SilkS"))
        (pad "1" smd roundrect (at -0.5 0 90) (size 0.6 0.5) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25) (net 1 "GND"))
        (pad "2" smd rect (at 0.5 0 90) (size 0.6 0.5) (layers "F.Cu") (net 2 "/CS")))
      (footprint "Lib:Hole" (layer "F.Cu") (at 30 20) (property "Reference" "J1" (at 0 0) (layer "F.SilkS") (hide yes)) (pad "1" thru_hole circle (at 0 0) (size 2 2) (drill 1) (layers "*.Cu" "*.Mask") (net 1 "GND")))
      (segment (start 10 9.5) (end 20 9.5) (width 0.25) (layer "F.Cu") (net 2))
      (arc (start 20 9.5) (mid 22 10.3) (end 23 12) (width 0.25) (layer "F.Cu") (net 2))
      (via (at 23 12) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2))
      (zone (net 1) (net_name "GND") (layer "B.Cu") (polygon (pts (xy 0 0) (xy 40 0) (xy 40 30))) (filled_polygon (layer "B.Cu") (pts (xy 1 1) (xy 39 1) (xy 39 29) (xy 1 29))))
      (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type default)) (fill none) (layer "Edge.Cuts")))"#;

    #[test]
    fn a_board_lies_as_its_file_says() {
        let b = read(BOARD).unwrap();
        let p = &b.plan;
        assert_eq!((b.copper, b.holes, b.thinnest), (2, 2, Some(0.25)));
        let s = b.size.unwrap();
        assert!((s.0 - 40.1).abs() < 0.01 && (s.1 - 30.1).abs() < 0.01);
        assert_eq!(p.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["R1", "J1"]);
        let what = |q: P| p.at(q, 0.05).map(|i| (p.nets[p.items[i].net as usize].as_str(), p.items[i].part, p.layers[p.items[i].layer as usize].name.as_str()));
        // Turned by 90 degrees against the clock, what was at the left is below.
        assert_eq!(what((10., 10.5)), Some(("GND", 1, "F.Cu")));
        assert_eq!(what((10., 9.5)), Some(("/CS", 1, "F.Cu")), "{:?}", p.parts);
        assert_eq!(what((15., 9.5)), Some(("/CS", 0, "F.Cu")));
        assert_eq!(what((5., 25.)), Some(("GND", 0, "B.Cu")));
        assert!(p.items.iter().any(|i| matches!(&i.shape, Shape::Line { points, .. } if points.len() > 4)), "the arc is round");
        assert!(read("(other)").is_err() && read("(kicad_pcb").is_err());
    }

    const SHEET: &str = r#"(kicad_sch (version 20231120) (lib_symbols (symbol "Device:R" (pin_numbers hide) (pin_names (offset 0)) (property "Reference" "R" (at 0 0 0))
        (symbol "R_0_1" (rectangle (start -1.016 -2.54) (end 1.016 2.54) (stroke (width 0.254) (type default)) (fill (type none))))
        (symbol "R_1_1" (pin passive line (at 0 3.81 270) (length 1.27) (name "~") (number "1")) (pin passive line (at 0 -3.81 90) (length 1.27) (name "~") (number "2")))))
      (wire (pts (xy 100 46.19) (xy 100 40))) (wire (pts (xy 120 50) (xy 123.81 50))) (label "TOP" (at 100 40 0))
      (no_connect (at 100 53.81)) (no_connect (at 131.43 50))
      (symbol (lib_id "Device:R") (at 100 50 0) (unit 1) (property "Reference" "R1" (at 102 49 0)) (property "Value" "10k" (at 102 51 0)) (property "Footprint" "X:R_0402" (at 0 0 0) (effects (hide yes))))
      (symbol (lib_id "Device:R") (at 127.62 50 90) (unit 1) (property "Reference" "R2" (at 127 47 90)) (property "Value" "1k" (at 127 53 90))))"#;

    #[test]
    fn symbols_meet_their_wires() {
        assert_eq!(pins_on_wires(SHEET).unwrap(), (4, 4));
        let b = read(SHEET).unwrap();
        assert!(!b.board && b.plan.parts.len() == 2 && b.plan.parts[0].form == "R_0402");
        let r = b.plan.parts[1].room;
        assert!((r.1.0 - r.0.0) > (r.1.1 - r.0.1), "the second one lies down: {r:?}");
    }
}
