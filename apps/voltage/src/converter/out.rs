//! The report of a converter: the page and the workbook of `quarter_report`, words for a terminal, and JSON.

use quarter_report::{exact, text, Answer, Cell, Curve, Part, Plot, Report, Table, Verdict};
use serde_json::{json, Value};

use super::spec::{Kind, Loads, Phase, What, SPEC};
use super::{gain, waves, Converter, Data, Source};

const HOW: &[&str] = &[
    "Efficiency is Vout x Iout / (Vin x Iin) of one row of the table. Its uncertainty is the one with every meter off by all its accuracy and to the worse side: (1 + a)(1 + b) / ((1 - c)(1 - d)) - 1 of it.",
    "Readings whose input voltages lie within 2 % of each other are one curve. A load within 1 % of the one asked for is that load, and of several readings there the lowest efficiency counts. Between two measured loads a value lies on a straight line, and the row says that it was interpolated. Beyond the first and the last measured load nothing is worked out.",
    "Load regulation is the highest less the lowest output voltage from the smallest load to the rated current at one input. Line regulation is the same over the input range at one load. In percent they are parts of the output voltage asked for.",
    "The loop crosses over where its gain goes through 0 dB. The phase margin is how far the phase is from its edge there, and the gain margin how far the gain is under 0 dB where the phase is at its edge. Between two points of the sweep both lie on a straight line over the logarithm of the frequency. The accuracy of the analyser is not included.",
    "The inrush current is the highest sample of the input current. The soft-start time runs to 90 % of the settled output. The settled output is the middle value of the last tenth of the capture. When the output still goes up there, the start may be longer than what was read, and a result that this could change is Not checked. When one ADC step is over 1 / 400 of the output, a slow rise cannot be seen. Then the start counts as settled only when the output stays within one step of its end for at least half as long as it took to come there. The uncertainty of the time has two samples in it, and the time that the output takes for two ADC steps at 90 %.",
    "Ripple is the highest less the lowest sample of the whole capture. It passes only when the capture shows it repeat. A spike or a burst that is higher than the rest and is in the capture only once leaves it Not checked, also when the rest repeats.",
    "The switch node is held by its highest sample against the rating. High and low are the levels at which it stays most. The ringing frequency comes from the times at which the node goes through its high level behind an edge. With n samples in a period of the ringing, the real peak over the level can be higher by 1 / cos(180° / n), and that is a part of the uncertainty. A ringing faster than half the sample rate cannot be told from a slower one by the file alone.",
    "A simulated value is what the named .meas line of the drawing gives. The gap is the measured less the simulated value. It is shown and not judged.",
    "The dead time is judged only from the two gate drives named on the file switch line (gate HS LS): on each edge, the time from one gate going below the middle of its swing to the other going above it, below zero when both are on at once. With a level on its line (at 2.0 V) both gates are timed there, in the volts of the file, and the uncertainty has the time that each edge takes to go clearly through it. Each phase named on a file switch line has its own row. From the switch node alone it is an estimate and not judged: the stretch right before a rise in which the node lies a diode drop (over 0.2 V) below its low level. A switch rating is judged only when each channel on the file switch line states its probe setting (probe x10). Both rules hold until the way to judge them is decided.",
    "A value nearer to its limit than its uncertainty is Not checked, and the reason says which way it reads. A clipped or cut off capture can fail a limit and never pass one.",
];

const LAST: &str = "This report shows what the files contain. Whether the converter is acceptable is the engineer's decision.";

fn verdicts(c: &Converter) -> Vec<Verdict> {
    c.spec.wants.iter().zip(&c.found).map(|(w, f)| {
        let place = c.spec.files.iter().find(|x| w.is_from(x)).map_or(String::new(), |x| x.name.clone());
        let what = w.requirement.as_ref().map_or(w.name(), |r| format!("{} ({r})", w.name()));
        Verdict { place: vec![place], what, value: f.value, found: f.found.clone(), least: w.least, most: w.most, unit: w.unit.into(), answer: f.answer.clone() }
    }).collect()
}

fn summary(c: &Converter) -> String {
    let read = c.sources.iter().filter(|s| s.data.is_ok()).count();
    if c.spec.gates_only {
        let legs: Vec<&str> = c.spec.files.iter().filter_map(|f| f.leg.as_deref()).collect();
        let of = match legs.len() { 0 => String::new(), 1 => format!(" of phase {}", legs[0]), _ => format!(" of the phases {}", legs.join(", ")) };
        return format!("Gate drives{of}. {read} of {} captures read.", c.sources.len());
    }
    let (lo, hi) = c.spec.vin;
    let input = if lo == hi { exact(lo, "V") } else { quarter_report::both(lo, hi, "V") };
    format!("{input} in to {} at {}. {read} of {} files read.", exact(c.spec.vout, "V"), exact(c.spec.rated, "A"), c.sources.len())
}

/// A part as percent, with all its digits: 0.05 % is no 0.1 %.
fn percent(part: f64) -> String {
    format!("{} %", (part * 1e8).round() / 1e6)
}

fn settings(c: &Converter) -> Vec<(String, String)> {
    let s = &c.spec;
    let scope = ("Accuracy of the scope".to_string(), s.scope.map_or("not given, so only its ADC steps are included".into(), percent));
    if s.gates_only {
        return vec![scope];
    }
    let mut out = vec![("Nominal input".to_string(), exact(s.nominal, "V"))];
    let meters: Vec<String> = ["Vin", "Iin", "Vout", "Iout"].iter().zip(&s.meters).zip(["V", "A", "V", "A"]).filter_map(|((n, a), u)| a.map(|a| format!("{n} {}{}", percent(a.part), if a.plus > 0. { format!(" + {}", exact(a.plus, u)) } else { String::new() }))).collect();
    out.push(("Accuracy of the meters".into(), if meters.is_empty() { "not given, so it is not included".into() } else { meters.join(", ") + if meters.len() < 4 { ", the others not given" } else { "" } }));
    out.push(scope);
    if let Some(f) = s.file(Kind::Ripple) {
        out.push(("Ripple measured with".into(), waves::bandwidth_words(f.bandwidth)));
    }
    if let Some(Source { file, data: Ok(Data::Loop(l)), .. }) = c.sources.iter().find(|x| x.file.kind == Kind::Loop) {
        out.push(("Phase of the loop sweep".into(), match gain::convention(l, file) { Ok(Phase::Margin) => "180° less the lag, edge at 0°".into(), Ok(Phase::Raw) => "of the loop gain, edge at -180°".into(), Err(_) => "not said".into() }));
    }
    out
}

pub fn report(c: &Converter, company: &str) -> Report {
    let mut r = Report {
        title: if c.spec.name.is_empty() { c.folder.clone() } else { c.spec.name.clone() },
        company: company.into(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: summary(c),
        places: vec!["File".into()],
        verdicts: verdicts(c),
        margins: true,
        // The first line names the measurement. Which file it is from stands in the table.
        called: c.spec.files.iter().map(|f| (f.name.clone(), String::new())).collect(),
        not_read: c.sources.iter().filter_map(|s| s.data.as_ref().err().map(|e| format!("{}: {e}", s.file.name))).collect(),
        only_unread: true,
        aside: c.others.clone(),
        how: HOW.iter().map(|h| h.to_string()).collect(),
        settings: settings(c),
        sources: std::iter::once(quarter_report::Source { name: SPEC.into(), sha256: c.spec_sha256.clone() }).chain(c.sources.iter().enumerate().filter(|(i, s)| !s.sha256.is_empty() && c.sources[..*i].iter().all(|o| o.file.name != s.file.name)).map(|(_, s)| s).map(|s| quarter_report::Source { name: s.file.name.clone(), sha256: s.sha256.clone() })).collect(),
        last_word: LAST.into(),
        ..Report::default()
    };
    for s in &c.sources {
        match &s.data {
            Ok(Data::Table(t)) => {
                r.skipped.extend(t.left.iter().cloned());
                r.parts.extend(loads(c, t));
            }
            Ok(Data::Loop(l)) => {
                r.skipped.extend(l.left.iter().cloned());
                r.parts.extend(sweep(s, l));
            }
            Ok(Data::Wave(w)) => r.parts.extend(wave(c, s, w)),
            Ok(Data::Drawing(_)) | Err(_) => {}
        }
    }
    r.parts.extend(beside(c));
    // A simulated value that was asked for and is not there leaves the report open, as anything else that is missing.
    r.skipped.extend(c.spec.wants.iter().zip(&c.simulated).filter_map(|(w, s)| Some((format!("Simulated value of {}", w.name()), s.as_ref()?.as_ref().err()?.clone()))));
    // Only of the readers that were used: the page of a plain CSV has no part in what is not known of the others.
    r.unproven = crate::proof::once(c.sources.iter().filter(|s| s.data.is_ok()).filter_map(|s| s.unproven.as_ref()));
    r
}

/// The chart of efficiency over load, with a line for each input and the limits, and the table it is made of.
fn loads(c: &Converter, t: &super::table::Table) -> Vec<Part> {
    let points: Vec<(usize, &super::table::Point)> = t.groups.iter().enumerate().flat_map(|(i, g)| g.points.iter().map(move |p| (i, p))).collect();
    let mut limits: Vec<(f64, f64)> = vec![];
    let mut spans: Vec<(f64, f64, f64)> = vec![];
    for w in &c.spec.wants {
        match (w.what, w.least) {
            (What::Efficiency { loads: Loads::At(a), .. }, Some(l)) => limits.push((a, l)),
            (What::Efficiency { loads: Loads::Over(a, b), .. }, Some(l)) => spans.push((a, b, l)),
            _ => {}
        }
    }
    // One x for all: the measured loads and those of the limits. Where a curve has no value there is no point of it. The limits
    // are dots and the measured curves are lines, so that nobody reads a limit between two loads that were never named.
    struct At { load: f64, of: usize, y: f64 }
    let n = t.groups.len();
    let mut all: Vec<At> = points.iter().filter_map(|(i, p)| Some(At { load: p.read[3], of: *i, y: p.efficiency? })).collect();
    let most = all.iter().map(|p| p.load).chain(limits.iter().map(|l| l.0)).chain(spans.iter().map(|s| s.1)).fold(0., f64::max);
    // A short row of dots around a named load, and a long one over a range.
    let rows = limits.iter().map(|(a, l)| ((a - 0.01 * most).max(0.), a + 0.01 * most, *l, 4)).chain(spans.iter().map(|(a, b, l)| (*a, *b, *l, 80)));
    all.extend(rows.flat_map(|(a, b, l, k)| (0..=k).map(move |i| At { load: a + (b - a) * f64::from(i) / f64::from(k), of: n, y: l })));
    all.sort_by(|a, b| a.load.total_cmp(&b.load));
    let only = |k: usize| all.iter().map(|p| if p.of == k { p.y } else { f64::NAN }).collect::<Vec<f64>>();
    // Three lines have a colour of their own. Of more inputs, the lowest, the nominal and the highest are drawn.
    let nominal = t.groups.iter().enumerate().min_by(|a, b| (a.1.vin - c.spec.nominal).abs().total_cmp(&(b.1.vin - c.spec.nominal).abs())).map_or(0, |g| g.0);
    let drawn: Vec<usize> = (0..n).filter(|i| n <= 3 || [0, nominal, n - 1].contains(i)).collect();
    let over: Vec<(String, Vec<f64>)> = drawn.iter().map(|i| (format!("{} in", text(t.groups[*i].vin, "V")), only(*i))).collect();
    let mut notes = t.notes.clone();
    if drawn.len() < n {
        notes.push(format!("{} of {n} inputs are drawn. The table has them all.", drawn.len()));
    }
    let single: Vec<String> = drawn.iter().filter(|i| t.groups[**i].points.iter().filter(|p| p.efficiency.is_some()).count() < 2).map(|i| text(t.groups[*i].vin, "V")).collect();
    if !single.is_empty() {
        notes.push(format!("With {} in there is one load or none, and no line to draw.", single.join(" and ")));
    }
    let best = points.iter().filter_map(|(i, p)| p.efficiency.map(|e| (e, t.groups[*i].vin, p.read[3]))).max_by(|a, b| a.0.total_cmp(&b.0));
    let mut facts: Vec<(String, String)> = best.map(|(e, v, i)| ("Highest efficiency".to_string(), format!("{} at {} with {} in", text(e, "%"), text(i, "A"), text(v, "V")))).into_iter().collect();
    if let Some((_, p)) = points.iter().max_by(|a, b| (a.1.power_in - a.1.power_out).total_cmp(&(b.1.power_in - b.1.power_out))) {
        facts.push(("Most power lost".into(), format!("{} at {}", text(p.power_in - p.power_out, "W"), text(p.read[3], "A"))));
    }
    let v = |x: f64| Cell::Value(x, "");
    let known = c.spec.meters.iter().any(Option::is_some);
    let name = c.spec.file(Kind::Table).map_or(String::new(), |f| f.name.clone());
    vec![
        // The page counts its colours anew behind an item, so that a curve never has the colour of one drawn over it.
        Part::Item { title: "Efficiency".into(), about: format!("{name}, {} points at {n} inputs", t.len()), notes: vec![] },
        Part::Curve(Curve {
            title: "Efficiency over load".into(),
            aside: "straight lines between the measured loads".into(),
            x: all.iter().map(|p| p.load).collect(),
            y: only(n),
            facts,
            note: notes.join(" "),
            plot: Some(Plot { x_label: "Load".into(), x_unit: "A".into(), y_label: "Efficiency".into(), y_unit: "%".into(), name: if limits.is_empty() && spans.is_empty() { String::new() } else { "Limits".into() }, dots: true, over, zero: false }),
            ..Curve::default()
        }),
        Part::Table(Table {
            title: "Loads".into(),
            head: ["Vin (V)", "Iin (A)", "Vout (V)", "Iout (A)", "Lost (W)", "Efficiency (%)", "Uncertainty (± %)"].map(String::from).into(),
            rows: points.iter().map(|(_, p)| vec![shown(p.read[0]), shown(p.read[1]), shown(p.read[2]), shown(p.read[3]), v(p.power_in - p.power_out), p.efficiency.map_or(Cell::Empty, |e| Cell::Shown(e, format!("{e:.2}"))), if known && p.efficiency.is_some() { Cell::Shown(p.doubt, format!("{:.2}", p.doubt)) } else { Cell::Empty }]).collect(),
        }),
    ]
}

/// The gap from a simulated to a measured value, and how large a part of the simulated one it is. Two percents have a gap
/// in points, and no part.
fn gap(measured: f64, simulated: f64, unit: &str) -> (f64, Option<f64>) {
    let g = measured - simulated;
    (g, (unit != "%" && simulated != 0.).then(|| g / simulated.abs() * 100.))
}

/// The measured values with the simulated ones beside them.
fn beside(c: &Converter) -> Option<Part> {
    let rows: Vec<Vec<Cell>> = c.spec.wants.iter().zip(&c.found).zip(&c.simulated).filter_map(|((w, f), s)| {
        let s = s.as_ref()?;
        let v = |x: f64| Cell::Value(x, w.unit);
        let (value, name) = (s.as_ref().ok().copied(), w.sim.clone().unwrap_or_default());
        let g = f.value.zip(value).map(|(m, s)| gap(m, s, w.unit));
        let note = match (s, f.value) { (Err(e), _) => e.clone(), (_, None) => "Not measured.".into(), _ => String::new() };
        Some(vec![w.name().into(), f.value.map_or(Cell::Empty, v), value.map_or(Cell::Empty, v), g.map_or(Cell::Empty, |g| v(g.0)), g.and_then(|g| g.1).map_or(Cell::Empty, |p| Cell::Value(p, "%")), name.into(), note.into()])
    }).collect();
    let file = c.spec.file(Kind::Simulation).map_or(String::new(), |f| format!(" ({})", f.name));
    (!rows.is_empty()).then(|| Part::Table(Table { title: format!("Measured beside simulated{file}"), head: ["Measurement", "Measured", "Simulated", "Gap", "Gap of simulated", ".meas", "Note"].map(String::from).into(), rows }))
}

/// A reading as it stands in the file, and not rounded to three digits: an output of 3.312 V is no 3.31 V here.
fn shown(v: f64) -> Cell {
    let t = format!("{v:.6}");
    Cell::Shown(v, t.trim_end_matches('0').trim_end_matches('.').to_string())
}

fn sweep(s: &Source, l: &gain::Sweep) -> Vec<Part> {
    let x: Vec<f64> = l.hertz.iter().map(|f| f.log10()).collect();
    let (over, facts, note) = match gain::convention(l, &s.file) {
        Err(why) => (vec![("Phase as in the file (°)".to_string(), l.phase.clone())], vec![], why),
        Ok(p) => {
            let m = gain::margins(l, p);
            let mut facts = vec![];
            if let Ok((f, v)) = &m.phase {
                facts.extend([("Crossover".to_string(), text(*f, "Hz")), ("Phase margin".into(), text(*v, "°"))]);
            }
            if let Ok((f, v)) = &m.gain {
                facts.push(("Gain margin".into(), format!("{} at {}", text(*v, "dB"), text(*f, "Hz"))));
            }
            (vec![("Phase over its edge (°)".to_string(), m.over)], facts, String::new())
        }
    };
    let note = std::iter::once(note).chain(l.notes.iter().cloned()).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(" ");
    let item = Part::Item { title: "Loop gain".into(), about: format!("{}, {} points", s.file.name, l.hertz.len()), notes: vec![] };
    vec![item, Part::Curve(Curve {
        title: "Gain and phase over frequency".into(),
        x,
        y: l.gain.clone(),
        facts,
        note,
        plot: Some(Plot { x_label: "Frequency as a power of ten (3 is 1 kHz, 6 is 1 MHz)".into(), y_label: "Gain (dB) and phase (°)".into(), name: "Gain (dB)".into(), over, zero: true, ..Plot::default() }),
        ..Curve::default()
    })]
}

fn wave(c: &Converter, s: &Source, w: &waves::Capture) -> Vec<Part> {
    let f = &s.file;
    let (title, names) = match f.kind {
        Kind::Start => ("Start", vec![(w.pick(f.channel.as_ref(), "V", "output"), "V"), (w.pick(f.input.as_ref(), "A", "input"), "A")]),
        Kind::Ripple => ("Output ripple", vec![(w.pick(f.channel.as_ref(), "V", "output"), "V")]),
        _ => match (&f.channel, &f.gates) {
            (None, Some((high, low))) => ("Gate drives", vec![(w.pick(Some(high), "V", "gate"), "V"), (w.pick(Some(low), "V", "gate"), "V")]),
            _ => ("Switch node", vec![(w.pick(f.channel.as_ref(), "V", "node"), "V")]),
        },
    };
    let title = f.leg.as_ref().map_or(title.to_string(), |p| format!("{title} of phase {p}"));
    let mut facts: Vec<(String, String)> = vec![];
    match f.kind {
        Kind::Start => if let Ok(r) = waves::rise(w, f, &c.spec) {
            facts.extend([("Settled output".to_string(), text(r.settled, "V")), ("Highest".into(), text(r.highest, "V"))]);
            if w.untimed.is_none() {
                facts.push(("Time to 90 %".into(), format!("{}, {}", text(r.time, "s"), r.from)));
            }
        },
        Kind::Switch if f.channel.is_some() || f.gates.is_none() => if let Ok(n) = waves::node(w, f) {
            facts.extend([("Low level".to_string(), text(n.low, "V")), ("High level".into(), text(n.high, "V")), ("Peak".into(), text(n.peak, "V"))]);
            if w.untimed.is_none() {
                facts.extend(n.ring.map(|r| ("Ringing".to_string(), if r.period / w.every() < waves::PER_CYCLE { "sampled too slowly".into() } else { text(1. / r.period, "Hz") })));
                facts.extend(n.dead.ok().map(|d| ("Dead time before a rise (estimate from the node)".to_string(), quarter_report::spread(d.0, d.1, "s"))));
            }
        },
        _ => {}
    }
    let mut out = vec![Part::Item { title, about: format!("{}, {} samples{}", f.name, w.time.len(), if w.untimed.is_none() { format!(", {} apart", text(w.every(), "s")) } else { String::new() }), notes: w.notes.clone() }];
    for (t, unit) in names.into_iter().filter_map(|(t, u)| t.ok().map(|t| (t, u))) {
        out.push(Part::Curve(Curve {
            title: t.name.clone(),
            aside: if f.kind == Kind::Ripple { waves::bandwidth_words(f.bandwidth) } else { String::new() },
            x: w.time.clone(),
            y: t.y.clone(),
            facts: std::mem::take(&mut facts),
            plot: Some(Plot { x_label: "Time".into(), x_unit: if w.untimed.is_none() { "s".into() } else { String::new() }, y_label: t.name.clone(), y_unit: unit.into(), ..Plot::default() }),
            ..Curve::default()
        }));
    }
    out
}

pub fn words(c: &Converter) -> String {
    let r = report(c, "");
    let mut s = format!("{}.\n{}\n", r.headline().trim_end_matches('.'), r.summary);
    for v in r.sorted() {
        let tag = match v.answer { Answer::Crossed => "[FAIL]       ", Answer::NotChecked(_) => "[not checked]", Answer::Held => "[PASS]       " };
        let found = if v.found.is_empty() { String::new() } else { format!(" is {},", v.found) };
        let margin = if matches!(v.answer, Answer::NotChecked(_)) { String::new() } else { format!(" Margin {}.", v.margin_text()) };
        s += format!("{tag} {}{found} limit {}.{margin} {}", v.what, v.range(), v.answer.why()).trim_end();
        s += "\n";
    }
    for ((w, f), sim) in c.spec.wants.iter().zip(&c.found).zip(&c.simulated) {
        if let (Some(m), Some(Ok(x))) = (f.value, sim) {
            let (g, part) = gap(m, *x, w.unit);
            s += &format!("[simulated]   {}: measured {}, simulated {}, gap {}{}\n", w.name(), text(m, w.unit), text(*x, w.unit), text(g, w.unit), part.map_or(String::new(), |p| format!(" ({})", text(p, "%"))));
        }
    }
    r.not_read.iter().for_each(|n| s += &format!("[not read]    {n}\n"));
    r.skipped.iter().for_each(|(a, b)| s += &format!("[left out]    {a}: {b}\n"));
    for x in &c.sources {
        let notes = match &x.data { Ok(Data::Table(t)) => &t.notes, Ok(Data::Loop(l)) => &l.notes, Ok(Data::Wave(w)) => &w.notes, Ok(Data::Drawing(d)) => &d.notes, Err(_) => continue };
        notes.iter().for_each(|n| s += &format!("[note]        {}: {n}\n", x.file.name));
    }
    if !c.others.is_empty() {
        s += &format!("Not used, because {SPEC} does not name them: {}.\n", c.others.join(", "));
    }
    s
}

pub fn json(c: &Converter) -> Value {
    let r = report(c, "");
    let checks: Vec<Value> = c.spec.wants.iter().zip(&c.found).zip(&r.verdicts).zip(&c.simulated).map(|(((w, f), v), s)| json!({"what": v.what, "line": w.text, "file": v.place[0], "value": f.value, "found": f.found, "uncertainty": f.doubt, "simulated": s.as_ref().and_then(|s| s.as_ref().ok()), "least": w.least, "most": w.most, "unit": w.unit, "margin": v.margin().map(|m| json!({"amount": m.amount, "percent": m.percent})), "requirement": w.requirement, "verdict": f.answer.word(), "why": f.answer.why()})).collect();
    let loads: Vec<Value> = c.sources.iter().filter_map(|s| match &s.data { Ok(Data::Table(t)) => Some(t), _ => None }).flat_map(|t| t.groups.iter().flat_map(|g| g.points.iter())).map(|p| json!({"vin": p.read[0], "iin": p.read[1], "vout": p.read[2], "iout": p.read[3], "efficiency": p.efficiency, "uncertainty": p.doubt})).collect();
    let files: Vec<Value> = c.sources.iter().map(|s| json!({"name": s.file.name, "holds": s.file.kind.word(), "sha256": s.sha256, "not_read": s.data.as_ref().err()})).collect();
    json!({"made_by": r.made_by, "name": r.title, "headline": r.headline(), "spec_sha256": c.spec_sha256, "files": files, "checks": checks, "loads": loads, "left_out": r.skipped.iter().map(|(a, b)| json!({"what": a, "why": b})).collect::<Vec<_>>(), "not_used": c.others, "exit_code": r.exit_code()})
}
