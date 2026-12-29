//! A network or a phase noise file as a report: the page and the workbook of `quarter_report`, words for a terminal, and
//! JSON.

use quarter_report::limits::range;
use quarter_report::{Answer, Cell, Curve, Part, Plot, Report, Source, Table, Verdict};
use serde_json::{json, Value};

use super::judge::{between, db, extremes, no_stability, on_the_edge, unstable, value, Found};
use super::mask::{hz, s_name, Band, What};
use super::touchstone::Network;
use super::{noise, Content, Run};

const HOW: &[&str] = &[
    "The measured points in a band are judged, and the straight line between two points where a band begins or ends between them. Between points nothing is known: a narrow resonance there is not seen.",
    "A band that the file does not cover, that has too few measured points, that has a gap of more than half of it, or where the sweep lost points, is not checked. A point beyond its limit still fails.",
    "The lowest number of points in a band is 3, or what the mask asks for with a line such as: points 11.",
];

const HOW_S: &[&str] = &[
    "Levels are 20 · log10|S| at the reference resistance of the file. Return loss, insertion loss and isolation are the same with the sign turned. VSWR = (1 + |S|) / (1 − |S|).",
    "Flatness is the highest less the lowest level in the band.",
    "K = (1 − |S11|² − |S22|² + |Δ|²) / (2 · |S12 · S21|) with Δ = S11 · S22 − S12 · S21, and mu = (1 − |S11|²) / (|S22 − Δ · S11*| + |S12 · S21|). A 2-port is unconditionally stable where mu > 1, which says the same as K > 1 with |Δ| < 1. Only the frequencies of the file are judged: an amplifier can oscillate below or above them.",
    "Two files are compared at every point of either one. The other one is read on the straight line between its points, in dB or in degrees.",
    "A parameter that is exactly 0 at every frequency was not measured, and nothing in which it stands is checked.",
];

const HOW_NOISE: &[&str] = &[
    "The curve is straight between its points in dB over the logarithm of the offset, and it is summed in closed form. L(f) is one side of the carrier: rms phase = √(2 · sum) in radians, rms jitter = rms phase / (2π · carrier).",
    "Spurs that the file lists in dBc are added to the integrated noise and to the jitter. A spur that is only a peak in the dBc/Hz curve is summed as noise, which depends on the bandwidth of the analyser.",
];

/// With this many digits that count, and no zeros at the end.
pub fn digits(v: f64, n: i32) -> String {
    if v == 0. || !v.is_finite() {
        return format!("{v}");
    }
    if v.abs() >= 1e6 || v.abs() < 1e-4 {
        return format!("{v:.*e}", (n - 1).max(0) as usize);
    }
    let t = format!("{v:.*}", (n - 1 - v.abs().log10().floor() as i32).clamp(0, 12) as usize);
    let t = if t.contains('.') { t.trim_end_matches('0').trim_end_matches('.') } else { &t };
    if t == "-0" { "0".into() } else { t.into() }
}

/// A value beside its limits: a 10.004 beside a limit of 10 does not read "10.00".
pub fn show(v: f64, limits: &[f64], unit: &str) -> String {
    if unit == "s" {
        return quarter_report::beside(v, limits, unit);
    }
    let level = unit.starts_with("dB") || unit == "°";
    let one = |n: usize| if level { format!("{v:.n$}") } else { digits(v, n as i32 + 2) };
    let same = |t: &str| limits.iter().any(|l| *l != v && t.parse::<f64>().ok() == Some(*l));
    let t = (2..9).map(one).find(|t| !same(t)).unwrap_or_else(|| one(9));
    match unit { "" => t, "°" => format!("{t}°"), u => format!("{t} {u}") }
}

fn found(r: &Run, f: &Found) -> String {
    let l = &r.mask.lines[f.line];
    let limits: Vec<f64> = l.least.into_iter().chain(l.most).collect();
    let mut all = vec![];
    if let Some(v) = f.value {
        let at = f.at.filter(|_| !matches!(l.what, What::Flatness(..))).map_or(String::new(), |x| format!(" at {}", hz(x)));
        all.push(format!("{}{at}", show(v, &limits, l.what.unit())));
        if let Some(m) = f.margin.filter(|_| !matches!(f.answer, Answer::NotChecked(_))) {
            all.push(format!("{} {}", show(m.abs(), &[0.], l.what.unit()), if m < 0. { "beyond the limit" } else { "to spare" }));
        }
    }
    all.extend(Some(f.more.clone()).filter(|m| !m.is_empty()));
    all.join(", ")
}

fn verdicts(r: &Run) -> Vec<Verdict> {
    r.found.iter().map(|f| {
        let l = &r.mask.lines[f.line];
        let id = l.requirement.as_ref().map_or(String::new(), |i| format!(" ({i})"));
        Verdict { place: vec![r.name.clone()], what: format!("{}, {}{id}", l.what.name(), f.band.text()), value: f.value, found: found(r, f), least: l.least, most: l.most, unit: l.what.unit().into(), answer: f.answer.clone() }
    }).collect()
}

fn worst_points(r: &Run) -> Table {
    let c = |v: Option<f64>| v.map_or(Cell::Empty, |v| Cell::Shown(v, digits(v, 6)));
    Table {
        title: "Worst points".into(),
        head: ["Limit as written", "Band", "Result", "Worst value", "Unit", "At (Hz)", "Margin", "Measured points"].map(String::from).into(),
        rows: r.found.iter().map(|f| {
            let l = &r.mask.lines[f.line];
            vec![l.text.as_str().into(), f.band.text().into(), f.answer.word().into(), c(f.value), l.what.unit().into(), f.at.map_or(Cell::Empty, |x| Cell::Shown(x, hz(x))), c(f.margin), Cell::Shown(f.points as f64, f.points.to_string())]
        }).collect(),
    }
}

/// The parameters that the page draws: those the mask asks for, or all of a small file.
fn drawn(r: &Run, n: &Network) -> Vec<(usize, usize)> {
    let mut all: Vec<(usize, usize)> = r.mask.lines.iter().filter_map(|l| l.what.parameter()).filter(|(i, j)| *i <= n.ports && *j <= n.ports).collect();
    if all.is_empty() {
        let p = n.ports;
        all = if p <= 2 { (1..=p).flat_map(|i| (1..=p).map(move |j| (i, j))).collect() } else { (1..=p.min(16)).map(|i| (i, i)).collect() };
    }
    all.sort_unstable();
    all.dedup();
    all.retain(|(i, j)| !n.is_empty_at(*i, *j));
    all.truncate(24);
    all
}

/// The points that a picture needs: of a long sweep the lowest and the highest of each piece, so no peak is lost.
fn thin(y: &[f64]) -> Vec<usize> {
    if y.len() <= 1400 {
        return (0..y.len()).collect();
    }
    let step = y.len().div_ceil(690);
    let mut keep: Vec<usize> = (0..y.len()).step_by(step).flat_map(|a| {
        let part = a..(a + step).min(y.len());
        [part.clone().min_by(|p, q| y[*p].total_cmp(&y[*q])), part.max_by(|p, q| y[*p].total_cmp(&y[*q]))].into_iter().flatten()
    }).chain([0, y.len() - 1]).collect();
    keep.sort_unstable();
    keep.dedup();
    keep
}

/// The ends of a band as they are drawn.
fn ends(b: Band, first: f64, last: f64) -> (f64, f64) {
    match b { Band::All => (first, last), Band::At(f) => (f, f), Band::From(a, b) => (a, b) }
}

/// A curve with the limits over their own bands. `map` puts an x where the picture has it.
fn curve(title: String, x: &[f64], y: &[f64], at: &dyn Fn(f64) -> f64, limits: &[(Band, f64)], map: fn(f64) -> f64) -> (Curve, Vec<f64>) {
    let (first, last) = (x[0], x[x.len() - 1]);
    let mut all: Vec<(f64, f64)> = thin(y).into_iter().map(|k| (x[k], y[k])).collect();
    for (b, _) in limits {
        let (lo, hi) = ends(*b, first, last);
        for f in [lo, hi] {
            if !all.iter().any(|p| (p.0 - f).abs() <= 1e-9 * f) {
                all.push((f, if (first..=last).contains(&f) { at(f) } else { f64::NAN }));
            }
        }
    }
    all.sort_by(|p, q| p.0.total_cmp(&q.0));
    let mut over: Vec<(String, Vec<f64>)> = vec![];
    for (i, (b, v)) in limits.iter().enumerate() {
        let (lo, hi) = ends(*b, first, last);
        let line = all.iter().map(|p| if p.0 >= lo * (1. - 1e-9) && p.0 <= hi * (1. + 1e-9) { *v } else { f64::NAN }).collect();
        // The key names the first one: all of them are lines of the mask.
        over.push((if i == 0 { "mask".into() } else { String::new() }, line));
    }
    let xs: Vec<f64> = all.iter().map(|p| p.0).collect();
    let c = Curve { title, x: xs.iter().map(|x| map(*x)).collect(), y: all.iter().map(|p| p.1).collect(), plot: Some(Plot { over, ..Plot::default() }), ..Curve::default() };
    (c, xs)
}

fn network_parts(r: &Run, n: &Network) -> Vec<Part> {
    let mut parts = vec![];
    let shown = drawn(r, n);
    if let Some(t) = stability_table(n) {
        parts.push(Part::Table(t));
    }
    if !n.noise.is_empty() {
        parts.push(Part::Table(Table {
            title: "Noise data".into(),
            head: ["Frequency (Hz)", "Lowest noise figure (dB)", "Best source reflection", "Angle (°)", "Noise resistance (Ω)"].map(String::from).into(),
            rows: n.noise.iter().map(|x| vec![Cell::Shown(x.freq, hz(x.freq)), num(x.figure), num(x.source.abs()), num(x.source.deg()), num(x.resistance)]).collect(),
        }));
    }
    parts.push(Part::Head("Curves".into()));
    for (i, j) in &shown {
        let (i, j) = (*i, *j);
        let y: Vec<f64> = (0..n.freq.len()).map(|k| db(n.at(k, i, j).abs())).collect();
        let mut limits = vec![];
        for l in r.mask.lines.iter().filter(|l| l.what.parameter() == Some((i, j))) {
            let level = |v: f64| match l.what {
                What::S(..) => Some(v),
                What::ReturnLoss(_) | What::Loss(..) | What::Isolation(..) => Some(-v),
                What::Vswr(_) => Some(db((v - 1.) / (v + 1.)).max(-60.)),
                _ => None,
            };
            limits.extend(l.bands.iter().flat_map(|b| l.least.into_iter().chain(l.most).filter_map(level).map(move |v| (*b, v))));
        }
        let read = |of: &Network, f: f64| between(of, What::S(i, j, ""), f, 0.).map_or(f64::NAN, |v| v.0);
        let (mut c, xs) = curve(s_name(i, j), &n.freq, &y, &|f| read(n, f), &limits, |x| x);
        if let Some(p) = &mut c.plot {
            (p.x_label, p.x_unit, p.y_label, p.y_unit, p.name) = ("Frequency".into(), "Hz".into(), s_name(i, j), "dB".into(), r.name.clone());
            if let Some((name, o)) = r.other.as_ref().filter(|o| i <= o.1.ports && j <= o.1.ports) {
                p.over.insert(0, (name.clone(), xs.iter().map(|f| read(o, *f)).collect()));
            }
        }
        let low = y.iter().copied().zip(&n.freq).min_by(|a, b| a.0.total_cmp(&b.0));
        let high = y.iter().copied().zip(&n.freq).max_by(|a, b| a.0.total_cmp(&b.0));
        for (name, v) in [("Lowest", low), ("Highest", high)] {
            if let Some((v, f)) = v {
                c.facts.push((name.into(), format!("{v:.2} dB at {}", hz(*f))));
            }
        }
        parts.push(Part::Curve(c));
    }
    if no_stability(n).is_none() && n.freq.len() > 1 {
        const TOP: f64 = 5.;
        let y: Vec<f64> = (0..n.freq.len()).map(|k| value(n, What::Mu, k, 0.).map_or(f64::NAN, |v| v.0.clamp(-TOP, TOP))).collect();
        let at = |f: f64| between(n, What::Mu, f, 0.).map_or(f64::NAN, |v| v.0.clamp(-TOP, TOP));
        let (mut c, _) = curve("Stability".into(), &n.freq, &y, &at, &[(Band::All, 1.)], |x| x);
        c.note = format!("Stable with any load where mu is above 1. Values above {TOP} are drawn at {TOP}.");
        if let Some(p) = &mut c.plot {
            (p.x_label, p.x_unit, p.y_label, p.name) = ("Frequency".into(), "Hz".into(), "mu".into(), "mu".into());
            p.over[0].0 = "1".into();
        }
        parts.push(Part::Curve(c));
    }
    parts.push(Part::Sheet(data(n, &shown)));
    parts
}

fn num(v: f64) -> Cell {
    Cell::Shown(v, digits(v, 4))
}

fn stability_table(n: &Network) -> Option<Table> {
    no_stability(n).is_none().then(|| {
        let [k, d, m] = extremes(n);
        let row = |name: &str, v: (f64, f64)| vec![name.into(), if v.0.is_finite() { num(v.0) } else { "no value: S12 × S21 is 0".into() }, if v.0.is_finite() { Cell::Shown(v.1, hz(v.1)) } else { Cell::Empty }];
        Table { title: "Stability".into(), head: ["Quantity", "Value", "At (Hz)"].map(String::from).into(), rows: vec![row("Lowest K", k), row("Highest |delta|", d), row("Lowest mu", m)] }
    })
}

/// Where a 2-port is not unconditionally stable, in a sentence. Empty when nobody can say.
pub fn stability_words(n: &Network) -> String {
    if no_stability(n).is_some() {
        return String::new();
    }
    let all = unstable(n);
    let points: usize = all.iter().map(|u| u.2).sum();
    let edge = on_the_edge(n);
    let edge_words = if edge == 0 { String::new() } else { format!(" At {edge} of {} frequencies mu is 1 within the digits of the file, as in a part that loses nothing, so stability cannot be told there.", n.freq.len()) };
    if points == 0 && edge > 0 {
        return format!("No frequency where mu is clearly below 1.{edge_words}");
    }
    if points == 0 {
        return format!("Unconditionally stable at all {} frequencies of the file, {} to {}.", n.freq.len(), hz(n.freq[0]), hz(n.freq[n.freq.len() - 1]));
    }
    let mut some: Vec<String> = all.iter().take(8).map(|(a, b, _)| if a == b { hz(*a) } else { format!("{} to {}", hz(*a), hz(*b)) }).collect();
    if all.len() > 8 {
        some.push(format!("and {} more ranges", all.len() - 8));
    }
    format!("Not unconditionally stable (mu not above 1) at {points} of {} frequencies: {}.{edge_words}", n.freq.len(), some.join(", "))
}

/// The numbers for the workbook: all of up to 4 ports, or what the page draws of more.
fn data(n: &Network, shown: &[(usize, usize)]) -> Table {
    let all: Vec<(usize, usize)> = if n.ports <= 4 { (1..=n.ports).flat_map(|i| (1..=n.ports).map(move |j| (i, j))).collect() } else { shown.to_vec() };
    let mut head = vec!["Frequency (Hz)".to_string()];
    head.extend(all.iter().flat_map(|(i, j)| [format!("{} (dB)", s_name(*i, *j)), format!("{} (°)", s_name(*i, *j))]));
    let rows = n.freq.iter().enumerate().map(|(k, f)| {
        let mut row = vec![Cell::Value(*f, "")];
        for (i, j) in &all {
            let v = n.at(k, *i, *j);
            row.extend(if v.abs() > 0. { [Cell::Value(db(v.abs()), ""), Cell::Value(v.deg(), "")] } else { [Cell::Empty, Cell::Empty] });
        }
        row
    }).collect();
    Table { title: "S-parameters".into(), head, rows }
}

fn noise_parts(r: &Run, p: &noise::PhaseNoise) -> Vec<Part> {
    let mut parts = vec![];
    if p.offset.len() > 1 {
        let limits: Vec<(Band, f64)> = r.mask.lines.iter().filter(|l| l.what == What::Noise).flat_map(|l| l.bands.iter().filter_map(|b| l.most.map(|m| (*b, m)))).collect();
        let at = |f: f64| super::judge::gather(&p.offset, &|k| Ok((p.level[k], 0.)), Band::At(f), 1, true).points.first().map_or(f64::NAN, |q| q.v);
        let (mut c, _) = curve("Phase noise".into(), &p.offset, &p.level, &at, &limits, f64::log10);
        if let Some(q) = &mut c.plot {
            (q.x_label, q.y_label, q.y_unit, q.name) = ("Offset in Hz, as a power of ten".into(), "Level".into(), "dBc/Hz".into(), r.name.clone());
        }
        c.facts = noise::facts(p, r.mask.carrier);
        parts.push(Part::Curve(c));
    }
    if let Some(s) = p.spurs.as_ref().filter(|s| !s.is_empty()) {
        parts.push(Part::Table(Table { title: "Spurs".into(), head: ["Offset (Hz)", "Level (dBc)"].map(String::from).into(), rows: s.iter().map(|s| vec![Cell::Shown(s.0, hz(s.0)), num(s.1)]).collect() }));
    }
    parts.push(Part::Sheet(Table { title: "Curve".into(), head: ["Offset (Hz)", "Phase noise (dBc/Hz)"].map(String::from).into(), rows: p.offset.iter().zip(&p.level).map(|(f, l)| vec![Cell::Value(*f, ""), Cell::Value(*l, "")]).collect() }));
    parts
}

pub fn summary(r: &Run) -> String {
    let many = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    match &r.content {
        Content::Network(n) => {
            let same = n.reference.iter().all(|x| *x == n.reference[0]);
            let ohm = if same { digits(n.reference[0], 6) } else { n.reference.iter().map(|x| digits(*x, 6)).collect::<Vec<_>>().join(", ") };
            format!("{}, {}, {} to {}, reference {ohm} Ω.", many(n.ports, "port"), if n.freq.len() == 1 { "1 frequency".into() } else { format!("{} frequencies", n.freq.len()) }, hz(n.freq[0]), hz(n.freq[n.freq.len() - 1]))
        }
        Content::Noise(p) => {
            let curve = match (p.offset.first(), p.offset.last()) { (Some(a), Some(b)) => format!("{}, {} to {}", many(p.offset.len(), "point"), hz(*a), hz(*b)), _ => "no curve".into() };
            format!("Phase noise, {curve}, {}.", p.spurs.as_ref().map_or("no list of spurs".into(), |s| many(s.len(), "spur")))
        }
    }
}

fn notes(r: &Run) -> Vec<String> {
    let mut all = vec![];
    if let Content::Network(n) = &r.content {
        all.extend(n.notes.iter().cloned());
        if !n.empty.is_empty() {
            let names: Vec<String> = n.empty.iter().take(16).map(|(i, j)| s_name(*i, *j)).collect();
            all.push(format!("Exactly 0 at every frequency, so not measured: {}{}.", names.join(", "), if n.empty.len() > 16 { " and more" } else { "" }));
        }
        all.extend(Some(stability_words(n)).filter(|s| !s.is_empty()));
    } else if let Content::Noise(p) = &r.content {
        all.extend(p.notes.iter().cloned());
    }
    all
}

pub fn report(r: &Run, company: &str) -> Report {
    let mut settings = vec![];
    if r.mask.accuracy > 0. {
        settings.push(("Accuracy of the analyser".to_string(), format!("{} dB", digits(r.mask.accuracy, 4))));
    }
    if !r.mask.lines.is_empty() {
        settings.push(("Measured points a band needs".into(), r.mask.points.to_string()));
    }
    if let Some(c) = r.mask.carrier {
        settings.push(("Carrier".into(), hz(c)));
    }
    if let Content::Network(n) = &r.content {
        settings.push(("File format".into(), format!("Touchstone version {}, {}-parameters, {}", n.version, n.kind, n.format.word())));
    }
    let doubt = if r.mask.accuracy > 0. { format!("A value closer to its limit than the last digit of the file and the accuracy of {} dB is not checked.", digits(r.mask.accuracy, 4)) } else { "A value closer to its limit than the last digit of the file is not checked. The accuracy of the analyser and its calibration is not included. To include it, add a line to the mask such as: accuracy 0.2 dB".into() };
    let (own, parts, proof): (&[&str], Vec<Part>, (&str, &str)) = match &r.content {
        Content::Network(n) => (HOW_S, network_parts(r, n), ("Touchstone files", "read as the specification says, and not tried on files of real analysers yet")),
        Content::Noise(p) => (HOW_NOISE, noise_parts(r, p), ("Phase noise CSV", "read by its header, and not tried on files of real analysers yet")),
    };
    let mut out = Report {
        title: if r.mask.title.is_empty() { r.name.clone() } else { r.mask.title.clone() },
        company: company.into(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: summary(r),
        places: vec!["File".into()],
        verdicts: verdicts(r),
        limits: r.mask.lines.len(),
        only_unread: true,
        skipped: match &r.content {
            Content::Noise(p) => p.skipped.clone(),
            // A file that may be cut off is never a plain pass.
            Content::Network(n) => [(&r.name, n)].into_iter().chain(r.other.iter().map(|o| (&o.0, &o.1))).filter_map(|(name, n)| n.perhaps_cut.as_ref().map(|c| (format!("{name}, {}", c.0), c.1.clone()))).collect(),
        },
        how: HOW.iter().chain(own).map(|h| h.to_string()).chain([doubt]).collect(),
        settings,
        sources: r.sources.iter().map(|(name, sha256)| Source { name: name.clone(), sha256: sha256.clone() }).collect(),
        last_word: "This report shows what the file contains. Whether the part is good enough is the engineer's decision.".into(),
        unproven: vec![(proof.0.into(), proof.1.into())],
        ..Report::default()
    };
    if !r.found.is_empty() {
        out.parts.push(Part::Table(worst_points(r)));
    }
    out.parts.push(Part::Item { title: r.name.clone(), about: summary(r), notes: notes(r) });
    out.parts.extend(parts);
    out
}

pub fn words(r: &Run, report: &Report) -> String {
    let first = if report.verdicts.is_empty() { report.score() } else { format!("{}.", report.headline().trim_end_matches('.')) };
    let mut s = format!("{first}\n{}: {}\n", r.name, summary(r));
    for v in report.sorted() {
        let tag = match v.answer { Answer::Crossed => "[FAIL]       ", Answer::NotChecked(_) => "[not checked]", Answer::Held => "[PASS]       " };
        let found = if v.found.is_empty() { String::new() } else { format!(" {}.", v.found) };
        s += format!("{tag} {}, limit {}:{found} {}", v.what, range(v.least, v.most, &v.unit), v.answer.why()).trim_end();
        s += "\n";
    }
    if r.found.is_empty() {
        match &r.content {
            Content::Network(n) => {
                for (i, j) in drawn(r, n) {
                    let y = |k: usize| db(n.at(k, i, j).abs());
                    let (mut low, mut high) = (0, 0);
                    for k in 0..n.freq.len() {
                        if y(k) < y(low) { low = k }
                        if y(k) > y(high) { high = k }
                    }
                    s += &format!("{}: {:.2} dB at {} to {:.2} dB at {}\n", s_name(i, j), y(low), hz(n.freq[low]), y(high), hz(n.freq[high]));
                }
            }
            Content::Noise(p) => noise::facts(p, r.mask.carrier).iter().for_each(|(n, v)| s += &format!("{n}: {v}\n")),
        }
    }
    report.skipped.iter().for_each(|(what, why)| s += &format!("[left out]    {what}: {why}\n"));
    notes(r).iter().for_each(|n| s += &format!("[note]        {n}\n"));
    s
}

pub fn json(r: &Run, report: &Report) -> Value {
    let limits: Vec<Value> = r.found.iter().zip(&report.verdicts).map(|(f, v)| {
        let l = &r.mask.lines[f.line];
        let (lo, hi) = match f.band { Band::All => (None, None), Band::At(f) => (Some(f), Some(f)), Band::From(a, b) => (Some(a), Some(b)) };
        json!({"limit": l.text, "what": l.what.name(), "requirement": l.requirement, "from_hz": lo, "to_hz": hi, "value": f.value, "at_hz": f.at, "margin": f.margin, "points": f.points, "found": v.found, "least": l.least, "most": l.most, "strict": l.strict, "unit": v.unit, "verdict": f.answer.word(), "why": f.answer.why()})
    }).collect();
    let content = match &r.content {
        Content::Network(n) => {
            let stable = no_stability(n).is_none().then(|| {
                let [k, d, m] = extremes(n);
                let one = |v: (f64, f64)| json!({"value": v.0, "at_hz": v.1});
                json!({"lowest_k": one(k), "highest_delta": one(d), "lowest_mu": one(m), "on_the_edge_points": on_the_edge(n), "not_unconditionally_stable": unstable(n).iter().map(|(a, b, p)| json!({"from_hz": a, "to_hz": b, "points": p})).collect::<Vec<_>>()})
            });
            json!({"kind": "network", "ports": n.ports, "frequencies": n.freq.len(), "from_hz": n.freq[0], "to_hz": n.freq[n.freq.len() - 1], "reference_ohm": n.reference, "stability": stable, "stability_why_not": no_stability(n), "noise_points": n.noise.len()})
        }
        Content::Noise(p) => json!({"kind": "phase_noise", "points": p.offset.len(), "from_hz": p.offset.first(), "to_hz": p.offset.last(), "spurs": p.spurs.as_ref().map(|s| s.iter().map(|s| json!({"offset_hz": s.0, "dbc": s.1})).collect::<Vec<_>>()), "carrier_hz": r.mask.carrier}),
    };
    json!({"made_by": report.made_by, "file": r.name, "sources": r.sources.iter().map(|(n, s)| json!({"name": n, "sha256": s})).collect::<Vec<_>>(), "content": content, "limits": limits, "headline": report.headline(), "notes": notes(r), "left_out": report.skipped.iter().map(|(a, b)| json!({"what": a, "why": b})).collect::<Vec<_>>(), "exit_code": report.exit_code()})
}
