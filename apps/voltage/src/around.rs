//! The way along the surface of a board around its slots, for creepage. Two lengths are worked out: one that the real way is
//! never shorter than, and one that is a real way. A distance passes only by the first and fails only by the second.
//!
//! A standard lets a groove count only from some width on: a narrower one is taken as bridged. So a slot is made smaller by half
//! of that width on every side before the way goes around it. Every line across the slot that is shorter than the width stays out
//! of what is left, so the way around that is never longer than the one that counts.

use crate::copper::{crossing, lines, nearest, track, Shape};
use crate::pcb::{arc, dist, to_polygon, turned, Edge, Pcb, Track, P};

/// Degrees from one point of a round slot to the next.
const TURN: f64 = 6.;
/// A way along chords of that turn is at most by this factor shorter than along the arc: 1 / cos(3 degrees).
pub const CHORDS: f64 = 1.0014;
/// Millimetres that count as touching.
const TOUCH: f64 = 1e-7;
/// More corners than this are not worked out.
const MOST: usize = 2_000;

/// The slots and holes of a board, each with straight sides and without a dent, in the same order of its points.
#[derive(Debug, Default)]
pub struct Slots {
    /// As they are cut.
    full: Vec<Vec<P>>,
    /// What counts of them.
    core: Vec<Vec<P>>,
    /// The other lines of the outline. No way is known across one.
    bars: Vec<(P, P)>,
}

/// Twice the area of a triangle; above 0 when `p` is on the inner side of the line from `a` to `b`.
fn cross(a: P, b: P, p: P) -> f64 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

/// An outline without a dent, its points in one order. None when it has a dent or no area.
fn convex(mut points: Vec<P>) -> Option<Vec<P>> {
    points.dedup_by(|a, b| dist(*a, *b) < TOUCH);
    while points.len() > 1 && dist(points[0], points[points.len() - 1]) < TOUCH {
        points.pop();
    }
    let n = points.len();
    if n < 3 {
        return None;
    }
    let area: f64 = (1..n - 1).map(|i| cross(points[0], points[i], points[i + 1])).sum();
    if area.abs() < 1e-9 {
        return None;
    }
    if area < 0. {
        points.reverse();
    }
    let inside = (0..n).all(|i| points.iter().all(|p| cross(points[i], points[(i + 1) % n], *p) > -1e-9));
    inside.then_some(points)
}

/// What is left of an outline when `by` goes off on every side.
fn smaller(points: &[P], by: f64) -> Option<Vec<P>> {
    let mut left = points.to_vec();
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        let long = dist(a, b);
        let depth = |p: P| cross(a, b, p) / long - by;
        let mut next = vec![];
        for k in 0..left.len() {
            let (p, q) = (left[k], left[(k + 1) % left.len()]);
            let (at_p, at_q) = (depth(p), depth(q));
            if at_p >= 0. {
                next.push(p);
            }
            if (at_p < 0.) != (at_q < 0.) {
                let t = at_p / (at_p - at_q);
                next.push((p.0 + t * (q.0 - p.0), p.1 + t * (q.1 - p.1)));
            }
        }
        left = next;
        if left.len() < 3 {
            return None;
        }
    }
    convex(left)
}

/// Whether the line from `p` to `q` goes through the inside of an outline without a dent.
fn through(p: P, q: P, outline: &[P]) -> bool {
    let (mut from, mut to) = (0f64, 1f64);
    for i in 0..outline.len() {
        let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
        let long = dist(a, b);
        let (at_p, at_q) = (cross(a, b, p) / long - TOUCH, cross(a, b, q) / long - TOUCH);
        if at_p <= 0. && at_q <= 0. {
            return false;
        }
        if at_p < 0. {
            from = from.max(at_p / (at_p - at_q));
        } else if at_q < 0. {
            to = to.min(at_p / (at_p - at_q));
        }
    }
    from < to
}

/// A round or long hole as points on its rim. The last point is the first one again.
fn hole(middle: P, size: P, turn: f64) -> Vec<P> {
    let (r, shift, tilt) = if size.0 >= size.1 { (size.1 / 2., (size.0 - size.1) / 2., 0.) } else { (size.0 / 2., (size.1 - size.0) / 2., 90.) };
    let mut out = vec![];
    for (from, shift) in [(-90f64, shift), (90f64, -shift)] {
        for k in 0..=(180. / TURN) as usize {
            let a = (from + TURN * k as f64).to_radians();
            let p = turned((r * a.cos() + shift, r * a.sin()), turn + tilt);
            out.push((middle.0 + p.0, middle.1 + p.1));
        }
    }
    out.push(out[0]);
    out
}

fn sides(points: &[P]) -> impl Iterator<Item = (P, P)> + '_ {
    points.windows(2).map(|w| (w[0], w[1]))
}

/// The holes without plating: middle, size and turn.
fn holes(board: &Pcb) -> impl Iterator<Item = (P, P, f64)> + '_ {
    board.feet.iter().flat_map(|f| &f.pads).filter(|p| p.unplated).filter_map(|p| p.drill.map(|(size, at)| (at, size, p.turn)))
}

/// `groove` is the least width from which a slot counts, in mm.
pub fn slots(board: &Pcb, groove: f64) -> Slots {
    let mut open: Vec<Vec<P>> = vec![];
    let mut loops: Vec<Vec<P>> = vec![];
    for e in &board.edges {
        match *e {
            Edge::Line(a, b) => open.push(vec![a, b]),
            Edge::Circle(c, r) => loops.push(hole(c, (2. * r, 2. * r), 0.)),
            Edge::Arc(a, m, b) => open.push(match arc(a, m, b) {
                // Two steps or more, so that an arc into the slot shows as a dent.
                Some((c, r, from, sweep)) => {
                    let n = (sweep.abs() / TURN.to_radians()).ceil().max(2.) as usize;
                    (0..=n).map(|i| from + sweep * i as f64 / n as f64).map(|t| (c.0 + r * t.cos(), c.1 + r * t.sin())).collect()
                }
                None => vec![a, m, b],
            }),
        }
    }
    let near = |a: P, b: P| dist(a, b) < 1e-3;
    open.retain(|l| l.len() > 2 || !near(l[0], l[1]));
    let mut out = Slots::default();
    while let Some(mut chain) = open.pop() {
        loop {
            let (first, last) = (chain[0], chain[chain.len() - 1]);
            if chain.len() > 2 && near(first, last) {
                loops.push(chain);
                break;
            }
            let next: Vec<usize> = (0..open.len()).filter(|i| near(open[*i][0], last) || near(open[*i][open[*i].len() - 1], last)).collect();
            // Where more than one line goes on, or none, it is no plain outline.
            if next.len() != 1 {
                out.bars.extend(sides(&chain));
                break;
            }
            let mut more = open.swap_remove(next[0]);
            if !near(more[0], last) {
                more.reverse();
            }
            chain.extend(more.into_iter().skip(1));
        }
    }
    let mut cuts: Vec<Vec<P>> = vec![];
    for (i, l) in loops.iter().enumerate() {
        // A slot lies in the outline of the board, and in nothing else, and has no pad in it.
        let within = loops.iter().enumerate().filter(|(k, o)| *k != i && to_polygon(l[0], o) == 0.).count();
        let pads = board.feet.iter().flat_map(|f| &f.pads).any(|p| !p.unplated && to_polygon(p.mid, l) == 0.);
        match convex(l.clone()).filter(|_| within == 1 && !pads) {
            Some(c) => cuts.push(c),
            None => out.bars.extend(sides(l)),
        }
    }
    cuts.extend(holes(board).filter_map(|(at, size, turn)| convex(hole(at, size, turn))));
    // A little less than half, so that a slot of just this width counts.
    out.core = cuts.iter().filter_map(|c| smaller(c, groove / 2. - 1e-6)).collect();
    out.full = cuts;
    out
}

/// The shortest way from one of `a` to one of `b` that goes through none of `walls` and across none of `bars`, up to `within`.
/// Such a way is straight, or it goes by corners of the walls. The error says that there are too many corners.
fn way(a: &[&Shape], b: &[&Shape], walls: &[Vec<P>], bars: &[(P, P)], within: f64) -> Result<f64, String> {
    let free = |p: P, q: P| !walls.iter().any(|w| through(p, q, w)) && !bars.iter().any(|(c, d)| crossing(p, q, *c, *d).is_some());
    let corners: Vec<P> = walls.iter().flatten().copied().collect();
    if corners.len() > MOST {
        return Err("The board has too many slots and holes to work out the way around them.".into());
    }
    let mut best = within;
    for x in a {
        for y in b {
            if x.apart(y, best).is_none() {
                continue;
            }
            for i in x.edges() {
                for k in y.edges() {
                    let (d, p, q) = lines(i, k);
                    let d = (d - x.radius - y.radius).max(0.);
                    if d < best && free(p, q) {
                        best = d;
                    }
                }
            }
        }
    }
    // From each corner straight to the copper, where nothing is in the way.
    let reach = |all: &[&Shape], v: P| {
        let mut least = f64::INFINITY;
        for s in all {
            for (c, d) in s.edges() {
                let p = nearest(v, c, d);
                let far = (dist(v, p) - s.radius).max(0.);
                if far < least && far < within && free(v, p) {
                    least = far;
                }
            }
        }
        least
    };
    let mut from: Vec<f64> = corners.iter().map(|v| reach(a, *v)).collect();
    let to: Vec<f64> = corners.iter().map(|v| reach(b, *v)).collect();
    let mut done = vec![false; corners.len()];
    while let Some(u) = (0..corners.len()).filter(|i| !done[*i] && from[*i] < best).min_by(|i, k| from[*i].total_cmp(&from[*k])) {
        done[u] = true;
        best = best.min(from[u] + to[u]);
        for v in 0..corners.len() {
            let d = from[u] + dist(corners[u], corners[v]);
            if !done[v] && d < from[v] && d < best && free(corners[u], corners[v]) {
                from[v] = d;
            }
        }
    }
    Ok(best)
}

/// The way along one side: never shorter than the first, and the second is a real one. Both are `within` when they are longer.
pub fn along(a: &[&Shape], b: &[&Shape], slots: &Slots, within: f64) -> Result<(f64, f64), String> {
    let sure = |all: &[&Shape]| -> Vec<Shape> { all.iter().filter(|s| !s.guess).map(|s| (*s).clone()).collect() };
    let (x, y) = (sure(a), sure(b));
    let real = way(&x.iter().collect::<Vec<_>>(), &y.iter().collect::<Vec<_>>(), &slots.full, &slots.bars, within)?;
    Ok((way(a, b, &slots.core, &[], within)?, real))
}

/// The way from copper on one side over an edge, a slot or a hole to copper on the other side: a length that it is never
/// shorter than, and about where. None when that is `within` or more.
pub fn over(board: &Pcb, a: &[&Shape], b: &[&Shape], slots: &Slots, within: f64) -> Result<Option<(f64, P)>, String> {
    let round = |r: f64| r * (1. - (TURN / 2.).to_radians().cos());
    let rim = |points: Vec<P>, radius: f64| Shape { points, closed: false, radius, guess: false };
    let mut rims: Vec<Shape> = board.edges.iter().map(|e| match *e {
        Edge::Line(c, d) => rim(vec![c, d], 0.),
        Edge::Arc(from, m, to) => track(&Track { net: String::new(), layer: String::new(), width: 0., from, mid: Some(m), to }),
        Edge::Circle(c, r) => rim(hole(c, (2. * r, 2. * r), 0.), round(r)),
    }).collect();
    rims.extend(holes(board).map(|(at, size, turn)| rim(hole(at, size, turn), round(size.0.min(size.1) / 2.))));
    let mut best: Option<(f64, P)> = None;
    for r in &rims {
        let least = |all: &[&Shape]| all.iter().filter_map(|s| s.apart(r, within)).min_by(|x, y| x.0.total_cmp(&y.0));
        let (Some(x), Some(y)) = (least(a), least(b)) else { continue };
        let d = x.0 + board.thickness + y.0;
        if d < best.map_or(within, |b| b.0) {
            best = Some((d, x.2));
        }
    }
    // Seen from above, that way is a way too, and has to go around the slots.
    let Some((d, at)) = best else { return Ok(None) };
    let d = d.max(way(a, b, &slots.core, &[], within)?);
    Ok((d < within).then_some((d, at)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slot of 1 by 8 mm that counts from 1 mm on leaves a line of 7 mm. From 1 mm beside its middle around its end and back is
    /// 2 hypot(1, 3.5) mm, and around the slot as it is cut 2 hypot(0.5, 4) + 1 mm.
    #[test]
    fn the_way_around_a_slot_is_as_by_hand() {
        let slot = convex(vec![(1., -4.), (2., -4.), (2., 4.), (1., 4.)]).unwrap();
        let core = smaller(&slot, 0.5 - 1e-6).unwrap();
        assert!(smaller(&slot, 0.6).is_none());
        let dot = |x: f64| Shape { points: vec![(x, 0.)], ..Shape::default() };
        let (a, b) = (dot(0.5), dot(2.5));
        let slots = Slots { full: vec![slot], core: vec![core], bars: vec![] };
        let (low, real) = along(&[&a], &[&b], &slots, 100.).unwrap();
        assert!((low - 2. * 1f64.hypot(3.5)).abs() < 1e-4, "{low}");
        assert!((real - (2. * 0.5f64.hypot(4.) + 1.)).abs() < 1e-6, "{real}");
        // Nothing in the way: the straight line.
        assert_eq!(along(&[&a], &[&b], &Slots::default(), 100.).unwrap(), (2., 2.));
    }

    /// A round hole of 2 mm between two points 2 mm from its middle: two tangents of sqrt(3) mm and an arc of 60 degrees.
    #[test]
    fn the_way_around_a_round_hole_is_as_by_hand() {
        let round = convex(hole((0., 0.), (2., 2.), 0.)).unwrap();
        assert_eq!(round.len(), 60);
        let dot = |x: f64| Shape { points: vec![(x, 0.)], ..Shape::default() };
        let slots = Slots { full: vec![round], core: vec![], bars: vec![] };
        let real = along(&[&dot(-2.)], &[&dot(2.)], &slots, 100.).unwrap().1;
        let want = 2. * 3f64.sqrt() + std::f64::consts::FRAC_PI_3;
        assert!(real <= want + 1e-9 && real * CHORDS >= want, "{real} {want}");
    }

    #[test]
    fn an_outline_with_a_dent_is_no_slot() {
        assert!(convex(vec![(0., 0.), (4., 0.), (4., 4.), (2., 1.), (0., 4.)]).is_none());
        assert!(convex(vec![(0., 0.), (1., 1.), (2., 2.)]).is_none());
    }
}
