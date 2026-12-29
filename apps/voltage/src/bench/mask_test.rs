//! A mask test: `CLK mask eye.mask >= 1000 cycles`. The mask is a small text file beside the captures, with the corners of the
//! zones that the curve may not touch. Every edge or every period of the capture is laid over the others at its middle, and
//! each is held against each zone, the straight line between two samples too.
//!
//! ```text
//! # Receiver of the clock
//! on each rise            (or: on each fall, on each period)
//! time ns                 (or another unit; with "on each period" also %, 0 at one rise and 100 at the next)
//! level V                 (or mV, A; or %, 0 at the low level of the curve and 100 at its high level)
//! zones 2
//! zone 1 0.5, 4 0.5, 4 2.4, 1 2.4
//! zone 0 3.6, 5 3.6, 5 9, 0 9
//! ```
//!
//! The file says how many zones it has, so that one that was cut off is refused and does not pass a curve too easily.
//!
//! A curve hits a zone when it is in it by more than its doubt: the doubt of the volts, and that of the edge from which the time
//! is counted. One that comes closer to a zone than that is Not checked, and so is a capture with fewer cycles than the limit
//! asks for, or with an edge that turns back half way, which is laid over nothing.
//!
//! After the last rise there is a part of a period. A mask with times in seconds is held against it as against any other. In
//! parts of a period nobody knows how long it is: it is held with the length of the period before it, counts as no cycle, and
//! a curve that comes to a zone there is Not checked. What lies before the first edge belongs to no cycle and is held only where
//! the mask reaches back to it, with times below zero.

use quarter_report::limits::Limit;
use quarter_report::{gaps, text, Answer};

use super::cycles::Cross;
use super::{clipped, every, no_unit, scope, untimed, By, File, Judged, Row, What, ONE_STEP};

/// The name of this limit, for the list of the measurements. The page says the file too: see [`words`].
pub const NAME: &str = "Mask";
/// How the file of a mask ends.
pub const ENDING: &str = ".mask";
/// The largest file that is read as a mask, in bytes, and the most corners that it may have.
pub(super) const LARGEST: u64 = 1 << 20;
const CORNERS: usize = 1000;
/// The most pairs of a sample and a corner that are held: some seconds of work.
const MOST_WORK: usize = 400_000_000;
const EXAMPLE: &str = "write it with the file of the mask and how many cycles are enough, as: CLK mask eye.mask >= 1000 cycles";

#[derive(Debug, Clone, PartialEq)]
pub struct MaskTest {
    /// Index in `Limits::all`.
    pub limit: usize,
    /// The file of the mask, beside the captures.
    pub mask: String,
    /// So many cycles have to be in the capture.
    pub least: usize,
}

/// A line without its requirement: the file in front, if any, the channel, and what comes after "mask".
fn split(line: &str) -> Option<(Option<&str>, &str, &str)> {
    if line.trim_start().starts_with('#') {
        return None;
    }
    let (file, body) = line.split_once(':').map_or((None, line), |(f, r)| (Some(f.trim()), r));
    let k = body.to_ascii_lowercase().find(" mask ")?;
    Some((file, body[..k].trim(), body[k + 6..].trim()))
}

/// None when the line is no such line.
pub(super) fn line(written: &str) -> Option<Result<(Limit, String, usize), String>> {
    let written = written.trim();
    let line = quarter_report::limits::requirement_of(written).map_or(written, |x| x.0);
    split(line).map(|_| read(written))
}

fn read(written: &str) -> Result<(Limit, String, usize), String> {
    let (line, requirement) = quarter_report::limits::requirement_of(written)?;
    let (file, of, tail) = split(line).ok_or(EXAMPLE)?;
    let (mask, count) = tail.split_once(">=").or_else(|| tail.split_once('≥')).ok_or(EXAMPLE)?;
    let mask = mask.trim();
    if of.is_empty() || mask.len() <= ENDING.len() || !mask.to_ascii_lowercase().ends_with(ENDING) || mask.contains(['/', '\\']) {
        return Err(EXAMPLE.into());
    }
    let mut words = count.split_whitespace();
    let (Some(n), Some("cycles" | "cycle" | "edges" | "periods"), None) = (words.next().and_then(|n| n.parse::<usize>().ok()).filter(|n| *n > 0), words.next(), words.next()) else { return Err(EXAMPLE.into()) };
    let limit = Limit { text: written.into(), file: file.map(String::from), of: of.into(), what: NAME, least: None, most: Some(0.), unit: "hits".into(), requirement };
    Ok((limit, mask.into(), n))
}

/// "Mask eye.mask", for the table and the page.
pub(crate) fn words(line: &str) -> Option<String> {
    read(line.trim()).ok().map(|(_, mask, _)| format!("Mask {mask}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum On {
    Rise,
    Fall,
    Period,
}

/// What a mask file says. The times are in seconds or percent of a period, the levels in volts, amperes or percent.
#[derive(Debug, Clone, PartialEq)]
pub struct Mask {
    on: On,
    /// Whether a time is a part of the period, in percent.
    of_period: bool,
    /// "V", "A" or "%".
    unit: &'static str,
    zones: Vec<Vec<(f64, f64)>>,
}

impl Mask {
    pub fn parse(text: &str) -> Result<Mask, String> {
        let (mut on, mut time, mut level, mut count) = (None, None, None, None);
        let mut zones: Vec<Vec<(f64, f64)>> = vec![];
        for (i, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let t = raw.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let bad = |why: &str| format!("line {}, \"{t}\": {why}", i + 1);
            let (word, rest) = t.split_once(char::is_whitespace).map_or((t, ""), |(a, b)| (a, b.trim()));
            // A second line of one kind would change what the first one said.
            let twice = || bad("this is said twice");
            match word.to_ascii_lowercase().as_str() {
                "on" => {
                    let what = match rest.to_ascii_lowercase().as_str() {
                        "each rise" => On::Rise,
                        "each fall" => On::Fall,
                        "each period" => On::Period,
                        _ => return Err(bad("write one of: on each rise, on each fall, on each period")),
                    };
                    if on.replace(what).is_some() {
                        return Err(twice());
                    }
                }
                "time" => {
                    let unit = match (rest, scope::unit(rest)) {
                        ("%", _) => (1., true),
                        (_, Some((k, "s"))) => (k, false),
                        _ => return Err(bad("write the unit of the times, such as: time ns")),
                    };
                    if time.replace(unit).is_some() {
                        return Err(twice());
                    }
                }
                "level" => {
                    let unit = match (rest, scope::unit(rest)) {
                        ("%", _) => (1., "%"),
                        (_, Some((k, unit @ ("V" | "A")))) => (k, unit),
                        _ => return Err(bad("write the unit of the levels, such as: level V")),
                    };
                    if level.replace(unit).is_some() {
                        return Err(twice());
                    }
                }
                "zones" => {
                    let n = rest.parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(|| bad("write how many zones the file has, such as: zones 2"))?;
                    if count.replace(n).is_some() {
                        return Err(twice());
                    }
                }
                "zone" => {
                    let corners: Option<Vec<(f64, f64)>> = rest.split(',').map(|c| {
                        let mut n = c.split_whitespace().map(|v| v.parse::<f64>().ok().filter(|v| v.is_finite()));
                        match (n.next(), n.next(), n.next()) { (Some(Some(x)), Some(Some(y)), None) => Some((x, y)), _ => None }
                    }).collect();
                    let corners = corners.ok_or_else(|| bad("write each corner as a time and a level with a space between, and a comma between two corners, such as: zone 1 0.5, 4 0.5, 4 2.4"))?;
                    if corners.len() < 3 {
                        return Err(bad("a zone has three corners or more"));
                    }
                    if zones.iter().map(Vec::len).sum::<usize>() + corners.len() > CORNERS {
                        return Err(bad(&format!("a mask has at most {CORNERS} corners")));
                    }
                    if !simple(&corners) {
                        return Err(bad("the sides of this zone cross or it has no area, so its inside is not clear. Write its corners in their order around it"));
                    }
                    zones.push(corners);
                }
                _ => return Err(bad("a mask has lines that begin with on, time, level, zones and zone")),
            }
        }
        let on = on.ok_or("it does not say what is laid over each other, such as: on each rise")?;
        let (seconds, of_period) = time.ok_or("it does not say the unit of its times, such as: time ns")?;
        let (volts, unit) = level.ok_or("it does not say the unit of its levels, such as: level V")?;
        let count = count.ok_or("it does not say how many zones it has, such as: zones 2. Without that nobody can tell whether the file is whole")?;
        if count != zones.len() {
            return Err(format!("it says that it has {count} zones, and {} are in it", zones.len()));
        }
        if of_period && on != On::Period {
            return Err("a time in % is a part of a period: write on each period, or give the times in a unit such as ns".into());
        }
        zones.iter_mut().flatten().for_each(|c| *c = (c.0 * seconds, c.1 * volts));
        Ok(Mask { on, of_period, unit, zones })
    }
}

pub(crate) type Point = (f64, f64);

fn turn(a: Point, b: Point, c: Point) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

/// Whether two lines cross or touch.
fn meet(a: Point, b: Point, c: Point, d: Point) -> bool {
    let side = |v: f64| if v > 0. { 1 } else if v < 0. { -1 } else { 0 };
    let (p, q, r, s) = (side(turn(a, b, c)), side(turn(a, b, d)), side(turn(c, d, a)), side(turn(c, d, b)));
    let on = |a: Point, b: Point, p: Point| p.0 >= a.0.min(b.0) && p.0 <= a.0.max(b.0) && p.1 >= a.1.min(b.1) && p.1 <= a.1.max(b.1);
    p != q && r != s || p == 0 && on(a, b, c) || q == 0 && on(a, b, d) || r == 0 && on(c, d, a) || s == 0 && on(c, d, b)
}

/// The sides of a zone, from each corner to the next and back to the first.
fn sides(z: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    (0..z.len()).map(move |i| (z[i], z[(i + 1) % z.len()]))
}

/// Whether the sides of a zone meet only at its corners, and it has an area.
pub(crate) fn simple(z: &[Point]) -> bool {
    let n = z.len();
    let area: f64 = sides(z).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
    let all: Vec<(Point, Point)> = sides(z).collect();
    let apart = (0..n).all(|i| (i + 2..n).filter(|j| !(i == 0 && *j == n - 1)).all(|j| !meet(all[i].0, all[i].1, all[j].0, all[j].1)));
    // Two sides beside each other share a corner, and may not run back over each other.
    let back = (0..n).any(|i| {
        let (a, b, c) = (z[i], z[(i + 1) % n], z[(i + 2) % n]);
        a == b || turn(a, b, c) == 0. && (a.0 - b.0) * (c.0 - b.0) + (a.1 - b.1) * (c.1 - b.1) > 0.
    });
    area != 0. && apart && !back
}

/// Whether a point is inside, by the sides that a line to the right of it goes through (even and odd).
fn inside(p: Point, z: &[Point]) -> bool {
    sides(z).filter(|(a, b)| (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1)).count() % 2 == 1
}

/// How far a point is from a line, as the larger of the distance across and the distance up. Along the line that is the higher
/// of two broken lines, so its lowest place is an end, a corner of one of them, or where the two are equal.
fn away(p: Point, a: Point, b: Point) -> f64 {
    let (x, y, dx, dy) = (a.0 - p.0, a.1 - p.1, b.0 - a.0, b.1 - a.1);
    let zero = |c: f64, d: f64| if d == 0. { 0. } else { (-c / d).clamp(0., 1.) };
    [0., 1., zero(x, dx), zero(y, dy), zero(x - y, dx - dy), zero(x + y, dx + dy)].into_iter().map(|t| (x + t * dx).abs().max((y + t * dy).abs())).fold(f64::INFINITY, f64::min)
}

/// What a piece of the curve does to one zone, when both are drawn in units of the doubt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Touch {
    /// Further away than the doubt.
    Clear,
    /// Closer than that, inside or outside.
    Close,
    /// Inside by more than the doubt, at this part of the piece.
    Hit(f64),
}

pub(crate) fn touch(a: Point, b: Point, z: &[Point]) -> Touch {
    let close = inside(a, z) || inside(b, z) || sides(z).any(|(c, d)| meet(a, b, c, d) || away(a, c, d).min(away(b, c, d)).min(away(c, a, b)).min(away(d, a, b)) <= 1.);
    if !close {
        return Touch::Clear;
    }
    // The part of the piece that is over the zone, across and up, in 16 steps: a place that is missed between two of them reads
    // as close, and never as clear.
    let (mut from, mut to) = (0f64, 1f64);
    for (p, d, low, high) in [
        (a.0, b.0 - a.0, z.iter().map(|p| p.0).fold(f64::INFINITY, f64::min), z.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max)),
        (a.1, b.1 - a.1, z.iter().map(|p| p.1).fold(f64::INFINITY, f64::min), z.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max)),
    ] {
        if d != 0. {
            let (s, t) = ((low - p) / d, (high - p) / d);
            (from, to) = (from.max(s.min(t)), to.min(s.max(t)));
        }
    }
    let at = |t: f64| (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
    (0..=16).map(|k| from + (to - from) * f64::from(k) / 16.).filter(|t| (0. ..=1.).contains(t)).find(|t| inside(at(*t), z) && sides(z).all(|(c, d)| away(at(*t), c, d) > 1.)).map_or(Touch::Close, Touch::Hit)
}

/// The least distance up or down from a piece of the curve to a zone. Between two lines it is at an end of one of them.
fn beside(a: Point, b: Point, z: &[Point]) -> f64 {
    let on = |p: Point, a: Point, b: Point| {
        let (l, r) = if a.0 <= b.0 { (a, b) } else { (b, a) };
        if p.0 < l.0 || p.0 > r.0 {
            return f64::INFINITY;
        }
        if l.0 == r.0 { (p.1 - l.1).abs().min((p.1 - r.1).abs()) } else { (p.1 - l.1 - (r.1 - l.1) * (p.0 - l.0) / (r.0 - l.0)).abs() }
    };
    sides(z).map(|(c, d)| on(a, c, d).min(on(b, c, d)).min(on(c, a, b))).fold(f64::INFINITY, f64::min)
}

/// Where a curve was first in a zone, or close to one.
struct Place {
    zone: usize,
    time: f64,
    value: f64,
    /// After the edge from which its cycle is counted.
    after: f64,
}

pub(super) fn judge(l: &Limit, t: &MaskTest, masks: &[(String, Result<String, String>)], r: &Row, f: &File, by: &By) -> Judged {
    let no = Judged::open;
    let mask = match masks.iter().find(|m| m.0.eq_ignore_ascii_case(&t.mask)) {
        None => return no(format!("There is no {} beside the captures. Put it there and open the folder again.", t.mask)),
        Some((name, Err(why))) => return no(format!("{name} could not be read: {why}.")),
        Some((name, Ok(text))) => match Mask::parse(text) {
            Ok(_) if !quarter_report::ends_its_line(text) => return no(format!("The last line of {name} has no line break, as in a file that was cut off. If the mask is whole, add an empty line at its end.")),
            Ok(m) => m,
            Err(why) => return no(format!("{name} could not be read: {why}.")),
        },
    };
    if let Some(why) = f.broken() {
        return no(why.clone());
    }
    let Some(m) = &r.measured else { return no(r.why.clone()) };
    // A part of the period needs no unit of time, but a file without a time has no samples at known places.
    if let Some(why) = untimed(What::Period, f).or_else(|| clipped(What::Duty, r)) {
        return no(why);
    }
    if mask.unit != "%" && mask.unit != r.unit {
        return no(if r.unit.is_empty() { no_unit(r, f, mask.unit) } else { format!("The channel is in {}, and the mask in {}.", r.unit, mask.unit) });
    }
    let c = &r.cycles;
    if r.unsure == ONE_STEP || c.edges.is_empty() {
        return no("No complete edge found. An edge has to go from one level to the other and be well above the noise. A curve that stays at no level, such as a sine, also has to repeat without a cycle that is missing or too low.".into());
    }
    // The doubt of the volts, as for a highest value. A part of the way between the levels is not moved by a gain that is off.
    let largest = m.max.abs().max(m.min.abs()).max(r.range);
    let steps = if !r.unsure.is_empty() && (by.accuracy == 0. || mask.unit == "%") { 0.02 * largest } else { 2. * r.step };
    // From volts to the unit of the mask: what stands at 0, how much one is, and the doubt.
    let (zero, one, doubt) = if mask.unit == "%" {
        let Some((low, high)) = m.settled.0.zip(m.settled.1) else { return no("The curve does not stay at a low and at a high level, so a level in percent has nothing to be counted from. Give the mask in volts.".into()) };
        let one = (high - low) / 100.;
        (low, one, (steps + c.level_doubt) / one)
    } else {
        (0., 1., steps + by.accuracy * largest + by.amount(r))
    };
    let (first, last) = mask.zones.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.0), b.max(p.0)));
    let starts: Vec<&Cross> = c.edges.iter().filter(|e| e.up == (mask.on != On::Fall)).collect();
    let (x, y) = (&f.time, &r.samples);
    let (begin, end) = (x[0], x[x.len() - 1]);
    let corners: usize = mask.zones.iter().map(Vec::len).sum();
    let (mut laid, mut whole, mut hits, mut work) = (0usize, 0usize, 0usize, 0usize);
    let (mut hit, mut close): (Option<Place>, Option<Place>) = (None, None);
    let mut nearest = (f64::INFINITY, 0usize);
    // Where the curve comes to a zone in the last period, which has no end.
    let mut tail: Option<Place> = None;
    for (i, e) in starts.iter().enumerate() {
        // How many of the units of the mask a second is, and how far a time may be off in them. The last rise has no next one.
        let guess = mask.of_period && i + 1 == starts.len();
        let (scale, doubt_x) = if mask.of_period {
            let (a, b) = if guess { (i.wrapping_sub(1), i) } else { (i, i + 1) };
            let Some((a, b)) = starts.get(a).zip(starts.get(b)) else { continue };
            let k = 100. / (b.time - a.time);
            (k, k * (a.doubt + b.doubt) * (first.abs().max(last.abs()) / 100.).max(1.))
        } else {
            (1., e.doubt)
        };
        let unit = (doubt_x.max(1e-12 * (last - first)), doubt.max(1e-12 * largest / one).max(f64::MIN_POSITIVE));
        let (from, to) = (e.time + first / scale, e.time + last / scale);
        // The piece of the curve that reaches over the zones, with the doubt of the time, and one sample more on each side.
        let (a, z) = (x.partition_point(|t| *t < from - unit.0 / scale).saturating_sub(1), (x.partition_point(|t| *t <= to + unit.0 / scale) + 1).min(x.len()));
        work += (z - a).max(1) * corners;
        if work > MOST_WORK {
            return no("The mask reaches over so much of this capture for each cycle that it was not worked out. Take a shorter capture, or a mask of one cycle.".into());
        }
        laid += usize::from(!guess);
        // A cycle counts when all of the mask lies in the capture. A hit counts all the same.
        whole += usize::from(!guess && from >= begin && to <= end);
        let at = |k: usize| (((x[k] - e.time) * scale) / unit.0, (y[k] - zero) / one / unit.1);
        let mut struck = false;
        for (n, corners) in mask.zones.iter().enumerate() {
            let drawn: Vec<Point> = corners.iter().map(|p| (p.0 / unit.0, p.1 / unit.1)).collect();
            let (left, right) = drawn.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.0), b.max(p.0)));
            for k in a..z.saturating_sub(1) {
                let (p, q) = (at(k), at(k + 1));
                if q.0 < left - 1. || p.0 > right + 1. {
                    continue;
                }
                let place = |part: f64| {
                    let time = x[k] + part * (x[k + 1] - x[k]);
                    Place { zone: n + 1, time, value: y[k] + part * (y[k + 1] - y[k]), after: time - e.time }
                };
                let earlier = |old: &Option<Place>, new: &Place| old.as_ref().is_none_or(|o| new.time < o.time);
                match touch(p, q, &drawn) {
                    Touch::Hit(part) if guess => {
                        let new = place(part);
                        if earlier(&tail, &new) {
                            tail = Some(new);
                        }
                        break;
                    }
                    Touch::Close if guess => {
                        let new = place(0.);
                        if earlier(&tail, &new) {
                            tail = Some(new);
                        }
                        break;
                    }
                    Touch::Hit(part) => {
                        struck = true;
                        let new = place(part);
                        if earlier(&hit, &new) {
                            hit = Some(new);
                        }
                        // The first place in this zone is enough.
                        break;
                    }
                    Touch::Close => {
                        let new = place(0.);
                        if earlier(&close, &new) {
                            close = Some(new);
                        }
                    }
                    Touch::Clear => {}
                }
                let up = beside(p, q, &drawn) * unit.1;
                if !guess && up < nearest.0 {
                    nearest = (up, n + 1);
                }
            }
        }
        hits += usize::from(struck);
    }
    let shown_in: &str = if mask.unit == "%" { "%" } else { &r.unit };
    let dt = every(f);
    // A time with as many digits as the samples have.
    let when = |t: f64| quarter_report::exact(if dt > 0. { (t / dt).round() * dt } else { t }, "s");
    let cycles = |n: usize| if n == 1 { "1 cycle".to_string() } else { format!("{n} cycles") };
    let edge = if mask.on == On::Fall { "fall" } else { "rise" };
    let said = |p: &Place| format!("zone {} at {}, {} after its {edge}, with {}", p.zone, when(p.time), text(p.after, "s"), text(p.value, &r.unit));
    let count = hits as f64;
    if let Some(p) = &hit {
        return Judged::new(count, format!("{hits} {}, of {}, first in {}", if hits == 1 { "hit" } else { "hits" }, cycles(laid), said(p)), Answer::Crossed, 0.).at(vec![p.time]);
    }
    let open = |why: String| Judged::new(count, format!("0 hits, of {}", cycles(whole)), Answer::NotChecked(why), 0.);
    if let Some(p) = &close {
        return open(format!("The curve comes closer to a zone than its doubt: {}. The doubt is {} and, for the edge, {}.", said(p), text(doubt, shown_in), text(starts.iter().map(|e| e.doubt).fold(0., f64::max), "s"))).at(vec![p.time]);
    }
    if let Some(p) = &tail {
        return open(format!("The last period has no end in this capture, so its parts are not known. With the length of the one before it the curve comes to {}. Take a longer capture, or give the mask its times in a unit such as ns.", said(p))).at(vec![p.time]);
    }
    if let Some(at) = c.runt {
        return open(format!("{}. It is no edge, so it was not laid under the mask.", super::cycles::runt_words(at))).at(vec![at]);
    }
    if whole < t.least {
        return open(format!("Only {} in this capture have all of the mask in them, and the limit asks for {}.", cycles(whole), t.least));
    }
    if x.len() < gaps::FEW {
        return open(format!("The capture has {} samples, too few to show what {} did between them. It takes {} or more.", x.len(), r.channel, gaps::FEW));
    }
    let near = if nearest.0.is_finite() { format!(", nearest {} from zone {}", text(nearest.0, shown_in), nearest.1) } else { String::new() };
    Judged::new(count, format!("0 hits, of {}{near}", cycles(whole)), Answer::Held, 0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: [Point; 4] = [(0., 0.), (10., 0.), (10., 10.), (0., 10.)];

    /// By hand, with a doubt of one on each axis: 1.5 beside the square is clear and 0.5 is close, 0.5 inside is close and 1.5
    /// inside is a hit. A line through all of it is a hit though both its ends are far away.
    #[test]
    fn a_piece_is_clear_close_or_a_hit() {
        let at = |x: f64| touch((x, 4.), (x, 6.), &SQUARE);
        assert_eq!((at(-1.5), at(-0.5), at(0.5), at(11.5)), (Touch::Clear, Touch::Close, Touch::Close, Touch::Clear));
        assert!(matches!(at(1.5), Touch::Hit(_)));
        assert!(matches!(touch((-50., 5.), (50., 5.), &SQUARE), Touch::Hit(_)));
        // Past a corner: 1.5 across and 1.5 up is clear, and the line that goes between them at 0.5 is close.
        assert_eq!(touch((11.5, 11.5), (20., 20.), &SQUARE), Touch::Clear);
        assert_eq!(touch((9., 11.5), (12., 10.5), &SQUARE), Touch::Close);
        // A zone that is thinner than the doubt can be touched and never surely hit.
        assert_eq!(touch((5., -5.), (5., 5.), &[(0., 0.), (10., 0.), (10., 1.), (0., 1.)]), Touch::Close);
    }

    #[test]
    fn the_distance_is_taken_up_and_down() {
        assert_eq!(beside((2., 13.), (4., 12.), &SQUARE), 2.);
        assert_eq!(beside((-5., 12.), (-2., 12.), &SQUARE), f64::INFINITY);
        // The corner of a roof under a flat line.
        assert_eq!(beside((0., 5.), (10., 5.), &[(2., 0.), (8., 0.), (5., 3.)]), 2.);
    }

    #[test]
    fn a_mask_that_is_not_whole_or_not_clear_is_refused() {
        let good = "on each rise\ntime ns\nlevel mV\nzones 1\nzone 0 0, 5 0, 5 300\n";
        let m = Mask::parse(good).unwrap();
        assert!((m.zones[0][2].0 - 5e-9).abs() < 1e-20 && (m.zones[0][2].1 - 0.3).abs() < 1e-12 && m.unit == "V");
        for (old, new, said) in [
            ("zones 1", "zones 2", "says that it has 2 zones, and 1 are in it"),
            ("zones 1\n", "", "how many zones"),
            ("time ns", "time %", "part of a period"),
            ("time ns", "time parsec", "unit of the times"),
            ("level mV\n", "", "unit of its levels"),
            ("0 0, 5 0, 5 300", "0 0, 5 0", "three corners"),
            ("0 0, 5 0, 5 300", "0 0, 5 0, 10 0", "cross or it has no area"),
            ("0 0, 5 0, 5 300", "0 0, 5 5, 5 0, 0 5", "cross or it has no area"),
            ("0 0, 5 0, 5 300", "0 0, 5 0, 5 NaN", "each corner"),
            ("0 0, 5 0, 5 300", "0,0 5,0 5,300", "each corner"),
            ("on each rise", "on each rise\non each fall", "twice"),
            ("on each rise", "on each eye", "on each rise"),
        ] {
            let e = Mask::parse(&good.replace(old, new)).unwrap_err();
            assert!(e.contains(said), "{new}: {e}");
        }
    }
}
