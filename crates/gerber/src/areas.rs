//! Whether a filled area is narrow somewhere. Some programs write their tracks as filled areas, and a pour can have a
//! thin neck, so an area gets no PASS for a width that nobody looked at.
//!
//! The answer is yes or no for one width, and it leans to one side: "narrow" may be said of an area that is good, such as one
//! with a spike sharper than 40 degrees, and is therefore a question and never a stop.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};

use crate::check::SAME_MM;
use crate::geom::{self, Bounds, P};
use crate::gerber::{Aperture, Layer, Shape};

/// The filled areas of one layer, held against one width.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Areas {
    /// Areas that are narrower than the width somewhere, or may be.
    pub narrow: usize,
    /// The first narrow place that was found, mm.
    pub at_mm: Option<P>,
    /// False when the work limit ended the search.
    pub complete: bool,
}

/// Pairs of walls that one layer may cost.
const WORK: u64 = 30_000_000;
/// Points closer than this are one, mm.
const TOUCH_MM: f64 = 1e-6;
/// Two walls run together into a corner, and near it they are always close. In a corner of angle a the way along the walls is
/// cot(a / 2) times the distance across it. Up to this many times it is a corner, here one of 40 degrees or more: cot(20 degrees).
const CORNER: f64 = 2.75;

/// One straight piece of the edge of an area. The copper is at its left.
struct Wall {
    a: P,
    b: P,
    /// Along it and into the copper, both of length 1.
    u: P,
    n: P,
    len: f64,
    /// The closed line that it is part of, and how far along it the wall begins.
    ring: usize,
    at: f64,
    before: usize,
    after: usize,
}

type Bits = (u64, u64);

fn bits(p: P) -> Bits {
    ((p.x + 0.0).to_bits(), (p.y + 0.0).to_bits())
}

/// Tries every filled area of a layer. `width_mm` is the narrowest that copper may be.
pub fn areas(layer: &Layer, width_mm: f64) -> Areas {
    let mut found = Areas { narrow: 0, at_mm: None, complete: true };
    if !layer.objects.iter().any(|o| o.dark && matches!(o.shape, Shape::Region { .. })) {
        return found;
    }
    // Lines that are wide enough. An area whose whole border is drawn with them is at least as wide as they are.
    let hash = RandomState::new();
    let edge = |a: P, b: P| {
        let (a, b) = (bits(a), bits(b));
        hash.hash_one(if a <= b { (a, b) } else { (b, a) })
    };
    let mut wide: HashSet<u64> = HashSet::new();
    for o in layer.objects.iter().filter(|o| o.dark) {
        if let Shape::Draw { from, to, aperture } = &o.shape
            && !layer.holed.contains(aperture)
            && layer.apertures.get(aperture).and_then(Aperture::width_mm).is_some_and(|w| w >= width_mm - SAME_MM)
        {
            wide.insert(edge(*from, *to));
        }
    }
    let mut work = 0u64;
    for o in layer.objects.iter().filter(|o| o.dark) {
        let Shape::Region { contour } = &o.shape else { continue };
        let mut pts: Vec<P> = Vec::with_capacity(contour.len());
        for &p in contour {
            if pts.last() != Some(&p) {
                pts.push(p);
            }
        }
        while pts.len() > 1 && pts.first() == pts.last() {
            pts.pop();
        }
        if pts.len() < 2 || (0..pts.len()).all(|i| wide.contains(&edge(pts[i], pts[(i + 1) % pts.len()]))) {
            continue;
        }
        // The chords of its arcs may make it look wider than it is, by 0.001 mm on each side.
        let limit = width_mm - SAME_MM + if o.curved { 2.0 * geom::ARC_TOLERANCE_MM } else { 0.0 };
        match narrow(pts, limit, &mut work) {
            Some(None) => {}
            Some(Some(at)) => {
                found.narrow += 1;
                found.at_mm.get_or_insert(at);
            }
            None => {
                found.complete = false;
                break;
            }
        }
    }
    found
}

/// A place where the area is narrower than the limit, or `Some(None)`. `None` when the work limit ended the search.
fn narrow(mut pts: Vec<P>, limit: f64, work: &mut u64) -> Option<Option<P>> {
    let first = pts[0];
    // As a whole: a small patch can be narrow without a neck.
    if least_width(geom::hull(pts.clone())) < limit {
        return Some(Some(first));
    }
    if geom::area_mm2(&pts) < 0.0 {
        pts.reverse();
    }
    let n = pts.len();
    // A hole in an area is reached by a cut: the edge runs to it and back over the same points. Such a cut takes no copper away,
    // so both of its edges go, and what lies between them is a closed line of its own.
    let mut open: HashMap<(Bits, Bits), Vec<usize>> = HashMap::new();
    let mut back: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        let (a, b) = (bits(pts[i]), bits(pts[(i + 1) % n]));
        if let Some(k) = open.get_mut(&(b, a)).and_then(Vec::pop) {
            back[i] = Some(k);
            back[k] = Some(i);
        } else {
            open.entry((a, b)).or_default().push(i);
        }
    }
    let mut walls: Vec<Wall> = Vec::new();
    let mut rings: Vec<Vec<usize>> = vec![Vec::new()];
    let mut inside: Vec<(usize, Option<usize>)> = vec![(0, None)];
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let ring = inside.last().map_or(0, |r| r.0);
        match back[i] {
            Some(k) if k > i => {
                rings.push(Vec::new());
                inside.push((rings.len() - 1, Some(i)));
            }
            Some(k) if inside.last().is_some_and(|r| r.1 == Some(k)) => {
                inside.pop();
            }
            // Cuts that cross each other are no cuts.
            Some(_) => return Some(Some(a)),
            None => {
                let len = a.to(b);
                let u = P::new((b.x - a.x) / len, (b.y - a.y) / len);
                rings[ring].push(walls.len());
                walls.push(Wall { a, b, u, n: P::new(-u.y, u.x), len, ring, at: 0.0, before: 0, after: 0 });
            }
        }
    }
    if walls.is_empty() || walls.iter().any(|w| !w.len.is_finite() || w.len <= 0.0) {
        return Some(Some(first));
    }
    let mut round = vec![0.0f64; rings.len()];
    for (r, ring) in rings.iter().enumerate() {
        for (k, &w) in ring.iter().enumerate() {
            walls[w].at = round[r];
            walls[w].before = ring[(k + ring.len() - 1) % ring.len()];
            walls[w].after = ring[(k + 1) % ring.len()];
            round[r] += walls[w].len;
        }
    }
    // A grid, with every wall in the cells that it comes near. Two walls closer than the limit share one.
    let mut bounds = None;
    for p in &pts {
        Bounds::grow(&mut bounds, *p, 0.0);
    }
    let bounds: Bounds = bounds?;
    let (w, h) = (bounds.width_mm(), bounds.height_mm());
    let cell = limit.max(w.max(h) / 384.0).max(1e-3);
    let (nx, ny) = ((w / cell) as usize + 1, (h / cell) as usize + 1);
    let mut cells: Vec<Vec<usize>> = vec![Vec::new(); nx * ny];
    let col = |x: f64| (((x - bounds.min.x) / cell).max(0.0) as usize).min(nx - 1);
    let row = |y: f64| (((y - bounds.min.y) / cell).max(0.0) as usize).min(ny - 1);
    let reach = limit / 2.0 + TOUCH_MM;
    for (i, wall) in walls.iter().enumerate() {
        let steps = ((wall.len / cell).ceil() as usize).clamp(1, 100_000);
        let mut from = wall.a;
        for k in 1..=steps {
            let t = wall.len * k as f64 / steps as f64;
            let to = P::new(wall.a.x + wall.u.x * t, wall.a.y + wall.u.y * t);
            for y in row(from.y.min(to.y) - reach)..=row(from.y.max(to.y) + reach) {
                for x in col(from.x.min(to.x) - reach)..=col(from.x.max(to.x) + reach) {
                    *work += 1;
                    // The grid itself can fill the memory, so the limit holds here too.
                    if *work > WORK {
                        return None;
                    }
                    let c = &mut cells[y * nx + x];
                    if c.last() != Some(&i) {
                        c.push(i);
                    }
                }
            }
            from = to;
        }
    }
    for c in &cells {
        *work = work.saturating_add((c.len() as u64).saturating_mul(c.len() as u64));
        if *work > WORK {
            return None;
        }
        for &i in c {
            for &k in c {
                if i != k
                    && let Some(at) = between(&walls, &round, i, k, limit)
                {
                    return Some(Some(at));
                }
            }
        }
    }
    Some(None)
}

/// The least distance between two parallel lines with the whole outline between them, for a convex outline.
fn least_width(hull: Vec<P>) -> f64 {
    let n = hull.len();
    if n < 3 {
        return 0.0;
    }
    let mut least = f64::INFINITY;
    let mut far = 1;
    for i in 0..n {
        let (a, b) = (hull[i], hull[(i + 1) % n]);
        let off = |k: usize| b.sub(a).cross(hull[k % n].sub(a));
        // The farthest corner goes round together with the side, so it is never looked for from the start.
        for _ in 0..n {
            if off(far + 1) <= off(far) {
                break;
            }
            far = (far + 1) % n;
        }
        least = least.min(off(far) / a.to(b));
    }
    least
}

/// Whether the way v from the point t along wall i goes into the copper. At a corner both of its walls have a say.
fn into(walls: &[Wall], i: usize, t: f64, v: P) -> bool {
    let w = &walls[i];
    let on = |k: usize| walls[k].n.dot(v) > 1e-9;
    let (one, two) = if t <= 1e-9 {
        (w.before, i)
    } else if t >= w.len - 1e-9 {
        (i, w.after)
    } else {
        return on(i);
    };
    // The copper is at the left, so a turn to the right is a corner that is cut into it.
    if walls[one].u.cross(walls[two].u) < 0.0 { on(one) || on(two) } else { on(one) && on(two) }
}

/// A place where two walls are closer than the limit with copper between them, and not only because they meet in a corner.
fn between(walls: &[Wall], round: &[f64], i: usize, k: usize, limit: f64) -> Option<P> {
    let (s, o) = (&walls[i], &walls[k]);
    // The way along the edge from one to the other. Two closed lines have none.
    let way = |t: f64, l: f64| {
        if s.ring != o.ring {
            return f64::INFINITY;
        }
        let d = (s.at + t - o.at - l).abs();
        d.min(round[s.ring] - d)
    };
    let thin = |a: P, t: f64, b: P, l: f64, d: f64| {
        let v = P::new((b.x - a.x) / d, (b.y - a.y) / d);
        (d < limit && way(t, l) > CORNER * d && into(walls, i, t, v) && into(walls, k, l, P::new(-v.x, -v.y))).then(|| P::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0))
    };
    // Where they are nearest. This is the same for both orders of the two.
    if i < k {
        let (d, a, b) = geom::seg_dist(s.a, s.b, o.a, o.b);
        let (t, l) = (a.sub(s.a).dot(s.u), b.sub(o.a).dot(o.u));
        if d <= TOUCH_MM {
            // Next to each other they share a corner. Any others that touch leave no width there, or cross.
            if way(t, l) > 10.0 * TOUCH_MM {
                return Some(a);
            }
        } else if let Some(at) = thin(a, t, b, l, d) {
            return Some(at);
        }
    }
    // Where s runs over o and closer than the limit: from lo to hi along s. Its height over o and its place along o are straight
    // lines of the way along s.
    if s.n.dot(o.n) >= 0.0 {
        return None;
    }
    let from = s.a.sub(o.a);
    let (h0, dh, l0, dl) = (from.dot(o.n), s.u.dot(o.n), from.dot(o.u), s.u.dot(o.u));
    let (mut lo, mut hi) = (0.0f64, s.len);
    for (start, slope, top) in [(h0, dh, limit), (l0, dl, o.len)] {
        if slope.abs() < 1e-12 {
            if start < 0.0 || start > top {
                return None;
            }
        } else {
            let (x, y) = (-start / slope, (top - start) / slope);
            lo = lo.max(x.min(y));
            hi = hi.min(x.max(y));
        }
    }
    if hi <= lo {
        return None;
    }
    [0.02, 0.5, 0.98].into_iter().find_map(|f| {
        let t = lo + (hi - lo) * f;
        let (d, l) = (h0 + dh * t, l0 + dl * t);
        if d <= TOUCH_MM {
            return None;
        }
        thin(P::new(s.a.x + s.u.x * t, s.a.y + s.u.y * t), t, P::new(o.a.x + o.u.x * l, o.a.y + o.u.y * l), l, d)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One area whose edge runs 60 000 times across 100 mm, 0.0005 mm higher each time. The cells are 100 / 384 mm wide, so
    /// each run is put down in 384 pieces, and each of them comes near two cells or more: over 46 million entries in all, where
    /// 30 million are allowed.
    #[test]
    fn the_grid_is_not_filled_past_the_work_limit() {
        let pts: Vec<P> = (0..60_000).map(|i| P::new(if i % 2 == 0 { 0.0 } else { 100.0 }, f64::from(i) * 0.0005)).collect();
        let mut work = 0;
        assert!(narrow(pts, 0.15, &mut work).is_none());
        assert_eq!(work, WORK + 1);
    }
}
