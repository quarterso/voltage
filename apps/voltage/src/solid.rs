//! Bodies made of triangles, for `voltage enclosure` (row 75): the case as the STL file of a CAD program, whether a board or a box touches it, and
//! a page that shows board, components and case in three dimensions.
//!
//! Millimetres. x goes to the right as on the board, y up (so it is minus the y of the board file), and z up from the bottom face of the board.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::pcb::{dist, within, P};

pub(crate) type V = [f64; 3];
pub(crate) type Tri = [V; 3];

/// A file of a CAD program rounds to about this much.
const SLACK: f64 = 1e-4;

/// The most triangles that a case may have.
const MOST: usize = 5_000_000;

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The triangles of an STL file, in words or in numbers.
pub(crate) fn read_stl(bytes: &[u8]) -> Result<Vec<Tri>, String> {
    let count = bytes.get(80..84).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as usize);
    let mut out: Vec<Tri> = vec![];
    if let Some(n) = count.filter(|n| *n <= MOST && bytes.len() == 84 + 50 * *n) {
        for k in 0..n {
            let at = 84 + 50 * k + 12;
            let number = |i: usize| -> f64 {
                let p = at + 4 * i;
                f64::from(f32::from_le_bytes([bytes[p], bytes[p + 1], bytes[p + 2], bytes[p + 3]]))
            };
            out.push([[number(0), number(1), number(2)], [number(3), number(4), number(5)], [number(6), number(7), number(8)]]);
        }
    } else {
        let text = std::str::from_utf8(bytes).map_err(|_| "it is no STL file, or it was cut off".to_string())?;
        if !text.trim_start().starts_with("solid") || !text.trim_end().lines().next_back().is_some_and(|l| l.trim_start().starts_with("endsolid")) {
            return Err("it is no STL file, or it was cut off".into());
        }
        let mut points: Vec<V> = vec![];
        for line in text.lines() {
            let mut words = line.split_whitespace();
            match words.next() {
                Some("vertex") => {
                    let n: Vec<f64> = words.map(|w| w.parse::<f64>().map_err(|_| format!("a vertex is not a number: {w}"))).collect::<Result<Vec<f64>, String>>()?;
                    let [x, y, z] = n.as_slice() else { return Err("a vertex has not three numbers".into()) };
                    points.push([*x, *y, *z]);
                }
                Some("endfacet") => {
                    let [a, b, c] = points.as_slice() else { return Err("a facet has not three corners".into()) };
                    out.push([*a, *b, *c]);
                    points.clear();
                }
                _ => {}
            }
        }
        if out.len() > MOST || !points.is_empty() {
            return Err("it has too many facets, or one without an end".into());
        }
    }
    if out.is_empty() || out.iter().flatten().flatten().any(|v| !v.is_finite() || v.abs() > 1e5) {
        return Err("it has no facets, or a number that is no place in mm".into());
    }
    Ok(out)
}

/// Whether the triangles close: each edge is gone along once in each direction. Only then is there an inside.
pub(crate) fn closed(all: &[Tri]) -> bool {
    let key = |p: V| p.map(|v| (v * 1e4).round() as i64);
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), i64> = BTreeMap::new();
    for t in all {
        let k = [key(t[0]), key(t[1]), key(t[2])];
        for i in 0..3 {
            let (a, b) = (k[i], k[(i + 1) % 3]);
            if a < b {
                *edges.entry((a, b)).or_default() += 1;
            } else if b < a {
                *edges.entry((b, a)).or_default() -= 1;
            }
        }
    }
    edges.values().all(|n| *n == 0)
}

/// Whether a point is in the material of a closed body: the triangles then fill the whole sphere around it. In a hollow of the body they do not.
pub(crate) fn in_material(p: V, all: &[Tri]) -> bool {
    let mut sum = 0.;
    for t in all {
        let (a, b, c) = (sub(t[0], p), sub(t[1], p), sub(t[2], p));
        let (la, lb, lc) = (dot(a, a).sqrt(), dot(b, b).sqrt(), dot(c, c).sqrt());
        let over = dot(a, cross(b, c));
        let under = la * lb * lc + dot(a, b) * lc + dot(b, c) * la + dot(c, a) * lb;
        sum += 2. * over.atan2(under);
    }
    (sum / (4. * std::f64::consts::PI)).abs() > 0.5
}

/// Whether a way from a point in this direction meets a triangle.
fn hits(from: V, way: V, t: &Tri) -> bool {
    let (e, f) = (sub(t[1], t[0]), sub(t[2], t[0]));
    let h = cross(way, f);
    let det = dot(e, h);
    if det.abs() < 1e-12 {
        return false;
    }
    let s = sub(from, t[0]);
    let u = dot(s, h) / det;
    let q = cross(s, e);
    let v = dot(way, q) / det;
    u >= 0. && v >= 0. && u + v <= 1. && dot(f, q) / det > 0.
}

/// Whether the case has a wall on each of the four sides of a point. An opening in a wall is no missing wall: five ways go to each side.
pub(crate) fn walled(p: V, all: &[Tri]) -> bool {
    (0..4i32).all(|side| {
        (0..5i32).any(|k| {
            let a = (f64::from(side) * 90. - 30. + f64::from(k) * 15. + 0.7).to_radians();
            all.iter().any(|t| hits(p, [a.cos(), a.sin(), 0.], t))
        })
    })
}

/// The box around bodies.
pub(crate) fn bounds(all: &[Tri]) -> (V, V) {
    all.iter().flatten().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |b, p| ([b.0[0].min(p[0]), b.0[1].min(p[1]), b.0[2].min(p[2])], [b.1[0].max(p[0]), b.1[1].max(p[1]), b.1[2].max(p[2])]))
}

/// An upright box: the corners of its foot on the board, one after the other, and from where to where it goes up.
#[derive(Debug, Clone)]
pub(crate) struct Block {
    pub foot: [P; 4],
    pub low: f64,
    pub high: f64,
}

impl Block {
    pub(crate) fn middle(&self) -> V {
        let f = &self.foot;
        [(f[0].0 + f[2].0) / 2., -(f[0].1 + f[2].1) / 2., (self.low + self.high) / 2.]
    }

    /// The first triangle that reaches into the box, when the box is `side` larger all around, `under` below and `over` above. One that only touches it
    /// does not.
    pub(crate) fn meets<'t>(&self, side: f64, under: f64, over: f64, all: &'t [Tri]) -> Option<&'t Tri> {
        let f = self.foot.map(|p| (p.0, -p.1));
        let (long, wide) = (dist(f[0], f[1]), dist(f[1], f[2]));
        if long < 1e-9 || wide < 1e-9 {
            return None;
        }
        let u = ((f[1].0 - f[0].0) / long, (f[1].1 - f[0].1) / long);
        let v = (-u.1, u.0);
        let (low, high) = (self.low - under, self.high + over);
        let mid = [(f[0].0 + f[2].0) / 2., (f[0].1 + f[2].1) / 2., (low + high) / 2.];
        let half = [long / 2. + side, wide / 2. + side, (high - low) / 2.].map(|h| (h - SLACK).max(1e-9));
        all.iter().find(|t| {
            let own = t.map(|p| {
                let d = sub(p, mid);
                [d[0] * u.0 + d[1] * u.1, d[0] * v.0 + d[1] * v.1, d[2]]
            });
            tri_box(&own, half)
        })
    }
}

/// Whether a triangle shares room with the box of these half sizes about 0. Two such bodies are apart when they are apart along a face of the box, along
/// the triangle, or along an edge of both.
fn tri_box(t: &Tri, half: V) -> bool {
    for k in 0..3 {
        if t[0][k].min(t[1][k]).min(t[2][k]) >= half[k] || t[0][k].max(t[1][k]).max(t[2][k]) <= -half[k] {
            return false;
        }
    }
    let edges = [sub(t[1], t[0]), sub(t[2], t[1]), sub(t[0], t[2])];
    let mut ways: Vec<V> = vec![cross(edges[0], edges[1])];
    for e in edges {
        ways.extend([[0., -e[2], e[1]], [e[2], 0., -e[0]], [-e[1], e[0], 0.]]);
    }
    ways.into_iter().all(|w| {
        let long = dot(w, w).sqrt();
        if long < 1e-12 {
            return true;
        }
        let n = w.map(|x| x / long);
        let on = [dot(n, t[0]), dot(n, t[1]), dot(n, t[2])];
        let reach = half[0] * n[0].abs() + half[1] * n[1].abs() + half[2] * n[2].abs();
        on[0].min(on[1]).min(on[2]) < reach && on[0].max(on[1]).max(on[2]) > -reach
    })
}

/// The part of a triangle between two heights, seen from above, in the coordinates of the board.
fn slice(t: &Tri, low: f64, high: f64) -> Vec<P> {
    let mut points: Vec<V> = t.to_vec();
    for (limit, sign) in [(low, 1.), (high, -1.)] {
        let mut kept: Vec<V> = vec![];
        for i in 0..points.len() {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            let (da, db) = ((a[2] - limit) * sign, (b[2] - limit) * sign);
            if da >= 0. {
                kept.push(a);
            }
            if (da > 0. && db < 0.) || (da < 0. && db > 0.) {
                let s = da / (da - db);
                kept.push([a[0] + s * (b[0] - a[0]), a[1] + s * (b[1] - a[1]), limit]);
            }
        }
        points = kept;
    }
    points.into_iter().map(|p| (p[0], -p[1])).collect()
}

/// The first triangle that reaches into the board, or nearer than `clear` to its edge. What stands under the board and touches its face is a support,
/// and what goes through one of its round holes is a pin.
pub(crate) fn meets_board<'t>(outline: &[(P, P)], holes: &[(P, f64)], thick: f64, clear: f64, all: &'t [Tri]) -> Option<&'t Tri> {
    let first = outline.first()?.0;
    let around = outline.iter().fold((first, first), |b, l| ((b.0 .0.min(l.0 .0), b.0 .1.min(l.0 .1)), (b.1 .0.max(l.0 .0), b.1 .1.max(l.0 .1))));
    let edge = |p: P| outline.iter().map(|l| dist(p, crate::copper::nearest(p, l.0, l.1))).fold(f64::INFINITY, f64::min);
    all.iter().find(|t| {
        let s = slice(t, SLACK, thick - SLACK);
        let far = |of: fn(&P) -> f64, low: f64, high: f64| s.iter().map(of).fold(f64::INFINITY, f64::min) > high + clear || s.iter().map(of).fold(f64::NEG_INFINITY, f64::max) < low - clear;
        if s.is_empty() || far(|p| p.0, around.0 .0, around.1 .0) || far(|p| p.1, around.0 .1, around.1 .1) {
            return false;
        }
        if holes.iter().any(|(mid, size)| s.iter().all(|p| dist(*p, *mid) <= size / 2. + SLACK)) {
            return false;
        }
        let sides: Vec<(P, P)> = (0..s.len()).map(|i| (s[i], s[(i + 1) % s.len()])).collect();
        s.iter().any(|p| within(*p, outline) && edge(*p) > SLACK)
            || sides.iter().any(|a| outline.iter().any(|b| crate::arrange::through(*a, *b) || crate::copper::lines(*a, *b).0 < clear - SLACK))
            || within(first, &sides) && sides.iter().all(|a| dist(first, crate::copper::nearest(first, a.0, a.1)) > SLACK)
    })
}

/// What the page shows: a name, a colour, whether one can look through it, and its triangles.
pub(crate) struct Shown {
    pub name: String,
    pub colour: [u8; 3],
    pub clear: bool,
    pub body: Vec<Tri>,
}

/// A page that shows the bodies and turns them with the mouse. It needs nothing from the network.
pub(crate) fn page(title: &str, all: &[Shown]) -> String {
    let mut data = String::from("[");
    for (k, s) in all.iter().enumerate() {
        let name = serde_json::Value::from(s.name.as_str()).to_string().replace('<', "\\u003c");
        let _ = write!(data, "{}{{\"name\":{name},\"colour\":[{},{},{}],\"clear\":{},\"body\":[", if k > 0 { ",\n" } else { "" }, s.colour[0], s.colour[1], s.colour[2], s.clear);
        for (i, v) in s.body.iter().flatten().flatten().enumerate() {
            let _ = write!(data, "{}{}", if i > 0 { "," } else { "" }, crate::arrange::short((v * 1e4).round() / 1e4));
        }
        data += "]}";
    }
    data += "]";
    let title = title.replace('&', "&amp;").replace('<', "&lt;");
    format!("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{title}</title>\n<style>body {{ margin: 0; font: 14px sans-serif; background: #fff }} p {{ margin: 0; padding: 8px 12px }} canvas {{ display: block; width: 100vw; height: calc(100vh - 34px); cursor: grab }}</style>\n</head>\n<body>\n<p>{title}. Drag to turn, scroll to come nearer, point at a body for its name. <label><input type=\"checkbox\" id=\"case\" checked> Case</label> <b id=\"name\"></b></p>\n<canvas id=\"view\"></canvas>\n<script>\nconst bodies = {data};\n{}</script>\n</body>\n</html>\n", include_str!("solid.js"))
}
