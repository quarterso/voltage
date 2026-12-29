//! `voltage eye CAPTURE.csv --channel CH1 --rate MBITS` (row 88): the eye of a data signal from a capture, its jitter against a steady
//! clock, and with `--strobe` the setup and hold of the data at each edge of its strobe, as for DDR memory.
//!
//! A crossing lies between two samples, so a time is known to one sample. That is the doubt of every time here, and what is nearer to
//! its limit than the doubt is Not checked. The limits are the ones of the person's interface; none is built in. That goes for the
//! mask too, the zones that the signal may not touch: `--mask` reads them from a table that the person makes.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;

use quarter_report::limits::hold;
use quarter_report::{Answer, Report, Verdict};

use crate::bench::mask_test::{simple, touch, Point, Touch};
use crate::bench::CLIPPED;
use crate::scope::Capture;

pub const USAGE: &str = "usage: voltage eye CAPTURE.csv --channel NAME --rate MBITS [--level V] [--height V] [--width PS] [--jitter PS] [--strobe NAME [--edges both|rising|falling] [--strobe-level V] [--setup PS] [--hold PS]] [--mask ZONES.csv --accuracy V] [--svg EYE.svg] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         the eye of a data signal in a capture. --rate is in Mbit/s. --level is where a 0 becomes a 1, by default the middle between them. --height is the least opening in the middle tenth of a bit, --width the least opening in time, --jitter the most from the earliest to the latest edge against a steady clock. --strobe is the clock that the data is read with: --setup and --hold are the least times that the data stands still before and after its edges. --mask compares the signal with zones that it may not touch, from your interface standard or the data sheet of the receiver: ZONES.csv has the columns Zone,Time ps,Level V, a row for each corner of a zone, in their order around it. Time 0 is the middle of every bit in the capture, or with --strobe every edge of it that --edges names, also before the first and after the last edge of the data, and no corner is more than one bit away from it. Cut off the part of a capture that is not data, such as a bus that is not driven. No mask is built in. --accuracy is how far the scope and the probe may be off, in V; where the signal comes closer to a zone than that, or than the doubt of its time, the mask is Not checked, and also where the waveform reaches the ADC full scale and a zone goes beyond it. --svg draws the eye over two bits; exit codes: 0 every limit is kept, 2 could not run, 3 one is not, 5 something could not be checked";

/// Fewer edges or samples in a bit than these say little.
const EDGES: usize = 20;
const SAMPLES: f64 = 5.;

/// The middle between the mean of what is high and of what is low, and how far apart these are.
fn levels(v: &[f64]) -> Option<(f64, f64)> {
    let (low, high) = v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, x| (b.0.min(*x), b.1.max(*x)));
    let mid = (low + high) / 2.;
    let mean = |up: bool| {
        let all: Vec<f64> = v.iter().copied().filter(|x| (*x > mid) == up).collect();
        (!all.is_empty()).then(|| all.iter().sum::<f64>() / all.len() as f64)
    };
    let (a, b) = (mean(false)?, mean(true)?);
    (b > a).then_some(((a + b) / 2., b - a))
}

/// When a signal goes through a level for good, and whether it goes up. Noise at the level is one edge until the signal is a tenth
/// of its swing away from it.
fn crossings(t: &[f64], v: &[f64], level: f64, swing: f64) -> Vec<(f64, bool)> {
    let away = swing / 10.;
    let side = |x: f64| if x > level + away { Some(true) } else if x < level - away { Some(false) } else { None };
    let (mut out, mut is, mut last) = (vec![], None, None);
    for i in 0..v.len() {
        if i > 0 && (v[i - 1] > level) != (v[i] > level) {
            last = Some(t[i - 1] + (t[i] - t[i - 1]) * (level - v[i - 1]) / (v[i] - v[i - 1]));
        }
        let now = side(v[i]);
        if let (Some(a), Some(b), Some(at)) = (is, now, last) {
            if a != b {
                out.push((at, b));
            }
        }
        if now.is_some() {
            is = now;
        }
    }
    out
}

/// A steady clock through the edges: the time of the first and the length of a bit, by least squares.
fn clock(edges: &[(f64, bool)], bit: f64) -> Option<(f64, f64, Vec<f64>)> {
    let mut k = vec![0f64];
    for w in edges.windows(2) {
        k.push(k[k.len() - 1] + ((w[1].0 - w[0].0) / bit).round());
    }
    let n = k.len() as f64;
    let zero = edges.first()?.0;
    let (mk, mt) = (k.iter().sum::<f64>() / n, edges.iter().map(|e| e.0 - zero).sum::<f64>() / n);
    let (mut top, mut low) = (0., 0.);
    for (a, e) in k.iter().zip(edges) {
        top += (a - mk) * (e.0 - zero - mt);
        low += (a - mk) * (a - mk);
    }
    (low > 0.).then(|| (zero + mt - top / low * mk, top / low, k))
}

/// The value at a time between two samples.
fn at(t: &[f64], v: &[f64], x: f64) -> Option<f64> {
    let i = t.partition_point(|s| *s <= x);
    if i == 0 || i == t.len() {
        return None;
    }
    Some(v[i - 1] + (v[i] - v[i - 1]) * (x - t[i - 1]) / (t[i] - t[i - 1]))
}

/// A zone of a mask: its name, and its corners in ps from the middle and in V.
type Zone = (String, Vec<Point>);

/// The zones that a person wrote down, and the bytes of their table.
fn zones(file: &str) -> Result<(Vec<Zone>, Vec<u8>), String> {
    let known = ["zone", "time ps", "level v"];
    let table = crate::table::read(file, &known, &known)?;
    let mut out: Vec<Zone> = vec![];
    for r in &table.rows {
        let name = table.get(r, "zone");
        if name.is_empty() {
            return Err(format!("{file}: a row has no Zone"));
        }
        let number = |column: &str, key: &str| crate::rows_b::needed(file, name, column, table.get(r, key));
        let corner = (number("Time ps", "time ps")?, number("Level V", "level v")?);
        match out.iter_mut().find(|z| z.0.eq_ignore_ascii_case(name)) {
            Some(z) => z.1.push(corner),
            None => out.push((name.into(), vec![corner])),
        }
    }
    if table.rows.len() > 1000 {
        return Err(format!("{file}: a mask has at most 1000 corners"));
    }
    if let Some(z) = out.iter().find(|z| z.1.len() < 3 || !simple(&z.1)) {
        return Err(format!("{file}: zone {} has under three corners, or its sides cross. Write its corners in their order around it", z.0));
    }
    Ok((out, table.bytes))
}

/// What the zones do to a signal, laid around each of these times.
#[derive(Default)]
struct Laid {
    /// How many times have all of the mask in the capture.
    whole: usize,
    hits: usize,
    /// The first zone that is hit, with the time.
    hit: Option<(String, f64)>,
    /// The first one that is closer than the doubt, and the doubt of the time there in ps.
    close: Option<((String, f64), f64)>,
}

/// Each of `middles` has its doubt in ps, and `accuracy` is the doubt of a level in V.
fn lay(t: &[f64], v: &[f64], middles: &[Point], zones: &[Zone], accuracy: f64) -> Laid {
    let (first, last) = zones.iter().flat_map(|z| &z.1).fold((f64::INFINITY, f64::NEG_INFINITY), |b, p| (b.0.min(p.0), b.1.max(p.0)));
    let mut out = Laid::default();
    for (m, late) in middles {
        // Drawn in units of the doubt, as the mask test of the bench does it.
        let drawn: Vec<(&str, Vec<Point>)> = zones.iter().map(|z| (z.0.as_str(), z.1.iter().map(|p| (p.0 / late, p.1 / accuracy)).collect())).collect();
        let (from, to) = (m + (first - late) * 1e-12, m + (last + late) * 1e-12);
        out.whole += usize::from(from >= t[0] && to <= t[t.len() - 1]);
        // One sample more on each side, for the line between two samples counts too.
        let (a, b) = (t.partition_point(|s| *s < from).saturating_sub(1), (t.partition_point(|s| *s <= to) + 1).min(t.len()));
        let at = |k: usize| ((t[k] - m) * 1e12 / late, v[k] / accuracy);
        let mut struck = false;
        for (name, zone) in &drawn {
            for k in a..b.saturating_sub(1) {
                match touch(at(k), at(k + 1), zone) {
                    Touch::Hit(_) => {
                        struck = true;
                        if out.hit.is_none() {
                            out.hit = Some((name.to_string(), t[k]));
                        }
                        break;
                    }
                    Touch::Close => {
                        if out.close.is_none() {
                            out.close = Some(((name.to_string(), t[k]), *late));
                        }
                    }
                    Touch::Clear => {}
                }
            }
        }
        out.hits += usize::from(struck);
    }
    out
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn channel<'a>(c: &'a Capture, name: &str) -> Result<&'a [f64], String> {
    let found: Vec<_> = c.channels.iter().filter(|x| x.name.eq_ignore_ascii_case(name)).collect();
    let [one] = found.as_slice() else { return Err(format!("the capture has {} channels {name}; it has {}", found.len(), c.channels.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", "))) };
    if one.unit.as_deref().is_some_and(|u| u != "V") {
        return Err(format!("{name} is in {} and not in V", one.unit.as_deref().unwrap_or("")));
    }
    if one.samples.iter().any(|v| !v.is_finite()) {
        return Err(format!("{name} has samples that are no number or out of range{}", crate::scope::torn(&c.notes).map_or(String::new(), |why| format!(". {why}"))));
    }
    Ok(&one.samples)
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let known = ["--channel", "--rate", "--level", "--height", "--width", "--jitter", "--strobe", "--edges", "--strobe-level", "--setup", "--hold", "--mask", "--accuracy", "--svg"];
    let (files, own, opts) = crate::cmd::split(args, USAGE, &known)?;
    let [file] = files.as_slice() else { return Err(USAGE.into()) };
    let number = |k: &str| own.get(k).map(|v| v.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{k} is a number"))).transpose();
    let above = |k: &str| number(k).and_then(|v| if v.is_some_and(|v| v <= 0.) { Err(format!("{k} has to be above 0")) } else { Ok(v) });
    let name = own.get("--channel").ok_or(USAGE)?;
    let bit = 1e-6 / above("--rate")?.ok_or(USAGE)?;
    let (height, width, jitter, setup, held) = (above("--height")?, above("--width")?, above("--jitter")?, above("--setup")?, above("--hold")?);
    let strobe = own.get("--strobe");
    if strobe.is_none() && ["--edges", "--strobe-level", "--setup", "--hold"].iter().any(|k| own.contains_key(*k)) {
        return Err("--edges, --strobe-level, --setup and --hold need --strobe".into());
    }
    // A signal keeps a whole bit of hold against its own edges, whatever the strobe does.
    if strobe.is_some_and(|s| s.eq_ignore_ascii_case(name)) {
        return Err(format!("--channel and --strobe are both {name}: the data and its strobe are two signals"));
    }
    let accuracy = above("--accuracy")?;
    let mask = own.get("--mask").map(|f| zones(f).map(|(z, bytes)| (f, z, bytes))).transpose()?;
    if mask.is_some() != accuracy.is_some() {
        return Err("--mask and --accuracy go together: how far the scope and the probe may be off, in V".into());
    }
    if let Some((f, all, _)) = &mask {
        if all.iter().flat_map(|z| &z.1).any(|p| p.0.abs() * 1e-12 > bit) {
            return Err(format!("{f} has a corner more than one bit away from the middle"));
        }
    }
    if mask.is_none() && [height, width, jitter, setup, held].iter().all(Option::is_none) {
        return Err("no limit is given: --height, --width, --jitter, --setup, --hold or --mask".into());
    }
    let bytes = quarter_report::read_file(file, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{file} was not opened: {e}"))?;
    let (c, top) = crate::scope::read_table_text(&String::from_utf8_lossy(&bytes)).map_err(|e| format!("{file}: {}", e.message))?;
    if c.time_unit.as_deref() != Some("s") || c.notes.iter().any(|n| n.as_str() == crate::scope::SECONDS_ASSUMED) {
        return Err(format!("{file} does not say the unit of its time, and an eye needs it"));
    }
    let t = &c.time;
    if t.len() < 2 || t.windows(2).any(|w| !(w[1] > w[0])) {
        return Err(format!("the time in {file} does not go on from sample to sample"));
    }
    let v = channel(&c, name)?;
    // Whether the lowest and the highest value are the ends of the converter: what lies beyond them is not in the file.
    let ends = crate::bench::grain(v, crate::scope::division(&top, name), false).2;
    let (bottom, peak) = v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, x| (b.0.min(*x), b.1.max(*x)));
    let sample = t.windows(2).map(|w| w[1] - w[0]).fold(0., f64::max);
    let (mid, swing) = levels(v).ok_or_else(|| format!("{name} does not change"))?;
    let level = number("--level")?.unwrap_or(mid);
    let edges = crossings(t, v, level, swing);
    // What makes every number of this capture worth little.
    let mut doubt: Option<String> = None;
    if !c.whole {
        doubt = Some("The capture was cut off.".into());
    } else if !quarter_report::ends_its_line(&bytes) {
        doubt = Some("The last row has no line break, as in a file that was cut off. If the file is whole, add an empty line at its end.".into());
    } else if let Some(why) = crate::scope::time_differs(&c.notes) {
        // The length of a bit is a time, and so is the middle of it where the height is taken.
        doubt = Some(why.to_string());
    } else if edges.len() < EDGES {
        doubt = Some(format!("{name} has {} edges, and at least {EDGES} are needed.", edges.len()));
    } else if let Some(h) = quarter_report::gaps::first(t) {
        // The bits in the hole are in no eye.
        doubt = Some(format!("{}.", h.words("s")));
    } else if bit / sample < SAMPLES {
        doubt = Some(format!("A bit has {:.1} samples, and at least {SAMPLES} are needed.", bit / sample));
    }
    let ps = 1e12;
    let (mut verdicts, mut notes) = (vec![], String::new());
    let mut limit = |what: &str, is: Option<f64>, unit: &str, unsure: f64, least: Option<f64>, most: Option<f64>, why: Option<String>| {
        if least.is_none() && most.is_none() {
            return;
        }
        let answer = match (is, why.or_else(|| doubt.clone())) {
            (_, Some(why)) => Answer::NotChecked(why),
            (None, None) => Answer::NotChecked("It cannot be determined from this capture.".into()),
            (Some(is), None) => hold(is, unsure, least, most, "It is nearer to the limit than one sample of the capture."),
        };
        let found = is.map_or(String::new(), |v| if unit == "V" { format!("{v:.4} V") } else { format!("{v:.1} ps") });
        verdicts.push(Verdict { place: vec![name.clone()], what: what.into(), value: is, found, least, most, unit: unit.into(), answer });
    };
    // 700 without a unit is 700 mV or 700 V. The times of the edges do not need it, the height does.
    let bare = c.channels.iter().any(|x| x.name.eq_ignore_ascii_case(name) && x.unit.is_none());
    let no_unit = bare.then(|| format!("{name} has no unit in the file, so its height in V is not known. Name it in the header, such as {name} (V)."));
    let fitted = clock(&edges, bit).filter(|_| edges.len() >= 3);
    let mut eye = None;
    // The times around which the mask is laid, each with how far it may be off in ps, and what makes them worth little.
    let mut middles: Vec<Point> = vec![];
    let mut loose = Some("The bits cannot be determined from this capture.".to_string());
    if let Some((zero, long, k)) = &fitted {
        // A clock that is another one than was said would hide edges that miss.
        let off = ((long / bit - 1.) * 100.).abs();
        let wrong = (off > 1.).then(|| format!("The bits are {:.1} ps long, which is {off:.1} % off the rate that was given.", long * ps));
        let off_by: Vec<f64> = edges.iter().zip(k).map(|(e, k)| e.0 - (zero + k * long)).collect();
        let (first, last) = off_by.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, x| (b.0.min(*x), b.1.max(*x)));
        let spread = last - first;
        let rms = (off_by.iter().map(|x| x * x).sum::<f64>() / off_by.len() as f64).sqrt();
        // An edge that is a third of a bit off could be counted to the bit beside it.
        let far = (first.abs().max(last.abs()) > long / 3.).then(|| "Edges are more than a third of a bit away from a steady clock, so which bit they belong to is not known.".to_string());
        let why = wrong.or(far);
        let (mut least_high, mut most_low) = (f64::INFINITY, f64::NEG_INFINITY);
        let bits = k.last().copied().unwrap_or(0.) as usize;
        // Every bit whose middle is in the capture. A bump in a run of equal bits makes no edge, also before the first one and after
        // the last.
        let all = ((t[0] - zero) / long - 0.5).ceil() as i64..=((t[t.len() - 1] - zero) / long - 0.5).floor() as i64;
        for b in all.clone() {
            let middle = zero + (b as f64 + 0.5) * long;
            let (from, to) = (middle - long / 20., middle + long / 20.);
            let Some(m) = at(t, v, middle) else { continue };
            let (i, j) = (t.partition_point(|s| *s < from), t.partition_point(|s| *s <= to));
            let near = v[i..j].iter().copied().chain(at(t, v, from)).chain(at(t, v, to)).chain([m]);
            let (low, high) = near.fold((f64::INFINITY, f64::NEG_INFINITY), |b, x| (b.0.min(x), b.1.max(x)));
            if m > level { least_high = least_high.min(low) } else { most_low = most_low.max(high) }
        }
        let open = (least_high.is_finite() && most_low.is_finite()).then_some(least_high - most_low);
        // Where every 1 or every 0 is at an end of the converter, the eye is open at least this far.
        let cut = ends.1 && least_high >= peak || ends.0 && most_low <= bottom;
        let more = open.zip(height).filter(|(is, least)| cut && is < least).map(|_| CLIPPED.to_string());
        limit("Eye height", open.filter(|_| !bare), "V", 0., height, None, why.clone().or(no_unit.clone()).or(more));
        limit("Eye width", Some((long - spread) * ps), "ps", sample * ps, width, None, why.clone());
        limit("Jitter, peak to peak", Some(spread * ps), "ps", sample * ps, None, jitter, why.clone());
        // Outside the edges the clock is only carried on, and with each bit its place is less sure: by twice the standard error of
        // the length of a bit.
        let mean = k.iter().sum::<f64>() / k.len() as f64;
        let drift = 2. * rms / k.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>().sqrt();
        middles = all.map(|b| b as f64 + 0.5).map(|b| (zero + b * long, (sample + (-b).max(b - bits as f64).max(0.) * drift) * ps)).collect();
        loose = why;
        let _ = writeln!(notes, "{} edges over {bits} bits of {:.2} ps. Jitter: {:.1} ps peak to peak, {:.1} ps RMS. Level {level:.4} V, one sample {:.1} ps.", edges.len(), long * ps, spread * ps, rms * ps, sample * ps);
        eye = Some((*zero, *long));
    } else {
        limit("Eye height", None, "V", 0., height, None, None);
        limit("Eye width", None, "ps", 0., width, None, None);
        limit("Jitter, peak to peak", None, "ps", 0., None, jitter, None);
    }
    if let Some(s) = strobe {
        let w = channel(&c, s)?;
        let (mid, swing) = levels(w).ok_or_else(|| format!("{s} does not change"))?;
        let which = match own.get("--edges").map_or("both", String::as_str) {
            "both" => None,
            "rising" => Some(true),
            "falling" => Some(false),
            _ => return Err("--edges is both, rising or falling".into()),
        };
        let marks: Vec<f64> = crossings(t, w, number("--strobe-level")?.unwrap_or(mid), swing).into_iter().filter(|e| which.map_or(true, |up| up == e.1)).map(|e| e.0).collect();
        let (mut before, mut after) = (f64::INFINITY, f64::INFINITY);
        let mut both = 0usize;
        for m in &marks {
            let i = edges.partition_point(|e| e.0 <= *m);
            // Before the first edge of the data and after the last one there is no time to measure.
            if i == 0 || i == edges.len() {
                continue;
            }
            both += 1;
            before = before.min(m - edges[i - 1].0);
            after = after.min(edges[i].0 - m);
        }
        let few = (both < EDGES).then(|| format!("{s} has {both} edges between edges of the data, and at least {EDGES} are needed."));
        let is = |x: f64| x.is_finite().then_some(x * ps);
        // Both the data and the strobe are known to one sample.
        limit("Setup before the strobe", is(before), "ps", 2. * sample * ps, setup, None, few.clone());
        limit("Hold after the strobe", is(after), "ps", 2. * sample * ps, held, None, few.clone());
        // The mask of a memory is laid around every edge of the strobe that reads it, wherever the bits are.
        middles = marks.iter().map(|m| (*m, 2. * sample * ps)).collect();
        loose = few;
        let _ = writeln!(notes, "{both} edges of {s} are between the first and the last edge of {name}.");
    }
    let mut sources = vec![crate::cmd::source(file, &bytes)];
    if let (Some((name_of, all, table)), Some(accuracy)) = (&mask, accuracy) {
        let laid = lay(t, v, &middles, all, accuracy);
        let around = strobe.map_or("bits".to_string(), |s| format!("edges of {s}"));
        let first = |p: &(String, f64)| format!("zone {} at {:.1} ps", p.0, p.1 * ps);
        let why = doubt.clone().or(no_unit).or(loose);
        let beyond = all.iter().find(|z| z.1.iter().any(|p| ends.0 && p.1 < bottom || ends.1 && p.1 > peak));
        let answer = match (why, &laid.hit, &laid.close) {
            (Some(why), ..) => Answer::NotChecked(why),
            (None, Some(_), _) => Answer::Crossed,
            (None, None, Some((p, late))) => Answer::NotChecked(format!("Too close to call: the signal comes closer than {accuracy} V and {late:.1} ps to {}.", first(p))),
            // The curve can fail as it is, and not pass a zone that it may have reached.
            (None, None, None) if beyond.is_some() => Answer::NotChecked(format!("{CLIPPED} Zone {} reaches there.", beyond.map_or("", |z| z.0.as_str()))),
            _ if laid.whole < EDGES => Answer::NotChecked(format!("The mask was laid around {} {around}, and at least {EDGES} are needed.", laid.whole)),
            _ => Answer::Held,
        };
        let found = format!("touched in {} of {} {around}{}", laid.hits, middles.len(), laid.hit.as_ref().map_or(String::new(), |p| format!(", first {}", first(p))));
        verdicts.push(Verdict { place: vec![name.clone()], what: format!("Mask {name_of}"), value: None, found, least: None, most: None, unit: String::new(), answer });
        let zones_of = if all.len() == 1 { "zone" } else { "zones" };
        let _ = writeln!(notes, "The mask has {} {zones_of} with {} corners.", all.len(), all.iter().map(|z| z.1.len()).sum::<usize>());
        let outside = edges.first().zip(edges.last()).map_or(0, |(a, z)| middles.iter().filter(|m| m.0 < a.0 || m.0 > z.0).count());
        let _ = writeln!(notes, "It is laid around {} {around}, {outside} of them before the first or after the last edge of {name}.", middles.len());
        sources.push(crate::cmd::source(name_of, table));
    }
    if let Some(path) = own.get("--svg") {
        let (zero, long) = eye.ok_or("the capture has too few edges to draw an eye")?;
        let mut open = std::fs::OpenOptions::new();
        if opts.force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
        open.open(path).and_then(|mut o| o.write_all(picture(t, v, zero, long, level).as_bytes())).map_err(|e| format!("{path} was not written: {e}. A file that is there is replaced with --force only"))?;
        let _ = writeln!(notes, "The eye is drawn in {path}.");
    }
    // What is said of a mask stands on the page only when one was given.
    let (touched, whose) = if mask.is_some() {
        (" A mask is touched where the signal, or the line between two samples, is in a zone by more than its doubt. Clipping is detected when the waveform covers all 256 codes of an 8-bit ADC, or when the file gives the volts per division. Otherwise, look at the waveform.", " The mask is the one in your table. Whether it is the mask of a standard is not checked.")
    } else {
        ("", "")
    };
    let r = Report {
        title: "Eye diagram".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{file}, {name}, at {} Mbit/s.", own["--rate"]),
        places: vec!["Channel".into()],
        limits: verdicts.len(),
        verdicts,
        how: vec![format!("Jitter is the time of each edge against a steady clock fitted to all edges. The height is the lowest 1 less the highest 0 in the middle tenth of a bit.{touched}")],
        sources,
        last_word: format!("It is the eye of the bits in this capture. More bits show a smaller one, and the error rate that a standard asks for needs far more than a scope keeps. A bit that never gets past the level is taken for the other one. Setup and hold are from and to the level: the AC and DC levels of a memory standard and its derating are not in them.{whose} The scope and the probe have to be fast enough for the edges."),
        ..Report::default()
    };
    let rows: Vec<_> = r.verdicts.iter().map(|v| serde_json::json!({"what": v.what, "value": v.value, "unit": v.unit, "verdict": v.answer.word(), "why": v.answer.why()})).collect();
    let json = serde_json::json!({"headline": r.headline(), "exit_code": r.exit_code(), "rows": rows, "notes": notes.lines().collect::<Vec<_>>()});
    opts.end(&r, &format!("{}\n{}\n{}{notes}", r.headline(), r.summary, crate::cmd::lines(&r)), &json)
}

/// Every two bits of the signal over each other, with the level as a line.
fn picture(t: &[f64], v: &[f64], zero: f64, long: f64, level: f64) -> String {
    const WIDE: f64 = 800.;
    const TALL: f64 = 400.;
    let (low, high) = v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, x| (b.0.min(*x), b.1.max(*x)));
    let y = |x: f64| TALL * (0.95 - 0.9 * (x - low) / (high - low));
    let mut out = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {WIDE} {TALL}\">\n<rect width=\"{WIDE}\" height=\"{TALL}\" fill=\"#fff\"/>\n");
    // From half a bit before an edge to half a bit after the next, so that a whole eye is in the middle.
    let mut traces: BTreeMap<i64, String> = BTreeMap::new();
    for (x, v) in t.iter().zip(v) {
        let u = (x - zero) / long + 0.5;
        let k = u.floor() as i64;
        for (k, u) in [(k, u - k as f64), (k - 1, u - k as f64 + 1.)] {
            let _ = write!(traces.entry(k).or_default(), "{:.1},{:.1} ", u / 2. * WIDE, y(*v));
        }
    }
    for p in traces.values() {
        let _ = writeln!(out, "<polyline points=\"{}\" fill=\"none\" stroke=\"#1f5fbf\" stroke-opacity=\"0.35\"/>", p.trim_end());
    }
    let _ = writeln!(out, "<path d=\"M 0 {:.1} H {WIDE}\" stroke=\"#888\" stroke-dasharray=\"4 4\"/>\n</svg>", y(level));
    out
}
