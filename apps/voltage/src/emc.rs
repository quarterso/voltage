//! `voltage emc SCAN.csv` (row 140): a pre-compliance scan of a spectrum analyser or receiver against the limits of the FCC for
//! unintentional radiators, or against a table of your own: 47 CFR 15.107 (conducted, on the mains) and 15.109 (radiated).
//!
//! 15.109 gives µV/m: class B at 3 m 100, 150, 200 and 500 over 30 to 88, 88 to 216, 216 to 960 and above 960 MHz; class A at
//! 10 m 90, 150, 210 and 300. 15.107 gives dBµV, quasi-peak and average; from 0.15 to 0.5 MHz class B falls with the logarithm of
//! the frequency. At the edge of a band the lower limit counts. Another distance is worked out with 20 dB a decade (15.31(f)).
//! How far up a scan has to go is 15.33(b). Which detector and width: quasi-peak of CISPR up to 1 GHz, average above with 1 MHz, and
//! there the peak may be 20 dB over the average limit at most, 15.35. All compared with the text of the eCFR of 18 December 2026.

use quarter_report::{Answer, Verdict};

mod scan;

pub const USAGE: &str = "usage: voltage emc SCAN.csv... --kind radiated|conducted --limit A|B|LIMITS.csv --detector peak|quasi-peak|average|both --rbw KHZ --unsure DB [--distance M] [--clock MHZ] [--factors FACTORS.csv|none] [--lines plus,minus] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         a pre-compliance scan against the FCC limits of class A or B (47 CFR 15.107 and 15.109), or your own. SCAN.csv: MHz and one of dBuV, dBm (50 ohm) or, for a field that is already worked out, dBuV/m. The export of a receiver is read as it is: title lines above the heading, and headings such as Frequency (MHz) and Level (dBuV). FACTORS.csv: MHz,Factor dB,Cable dB,Gain dB: the antenna factor (or the loss of the LISN), the loss of the cable and the gain of the amplifier. A radiated scan in dBuV or dBm needs it. --factors none says that the levels of a conducted scan are already corrected, and the page prints that. --detector both holds the quasi-peak and the average limits in one run: SCAN.csv then has the columns MHz,Quasi-peak dBuV,Average dBuV, or there are two files whose heading or title says the detector. When they do not say it, --detector quasi-peak,average gives the detectors in the order of the files. --lines names every line of the port that the limits are for, and each scan is then given as plus=SCAN.csv: a line without a scan is Not checked. --distance is from the antenna to the product, 3 to 30 m. --clock is the highest frequency the product makes or uses, and says how far up the scan has to go. --unsure is how far a level may be off. LIMITS.csv: From MHz,To MHz,Quasi-peak,Average in the unit of the limit at your distance, with an empty cell where there is none. A peak under a limit passes; a peak over it has to be measured again with the right detector; exit codes: 0 every band is under its limits, 2 could not run, 3 one is over, 5 something could not be told";

/// A band with its limits in dB, at its two ends: quasi-peak and average.
#[derive(Clone, Copy)]
struct Band {
    from: f64,
    to: f64,
    quasi: Option<(f64, f64)>,
    average: Option<(f64, f64)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Detector {
    Peak,
    Quasi,
    Average,
}

impl Detector {
    fn name(self) -> &'static str {
        match self { Detector::Peak => "peak", Detector::Quasi => "quasi-peak", Detector::Average => "average" }
    }
}

/// The levels of one detector on one line, in the unit of the limit.
struct Levels {
    used: Detector,
    points: Vec<(f64, f64)>,
    /// The frequencies that the table of factors does not reach.
    bare: Vec<f64>,
}

/// What was scanned on one line of the port. Without --lines there is one, and it has no name.
struct Line {
    name: String,
    main: Levels,
    average: Option<Levels>,
}

fn field(uv: f64) -> Option<(f64, f64)> {
    let db = 20. * uv.log10();
    Some((db, db))
}

/// The limits of the FCC, and the distance in m that they are for.
fn fcc(radiated: bool, a: bool) -> (Vec<Band>, f64) {
    if radiated {
        let uv = if a { [90., 150., 210., 300.] } else { [100., 150., 200., 500.] };
        let band = |from, to, uv, high: bool| Band { from, to, quasi: if high { None } else { field(uv) }, average: if high { field(uv) } else { None } };
        // Up to 1 GHz the detector is quasi-peak, above it average.
        return (vec![band(30., 88., uv[0], false), band(88., 216., uv[1], false), band(216., 960., uv[2], false), band(960., 1000., uv[3], false), band(1000., 40_000., uv[3], true)], if a { 10. } else { 3. });
    }
    let band = |from, to, q: (f64, f64), v: (f64, f64)| Band { from, to, quasi: Some(q), average: Some(v) };
    let all = if a {
        vec![band(0.15, 0.5, (79., 79.), (66., 66.)), band(0.5, 30., (73., 73.), (60., 60.))]
    } else {
        vec![band(0.15, 0.5, (66., 56.), (56., 46.)), band(0.5, 5., (56., 56.), (46., 46.)), band(5., 30., (60., 60.), (50., 50.))]
    };
    (all, 0.)
}

/// How far up a radiated scan has to go, in MHz, for the highest frequency of the product.
fn top(clock: f64) -> f64 {
    match clock {
        c if c < 1.705 => 30.,
        c if c < 108. => 1000.,
        c if c < 500. => 2000.,
        c if c <= 1000. => 5000.,
        c => (5. * c).min(40_000.),
    }
}

/// Between two points by the logarithm of the frequency, as the limits and the factors are drawn.
fn between(f: f64, a: (f64, f64), b: (f64, f64)) -> f64 {
    if b.0 <= a.0 { a.1 } else { a.1 + (b.1 - a.1) * (f / a.0).ln() / (b.0 / a.0).ln() }
}

/// Frequency and what is added to a reading there, from the table of factors.
fn factors(path: &str) -> Result<(Vec<(f64, f64)>, Vec<u8>), String> {
    let known = ["mhz", "factor db", "cable db", "gain db"];
    let t = crate::table::read(path, &known, &known)?;
    let mut out: Vec<(f64, f64)> = vec![];
    for (i, r) in t.rows.iter().enumerate() {
        let row = format!("row {}", i + 2);
        let cell = |c: &str| crate::rows_b::needed(path, &row, c, t.get(r, c));
        let (f, factor, cable, gain) = (cell("mhz")?, cell("factor db")?, cell("cable db")?, cell("gain db")?);
        if cable < 0. || gain < 0. {
            return Err(format!("{path}: {row}: Cable dB is a loss and Gain dB a gain, and both are 0 or more"));
        }
        if f <= 0. || out.last().is_some_and(|l| l.0 >= f) {
            return Err(format!("{path}: {row}: the frequencies have to rise"));
        }
        out.push((f, factor + cable - gain));
    }
    Ok((out, t.bytes))
}

fn at(all: &[(f64, f64)], f: f64) -> Option<f64> {
    if let [one] = all {
        return (one.0 == f).then_some(one.1);
    }
    all.windows(2).find(|w| f >= w[0].0 && f <= w[1].0).map(|w| between(f, w[0], w[1]))
}

/// The point that is nearest to a limit or the most over it: how far under, frequency, level, limit.
fn worst(points: &[(f64, f64)], band: &Band, limit: (f64, f64)) -> Option<(f64, f64, f64, f64)> {
    points.iter().filter(|p| p.0 >= band.from && p.0 <= band.to).map(|p| {
        let l = between(p.0, (band.from, limit.0), (band.to, limit.1));
        (l - p.1, p.0, p.1, l)
    }).min_by(|a, b| a.0.total_cmp(&b.0))
}

/// What a level says about a limit that is meant for another detector. A peak is never under the quasi-peak, and that never under
/// the average.
fn judge(room: f64, unsure: f64, used: Detector, meant: Detector) -> Answer {
    if room >= unsure {
        return match (used, meant) {
            (Detector::Average | Detector::Quasi, Detector::Peak) => Answer::NotChecked("This detector reads lower than a peak one, so it cannot pass the peak limit.".into()),
            (Detector::Average, Detector::Quasi) => Answer::NotChecked("An average reading is lower than a quasi-peak one, so it cannot pass this limit.".into()),
            _ => Answer::Held,
        };
    }
    if room > -unsure {
        return Answer::NotChecked("Too close to the limit to call.".into());
    }
    match (used, meant) {
        (a, b) if a == b => Answer::Crossed,
        (Detector::Average, Detector::Quasi) | (_, Detector::Peak) => Answer::Crossed,
        (_, Detector::Quasi) => Answer::NotChecked("The peak is over it. Measure this frequency again with the quasi-peak detector.".into()),
        _ => Answer::NotChecked("The reading is over it. Measure this frequency again with the average detector.".into()),
    }
}

/// The lines of the port that the limits hold for, as a person names them: `--lines plus,minus`.
fn lines(typed: Option<&String>) -> Result<Vec<String>, String> {
    let all: Vec<String> = typed.map_or(vec![], |t| t.split(',').map(|l| l.trim().to_string()).collect());
    let again = |i: usize| all[..i].iter().any(|l| l.eq_ignore_ascii_case(&all[i]));
    if (0..all.len()).any(|i| all[i].is_empty() || all[i].contains('=') || again(i)) {
        return Err("--lines names each line of the port once, such as plus,minus or L1,N".into());
    }
    Ok(all)
}

/// The line and the path of each scan: `plus=scan.csv` when the lines are named.
fn of_lines<'a>(files: &'a [String], lines: &[String]) -> Result<Vec<(String, &'a str)>, String> {
    files.iter().map(|f| {
        if lines.is_empty() {
            return Ok((String::new(), f.as_str()));
        }
        let named = f.split_once('=').and_then(|(l, path)| Some((lines.iter().find(|x| x.eq_ignore_ascii_case(l.trim()))?.clone(), path)));
        named.ok_or_else(|| format!("{f} does not say of which line it is. With --lines, write the line before each scan, such as {}={f}", lines[0]))
    }).collect()
}

/// One frequency from two files. 150.1 kHz is 0.15009999999999998 MHz after the division, and 0.1501 in a file in MHz.
fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs())
}

fn copy(a: &[(f64, f64)], b: &[(f64, f64)]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(p, q)| same(p.0, q.0) && p.1 == q.1)
}

/// An average is never over the quasi-peak. Read the wrong way round, the lower one would pass the lower limit.
fn wrong_way(quasi: &[(f64, f64)], average: &[(f64, f64)], unsure: f64) -> Option<f64> {
    let mut q = quasi.iter().peekable();
    average.iter().find(|a| {
        while q.next_if(|p| p.0 < a.0 && !same(p.0, a.0)).is_some() {}
        q.peek().is_some_and(|p| same(p.0, a.0) && a.1 > p.1 + unsure)
    }).map(|a| a.0)
}

/// The steps of a scan in a band, from one end of it to the other: how wide each is, and where it begins.
fn steps(l: &Levels, b: &Band) -> Vec<(f64, f64)> {
    let inside = l.points.iter().map(|p| p.0).filter(|f| *f >= b.from && *f <= b.to);
    let edges: Vec<f64> = std::iter::once(b.from).chain(inside).chain([b.to]).collect();
    edges.windows(2).map(|w| (w[1] - w[0], w[0])).collect()
}

/// How many dB too low a narrow line in a band can read. The filter is 6 dB down at half of its bandwidth, and its loss goes with
/// the square of the distance. Between two points a line is half a step away at most. At an end of the band there is a point on
/// one side only, and the line can be the whole step away, so the first and the last step count twice.
fn lost(l: &Levels, b: &Band, rbw: f64) -> f64 {
    let all = steps(l, b);
    let ends = all.first().into_iter().chain(all.last()).map(|s| 2. * s.0);
    let widest: f64 = all.iter().map(|s| s.0).chain(ends).fold(0., f64::max);
    6.02 * (widest * 1000. / rbw).powi(2)
}

/// Why levels that are `room` dB under the limits of a band are no pass. `table` has the frequencies of the table of factors.
fn hole(l: &Levels, b: &Band, rbw: f64, room: f64, table: &[f64]) -> Option<String> {
    let gap = steps(l, b).into_iter().fold((0., 0.), |m, x| if x.0 > m.0 { x } else { m });
    let low = lost(l, b, rbw);
    // A band of your own table may go over 30 MHz or 1 GHz, and its upper part asks for the wider one.
    let widest = if b.to > 1000. { 1000. } else if b.to > 30. { 120. } else { 9. };
    if l.bare.iter().any(|f| *f >= b.from && *f <= b.to) {
        Some("The table of factors does not reach over all of it.".to_string())
    } else if let Some(h) = quarter_report::gaps::in_frequency(table, b.from, b.to) {
        Some(format!("The table of factors has no row from {:.3} to {:.3} MHz, where one comes every {:.3} MHz.", h.from, h.to, h.usual))
    } else if rbw < widest * 0.99 {
        Some(format!("The bandwidth is {rbw} kHz and the limit is for {widest} kHz: a wide disturbance reads too low."))
    } else if gap.0 > rbw / 1000. * 1.001 {
        Some(format!("The scan has a gap of {:.3} MHz at {:.3} MHz, wider than its bandwidth.", gap.0, gap.1))
    } else if room < low {
        Some(format!("A narrow line between two points or at an end of the band can read {low:.1} dB too low, which is more than the room under the limit. Scan in smaller steps, with a point on each end of the band."))
    } else {
        None
    }
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args.into_iter(), USAGE, &["--kind", "--limit", "--detector", "--rbw", "--unsure", "--distance", "--clock", "--factors", "--lines"])?;
    if files.is_empty() {
        return Err(USAGE.into());
    }
    let word = |k: &str| own.get(k).map(String::as_str).ok_or_else(|| format!("{k} is needed"));
    let number = |k: &str| crate::rows_b::positive(&own, k);
    let radiated = match word("--kind")? {
        "radiated" => true,
        "conducted" => false,
        k => return Err(format!("--kind is radiated or conducted, not \"{k}\"")),
    };
    // The detector of each scan, and for both the order of two files when a person typed it.
    let (detector, both, order) = match word("--detector")? {
        "peak" => (Detector::Peak, false, None),
        "quasi-peak" => (Detector::Quasi, false, None),
        "average" => (Detector::Average, false, None),
        "both" => (Detector::Quasi, true, None),
        "quasi-peak,average" => (Detector::Quasi, true, Some([Detector::Quasi, Detector::Average])),
        "average,quasi-peak" => (Detector::Quasi, true, Some([Detector::Average, Detector::Quasi])),
        k => return Err(format!("--detector is peak, quasi-peak, average, both or, for two files, quasi-peak,average, not \"{k}\"")),
    };
    let lines = lines(own.get("--lines"))?;
    if radiated && !lines.is_empty() {
        return Err("--lines goes with a conducted scan: a field has no lines".into());
    }
    // Typed by a person: the loss of the LISN, the cable and the gain are in the levels already.
    let corrected = own.get("--factors").is_some_and(|f| f == "none");
    let rbw = number("--rbw")?.ok_or("--rbw is needed: the resolution bandwidth in kHz")?;
    let unsure = number("--unsure")?.ok_or("--unsure is needed: how far a level may be off, in dB")?;
    let distance = number("--distance")?;
    let clock = number("--clock")?;
    if radiated && !distance.is_some_and(|d| (3. ..=30.).contains(&d)) {
        return Err("a radiated scan needs --distance from 3 to 30 m. Nearer than that the field does not fall as the limits take it".into());
    }
    let mut sources = vec![];
    let built_in = matches!(word("--limit")?, "A" | "B" | "a" | "b");
    let (mut bands, name) = match word("--limit")? {
        l @ ("A" | "B" | "a" | "b") => {
            let a = l.eq_ignore_ascii_case("a");
            let (mut bands, meant) = fcc(radiated, a);
            if radiated {
                // Further away the field is weaker, and so is the limit.
                let more = 20. * (meant / distance.unwrap_or(meant)).log10();
                let shift = |x: Option<(f64, f64)>| x.map(|(p, q)| (p + more, q + more));
                bands.iter_mut().for_each(|b| (b.quasi, b.average) = (shift(b.quasi), shift(b.average)));
            }
            (bands, format!("47 CFR {} class {}", if radiated { "15.109" } else { "15.107" }, l.to_uppercase()))
        }
        path => {
            let known = ["from mhz", "to mhz", "quasi-peak", "average"];
            let t = crate::table::read(path, &known, &known)?;
            let mut bands: Vec<Band> = vec![];
            for (i, r) in t.rows.iter().enumerate() {
                let row = format!("row {}", i + 2);
                let level = |c: &str| crate::cmd::number(path, &row, c, t.get(r, c)).map(|v| v.map(|v| (v, v)));
                let b = Band { from: crate::rows_b::needed(path, &row, "From MHz", t.get(r, "from mhz"))?, to: crate::rows_b::needed(path, &row, "To MHz", t.get(r, "to mhz"))?, quasi: level("quasi-peak")?, average: level("average")? };
                if !(b.from > 0. && b.to > b.from) || bands.last().is_some_and(|l| l.to > b.from) || b.quasi.or(b.average).is_none() {
                    return Err(format!("{path}: {row}: a band goes from a frequency to a higher one, the bands rise, and each has a limit"));
                }
                bands.push(b);
            }
            sources.push(crate::cmd::source(path, &t.bytes));
            (bands, path.to_string())
        }
    };
    let mut scans: Vec<(String, scan::Scan)> = vec![];
    for (line, path) in of_lines(&files, &lines)? {
        let s = scan::read(path)?;
        if let Some(says) = s.other_line(&lines, &line) {
            return Err(format!("{path} names the line {says}, and it was given as {line}"));
        }
        if let Some((_, twin)) = scans.iter().find(|o| o.1.columns.iter().any(|c| s.columns.iter().any(|d| copy(&c.points, &d.points)))) {
            return Err(format!("{} and {path} have the same levels at every frequency, so one of them is a copy", twin.path));
        }
        scans.push((line, s));
    }
    let first = &scans[0].1;
    let unit = first.columns[0].unit;
    if let Some((_, s)) = scans.iter().find(|s| s.1.columns.iter().any(|c| c.unit != unit)) {
        return Err(format!("{} has levels in more than one unit, or in a different unit than {}", s.path, first.path));
    }
    let scan = scans.iter().map(|s| s.1.path.as_str()).collect::<Vec<_>>().join(" and ");
    if unit == "dbuv/m" && (!radiated || own.contains_key("--factors") && !corrected) {
        return Err(format!("{scan} is in dBuV/m, which is a field with its factors worked in: it goes with a radiated scan and without --factors"));
    }
    if corrected && radiated && unit != "dbuv/m" {
        return Err(format!("{scan} is in {}, and a field that has its factors worked in is in dBuV/m. Name the column dBuV/m if that is what it is, or give the table of --factors", if unit == "dbm" { "dBm" } else { "dBuV" }));
    }
    let add = match own.get("--factors") {
        Some(_) if corrected => None,
        Some(p) => {
            let (f, bytes) = factors(p)?;
            sources.push(crate::cmd::source(p, &bytes));
            Some(f)
        }
        None if unit == "dbuv/m" => None,
        None => return Err("a reading in dBuV or dBm needs --factors: the antenna factor or the loss of the LISN, the cable and the amplifier. If the levels of a conducted scan are already corrected, write --factors none".into()),
    };
    let mut table: Vec<f64> = add.iter().flatten().map(|r| r.0).collect();
    // Only rows that come evenly, in MHz or in parts of a decade, show that some are missing.
    let logs: Vec<f64> = table.iter().map(|f| f.ln()).collect();
    if !quarter_report::gaps::even(&table) && !quarter_report::gaps::even(&logs) {
        table.clear();
    }
    // 0 dBm in 50 ohm is 223.6 mV, 106.99 dBuV.
    let of_unit = if unit == "dbm" { 10. * (50. * 1e-3f64).log10() + 120. } else { 0. };
    let correct = |points: &[(f64, f64)], used: Detector| {
        let mut l = Levels { used, points: vec![], bare: vec![] };
        for (f, v) in points {
            match add.as_ref().map_or(Some(0.), |a| at(a, *f)) {
                Some(more) => l.points.push((*f, v + of_unit + more)),
                None => l.bare.push(*f),
            }
        }
        l
    };
    let mut all: Vec<Line> = vec![];
    let mut missing: Vec<&String> = vec![];
    let unnamed = [String::new()];
    for name in if lines.is_empty() { &unnamed[..] } else { &lines[..] } {
        let of: Vec<&scan::Scan> = scans.iter().filter(|s| s.0 == *name).map(|s| &s.1).collect();
        if of.is_empty() {
            missing.push(name);
        } else if both {
            let (quasi, average) = scan::two(&of, order)?;
            if let Some(f) = wrong_way(&quasi.points, &average.points, unsure) {
                return Err(format!("{scan}: the average is over the quasi-peak at {f} MHz, which cannot be. The two may be the wrong way round"));
            }
            all.push(Line { name: name.clone(), main: correct(&quasi.points, Detector::Quasi), average: Some(correct(&average.points, Detector::Average)) });
        } else {
            all.push(Line { name: name.clone(), main: correct(&scan::one(&of, detector)?.points, detector), average: None });
        }
    }
    let end = if radiated { clock.map(top) } else if built_in { Some(30.) } else { Some(f64::INFINITY) };
    if let Some(end) = end {
        bands.retain(|b| b.from < end);
        bands.iter_mut().for_each(|b| b.to = b.to.min(end).max(b.from));
    } else {
        // Without the clock nobody knows how far up it has to go: what was scanned is judged, and that is said below.
        let last = all.iter().flat_map(|l| std::iter::once(&l.main).chain(&l.average)).filter_map(|l| l.points.last()).fold(0., |m, p| p.0.max(m));
        bands.retain(|b| b.from < last);
        bands.iter_mut().for_each(|b| b.to = b.to.min(last.max(b.from)));
    }
    if bands.is_empty() {
        return Err("no band of the limits lies in this scan or below the end that --clock gives, so there is nothing to check".into());
    }
    let shown = if radiated { "dBuV/m" } else { "dBuV" };
    let mut verdicts: Vec<Verdict> = vec![];
    let mut notes: Vec<String> = vec![];
    for (line, b) in all.iter().flat_map(|l| bands.iter().map(move |b| (l, b))) {
        // The width that the standard measures with, in kHz.
        let need = if b.from >= 1000. { 1000. } else if b.from >= 30. { 120. } else { 9. };
        let place = format!("{}{} to {} MHz", if line.name.is_empty() { String::new() } else { format!("{}, ", line.name) }, b.from, b.to);
        let peak = if built_in && b.from >= 1000. { b.average.map(|(p, q)| (p + 20., q + 20.)) } else { None };
        for (limit, meant) in [(b.quasi, Detector::Quasi), (b.average, Detector::Average), (peak, Detector::Peak)] {
            let Some(limit) = limit else { continue };
            let what = format!("under the {} limit", meant.name());
            let levels = line.average.as_ref().filter(|_| meant == Detector::Average).unwrap_or(&line.main);
            let Some((room, f, level, l)) = worst(&levels.points, b, limit) else {
                verdicts.push(crate::cmd::verdict(&place, what, "", Answer::NotChecked("The scan has no point here.".into())));
                continue;
            };
            let answer = match (judge(room, unsure, levels.used, meant), hole(levels, b, rbw, room, &table)) {
                (Answer::Held, Some(why)) => Answer::NotChecked(why),
                // Up to 1 GHz the width is given. Above it is the least one, 15.35(b).
                (Answer::Crossed, _) if b.from < 1000. && rbw > need * 1.01 => Answer::NotChecked(format!("The bandwidth is {rbw} kHz and the limit is for {need} kHz: a wide disturbance reads too high. Measure this frequency again.")),
                (a, _) => a,
            };
            let low = lost(levels, b, rbw);
            if answer == Answer::Held && room < unsure + low {
                notes.push(format!("{place}, {what}: a narrow line between two points or at an end of the band can read {low:.1} dB too low. With the {unsure} dB of --unsure that is more than the {room:.1} dB of room. Smaller steps, with a point on each end of the band, make it certain."));
            }
            verdicts.push(crate::cmd::verdict(&place, what, format!("{level:.1} {shown} at {f:.3} MHz, limit {l:.1}, {:.1} dB {}", room.abs(), if room < 0. { "over" } else { "under" }), answer));
        }
    }
    verdicts.extend(missing.iter().map(|l| crate::cmd::verdict(l, "under the limits", "", Answer::NotChecked("No scan of this line was given.".into()))));
    let mut r = crate::rows_b::report("EMC pre-compliance scan", &opts, format!("{} points of {scan} against {name}{}.", scans.iter().map(|s| s.1.columns[0].points.len()).sum::<usize>(), distance.filter(|_| radiated).map_or(String::new(), |d| format!(" at {d} m"))), "Band", verdicts);
    if radiated && clock.is_none() {
        r.skipped.push(("how far up the scan has to go".into(), "--clock is not given".into()));
    }
    sources.splice(0..0, scans.iter().map(|s| crate::cmd::source(&s.1.path, &s.1.bytes)));
    r.sources = sources;
    r.settings = ["--kind", "--detector", "--rbw", "--unsure", "--distance", "--clock", "--lines"].iter().filter_map(|k| own.get(*k).map(|v| (k.trim_start_matches('-').to_string(), v.clone()))).collect();
    r.how = vec!["Level = reading + factor + cable - gain. Between two points of a table by the logarithm of the frequency.".into()];
    if corrected {
        r.settings.push(("factors".into(), "none: the levels were given as already corrected".into()));
        r.how = vec!["Level = reading. --factors none was given: a person says that the loss of the LISN and the cable and the gain of the amplifier are in the levels already. This program cannot see that in the file.".into()];
    }
    if both {
        r.how.push("Each quasi-peak limit is compared with the quasi-peak column of the scan, and each average limit with the average one.".into());
    }
    if !radiated && lines.is_empty() {
        notes.push("One line was scanned. The limits are for each line of the port, such as L and N or plus and minus: no other line is in this result. Name them with --lines, and a line without a scan is Not checked.".into());
    }
    for (_, s) in &scans {
        if s.line > 1 {
            notes.push(format!("The heading of {} is in line {}. The lines above it are not judged.", s.path, s.line));
        }
        if !s.unused.is_empty() {
            notes.push(format!("Columns of {} that are not used: {}.", s.path, s.unused.join(", ")));
        }
    }
    r.how.extend(notes.iter().cloned());
    r.last_word = "This is a pre-scan and no compliance test. It says what was in this scan: one turn of the product, one height and direction of the antenna and one state of its software. The surroundings are in it too. A disturbance that comes and goes needs a longer look.".into();
    crate::cmd::finish(&opts, &r, &notes.iter().map(|n| format!("{n}\n")).collect::<String>())
}
