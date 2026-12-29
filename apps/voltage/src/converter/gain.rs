//! The loop gain of a converter, as a network analyser swept it: crossover, phase margin and gain margin.
//!
//! Instruments show the phase in two ways. One that measures over a small resistor in the feedback shows 180° less the
//! lag, so the loop is at its edge at 0°. Another shows the phase of the loop gain itself, with the edge at -180°. The two
//! differ by 180°, so a wrong guess turns a loop that oscillates into a good one: the file or the specification has to say
//! which, and nothing is guessed.
//!
//! In here the phase is always the first kind, "phase over the edge", and it is followed from point to point, so that a jump
//! from -180° to 180° on the screen is no jump.

use quarter_report::text;

use super::spec::{File, Phase, Want, What, SPEC};
use super::{head, Found};

/// Between two points of a sweep the phase may turn this far. More, and nobody can say which way it went.
const TURN: f64 = 120.;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sweep {
    pub hertz: Vec<f64>,
    pub gain: Vec<f64>,
    /// As the file has it.
    pub phase: Vec<f64>,
    /// The header calls its phase a margin.
    pub says_margin: bool,
    pub left: Vec<(String, String)>,
    pub notes: Vec<String>,
    /// Why nothing of it can pass: the file was cut off, or the sweep lost points.
    pub cut: Option<String>,
}

pub fn read(bytes: &[u8], file: &str) -> Result<Sweep, String> {
    let rows = crate::csv::read_table(&String::from_utf8_lossy(bytes));
    let of = |r: &[String], unit: &str| -> Vec<(usize, f64)> { r.iter().enumerate().filter_map(|(i, c)| head(c).1.filter(|u| u.1 == unit).map(|u| (i, u.0))).collect() };
    let at = rows.iter().take(60).position(|r| !of(r, "Hz").is_empty()).ok_or("it has no column in Hz. Name the units in the header, such as Frequency (Hz), Gain (dB), Phase (deg)")?;
    let one = |unit: &str, what: &str| match of(&rows[at], unit)[..] {
        [x] => Ok(x),
        [] => Err(format!("it has no {what} column in {unit}. Name the unit in the header, such as Frequency (Hz), Gain (dB), Phase (deg)")),
        _ => Err(format!("it has several columns in {unit}, so it is not known which one is the {what}")),
    };
    let take = [one("Hz", "frequency")?, one("dB", "gain")?, one("°", "phase")?];
    let mut s = Sweep { says_margin: rows[at][take[2].0].to_lowercase().contains("margin"), cut: super::cut_off(bytes), ..Sweep::default() };
    s.notes.extend(s.cut.clone());
    let last = if s.cut.is_some() { (rows.len() - 1).max(at + 1) } else { rows.len() };
    let kind = crate::csv::Last::of(Some(rows[at].as_slice()), crate::csv::width(&rows[at]), &rows[at + 1..]);
    for (n, r) in rows[at + 1..last].iter().enumerate() {
        let cells = take.map(|(i, k)| r.get(i).and_then(|c| c.trim().parse::<f64>().ok()).filter(|v| v.is_finite()).map(|v| v * k));
        // A row whose numbers may stand under other columns is no point of the sweep.
        let torn = crate::csv::torn_under(&rows[at], r, &kind);
        match cells {
            [Some(f), Some(g), Some(p)] if torn.is_none() && f > 0. && p.abs() < 1e6 => {
                s.hertz.push(f);
                s.gain.push(g);
                s.phase.push(p);
            }
            _ if r.iter().all(|c| c.trim().is_empty()) => {}
            _ if s.left.len() < 20 => s.left.push((format!("{file} row {} of the data", n + 1), torn.map_or("a number is missing or cannot be, so the point was not used".into(), |row| format!("the row {row}. {}", crate::csv::TORN)))),
            _ => {}
        }
    }
    if s.hertz.len() < 2 {
        return Err("it has fewer than two points of a sweep".into());
    }
    if s.hertz.windows(2).all(|w| w[1] < w[0]) {
        s.hertz.reverse();
        s.gain.reverse();
        s.phase.reverse();
    }
    if s.hertz.windows(2).any(|w| w[1] <= w[0]) {
        return Err("its frequency does not go one way through the file, so it may hold several sweeps. Save one sweep in a file".into());
    }
    // Another crossover may stand where nothing was measured.
    if let Some(why) = lost(&s.hertz, 0., f64::INFINITY).filter(|_| s.cut.is_none()) {
        s.notes.push(why.clone());
        s.cut = Some(why);
    }
    Ok(s)
}

/// The points that a sweep lost between two frequencies, in words.
fn lost(hertz: &[f64], from: f64, to: f64) -> Option<String> {
    quarter_report::gaps::in_frequency(hertz, from, to).map(|h| format!("The sweep has no point from {} to {}, where one comes every {}, so what the loop does there is not known.", text(h.from, "Hz"), text(h.to, "Hz"), text(h.usual, "Hz")))
}

/// What a sweep says, each part with its reason when it says nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct Margins {
    /// The frequency at which the gain goes through 0 dB, and the phase margin there. Of several crossovers the one with the
    /// smallest margin.
    pub phase: Result<(f64, f64), String>,
    pub crossovers: usize,
    /// The frequency at which the phase is at its edge, and how far the gain is under 0 dB there.
    pub gain: Result<(f64, f64), String>,
    /// The phase over the edge, point by point.
    pub over: Vec<f64>,
}

/// Which way the phase is meant, by the header of the file and by the specification.
pub fn convention(s: &Sweep, f: &File) -> Result<Phase, String> {
    match (f.phase, s.says_margin) {
        (Some(Phase::Raw), true) => Err(format!("{SPEC} says phase raw, and the header of {} calls its phase a margin. One of them is wrong.", f.name)),
        (Some(p), _) => Ok(p),
        (None, true) => Ok(Phase::Margin),
        (None, false) => Err(format!("Neither the file nor {SPEC} says what its phase means, and the two ways differ by 180°. Add it to the line: file loop {} phase margin (the instrument shows 180° less the lag, as over an injection resistor) or phase raw (the phase of the loop gain, with its edge at -180°).", f.name)),
    }
}

/// The value between two points, on a straight line over the logarithm of the frequency.
fn between(hz: &[f64], y: &[f64], i: usize, part: f64) -> (f64, f64) {
    let (a, b) = (hz[i].log10(), hz[i + 1].log10());
    (10f64.powf(a + (b - a) * part), y[i] + (y[i + 1] - y[i]) * part)
}

pub fn margins(s: &Sweep, p: Phase) -> Margins {
    let n = s.hertz.len();
    let shift = if p == Phase::Raw { 180. } else { 0. };
    // Follow the phase. At the lowest frequency a loop that works lies between 0° and 180° over its edge, and a little noise
    // around 180° must not turn it round.
    let mut over = crate::measure::unwrap(&s.phase.iter().map(|v| v + shift).collect::<Vec<_>>());
    let turns = ((over[0] + 90.) / 360.).floor() * 360.;
    over.iter_mut().for_each(|v| *v -= turns);
    // The first step that is too wide to follow.
    let wide = (1..n).find(|i| (over[*i] - over[i - 1]).abs() > TURN);
    let follow = |i: usize| match wide.filter(|l| *l <= i + 1) {
        Some(l) => Err(format!("Between {} and {} the phase jumps by {}, and nobody can say which way it went. Sweep with more points, or start above the noise.", text(s.hertz[l - 1], "Hz"), text(s.hertz[l], "Hz"), text((over[l] - over[l - 1]).abs(), "°"))),
        // A straight line over a hole is a guess, for a pass and for a fail.
        None => lost(&s.hertz, s.hertz[i], s.hertz[i + 1]).map_or(Ok(()), Err),
    };
    // Where a line between two points goes through a level: the point before it, and how far along.
    let through = |y: &[f64], level: f64| -> Vec<(usize, f64)> { (0..n - 1).filter(|i| (y[*i] >= level) != (y[i + 1] >= level)).map(|i| (i, (level - y[i]) / (y[i + 1] - y[i]))).collect() };
    let cross = through(&s.gain, 0.);
    let (first, last) = (text(s.hertz[0], "Hz"), text(s.hertz[n - 1], "Hz"));
    if s.gain[0] < 0. || cross.is_empty() {
        let why = if s.gain[0] < 0. { format!("The gain is under 0 dB at the first frequency, {first}, so the crossover may lie before the sweep. Start lower.") } else { format!("The gain stays over 0 dB up to {last}, so the crossover is not in the sweep.") };
        return Margins { phase: Err(why.clone()), crossovers: cross.len(), gain: Err(why), over };
    }
    let mut phase: Result<(f64, f64), String> = Err(String::new());
    let mut trouble = None;
    for (i, part) in &cross {
        let (f, m) = between(&s.hertz, &over, *i, *part);
        if let Err(e) = follow(*i) {
            trouble.get_or_insert(e);
        } else if !(-180. ..=180.).contains(&m) {
            trouble.get_or_insert(format!("Up to the crossover at {} the phase goes round by more than a full turn, so the margin there is not clear. Look at the low end of the sweep for noise.", text(f, "Hz")));
        } else if phase.as_ref().map_or(true, |x| m < x.1) {
            phase = Ok((f, m));
        }
    }
    if let Some(why) = trouble {
        phase = Err(why);
    }
    // The gain where the phase is at its edge, or a full turn from it. Behind the first crossover, and the last one before
    // it when the loop has no phase margin left: that is where it went over the edge.
    let gain = match &phase {
        Err(e) => Err(e.clone()),
        Ok((_, m)) => {
            let (low, high) = over.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(*v), a.1.max(*v)));
            let mut edges: Vec<(usize, f64)> = ((low / 360.).floor() as i64..=(high / 360.).ceil() as i64).take(1000).flat_map(|k| through(&over, k as f64 * 360.)).collect();
            edges.sort_by(|a, b| (a.0 as f64 + a.1).total_cmp(&(b.0 as f64 + b.1)));
            let start = cross[0].0 as f64 + cross[0].1;
            let before = edges.iter().rfind(|e| e.0 as f64 + e.1 < start).filter(|_| *m < 0.);
            let all: Vec<&(usize, f64)> = before.into_iter().chain(edges.iter().filter(|e| e.0 as f64 + e.1 >= start)).collect();
            match all.iter().map(|e| (e.0, between(&s.hertz, &s.gain, e.0, e.1))).min_by(|a, b| (-a.1 .1).total_cmp(&-b.1 .1)) {
                Some((i, (f, g))) => follow(i).map(|()| (f, -g)),
                None => Err(format!("The phase does not come to its edge up to {last}, where the gain is {}. The gain margin lies beyond the sweep.", text(s.gain[n - 1], "dB"))),
            }
        }
    };
    Margins { phase, crossovers: cross.len(), gain, over }
}

pub fn judge(w: &Want, m: &Margins) -> Found {
    let phase = w.what == What::PhaseMargin;
    match if phase { &m.phase } else { &m.gain } {
        Err(why) => Found::no(why.clone()),
        Ok((f, v)) => {
            let at = text(*f, "Hz");
            let tail = match m.crossovers {
                _ if !phase => format!("at {at}, where the phase is at its edge"),
                1 => format!("crossover at {at}"),
                n => format!("the smallest of {n} crossovers, at {at}"),
            };
            Found::hold(w, *v, 0., &tail, "")
        }
    }
}
