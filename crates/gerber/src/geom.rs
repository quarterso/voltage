//! Plane geometry in millimetres: distances between lines, points in outlines, arcs as short lines.

/// A point, x and y in millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct P {
    pub x: f64,
    pub y: f64,
}

impl P {
    pub fn new(x: f64, y: f64) -> P {
        P { x, y }
    }
    pub(crate) fn add(self, o: P) -> P {
        P::new(self.x + o.x, self.y + o.y)
    }
    pub(crate) fn sub(self, o: P) -> P {
        P::new(self.x - o.x, self.y - o.y)
    }
    pub(crate) fn dot(self, o: P) -> f64 {
        self.x * o.x + self.y * o.y
    }
    pub(crate) fn cross(self, o: P) -> f64 {
        self.x * o.y - self.y * o.x
    }
    /// Distance to another point, mm.
    pub fn to(self, o: P) -> f64 {
        (self.x - o.x).hypot(self.y - o.y)
    }
    /// Turned about zero, counterclockwise, by degrees.
    pub(crate) fn turn(self, deg: f64) -> P {
        let (s, c) = deg.to_radians().sin_cos();
        P::new(self.x * c - self.y * s, self.x * s + self.y * c)
    }
}

/// The box around some points, mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min: P,
    pub max: P,
}

impl Bounds {
    pub(crate) fn grow(b: &mut Option<Bounds>, p: P, r: f64) {
        let (lo, hi) = (P::new(p.x - r, p.y - r), P::new(p.x + r, p.y + r));
        *b = Some(match *b {
            None => Bounds { min: lo, max: hi },
            Some(o) => Bounds { min: P::new(o.min.x.min(lo.x), o.min.y.min(lo.y)), max: P::new(o.max.x.max(hi.x), o.max.y.max(hi.y)) },
        });
    }
    pub fn width_mm(&self) -> f64 {
        self.max.x - self.min.x
    }
    pub fn height_mm(&self) -> f64 {
        self.max.y - self.min.y
    }
}

/// The point of the line a..b that is nearest to p.
pub(crate) fn nearest(p: P, a: P, b: P) -> P {
    let d = b.sub(a);
    let l2 = d.dot(d);
    if l2 <= 0.0 || !l2.is_finite() {
        return a;
    }
    let t = (p.sub(a).dot(d) / l2).clamp(0.0, 1.0);
    P::new(a.x + d.x * t, a.y + d.y * t)
}

/// Distance between the lines a..b and c..d in mm, and the two points where they are nearest. Zero when they cross.
/// A line whose ends are one point is a point.
pub fn seg_dist(a: P, b: P, c: P, d: P) -> (f64, P, P) {
    let (ab, cd) = (b.sub(a), d.sub(c));
    let (o1, o2) = (ab.cross(c.sub(a)), ab.cross(d.sub(a)));
    let (o3, o4) = (cd.cross(a.sub(c)), cd.cross(b.sub(c)));
    if o1 * o2 < 0.0 && o3 * o4 < 0.0 {
        // They cross properly: the crossing point lies on both.
        let t = o3 / (o3 - o4);
        let x = P::new(a.x + ab.x * t, a.y + ab.y * t);
        return (0.0, x, x);
    }
    let mut best = (f64::INFINITY, a, c);
    for (p, q) in [(a, nearest(a, c, d)), (b, nearest(b, c, d)), (nearest(c, a, b), c), (nearest(d, a, b), d)] {
        let l = p.to(q);
        if l < best.0 {
            best = (l, p, q);
        }
    }
    best
}

/// Whether p lies inside the closed line through the points (the last joins the first). A point is inside when a
/// ray from it crosses the line an odd number of times, which is also right for an outline with cut-in holes.
pub fn inside(p: P, pts: &[P]) -> bool {
    let mut odd = false;
    let Some(mut a) = pts.last().copied() else { return false };
    for &b in pts {
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            odd = !odd;
        }
        a = b;
    }
    odd
}

/// The area inside a closed line in mm², by the shoelace formula; positive when the points go counterclockwise.
pub fn area_mm2(pts: &[P]) -> f64 {
    let Some(mut a) = pts.last().copied() else { return 0.0 };
    let mut sum = 0.0;
    for &b in pts {
        sum += a.cross(b);
        a = b;
    }
    sum / 2.0
}

/// The smallest convex outline around the points, counterclockwise.
pub(crate) fn hull(mut pts: Vec<P>) -> Vec<P> {
    pts.retain(|p| p.x.is_finite() && p.y.is_finite());
    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let mut out: Vec<P> = Vec::with_capacity(pts.len() * 2);
    for pass in 0..2 {
        let start = out.len();
        let it: Box<dyn Iterator<Item = &P>> = if pass == 0 { Box::new(pts.iter()) } else { Box::new(pts.iter().rev()) };
        for &p in it {
            while out.len() >= start + 2 && out[out.len() - 1].sub(out[out.len() - 2]).cross(p.sub(out[out.len() - 2])) <= 0.0 {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
    }
    out
}

/// How far a flattened arc may leave the true arc, mm: one micrometre.
pub const ARC_TOLERANCE_MM: f64 = 0.001;

/// An arc as short lines. Pushes the points after `from`, and `to` itself as the last one, so lines that follow
/// meet it exactly. A chord of an arc with radius r that spans the angle a leaves the arc by r(1 - cos(a/2)), so
/// the step is 2 acos(1 - tolerance/r).
pub(crate) fn arc(from: P, to: P, centre: P, clockwise: bool, full: bool, out: &mut Vec<P>) {
    let r = from.to(centre);
    if !(r.is_finite() && r > 1e-9) {
        out.push(to);
        return;
    }
    let a0 = (from.y - centre.y).atan2(from.x - centre.x);
    let a1 = (to.y - centre.y).atan2(to.x - centre.x);
    let turn = std::f64::consts::TAU;
    let mut sweep = if clockwise { a0 - a1 } else { a1 - a0 };
    sweep = sweep.rem_euclid(turn);
    if full || sweep == 0.0 {
        sweep = if full { turn } else { 0.0 };
    }
    let step = if r > ARC_TOLERANCE_MM { 2.0 * (1.0 - ARC_TOLERANCE_MM / r).acos() } else { turn / 8.0 };
    let n = ((sweep / step.max(1e-4)).ceil() as usize).clamp(1, 4096);
    for k in 1..n {
        let a = a0 + (if clockwise { -sweep } else { sweep }) * k as f64 / n as f64;
        out.push(P::new(centre.x + r * a.cos(), centre.y + r * a.sin()));
    }
    out.push(to);
}
