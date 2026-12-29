//! What can be measured on one copper layer: the narrowest track and the narrowest gap.
//!
//! The nets that some files name in their X2 attributes (TO.N) are not read. So "gap" here is what the etching sees: the least distance between two pieces of
//! copper that do not touch each other on this layer, directly or through other pieces. Two pieces that are joined
//! only through a via on another layer count as apart, and the maker's limit holds for them just the same.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};

use crate::geom::{self, Bounds, P};
use crate::gerber::{Aperture, Layer, Part, Shape};

/// The narrowest gap of one layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Gap {
    /// The least distance between copper that does not touch, mm. `None` when nothing lies closer than
    /// `looked_mm`, or when the search was not finished (`complete` is false).
    pub smallest_mm: Option<f64>,
    /// How far `smallest_mm` may be off, because an arc in it was taken as chords, mm. Zero between straight edges.
    pub doubt_mm: f64,
    /// The least that any gap can be when the chords of its arcs are taken into account, mm.
    pub least_mm: Option<f64>,
    /// Where: the middle of the gap, mm.
    pub at_mm: Option<P>,
    /// Gaps wider than this were not looked for, mm.
    pub looked_mm: f64,
    /// False when the layer was too large to finish inside the work limit. Then `smallest_mm` proves nothing.
    pub complete: bool,
    /// False when some shape was left out or taken larger than it is; `why` says which.
    pub exact: bool,
    pub why: Vec<String>,
}

/// One copper layer, measured.
#[derive(Debug, Clone, PartialEq)]
pub struct Copper {
    pub draws: usize,
    pub flashes: usize,
    pub regions: usize,
    /// Lines that run along the edge of a filled region. They round its corners or make it larger, and are no tracks.
    pub border_draws: usize,
    /// The width of the narrowest drawn line, mm, and the middle of that line. Only lines that are drawn count, and
    /// no borders of regions: whether a filled region is narrow somewhere is asked of [`crate::areas::areas`].
    pub smallest_track_mm: Option<f64>,
    pub smallest_track_at_mm: Option<P>,
    /// Lines drawn with an aperture of size zero. They leave no copper; some programs draw outlines with them.
    pub zero_width_draws: usize,
    pub gap: Gap,
    /// The box around all copper, mm. When `whole` is false it is around a part of it only.
    pub bounds: Option<Bounds>,
    /// False when the layer has more edges than are kept, and the rest of its copper was left out.
    pub whole: bool,
}

/// Pair tests, cell entries and outline edges one layer may cost before the gap search gives up.
const WORK: u64 = 150_000_000;
/// Two pieces closer than this touch, mm: a millionth of a millimetre, far under what a file can say.
const TOUCH_MM: f64 = 1e-6;
/// Edges one layer may have before the gap search gives up. A small file can set a large macro down many times.
const EDGES: usize = 6_000_000;

struct Seg {
    a: P,
    b: P,
    r: f64,
    feat: u32,
    /// A chord of an arc.
    curved: bool,
}

struct Poly {
    pts: Vec<P>,
    feat: u32,
}

#[derive(Default)]
struct Pieces {
    segs: Vec<Seg>,
    polys: Vec<Poly>,
    /// One point of each feature.
    reps: Vec<P>,
    why: Vec<String>,
    /// What is added now came from an arc.
    curved: bool,
    /// More than [`EDGES`] were asked for: nothing is added any more and the gap is not measured.
    full: bool,
}

impl Pieces {
    /// Whether so many more edges still fit.
    fn room(&mut self, edges: usize) -> bool {
        self.full |= self.segs.len().saturating_add(edges) > EDGES;
        !self.full
    }
    fn why(&mut self, text: &str) {
        if !self.why.iter().any(|w| w == text) {
            self.why.push(text.into());
        }
    }
    fn stadium(&mut self, a: P, b: P, r: f64, feat: u32) {
        if self.room(1) {
            self.segs.push(Seg { a, b, r, feat, curved: self.curved });
        }
    }
    fn poly(&mut self, pts: Vec<P>, feat: u32) {
        if !self.room(pts.len()) {
            return;
        }
        let Some(mut a) = pts.last().copied() else { return };
        for &b in &pts {
            self.segs.push(Seg { a, b, r: 0.0, feat, curved: self.curved });
            a = b;
        }
        self.polys.push(Poly { pts, feat });
    }

    /// The copper an aperture leaves when it is set down at a point.
    fn flash(&mut self, ap: &Aperture, at: P, feat: u32) {
        match ap {
            Aperture::Circle { d_mm } => self.stadium(at, at, d_mm / 2.0, feat),
            Aperture::Rect { x_mm, y_mm } => self.poly(rect(at, *x_mm, *y_mm), feat),
            Aperture::Obround { x_mm, y_mm } => {
                let (r, half) = (x_mm.min(*y_mm) / 2.0, (x_mm - y_mm).abs() / 2.0);
                let d = if x_mm > y_mm { P::new(half, 0.0) } else { P::new(0.0, half) };
                self.stadium(at.sub(d), at.add(d), r, feat);
            }
            Aperture::Polygon { d_mm, corners, turn_deg } => {
                let n = f64::from(*corners);
                self.poly((0..*corners).map(|i| at.add(P::new(d_mm / 2.0, 0.0).turn(turn_deg + 360.0 * f64::from(i) / n))).collect(), feat);
            }
            Aperture::Macro { parts, exact, .. } => {
                if !exact {
                    self.why("an aperture macro with a piece that clears, a thermal or a moire: taken as its full outline");
                }
                if !self.room(parts.iter().map(Part::cost).sum()) {
                    return;
                }
                for p in parts {
                    match p {
                        Part::Circle { at: c, d_mm } => self.stadium(at.add(*c), at.add(*c), d_mm / 2.0, feat),
                        Part::Outline(pts) => self.poly(pts.iter().map(|p| at.add(*p)).collect(), feat),
                    }
                }
            }
        }
    }
}

fn rect(at: P, x: f64, y: f64) -> Vec<P> {
    vec![P::new(at.x - x / 2.0, at.y - y / 2.0), P::new(at.x + x / 2.0, at.y - y / 2.0), P::new(at.x + x / 2.0, at.y + y / 2.0), P::new(at.x - x / 2.0, at.y + y / 2.0)]
}

/// Measures one copper layer. `look_mm` is how wide a gap is still looked for; half a millimetre is plenty for an
/// order, and a smaller number is faster.
pub fn measure(layer: &Layer, look_mm: f64) -> Copper {
    let look = if look_mm.is_finite() { look_mm.clamp(0.001, 100.0) } else { 0.5 };
    let mut c = Copper { draws: 0, flashes: 0, regions: 0, border_draws: 0, smallest_track_mm: None, smallest_track_at_mm: None, zero_width_draws: 0, gap: Gap { smallest_mm: None, doubt_mm: 0.0, least_mm: None, at_mm: None, looked_mm: look, complete: true, exact: true, why: Vec::new() }, bounds: None, whole: true };
    let mut p = Pieces::default();
    // How far each odd aperture reaches from its middle, worked out once and not for every line.
    let mut reach: HashMap<u32, f64> = HashMap::new();
    for n in layer.notes.iter().filter(|n| n.not_read) {
        p.why(&n.text);
    }
    if layer.negative {
        p.why("the file says its image is negative: the copper is where nothing is drawn, and what was measured is the gaps");
    }
    // The edges of the regions, to tell a border from a track. Both come from the same numbers in the file, so they
    // are the same to the last bit. More than EDGES are not kept: then a border counts as a track.
    let hash = RandomState::new();
    let edge = |a: P, b: P| {
        let bits = |p: P| ((p.x + 0.0).to_bits(), (p.y + 0.0).to_bits());
        let (a, b) = (bits(a), bits(b));
        hash.hash_one(if a <= b { (a, b) } else { (b, a) })
    };
    let mut borders: HashSet<u64> = HashSet::new();
    if layer.objects.iter().any(|o| matches!(o.shape, Shape::Draw { .. })) {
        for o in layer.objects.iter().filter(|o| o.dark) {
            if let Shape::Region { contour } = &o.shape
                && borders.len() < EDGES
                && let Some(mut a) = contour.last().copied()
            {
                for &b in contour {
                    borders.insert(edge(a, b));
                    a = b;
                }
            }
        }
    }
    for o in &layer.objects {
        let feat = p.reps.len() as u32;
        let before = p.segs.len();
        p.curved = o.curved;
        if !o.dark {
            p.why("clear shapes take copper away: they are left out, so real gaps may be wider or narrower, and tracks narrower");
            continue;
        }
        if let Shape::Draw { aperture, .. } | Shape::Flash { aperture, .. } = &o.shape
            && layer.holed.contains(aperture)
        {
            p.why("an aperture with a hole in it: taken as solid, so a gap inside the hole is not seen");
        }
        match &o.shape {
            Shape::Draw { from, to, aperture } => {
                c.draws += 1;
                let Some(ap) = layer.apertures.get(aperture) else {
                    p.why("a line with an aperture that was never defined");
                    continue;
                };
                match ap.width_mm() {
                    Some(w) if w <= 0.0 => {
                        c.zero_width_draws += 1;
                        continue;
                    }
                    Some(_) if from != to && borders.contains(&edge(*from, *to)) => c.border_draws += 1,
                    Some(w) if from != to && c.smallest_track_mm.is_none_or(|s| w < s) => {
                        c.smallest_track_mm = Some(w);
                        c.smallest_track_at_mm = Some(P::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0));
                    }
                    _ => {}
                }
                match ap {
                    Aperture::Circle { d_mm } => p.stadium(*from, *to, d_mm / 2.0, feat),
                    Aperture::Rect { x_mm, y_mm } => {
                        // A rectangle pushed along a line covers the convex outline around its two ends.
                        let mut pts = rect(*from, *x_mm, *y_mm);
                        pts.extend(rect(*to, *x_mm, *y_mm));
                        p.poly(geom::hull(pts), feat);
                    }
                    other => {
                        p.why("a line drawn with an aperture that is neither round nor a rectangle: taken as round, as wide as its widest");
                        let r = *reach.entry(*aperture).or_insert_with(|| match other {
                            Aperture::Obround { x_mm, y_mm } => x_mm.max(*y_mm) / 2.0,
                            Aperture::Polygon { d_mm, .. } => d_mm / 2.0,
                            Aperture::Macro { parts, .. } => parts.iter().fold(0.0f64, |m, part| match part {
                                Part::Circle { at, d_mm } => m.max(at.to(P::default()) + d_mm / 2.0),
                                Part::Outline(pts) => pts.iter().fold(m, |m, q| m.max(q.to(P::default()))),
                            }),
                            _ => 0.0,
                        });
                        p.stadium(*from, *to, r, feat);
                    }
                }
            }
            Shape::Flash { at, aperture } => {
                c.flashes += 1;
                match layer.apertures.get(aperture) {
                    Some(ap) => p.flash(ap, *at, feat),
                    None => p.why("a flash with an aperture that was never defined"),
                }
            }
            Shape::Region { contour } => {
                c.regions += 1;
                if p.room(contour.len()) {
                    p.poly(contour.clone(), feat);
                }
            }
        }
        if let Some(s) = p.segs.get(before) {
            // The feature exists: it gets its point. Every piece pushed above carries this number.
            let rep = s.a;
            p.reps.push(rep);
        }
    }
    p.segs.retain(|s| s.a.x.is_finite() && s.a.y.is_finite() && s.b.x.is_finite() && s.b.y.is_finite() && s.r.is_finite() && s.r >= 0.0);
    for s in &p.segs {
        Bounds::grow(&mut c.bounds, s.a, s.r);
        Bounds::grow(&mut c.bounds, s.b, s.r);
    }
    c.gap.exact = p.why.is_empty();
    c.gap.why = std::mem::take(&mut p.why);
    if p.full {
        (c.gap.complete, c.whole) = (false, false);
    } else if let Some(b) = c.bounds {
        match gap(&p, b, look) {
            Some(found) => {
                c.gap.smallest_mm = found.map(|f| f.mm);
                c.gap.at_mm = found.map(|f| f.at);
                c.gap.doubt_mm = found.map_or(0.0, |f| f.doubt);
                c.gap.least_mm = found.map(|f| f.least);
            }
            None => c.gap.complete = false,
        }
    }
    c
}

fn find(parent: &mut [u32], mut i: u32) -> u32 {
    while let Some(&up) = parent.get(i as usize) {
        if up == i {
            break;
        }
        let over = parent.get(up as usize).copied().unwrap_or(up);
        parent[i as usize] = over;
        i = over;
    }
    i
}

fn join(parent: &mut [u32], a: u32, b: u32) {
    let (a, b) = (find(parent, a), find(parent, b));
    if a != b && (a as usize) < parent.len() {
        parent[a as usize] = b;
    }
}

/// The least gap: how wide, how far that may be off, where, and the least that any gap can be.
#[derive(Clone, Copy)]
struct Least {
    mm: f64,
    doubt: f64,
    at: P,
    least: f64,
}

/// The least gap and its place; `Some(None)` when nothing is closer than `look`; `None` when the work limit ended
/// the search.
fn gap(p: &Pieces, bounds: Bounds, look: f64) -> Option<Option<Least>> {
    let mut work = 0u64;
    let mut spend = |n: u64| {
        work = work.saturating_add(n);
        work <= WORK
    };
    // A grid over the layer. Every line is put into the cells it comes near, piece by piece along its length.
    let (w, h) = (bounds.width_mm(), bounds.height_mm());
    let cell = look.max(w.max(h) / 384.0).max(1e-3);
    let (nx, ny) = ((w / cell) as usize + 1, (h / cell) as usize + 1);
    let mut cells: Vec<Vec<u32>> = vec![Vec::new(); nx * ny];
    let col = |x: f64| (((x - bounds.min.x) / cell).max(0.0) as usize).min(nx - 1);
    let row = |y: f64| (((y - bounds.min.y) / cell).max(0.0) as usize).min(ny - 1);
    for (i, s) in p.segs.iter().enumerate() {
        let reach = s.r + look / 2.0 + TOUCH_MM;
        let steps = ((s.a.to(s.b) / cell).ceil() as usize).clamp(1, 100_000);
        let mut from = s.a;
        for k in 1..=steps {
            let t = k as f64 / steps as f64;
            let to = P::new(s.a.x + (s.b.x - s.a.x) * t, s.a.y + (s.b.y - s.a.y) * t);
            let (x0, x1) = (col(from.x.min(to.x) - reach), col(from.x.max(to.x) + reach));
            let (y0, y1) = (row(from.y.min(to.y) - reach), row(from.y.max(to.y) + reach));
            if !spend(((x1 - x0 + 1) * (y1 - y0 + 1)) as u64) {
                return None;
            }
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let c = &mut cells[y * nx + x];
                    if c.last() != Some(&(i as u32)) {
                        c.push(i as u32);
                    }
                }
            }
            from = to;
        }
    }
    for c in &mut cells {
        c.sort_unstable_by_key(|i| p.segs[*i as usize].feat);
    }
    let mut parent: Vec<u32> = (0..p.reps.len() as u32).collect();
    // First what touches, so that pieces of one net are known. Then the least distance between different ones.
    let mut best: Option<Least> = None;
    for pass in 0..2 {
        if pass == 1 {
            inside_joins(p, &mut parent, &mut spend)?;
        }
        for c in &cells {
            // The cell is in the order of its features, so those of one feature are stepped over at once.
            let mut other = 0;
            for (n, &i) in c.iter().enumerate() {
                let s = &p.segs[i as usize];
                if other <= n {
                    other = n + c[n..].partition_point(|j| p.segs[*j as usize].feat <= s.feat);
                }
                for &j in &c[other..] {
                    let o = &p.segs[j as usize];
                    if !spend(1) {
                        return None;
                    }
                    let (d, on_s, on_o) = geom::seg_dist(s.a, s.b, o.a, o.b);
                    let d = d - s.r - o.r;
                    if pass == 0 {
                        if d <= TOUCH_MM {
                            join(&mut parent, s.feat, o.feat);
                        }
                        continue;
                    }
                    // Each of the two may lie nearer by the height of its chords.
                    let doubt = geom::ARC_TOLERANCE_MM * f64::from(u8::from(s.curved) + u8::from(o.curved));
                    if d > TOUCH_MM && d < look && best.is_none_or(|b| d < b.mm || d - doubt < b.least) && find(&mut parent, s.feat) != find(&mut parent, o.feat) {
                        let least = best.map_or(d - doubt, |b| b.least.min(d - doubt));
                        if let Some(b) = best.as_mut().filter(|b| b.mm <= d) {
                            b.least = least;
                            continue;
                        }
                        // The middle of the gap lies between the two nearest points, each moved to its copper edge.
                        let l = on_s.to(on_o).max(1e-12);
                        let t = (s.r + d / 2.0) / l;
                        best = Some(Least { mm: d, doubt, at: P::new(on_s.x + (on_o.x - on_s.x) * t, on_s.y + (on_o.y - on_s.y) * t), least });
                    }
                }
            }
        }
    }
    Some(best)
}

/// A piece that lies wholly inside a filled outline touches it without their edges coming near. One point of each
/// feature is tried against every outline whose box holds it.
fn inside_joins(p: &Pieces, parent: &mut [u32], spend: &mut impl FnMut(u64) -> bool) -> Option<()> {
    let mut order: Vec<u32> = (0..p.reps.len() as u32).collect();
    order.sort_unstable_by(|a, b| p.reps[*a as usize].x.total_cmp(&p.reps[*b as usize].x));
    for poly in &p.polys {
        let mut b = None;
        for q in &poly.pts {
            Bounds::grow(&mut b, *q, 0.0);
        }
        let Some(b) = b else { continue };
        // A large outline is cut into rows, so that a point is tried only against the edges at its height.
        let rows = if poly.pts.len() > 64 { (poly.pts.len() / 8).min(512) } else { 1 };
        let tall = (b.max.y - b.min.y).max(1e-9);
        let row = |y: f64| ((((y - b.min.y) / tall) * rows as f64).max(0.0) as usize).min(rows - 1);
        let mut strips: Vec<Vec<(P, P)>> = vec![Vec::new(); rows];
        let mut a = poly.pts[poly.pts.len() - 1];
        for &c in &poly.pts {
            let (lo, hi) = (row(a.y.min(c.y)), row(a.y.max(c.y)));
            if !spend((hi - lo + 1) as u64) {
                return None;
            }
            for strip in &mut strips[lo..=hi] {
                strip.push((a, c));
            }
            a = c;
        }
        let start = order.partition_point(|f| p.reps[*f as usize].x < b.min.x);
        for &f in &order[start..] {
            let q = p.reps[f as usize];
            if q.x > b.max.x {
                break;
            }
            if !spend(1) {
                return None;
            }
            if f == poly.feat || q.y < b.min.y || q.y > b.max.y || find(parent, f) == find(parent, poly.feat) {
                continue;
            }
            let strip = &strips[row(q.y)];
            if !spend(strip.len() as u64) {
                return None;
            }
            // The same count of crossings as geom::inside, over the edges of this row only.
            let odd = strip.iter().filter(|(a, c)| (a.y > q.y) != (c.y > q.y) && q.x < a.x + (q.y - a.y) / (c.y - a.y) * (c.x - a.x)).count() % 2 == 1;
            if odd {
                join(parent, f, poly.feat);
            }
        }
    }
    Some(())
}
