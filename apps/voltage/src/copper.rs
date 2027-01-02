//! The copper of a board as shapes, and how far two of them are apart. A shape is a chain of points or a closed outline, with a
//! radius around it: a track is two points and half its width, a rounded pad an inner rectangle and the radius of its corners.
//! Where a shape is not exact it is larger than the copper, so a distance is never too long.

use crate::drc::named;
use crate::pcb::{arc, dist, to_polygon, turned, within, Foot, Pad, Pcb, Track, P};

/// Millimetres that count as nothing.
const TOUCH: f64 = 1e-6;

#[derive(Debug, Clone, Default)]
pub struct Shape {
    pub points: Vec<P>,
    pub closed: bool,
    pub radius: f64,
    /// Some of the copper is not understood, and the shape is a guess.
    pub guess: bool,
}

/// The nearest point to `p` on the line from `a` to `b`.
pub(crate) fn nearest(p: P, a: P, b: P) -> P {
    let v = (b.0 - a.0, b.1 - a.1);
    let long = v.0 * v.0 + v.1 * v.1;
    let t = if long > 0. { (((p.0 - a.0) * v.0 + (p.1 - a.1) * v.1) / long).clamp(0., 1.) } else { 0. };
    (a.0 + t * v.0, a.1 + t * v.1)
}

/// Where two lines cross, when they do.
pub fn crossing(a: P, b: P, c: P, d: P) -> Option<P> {
    let (r, s) = ((b.0 - a.0, b.1 - a.1), (d.0 - c.0, d.1 - c.1));
    let den = r.0 * s.1 - r.1 * s.0;
    if den == 0. {
        return None;
    }
    let q = (c.0 - a.0, c.1 - a.1);
    let (t, u) = ((q.0 * s.1 - q.1 * s.0) / den, (q.0 * r.1 - q.1 * r.0) / den);
    ((0. ..=1.).contains(&t) && (0. ..=1.).contains(&u)).then_some((a.0 + t * r.0, a.1 + t * r.1))
}

/// Two lines: how far apart, and the nearest point on each.
pub(crate) fn lines(a: (P, P), b: (P, P)) -> (f64, P, P) {
    if let Some(x) = crossing(a.0, a.1, b.0, b.1) {
        return (0., x, x);
    }
    let pairs = [(a.0, nearest(a.0, b.0, b.1)), (a.1, nearest(a.1, b.0, b.1)), (nearest(b.0, a.0, a.1), b.0), (nearest(b.1, a.0, a.1), b.1)];
    pairs.into_iter().map(|(p, q)| (dist(p, q), p, q)).fold((f64::INFINITY, a.0, b.0), |best, x| if x.0 < best.0 { x } else { best })
}

impl Shape {
    pub(crate) fn edges(&self) -> Vec<(P, P)> {
        let n = self.points.len();
        match n {
            0 => vec![],
            1 => vec![(self.points[0], self.points[0])],
            _ => (0..if self.closed { n } else { n - 1 }).map(|i| (self.points[i], self.points[(i + 1) % n])).collect(),
        }
    }

    /// The box around it, with its radius.
    pub(crate) fn room(&self) -> (P, P) {
        let r = self.radius;
        self.points.iter().fold(((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY)), |b, p| ((b.0 .0.min(p.0 - r), b.0 .1.min(p.1 - r)), (b.1 .0.max(p.0 + r), b.1 .1.max(p.1 + r))))
    }

    /// How far apart the copper of two shapes is, 0 when they touch, and the nearest points of their chains. None when it is more
    /// than `within`, or when one has no points.
    pub fn apart(&self, other: &Shape, within: f64) -> Option<(f64, P, P)> {
        let (first, second) = (*self.points.first()?, *other.points.first()?);
        let (a, b) = (self.room(), other.room());
        let gap = (a.0 .0 - b.1 .0).max(b.0 .0 - a.1 .0).max(0.).hypot((a.0 .1 - b.1 .1).max(b.0 .1 - a.1 .1).max(0.));
        if gap > within {
            return None;
        }
        if self.closed && to_polygon(second, &self.points) == 0. {
            return Some((0., second, second));
        }
        if other.closed && to_polygon(first, &other.points) == 0. {
            return Some((0., first, first));
        }
        let mine = other.edges();
        let mut best = (f64::INFINITY, first, second);
        for x in self.edges() {
            for y in &mine {
                let d = lines(x, *y);
                if d.0 < best.0 {
                    best = d;
                }
            }
        }
        let d = (best.0 - self.radius - other.radius).max(0.);
        (d <= within).then_some((d, best.1, best.2))
    }
}

/// The copper of a pad. A custom pad has more than one shape.
pub fn pad(p: &Pad) -> Vec<Shape> {
    let (w, h) = (p.size.0 / 2., p.size.1 / 2.);
    let at = |x: f64, y: f64| {
        let r = turned((x, y), p.turn);
        (p.mid.0 + r.0, p.mid.1 + r.1)
    };
    let block = |cut: f64| Shape { points: vec![at(-w + cut, -h + cut), at(w - cut, -h + cut), at(w - cut, h - cut), at(-w + cut, h - cut)], closed: true, radius: cut, guess: false };
    let dot = |r: f64| Shape { points: vec![p.mid], closed: false, radius: r, guess: false };
    let mut out = match p.shape.as_str() {
        "circle" => vec![dot(w)],
        "oval" if w > h => vec![Shape { points: vec![at(h - w, 0.), at(w - h, 0.)], closed: false, radius: h, guess: false }],
        "oval" if h > w => vec![Shape { points: vec![at(0., w - h), at(0., h - w)], closed: false, radius: w, guess: false }],
        "oval" => vec![dot(w)],
        "roundrect" => vec![block(p.round * 2. * w.min(h))],
        "custom" if p.round_anchor => vec![dot(w)],
        _ => vec![block(0.)],
    };
    out.extend(p.polys.iter().map(|(points, wide)| Shape { points: points.clone(), closed: true, radius: wide / 2., guess: false }));
    if p.more {
        // As far as it can reach; where nobody can tell, the pad as it is, and it is said.
        out.push(Shape { guess: true, ..dot(if p.reach.is_finite() { p.reach.max(w.hypot(h)) } else { w.hypot(h) }) });
    }
    out
}

pub fn track(t: &Track) -> Shape {
    let radius = t.width / 2.;
    if let Some((c, r, from, sweep)) = t.mid.and_then(|m| arc(t.from, m, t.to)) {
        // Steps of at most 3 degrees; the chords stay inside the arc by r (1 - cos(1.5 degrees)), which is added.
        let n = (sweep.abs() / 3f64.to_radians()).ceil().max(1.) as usize;
        let points = (0..=n).map(|i| {
            let a = from + sweep * i as f64 / n as f64;
            (c.0 + r * a.cos(), c.1 + r * a.sin())
        }).collect();
        return Shape { points, closed: false, radius: radius + r * (1. - 1.5f64.to_radians().cos()), guess: false };
    }
    Shape { points: vec![t.from, t.to], closed: false, radius, guess: false }
}

/// A piece of copper, or an opening: where it is from in words, its net, and its shape.
pub struct Piece {
    pub what: String,
    pub net: String,
    pub shape: Shape,
}

/// The copper layers that have something on them, the outer ones first.
pub fn layers(board: &Pcb) -> Vec<String> {
    let mut out = vec!["F.Cu".to_string(), "B.Cu".to_string()];
    for l in board.tracks.iter().map(|t| &t.layer).chain(board.fills.iter().map(|f| &f.1)) {
        if l.ends_with(".Cu") && !out.contains(l) {
            out.push(l.clone());
        }
    }
    out
}

/// All copper on a layer. A hole through the board has copper on every layer.
pub fn on(board: &Pcb, layer: &str) -> Vec<Piece> {
    numbered(board, layer).into_iter().map(|p| p.1).collect()
}

/// The same, each with a number that a pad, a track, a via or a filled zone has on every layer.
pub fn numbered(board: &Pcb, layer: &str) -> Vec<(usize, Piece)> {
    let mut out = vec![];
    let mut k = 0;
    for f in &board.feet {
        for p in &f.pads {
            // A hole without plating has no copper, unless its pad is larger than the hole.
            let bare = p.unplated && p.drill.is_some_and(|d| d.0 .0 >= p.size.0 && d.0 .1 >= p.size.1);
            let here = match layer { "F.Cu" => p.front, "B.Cu" => p.back, _ => p.through };
            if here && !bare {
                out.extend(pad(p).into_iter().map(|shape| (k, Piece { what: format!("{} pad {}", f.reference, p.number), net: p.net.clone(), shape })));
            }
            k += 1;
        }
    }
    for t in &board.tracks {
        if t.layer == layer {
            out.push((k, Piece { what: format!("a track at {:.2}, {:.2}", t.from.0, t.from.1), net: t.net.clone(), shape: track(t) }));
        }
        k += 1;
    }
    for (net, at, size, whole) in &board.rings {
        out.push((k, Piece { what: format!("a via at {:.2}, {:.2}", at.0, at.1), net: net.clone(), shape: Shape { points: vec![*at], closed: false, radius: size / 2., guess: !*whole } }));
        k += 1;
    }
    for (net, on, points, wide) in &board.fills {
        if on == layer {
            out.push((k, Piece { what: "a zone".into(), net: net.clone(), shape: Shape { points: points.clone(), closed: true, radius: wide / 2., guess: false } }));
        }
        k += 1;
    }
    out
}

/// The lines of a filled zone in rows from top to bottom, so that a pad is held only against the lines that are beside it. A zone
/// over a whole board has tens of thousands of lines and as many pads and vias in it.
struct Rows {
    lines: Vec<Vec<(P, P)>>,
    top: f64,
    high: f64,
    radius: f64,
}

impl Rows {
    fn new(s: &Shape) -> Rows {
        let (edges, room) = (s.edges(), s.room());
        let count = (edges.len() / 16).clamp(1, 256);
        let mut out = Rows { lines: vec![vec![]; count], top: room.0 .1, high: ((room.1 .1 - room.0 .1) / count as f64).max(TOUCH), radius: s.radius };
        for e in edges {
            let (a, b) = (out.at(e.0 .1.min(e.1 .1)), out.at(e.0 .1.max(e.1 .1)));
            out.lines[a..=b].iter_mut().for_each(|l| l.push(e));
        }
        out
    }

    /// The row of a height. What is above or below all rows is in the first or the last one.
    fn at(&self, y: f64) -> usize {
        (((y - self.top) / self.high) as usize).min(self.lines.len() - 1)
    }

    /// A place of a shape that touches the zone or lies in it.
    fn touch(&self, s: &Shape) -> Option<P> {
        let first = *s.points.first()?;
        if within(first, &self.lines[self.at(first.1)]) {
            return Some(first);
        }
        let (room, by) = (s.room(), self.radius + TOUCH);
        let beside = |e: &&(P, P)| {
            e.0 .0.min(e.1 .0) <= room.1 .0 + by && e.0 .0.max(e.1 .0) >= room.0 .0 - by && e.0 .1.min(e.1 .1) <= room.1 .1 + by && e.0 .1.max(e.1 .1) >= room.0 .1 - by
        };
        let near = self.lines[self.at(room.0 .1 - by)..=self.at(room.1 .1 + by)].iter().flatten().filter(beside);
        near.filter_map(|e| Shape { points: vec![e.0, e.1], radius: self.radius, ..Shape::default() }.apart(s, TOUCH)).map(|d| d.2).next()
    }
}

/// The first place where a filled zone touches a pad, a track or a via of another net on its layer, in words. KiCad keeps a distance
/// when it fills a zone, so that copper came there later. Only what is copper for certain is held: where a pad or a via can have less
/// than is read, its hole or its middle. A pad has only its hole on an inner layer that the file does not list for it. One that is
/// not understood is left out.
pub fn overrun(board: &Pcb) -> Option<String> {
    let pads: Vec<(&Foot, &Pad)> = board.feet.iter().flat_map(|f| f.pads.iter().map(move |p| (f, p))).collect();
    // `numbered` counts the pads, then the tracks, the vias and the zones.
    let vias = pads.len() + board.tracks.len();
    let zones = vias + board.rings.len();
    let dot = |at: P, radius: f64| Shape { points: vec![at], radius, ..Shape::default() };
    for layer in layers(board).into_iter().filter(|l| board.fills.iter().any(|f| f.1 == *l)) {
        let mut all: Vec<(usize, Piece, (P, P))> = vec![];
        let mut filled: Vec<Piece> = vec![];
        for (k, mut p) in numbered(board, &layer) {
            if k >= zones {
                filled.push(p);
                continue;
            }
            if let Some((_, pad)) = pads.get(k) {
                if pad.more {
                    continue;
                }
                let ring = layer == "F.Cu" || layer == "B.Cu" || pad.inner.iter().any(|l| *l == layer || l == "*.Cu");
                if pad.less || !ring {
                    // A circle in the middle of a pad lies inside of any corners that are cut off.
                    p.shape = match pad.drill {
                        Some((size, at)) => dot(at, size.0.min(size.1) / 2.),
                        None if !ring => continue,
                        None => dot(pad.mid, pad.size.0.min(pad.size.1) / 2. * std::f64::consts::FRAC_1_SQRT_2),
                    };
                }
            } else if k >= vias {
                let (_, at, _, whole) = &board.rings[k - vias];
                if !*whole {
                    continue;
                }
                if board.via_less[k - vias] {
                    p.shape = dot(*at, board.via_holes[k - vias] / 2.);
                }
            }
            let room = p.shape.room();
            all.push((k, p, room));
        }
        // From left to right, so that a zone is held only against what begins before it ends.
        all.sort_by(|a, b| a.2 .0 .0.total_cmp(&b.2 .0 .0));
        for z in &filled {
            // A pad has no net when its net has such a name.
            let own = if z.net.starts_with("unconnected-(") { "" } else { z.net.as_str() };
            let (rows, room) = (Rows::new(&z.shape), z.shape.room());
            for (k, p, r) in all.iter().take_while(|a| a.2 .0 .0 <= room.1 .0 + TOUCH) {
                if p.net == own || r.1 .0 < room.0 .0 - TOUCH || r.1 .1 < room.0 .1 - TOUCH || r.0 .1 > room.1 .1 + TOUCH {
                    continue;
                }
                let Some(at) = rows.touch(&p.shape) else { continue };
                // A net tie joins the nets of its pads on purpose.
                let tie = pads.get(*k).is_some_and(|(f, _)| f.package.to_ascii_lowercase().contains("nettie") && f.pads.iter().any(|o| o.net == own));
                if !tie {
                    // A part without a name leaves a space in front.
                    return Some(format!("{} over {} ({}), {layer} at {:.2}, {:.2}", named(own), p.what.trim_start(), named(&p.net), at.0, at.1));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad_of(shape: &str, mid: P, size: P, turn: f64) -> Pad {
        Pad { shape: shape.into(), mid, size, turn, round: 0.25, ..Pad::default() }
    }

    fn gap(a: &Pad, b: &Pad) -> f64 {
        pad(a)[0].apart(&pad(b)[0], f64::INFINITY).unwrap().0
    }

    /// By hand. Two pads of 2 by 1 mm, 5 mm apart in x: 3 mm. One turned by 90 degrees reaches 0.5 mm in x: 3.5 mm. Corner to
    /// corner, 5 mm in x and 5 mm in y, is hypot(3, 4) = 5 mm for the rectangles; rounded by 0.25 of 1 mm, the middles of
    /// the corners are hypot(3.5, 4.5) apart, and 0.5 goes off: 5.2009 mm.
    #[test]
    fn two_pads_are_as_far_apart_as_by_hand() {
        let rect = pad_of("rect", (0., 0.), (2., 1.), 0.);
        for (b, want) in [
            (pad_of("rect", (5., 0.), (2., 1.), 0.), 3.),
            (pad_of("rect", (5., 0.), (2., 1.), 90.), 3.5),
            (pad_of("rect", (5., 5.), (2., 1.), 0.), 5.),
            (pad_of("circle", (5., 0.), (2., 2.), 0.), 3.),
            (pad_of("oval", (5., 0.), (2., 1.), 0.), 3.),
            (pad_of("rect", (0.5, 0.), (0.1, 0.1), 0.), 0.),
        ] {
            assert!((gap(&rect, &b) - want).abs() < 1e-9 && (gap(&b, &rect) - want).abs() < 1e-9, "{b:?} is not {want}");
        }
        let round = |at: P| pad_of("roundrect", at, (2., 1.), 0.);
        assert!((gap(&round((0., 0.)), &round((5., 5.))) - (3.5f64.hypot(4.5) - 0.5)).abs() < 1e-9);
    }

    /// A zone on an inner layer with a square hole of 0.6 mm around a via of 0.8 mm with a hole of 0.4 mm: it touches the ring, and
    /// not when the via has no ring there. A hole of 0.3 mm in the zone touches the drilled hole too. A pad of 2 mm whose corners are
    /// cut off by 1 mm has nothing at 0.9, 0.9 from its middle, and has copper at 0.6, 0.
    #[test]
    fn a_zone_over_another_net_is_found_and_copper_that_is_left_out_is_none() {
        let via = |more: &str, half: f64| {
            let (a, b) = (7.5 - half, 7.5 + half);
            let text = format!("(kicad_pcb (version 20240108) (layers (0 \"F.Cu\" signal) (1 \"In1.Cu\" signal) (2 \"In2.Cu\" signal) (31 \"B.Cu\" signal)) (net 1 \"A\") (net 2 \"GND\")\n(via (at 7.5 7.5) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") {more} (net 1))\n(zone (net 2) (net_name \"GND\") (layer \"In1.Cu\") (min_thickness 0.2) (filled_areas_thickness no) (filled_polygon (layer \"In1.Cu\") (pts (xy 6 6) (xy 9 6) (xy 9 9) (xy 6 9) (xy 6 7.5) (xy {a} 7.5) (xy {a} {b}) (xy {b} {b}) (xy {b} {a}) (xy {a} {a}) (xy {a} 7.5) (xy 6 7.5)))))");
            overrun(&crate::pcb::read(&text).unwrap())
        };
        assert!(via("", 0.3).is_some_and(|w| w.starts_with("GND over a via at 7.50, 7.50 (A), In1.Cu at ")));
        assert_eq!(via("", 0.5), None);
        assert_eq!(via("(remove_unused_layers yes) (keep_end_layers yes)", 0.3), None);
        assert!(via("(remove_unused_layers no)", 0.3).is_some());
        assert!(via("(remove_unused_layers yes)", 0.15).is_some());
        let pad = |cut: &str, x: f64, y: f64| {
            let text = format!("(kicad_pcb (version 20240108) (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal)) (net 1 \"A\") (net 2 \"GND\")\n(footprint \"X:Y\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"U1\") (pad \"1\" smd roundrect (at 0 0) (size 2 2) (layers \"F.Cu\") (roundrect_rratio 0) {cut} (net 1 \"A\")))\n(zone (net 2) (net_name \"GND\") (layer \"F.Cu\") (min_thickness 0.2) (filled_areas_thickness no) (filled_polygon (layer \"F.Cu\") (pts (xy {x} {y}) (xy 5 {y}) (xy 5 5) (xy {x} 5)))))");
            overrun(&crate::pcb::read(&text).unwrap())
        };
        let cut = "(chamfer_ratio 0.5) (chamfer top_left top_right bottom_left bottom_right)";
        assert!(pad("", 0.9, 0.9).is_some() && pad(cut, 0.6, 0.).is_some());
        assert_eq!(pad(cut, 0.9, 0.9), None);
    }

    /// A pin of 1.6 mm with a hole of 0.8 mm, and a zone with a square hole of 0.6 mm around it, which is 0.2 mm from the drilled
    /// hole. That is right on an inner layer where the pin has no ring, and not where it has one.
    #[test]
    fn a_pin_without_a_ring_on_an_inner_layer_is_held_as_its_hole() {
        let pin = |on: &str, layer: &str, half: f64| {
            let (a, b) = (7.5 - half, 7.5 + half);
            let text = format!("(kicad_pcb (version 20240108) (layers (0 \"F.Cu\" signal) (1 \"In1.Cu\" signal) (2 \"In2.Cu\" signal) (31 \"B.Cu\" signal)) (net 1 \"A\") (net 2 \"GND\")\n(footprint \"X:Y\" (layer \"F.Cu\") (at 7.5 7.5) (property \"Reference\" \"J1\") (pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers {on} \"*.Mask\") (net 1 \"A\")))\n(zone (net 2) (net_name \"GND\") (layer \"{layer}\") (min_thickness 0.2) (filled_areas_thickness no) (filled_polygon (layer \"{layer}\") (pts (xy 6 6) (xy 9 6) (xy 9 9) (xy 6 9) (xy 6 7.5) (xy {a} 7.5) (xy {a} {b}) (xy {b} {b}) (xy {b} {a}) (xy {a} {a}) (xy {a} 7.5) (xy 6 7.5)))))");
            overrun(&crate::pcb::read(&text).unwrap())
        };
        for on in ["\"F&B.Cu\"", "\"F.Cu\" \"B.Cu\"", "\"F&B.Cu\" \"In2.Cu\""] {
            assert_eq!(pin(on, "In1.Cu", 0.6), None, "{on}");
            assert!(pin(on, "In1.Cu", 0.3).is_some(), "{on}: the zone is over the hole");
            assert!(pin(on, "F.Cu", 0.6).is_some() && pin(on, "B.Cu", 0.6).is_some(), "{on}: it has a ring there");
        }
        for on in ["\"*.Cu\"", "\"F&B.Cu\" \"In1.Cu\""] {
            assert!(pin(on, "In1.Cu", 0.6).is_some_and(|w| w.starts_with("GND over J1 pad 1 (A), In1.Cu at ")), "{on}");
            assert_eq!(pin(on, "In1.Cu", 0.9), None, "{on}");
        }
    }

    /// A large zone has its lines in rows. A comb of 400 teeth of 0.05 mm, 0.1 mm apart, from x = 0 to 10: a dot of 0.01 mm
    /// touches it on a tooth and not between two.
    #[test]
    fn a_zone_with_many_lines_is_held_in_all_its_rows() {
        let mut points = vec![(-1., 0.), (-1., 40.)];
        for k in (0..400).rev() {
            let y = f64::from(k) * 0.1;
            points.extend([(0., y + 0.05), (10., y + 0.05), (10., y), (0., y)]);
        }
        let zone = Shape { points, closed: true, ..Shape::default() };
        let rows = Rows::new(&zone);
        assert!(rows.lines.len() > 50, "{}", rows.lines.len());
        for k in 0..399 {
            let y = f64::from(k) * 0.1;
            for (at, on) in [((5., y + 0.025), true), ((5., y + 0.075), false)] {
                let dot = Shape { points: vec![at], radius: 0.005, ..Shape::default() };
                assert!(rows.touch(&dot).is_some() == on && zone.apart(&dot, TOUCH).is_some() == on, "{at:?}");
            }
        }
    }

    /// A quarter circle of radius 3 about 0, 0 with a width of 0.2, and a dot at 5, 0: 5 - 3 - 0.1 = 1.9 mm.
    #[test]
    fn an_arc_is_never_nearer_on_the_board_than_here() {
        let half = std::f64::consts::FRAC_1_SQRT_2 * 3.;
        let t = Track { net: "A".into(), layer: "F.Cu".into(), width: 0.2, from: (3., 0.), mid: Some((half, half)), to: (0., 3.) };
        let dot = Shape { points: vec![(5., 0.)], ..Shape::default() };
        let d = track(&t).apart(&dot, f64::INFINITY).unwrap().0;
        assert!(d <= 1.9 && d > 1.898, "{d}");
        assert!(track(&t).apart(&dot, 1.).is_none());
    }
}
