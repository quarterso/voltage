//! A capture laid over a simulation: how far apart they are. The capture's time zero is where its scope triggered and the
//! simulation's is the step, so the capture is shifted first, by a time that a person types ("−1 ms").

use crate::measure::value_at;
use crate::scope::{read_table_text, time_differs, Capture, SECONDS_ASSUMED, unit};

/// The capture in a file, to lay over a simulation: split, and with its decimal commas read, as a folder of captures reads it.
pub fn read_capture(path: &std::path::Path) -> Result<Capture, String> {
    let bytes = quarter_report::read_file(path, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{}: {e}", path.display()))?;
    read_table_text(&String::from_utf8_lossy(&bytes)).map(|(c, _)| c).map_err(|e| e.message)
}

/// The largest distance between a capture and a simulated curve, over the time they share.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Largest {
    /// In the unit of the curves.
    pub diff: f64,
    /// Where it is, on the simulation's time.
    pub at: f64,
    /// How many points of the capture were inside the simulation.
    pub points: usize,
}

/// A time as a person types it: "−1 ms", "1.5m", "20 us". Seconds when it has no unit.
pub fn shift(text: &str) -> Option<f64> {
    let t = text.trim().replace('−', "-");
    let end = (1..=t.len()).rev().filter(|i| t.is_char_boundary(*i)).find(|i| t[..*i].trim().parse::<f64>().is_ok())?;
    let (v, u) = (t[..end].trim().parse::<f64>().ok()?, t[end..].trim());
    if u.is_empty() {
        return Some(v);
    }
    match unit(u) {
        Some((k, "s")) => Some(v * k),
        _ => None,
    }
}

/// The capture is moved by `by` seconds onto the simulation's time, and each of its points is held against the simulation
/// between its two nearest points (a straight line, as the simulation is read everywhere). `None` when they share no time.
pub fn largest(capture: (&[f64], &[f64]), plot: (&[f64], &[f64]), by: f64) -> Option<Largest> {
    let mut best: Option<Largest> = None;
    let mut points = 0;
    for (t, v) in capture.0.iter().zip(capture.1) {
        let at = t + by;
        let Some(s) = value_at(plot.0, plot.1, at) else { continue };
        if !v.is_finite() {
            continue;
        }
        points += 1;
        let d = (v - s).abs();
        if best.is_none_or(|b| d > b.diff) {
            best = Some(Largest { diff: d, at, points: 0 });
        }
    }
    best.map(|b| Largest { points, ..b })
}

/// "largest difference 12.0 mV at 1.80 ms, over 1750 points"
pub fn words(l: &Largest, unit: &str) -> String {
    format!("largest difference {} at {}, over {} points", quarter_report::text(l.diff, unit), quarter_report::text(l.at, "s"), l.points)
}

/// A mask around the simulated curve, as on a scope: `volts` above and below it, and `seconds` before and after, so a
/// capture that is a little early or late is still inside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tolerance {
    pub volts: f64,
    pub seconds: f64,
}

/// How a capture lies in the band of a simulation.
#[derive(Debug, Clone, PartialEq)]
pub struct Band {
    /// Points of the capture inside the simulation's time, and how many of them are outside the band.
    pub points: usize,
    pub outside: usize,
    /// The first point outside: its time on the simulation's clock, its value, and the band there.
    pub first_out: Option<(f64, f64, f64, f64)>,
    /// Times of the simulation that no point of the capture covers, from and to: not checked.
    pub uncovered: Vec<(f64, f64)>,
    /// Two neighbouring points between which the simulation goes further than `volts` past both of its values at them: the
    /// capture has no point that shows whether it went there too.
    pub unseen: Vec<(f64, f64)>,
}

impl Band {
    /// 0 inside everywhere, 3 a point outside, 5 inside where there was a capture, but some of the time had none, or it has
    /// too few points to show what the simulation does between them.
    pub fn exit(&self) -> i32 {
        if self.outside > 0 { 3 } else if self.few() || !self.uncovered.is_empty() || !self.unseen.is_empty() { 5 } else { 0 }
    }

    /// Two points at the ends have no hole between them, and show nothing of what lies between.
    fn few(&self) -> bool {
        self.points < quarter_report::gaps::FEW
    }
}

/// "a tolerance of 0.1 V and 50 us": volts first, then seconds, either may be left out ("0.1 V").
pub fn tolerance(text: &str) -> Option<Tolerance> {
    tolerance_in(text, "V")
}

/// The same around a curve in `of`: "0.1 A, 50 us" around a current. A tolerance in volts says nothing of amperes, so it is
/// none there.
pub fn tolerance_in(text: &str, of: &str) -> Option<Tolerance> {
    let mut t = Tolerance { volts: 0., seconds: 0. };
    let mut any = false;
    for part in text.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let end = (1..=part.len()).rev().filter(|i| part.is_char_boundary(*i)).find(|i| part[..*i].trim().parse::<f64>().is_ok())?;
        let v = part[..end].trim().parse::<f64>().ok()?;
        match unit(part[end..].trim()) {
            Some((k, "s")) => t.seconds = v * k,
            Some((k, u)) if u == of => t.volts = v * k,
            _ => return None,
        }
        any = true;
    }
    (any && t.volts >= 0. && t.seconds >= 0.).then_some(t)
}

/// Why the band says nothing of this capture: its channel is not in the unit of the curve, or its time has none. `None`: it does.
pub fn unlike(cap: &Capture, channel: (&str, Option<&str>), curve: (&str, &str)) -> Option<String> {
    unlike_in((channel.0, channel.1.unwrap_or("")), curve).or_else(|| untimed(cap))
}

/// Why a channel and a curve do not compare, each a name and a unit. The unit is empty when the file gives none.
pub fn unlike_in((name, is): (&str, &str), (trace, of): (&str, &str)) -> Option<String> {
    if is.trim().is_empty() {
        return Some(format!("{name} has no unit in the file, and {trace} is in {of}. Name it in the heading, such as {name} ({of})."));
    }
    (unit(is).map(|x| x.1) != Some(of)).then(|| format!("{name} is in {is} and {trace} is in {of}."))
}

/// Why the time of a capture cannot be laid on the time of a run.
pub fn untimed(cap: &Capture) -> Option<String> {
    let guessed = cap.time_unit.as_deref() != Some("s") || cap.notes.iter().any(|n| n == SECONDS_ASSUMED);
    guessed.then(|| "The capture does not say the unit of its time, so where it lies on the run is a guess. Name it in the heading, such as Time (s).".to_string()).or_else(|| time_differs(&cap.notes).map(String::from))
}

/// The lowest and highest of the simulation between two times, its ends read on the straight line between points.
fn span_of(x: &[f64], y: &[f64], from: f64, to: f64) -> Option<(f64, f64)> {
    let ends = [value_at(x, y, from.max(x[0])), value_at(x, y, to.min(*x.last()?))];
    let inner = x.iter().zip(y).filter(|(t, _)| **t > from && **t < to).map(|(_, v)| *v);
    let all: Vec<f64> = ends.into_iter().flatten().chain(inner).collect();
    if all.is_empty() {
        return None;
    }
    Some((all.iter().copied().fold(f64::INFINITY, f64::min), all.iter().copied().fold(f64::NEG_INFINITY, f64::max)))
}

/// Holds each point of the capture, moved by `by` seconds, against the band of the simulation. A gap in the capture
/// longer than three of its usual steps, and the simulation's time before its first point and after its last, are not covered.
pub fn band(capture: (&[f64], &[f64]), plot: (&[f64], &[f64]), by: f64, tol: Tolerance) -> Band {
    let (x, y) = plot;
    let mut b = Band { points: 0, outside: 0, first_out: None, uncovered: vec![], unseen: vec![] };
    let (Some(&s0), Some(&s1)) = (x.first(), x.last()) else { return b };
    let mut times: Vec<f64> = vec![];
    // Stretches in which the capture has times and no values: an overload, or cells that cannot be read.
    let mut lost: Vec<(f64, f64)> = vec![];
    let mut losing = false;
    for (t, v) in capture.0.iter().zip(capture.1) {
        let at = t + by;
        if at < s0 || at > s1 {
            continue;
        }
        if !v.is_finite() {
            match lost.last_mut() {
                Some(l) if losing => l.1 = at,
                _ => lost.push((at, at)),
            }
            losing = true;
            continue;
        }
        losing = false;
        let Some((lo, hi)) = span_of(x, y, at - tol.seconds, at + tol.seconds) else { continue };
        let (lo, hi) = (lo - tol.volts, hi + tol.volts);
        b.points += 1;
        times.push(at);
        if *v < lo || *v > hi {
            b.outside += 1;
            b.first_out.get_or_insert((at, *v, lo, hi));
        }
    }
    if times.is_empty() {
        b.uncovered.push((s0, s1));
        return b;
    }
    let step = quarter_report::gaps::usual_step(&times).unwrap_or(0.);
    let first = times[0];
    let last = *times.last().expect("one");
    if first - s0 > step.max(1e-12) {
        b.uncovered.push((s0, first));
    }
    b.uncovered.extend(quarter_report::gaps::holes(&times).iter().map(|h| (h.from, h.to)));
    if s1 - last > step.max(1e-12) {
        b.uncovered.push((last, s1));
    }
    for l in lost {
        if !b.uncovered.iter().any(|u| u.0 <= l.0 && l.1 <= u.1) {
            b.uncovered.push(l);
        }
    }
    // The simulation is a straight line between its own points, so it turns only at them. An edge between two samples goes
    // from one of its values to the other and is no such place.
    for (t, v) in x.iter().zip(y) {
        let i = times.partition_point(|a| a <= t);
        if i == 0 || i == times.len() {
            continue;
        }
        let two = (times[i - 1], times[i]);
        let (Some(a), Some(z)) = (value_at(x, y, two.0), value_at(x, y, two.1)) else { continue };
        let past = *v < a.min(z) - tol.volts || *v > a.max(z) + tol.volts;
        if past && b.unseen.last() != Some(&two) && !b.uncovered.contains(&two) {
            b.unseen.push(two);
        }
    }
    b
}

/// The two edges of the band around a simulated curve, at its own points, to draw: the lowest and the highest within
/// `seconds` of each point, `volts` further out.
pub fn band_edges(x: &[f64], y: &[f64], tol: Tolerance) -> (Vec<f64>, Vec<f64>) {
    x.iter().filter_map(|t| span_of(x, y, t - tol.seconds, t + tol.seconds)).map(|(lo, hi)| (lo - tol.volts, hi + tol.volts)).unzip()
}

/// Whether the answer of the band turns on digits that the run `a` itself doubts: with the simulated curve moved by that
/// doubt it would be the other one. Then the band says nothing, and here is why. `None`: the answer stands.
pub fn undecided(a: &crate::work::Answer, capture: (&[f64], &[f64]), plot: (&[f64], &[f64]), by: f64, tol: Tolerance) -> Option<String> {
    let slack = a.slack(plot.1.iter().fold(0., |m, v| v.abs().max(m)));
    let out = |volts: f64| band(capture, plot, by, Tolerance { volts, ..tol }).outside > 0;
    (slack > 0. && out(tol.volts - slack) != out(tol.volts + slack)).then(|| format!("not checked: {}", a.slack_why()))
}

/// The band's answer in words: "inside the band of 0.1 V and 50 us at all 1750 points", or the first point outside.
pub fn band_words(b: &Band, tol: Tolerance, unit: &str) -> String {
    let t = |v: f64| quarter_report::text(v, "s");
    let mask = format!("{} and {}", quarter_report::text(tol.volts, unit), t(tol.seconds));
    let mut out = match b.first_out {
        Some((at, v, lo, hi)) => format!("outside the band of {mask} at {} of {} points; the first at {}: {} where the band is {} to {}", b.outside, b.points, t(at), quarter_report::text(v, unit), quarter_report::text(lo, unit), quarter_report::text(hi, unit)),
        None if b.points == 0 => "no point of the capture lies in the time of the simulation: not checked. Move it with --shift".to_string(),
        None => format!("inside the band of {mask} at all {} points", b.points),
    };
    for (a, z) in &b.uncovered {
        out += &format!("\nnot checked from {} to {}: the capture has no points there", t(*a), t(*z));
    }
    if let Some((a, z)) = b.unseen.first() {
        out += &format!("\nnot checked between two samples at {} of the capture, the first from {} to {}: the simulation goes further there than the samples can show", if b.unseen.len() == 1 { "1 place".to_string() } else { format!("{} places", b.unseen.len()) }, t(*a), t(*z));
    }
    if b.outside == 0 && b.points > 0 && b.few() {
        out += &format!("\nnot checked between its points: {} are too few to show what the capture did there", b.points);
    }
    out
}

#[cfg(test)]
mod band_tests {
    use super::*;

    /// An RC charge of 5 V and 1 ms, as simulated (coarse) and as captured (fine, from -1 ms).
    fn rc(t: f64) -> f64 {
        if t < 0. { 0. } else { 5. * (1. - (-t / 1e-3).exp()) }
    }

    #[test]
    fn a_capture_inside_its_band_passes_and_a_shift_makes_it_fail_at_a_named_point() {
        let sx: Vec<f64> = (0..=200).map(|i| f64::from(i) * 25e-6).collect();
        let sy: Vec<f64> = sx.iter().map(|t| rc(*t)).collect();
        let cx: Vec<f64> = (0..=6000).map(|i| -1e-3 + f64::from(i) * 1e-6).collect();
        let cy: Vec<f64> = cx.iter().map(|t| rc(*t) + 0.01 * (t * 1e5).sin()).collect();
        let tol = tolerance("0.1 V, 50 us").unwrap();
        assert!((tol.volts - 0.1).abs() < 1e-12 && (tol.seconds - 50e-6).abs() < 1e-15, "{tol:?}");
        let b = band((&cx, &cy), (&sx, &sy), 0., tol);
        assert_eq!((b.outside, b.exit()), (0, 0), "{b:?}");
        assert!(b.uncovered.is_empty(), "the capture covers the whole simulation: {:?}", b.uncovered);
        assert!(band_words(&b, tol, "V").starts_with("inside the band"));
        // Moved by 1 ms the edge is far outside: the first point outside is named.
        let late = band((&cx, &cy), (&sx, &sy), 1e-3, tol);
        assert_eq!(late.exit(), 3);
        let (at, ..) = late.first_out.unwrap();
        assert!(at < 1e-3, "the first point outside is early on the edge: {at}");
        assert!(band_words(&late, tol, "V").starts_with("outside the band"));
    }

    #[test]
    fn the_edges_of_the_band_lie_around_the_curve() {
        let sx: Vec<f64> = (0..=200).map(|i| f64::from(i) * 25e-6).collect();
        let sy: Vec<f64> = sx.iter().map(|t| rc(*t)).collect();
        let (lo, hi) = band_edges(&sx, &sy, Tolerance { volts: 0.1, seconds: 50e-6 });
        assert_eq!((lo.len(), hi.len()), (sx.len(), sx.len()));
        assert!(lo.iter().zip(&hi).zip(&sy).all(|((l, h), y)| *l <= y - 0.1 + 1e-12 && *h >= y + 0.1 - 1e-12));
    }

    #[test]
    fn a_pulse_of_the_simulation_between_two_samples_is_not_checked_and_an_edge_is() {
        let tol = Tolerance { volts: 0.1, seconds: 0. };
        // 0 V, and from 5.2 to 5.8 ms the simulation goes up to 1 V and back, or goes up and stays there. A sample every 1 ms.
        let x = [0., 5.2e-3, 5.4e-3, 5.8e-3, 18.5e-3];
        let cx: Vec<f64> = (0..20).map(|i| f64::from(i) * 1e-3).collect();
        let pulse = band((&cx, &[0.; 20]), (&x, &[0., 0., 1., 0., 0.]), 0., tol);
        assert_eq!((pulse.outside, pulse.exit(), pulse.unseen.len()), (0, 5, 1), "{pulse:?}");
        assert!(band_words(&pulse, tol, "V").contains("between two samples at 1 place"), "{}", band_words(&pulse, tol, "V"));
        let up: Vec<f64> = (0..20).map(|i| if i < 6 { 0. } else { 1. }).collect();
        let edge = band((&cx, &up), (&x, &[0., 0., 1., 1., 1.]), 0., tol);
        assert_eq!((edge.outside, edge.exit()), (0, 0), "{edge:?}");
    }

    #[test]
    fn time_without_capture_is_not_checked() {
        let sx: Vec<f64> = (0..=200).map(|i| f64::from(i) * 25e-6).collect();
        let sy: Vec<f64> = sx.iter().map(|t| rc(*t)).collect();
        // Only the first 2 ms of 5.
        let cx: Vec<f64> = (0..=2000).map(|i| f64::from(i) * 1e-6).collect();
        let cy: Vec<f64> = cx.iter().map(|t| rc(*t)).collect();
        let b = band((&cx, &cy), (&sx, &sy), 0., Tolerance { volts: 0.05, seconds: 0. });
        assert_eq!((b.outside, b.exit()), (0, 5));
        assert_eq!(b.uncovered.len(), 1);
        assert!((b.uncovered[0].0 - 2e-3).abs() < 1e-9 && (b.uncovered[0].1 - 5e-3).abs() < 1e-9);
        assert!(band_words(&b, Tolerance { volts: 0.05, seconds: 0. }, "V").contains("not checked from"));
        // Four samples in a row are missing, a step of five usual ones: nobody saw whether the curve stayed inside there.
        let (hx, hy): (Vec<f64>, Vec<f64>) = (0..=5100).filter(|i| !(2001..2005).contains(i)).map(|i| f64::from(i) * 1e-6).map(|t| (t, rc(t))).unzip();
        let b = band((&hx, &hy), (&sx, &sy), 0., Tolerance { volts: 0.05, seconds: 0. });
        assert_eq!((b.outside, b.exit(), b.uncovered.len()), (0, 5, 1), "{b:?}");
        // Two points lie on the curve, and nobody saw the way between them.
        let ends = band((&[0., 5e-3], &[0., rc(5e-3)]), (&sx, &sy), 0., Tolerance { volts: 0.05, seconds: 0. });
        assert_eq!((ends.outside, ends.points, ends.exit()), (0, 2, 5), "{ends:?}");
        assert!(band_words(&ends, Tolerance { volts: 0.05, seconds: 0. }, "V").contains("2 are too few"));
        // One sample over the range of the scope, which it writes as no number: that was not inside.
        let wx: Vec<f64> = (0..=5000).map(|i| f64::from(i) * 1e-6).collect();
        let mut wy: Vec<f64> = wx.iter().map(|t| rc(*t)).collect();
        assert_eq!(band((&wx, &wy), (&sx, &sy), 0., Tolerance { volts: 0.05, seconds: 0. }).exit(), 0);
        wy[2500] = f64::NAN;
        let over = band((&wx, &wy), (&sx, &sy), 0., Tolerance { volts: 0.05, seconds: 0. });
        assert_eq!((over.outside, over.exit(), over.uncovered.len()), (0, 5, 1), "{over:?}");
        assert!(tolerance("0.1 A").is_none() && tolerance("").is_none());
        // Around a current it is the other way round.
        assert!(tolerance_in("0.1 V", "A").is_none());
        let ma = tolerance_in("20 mA, 1 ms", "A").unwrap();
        assert!((ma.volts - 0.02).abs() < 1e-12 && (ma.seconds - 1e-3).abs() < 1e-15, "{ma:?}");
        let mv = tolerance("20 mV").unwrap();
        assert!((mv.volts - 0.02).abs() < 1e-12 && mv.seconds == 0., "{mv:?}");
    }
}
