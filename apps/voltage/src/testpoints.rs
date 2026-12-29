//! `voltage testpoints BOARD.kicad_pcb` (row 144): which connected nets of a board have a test point for an in-circuit test.
//! A test point is a footprint whose reference is TP and a number, or whose footprint name has "TestPoint" in it.
//!
//! Row 82, probe access: the side the probes come from, the distance between test points, and the room around each one. The
//! limits are the ones of the person's fixture maker; none is built in. A component stands in the way of a probe with its body: its
//! courtyard, as high as the person's table says.

use std::collections::BTreeMap;

use quarter_report::{Answer, Part, Report, Source, Table, Verdict};
use serde_json::json;

use crate::board_check::{order, sorted};
use crate::pcb::{dist, to_polygon, turned, Foot, Pad, Pcb, P};

pub const USAGE: &str = "usage: voltage testpoints BOARD.kicad_pcb [--coverage PERCENT] [--probe top|bottom] [--min-apart MM] [--min-clear MM] [--min-size MM] [--min-edge MM] [--min-body MM] [--heights HEIGHTS.csv [--tall MM --min-tall MM] [--max-height MM]] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         which connected nets of a board have a test point (a footprint TP1, TP2 and so on, or with TestPoint in its name). --coverage is the least share of nets that needs one; without it every net does. --probe says which side the probes come from, --min-apart the least distance between the middles of two test points, --min-clear the least distance from the middle of a test point to the pad of a component, --min-size the least width of the bare metal of a test point, which has to be open in the solder mask on the side it is probed from, --min-edge the least distance from the middle of a test point to the board edge. With --probe also: --min-body, the least distance from the middle of a test point to the courtyard of a component on that side; --heights, a table Reference,Height mm of how far the components stand out; --tall and --min-tall, a larger distance to the courtyard of a component that is higher than --tall; and --max-height, the room between the board and the probe plate, which no component on that side may exceed; exit codes: 0 enough, 2 could not run, 3 too few, 5 not checked";

fn is_test_point(f: &Foot) -> bool {
    f.reference.strip_prefix("TP").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())) || f.package.to_ascii_lowercase().contains("testpoint")
}

/// Pads and test points of each net.
fn nets(board: &Pcb) -> BTreeMap<String, (usize, Vec<String>)> {
    let mut out: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
    for f in &board.feet {
        for p in f.pads.iter().filter(|p| !p.net.is_empty()) {
            let n = out.entry(p.net.clone()).or_default();
            n.0 += 1;
            if is_test_point(f) && !f.has("dnp") && (p.front || p.back) {
                n.1.push(f.reference.clone());
            }
        }
    }
    out
}

/// The connected nets, and how many of them have a test point.
pub(crate) fn coverage(board: &Pcb) -> (usize, usize) {
    let all = nets(board);
    let connected: Vec<_> = all.values().filter(|n| n.0 > 1).collect();
    (connected.len(), connected.iter().filter(|n| !n.1.is_empty()).count())
}

/// From a point to the box around a pad; 0 inside it.
fn to_pad(at: P, pad: &Pad) -> f64 {
    let v = turned((at.0 - pad.mid.0, at.1 - pad.mid.1), -pad.turn);
    let anchor = (v.0.abs() - pad.size.0 / 2.).max(0.).hypot((v.1.abs() - pad.size.1 / 2.).max(0.));
    pad.polys.iter().fold(anchor, |near, p| near.min((to_polygon(at, &p.0) - p.1 / 2.).max(0.)))
}

fn share(a: &Pad, b: &Pad, side: Option<bool>) -> bool {
    match side {
        Some(true) => a.back && b.back,
        Some(false) => a.front && b.front,
        None => a.front && b.front || a.back && b.back,
    }
}

/// Whether the metal is wide enough and bare, and far enough from the board edge.
fn metal(board: &Pcb, side: Option<bool>, size: Option<f64>, edge: Option<f64>) -> Vec<(String, String, Answer)> {
    let points: Vec<(&str, &Pad)> = board.feet.iter().filter(|f| is_test_point(f) && !f.has("dnp")).flat_map(|f| f.pads.iter().map(move |p| (f.reference.as_str(), p))).filter(|t| !t.1.unplated && match side { Some(true) => t.1.back, Some(false) => t.1.front, None => t.1.front || t.1.back }).collect();
    let judge = |bad: &[String], open: Option<String>| {
        if points.is_empty() {
            Answer::NotChecked("The board has no test point there.".into())
        } else if !bad.is_empty() {
            Answer::Crossed
        } else {
            open.map_or(Answer::Held, Answer::NotChecked)
        }
    };
    let found = |bad: &[String]| if bad.is_empty() { format!("{} test point pads", points.len()) } else { bad.join("; ") };
    let mut out = vec![];
    if let Some(least) = size {
        let mut bad = vec![];
        let mut odd = None;
        for (name, p) in &points {
            let bare = match side { Some(true) => p.mask.1, Some(false) => p.mask.0, None => p.front && p.mask.0 || p.back && p.mask.1 };
            let wide = p.size.0.min(p.size.1);
            if !bare {
                bad.push(format!("{name} is covered by the solder mask"));
            } else if p.more || !p.polys.is_empty() {
                odd = Some(format!("The shape of {name} is not understood."));
            } else if wide < least - 1e-6 {
                bad.push(format!("{name} is {wide:.3} mm wide"));
            }
        }
        out.push((format!("test points bare and at least {least} mm wide"), found(&bad), judge(&bad, odd)));
    }
    if let Some(least) = edge {
        let lines = crate::pcb::pieces(&board.edges);
        let open = (board.unknown_edges > 0 || !crate::pcb::closes(&lines)).then(|| "The outline of the board is not closed or not understood.".to_string());
        let bad: Vec<String> = points.iter().filter_map(|(name, p)| {
            let d = lines.iter().map(|l| dist(p.mid, crate::copper::nearest(p.mid, l.0, l.1))).fold(f64::INFINITY, f64::min);
            if open.is_none() && !crate::pcb::within(p.mid, &lines) {
                return Some(format!("{name} is outside the board"));
            }
            (d < least - 1e-6).then(|| format!("{name} is {d:.3} mm from it"))
        }).collect();
        out.push((format!("test points at least {least} mm from the board edge"), found(&bad), judge(&bad, open)));
    }
    out
}

/// What the probe limits find. `side` is true for the bottom.
fn probing(board: &Pcb, side: Option<bool>, apart: Option<f64>, clear: Option<f64>) -> Vec<(String, String, Answer)> {
    // With the number of the footprint: two that share a reference, such as REF**, are still two.
    let mut points: Vec<(&str, &Pad, usize)> = vec![];
    let mut others: Vec<(&str, &Pad)> = vec![];
    for (k, f) in board.feet.iter().enumerate() {
        for p in &f.pads {
            if !is_test_point(f) {
                others.push((f.reference.as_str(), p));
            } else if !f.has("dnp") && !p.unplated && (p.front || p.back) {
                points.push((f.reference.as_str(), p, k));
            }
        }
    }
    let none = || Answer::NotChecked("The board has no test point.".into());
    let judge = |bad: &[String]| if bad.is_empty() { Answer::Held } else { Answer::Crossed };
    let mut out = vec![];
    if let Some(bottom) = side {
        let word = if bottom { "bottom" } else { "top" };
        let bad = sorted(points.iter().filter(|t| if bottom { !t.1.back } else { !t.1.front }).map(|t| t.0.to_string()));
        let found = if bad.is_empty() { format!("{} test point pads", points.len()) } else { format!("not on the {word}: {}", bad.join(" ")) };
        out.push((format!("test points reached from the {word}"), found, if points.is_empty() { none() } else { judge(&bad) }));
    }
    let reached: Vec<&(&str, &Pad, usize)> = points.iter().filter(|t| side.map_or(true, |bottom| if bottom { t.1.back } else { t.1.front })).collect();
    if let Some(least) = apart {
        let mut bad = vec![];
        for (i, a) in reached.iter().enumerate() {
            for b in reached.iter().skip(i + 1) {
                let d = dist(a.1.mid, b.1.mid);
                if a.2 != b.2 && share(a.1, b.1, side) && d < least - 1e-6 {
                    bad.push(format!("{} and {} {d:.3} mm", a.0, b.0));
                }
            }
        }
        let found = if bad.is_empty() { format!("{} test point pads", reached.len()) } else { bad.join("; ") };
        out.push((format!("test points at least {least} mm apart"), found, if reached.is_empty() { none() } else { judge(&bad) }));
    }
    if let Some(least) = clear {
        let mut bad = vec![];
        for t in &reached {
            let near = others.iter().filter(|o| share(t.1, o.1, side)).map(|o| (to_pad(t.1.mid, o.1), o)).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((d, o)) = near {
                if d < least - 1e-6 {
                    bad.push(format!("{} is {d:.3} mm from {} pad {}", t.0, o.0, o.1.number));
                }
            }
        }
        let found = if bad.is_empty() { format!("{} test point pads", reached.len()) } else { bad.join("; ") };
        // Only copper that could come nearer than the limit leaves it open.
        let unknown = others.iter().find(|o| o.1.more && reached.iter().any(|t| share(t.1, o.1, side) && dist(t.1.mid, o.1.mid) - o.1.reach < least));
        let answer = match unknown {
            _ if reached.is_empty() => none(),
            Some(o) if bad.is_empty() => Answer::NotChecked(format!("The shape of {} pad {} is not understood, so how near its copper comes is not known.", o.0, o.1.number)),
            _ => judge(&bad),
        };
        out.push((format!("test points at least {least} mm from the pads of components"), found, answer));
    }
    out
}

/// What the person gives about the bodies of components.
#[derive(Default)]
struct Bodies {
    clear: Option<f64>,
    /// Higher than the first, at least the second away.
    tall: Option<(f64, f64)>,
    most: Option<f64>,
    heights: BTreeMap<String, f64>,
}

fn heights(file: &str, board: &Pcb) -> Result<(BTreeMap<String, f64>, Vec<u8>), String> {
    let columns = ["reference", "height mm"];
    let table = crate::table::read(file, &columns, &columns)?;
    let mut out: BTreeMap<String, f64> = BTreeMap::new();
    for row in &table.rows {
        let name = table.get(row, "reference");
        let height = crate::cmd::number(file, name, "Height mm", table.get(row, "height mm"))?.filter(|h| *h >= 0.).ok_or_else(|| format!("{file}: {name} has no height, or one below 0"))?;
        if !board.feet.iter().any(|f| f.reference == name) {
            return Err(format!("{file}: the board has no component {name}"));
        }
        if out.insert(name.to_string(), height).is_some() {
            return Err(format!("{file}: {name} is there twice"));
        }
    }
    Ok((out, table.bytes))
}

/// Whether the bodies of the components on the probed side leave room for the probes and for their plate.
fn bodies(board: &Pcb, bottom: bool, given: &Bodies) -> Vec<(String, String, Answer)> {
    let points: Vec<(&str, P)> = board.feet.iter().filter(|f| is_test_point(f) && !f.has("dnp")).flat_map(|f| f.pads.iter().map(move |p| (f.reference.as_str(), p))).filter(|t| !t.1.unplated && if bottom { t.1.back } else { t.1.front }).map(|t| (t.0, t.1.mid)).collect();
    // Test points are no obstacle, and holes and marks that are in no list of parts have no body, unless the table gives them a height.
    let mut stand: Vec<(&Foot, Vec<(P, P)>, bool)> = vec![];
    for f in board.feet.iter().filter(|f| f.back == bottom && !is_test_point(f) && !f.has("dnp")) {
        let lines = crate::pcb::pieces(if bottom { &f.court.1 } else { &f.court.0 });
        if lines.is_empty() && f.odd_court == 0 && f.has("exclude_from_bom") && f.has("exclude_from_pos_files") && !given.heights.contains_key(&f.reference) {
            continue;
        }
        let known = f.odd_court == 0 && crate::pcb::closes(&lines);
        stand.push((f, lines, known));
    }
    let name = |f: &Foot| if f.reference.is_empty() { "a component without a reference".to_string() } else { f.reference.clone() };
    let some = |v: &[String]| if v.len() > 8 { format!("{} and {} more", v[..8].join(", "), v.len() - 8) } else { v.join(", ") };
    let judge = |bad: &[String], shape: &[String], height: &[String]| {
        if !bad.is_empty() {
            Answer::Crossed
        } else if !shape.is_empty() {
            Answer::NotChecked(format!("No closed courtyard, so where the body is is not known: {}.", some(shape)))
        } else if !height.is_empty() {
            Answer::NotChecked(format!("No height in the table: {}.", some(height)))
        } else {
            Answer::Held
        }
    };
    let shapeless: Vec<String> = stand.iter().filter(|s| !s.2).map(|s| name(s.0)).collect();
    let mut out: Vec<(String, String, Answer)> = vec![];
    // Which of these stand nearer to a test point than they may.
    let near = |least: f64, which: &dyn Fn(&Foot) -> bool| -> Vec<String> {
        let mut bad: Vec<String> = vec![];
        for (point, at) in &points {
            for (f, lines, _) in stand.iter().filter(|s| s.2 && which(s.0)) {
                let d = if crate::pcb::within(*at, lines) { 0. } else { lines.iter().map(|l| dist(*at, crate::copper::nearest(*at, l.0, l.1))).fold(f64::INFINITY, f64::min) };
                if d < least - 1e-6 {
                    bad.push(format!("{point} is {d:.3} mm from {}", name(f)));
                }
            }
        }
        bad
    };
    let none = || Answer::NotChecked("The board has no test point there.".into());
    let found = |bad: &[String]| if bad.is_empty() { format!("{} test point pads, {} components", points.len(), stand.len()) } else { bad.join("; ") };
    if let Some(least) = given.clear {
        let bad = near(least, &|_: &Foot| true);
        out.push((format!("test points at least {least} mm from the bodies of components"), found(&bad), if points.is_empty() { none() } else { judge(&bad, &shapeless, &[]) }));
    }
    let unknown: Vec<String> = stand.iter().filter(|s| !given.heights.contains_key(&s.0.reference)).map(|s| name(s.0)).collect();
    if let Some((tall, least)) = given.tall {
        let higher = |f: &Foot| given.heights.get(&f.reference).is_some_and(|h| *h > tall + 1e-6);
        let bad = near(least, &higher);
        // A low one may stand near, whatever its shape; one without a height counts only where it is near enough to matter.
        let shapes: Vec<String> = stand.iter().filter(|s| !s.2 && higher(s.0)).map(|s| name(s.0)).collect();
        let close = near(least, &|f: &Foot| !given.heights.contains_key(&f.reference));
        let open: Vec<String> = stand.iter().filter(|s| !given.heights.contains_key(&s.0.reference) && (!s.2 || !close.is_empty() && close.iter().any(|c| c.ends_with(&format!(" mm from {}", name(s.0)))))).map(|s| name(s.0)).collect();
        out.push((format!("test points at least {least} mm from components higher than {tall} mm"), found(&bad), if points.is_empty() { none() } else { judge(&bad, &shapes, &open) }));
    }
    if let Some(most) = given.most {
        let bad: Vec<String> = stand.iter().filter_map(|s| given.heights.get(&s.0.reference).filter(|h| **h > most + 1e-6).map(|h| format!("{} is {h} mm high", name(s.0)))).collect();
        let words = if bad.is_empty() { format!("{} components", stand.len()) } else { bad.join("; ") };
        out.push((format!("components at most {most} mm high under the probe plate"), words, judge(&bad, &[], &unknown)));
    }
    out
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut file, mut opts, mut need) = (None, crate::cmd::Opts::default(), 100.0_f64);
    let (mut side, mut apart, mut clear) = (None, None, None);
    let (mut size, mut edge) = (None, None);
    let mut body = Bodies::default();
    let (mut table, mut tall, mut far): (Option<String>, Option<f64>, Option<f64>) = (None, None, None);
    let mm = |v: String| v.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.).ok_or(format!("\"{v}\" is not a distance in mm above 0"));
    while let Some(a) = args.next() {
        match a.as_str() {
            "--coverage" => need = crate::cmd::next(&a, &mut args)?.parse::<f64>().ok().filter(|v| *v >= 0. && *v <= 100.).ok_or("--coverage is a percentage from 0 to 100")?,
            "--probe" => side = Some(match crate::cmd::next(&a, &mut args)?.as_str() {
                "top" => false,
                "bottom" => true,
                _ => return Err("--probe is top or bottom".into()),
            }),
            "--min-apart" => apart = Some(mm(crate::cmd::next(&a, &mut args)?)?),
            "--min-size" => size = Some(mm(crate::cmd::next(&a, &mut args)?)?),
            "--min-edge" => edge = Some(mm(crate::cmd::next(&a, &mut args)?)?),
            "--min-body" => body.clear = Some(mm(crate::cmd::next(&a, &mut args)?)?),
            "--max-height" => body.most = Some(mm(crate::cmd::next(&a, &mut args)?)?),
            "--tall" => tall = Some(mm(crate::cmd::next(&a, &mut args)?)?),
            "--min-tall" => far = Some(mm(crate::cmd::next(&a, &mut args)?)?),
            "--heights" => table = Some(crate::cmd::next(&a, &mut args)?),
            "--min-clear" => clear = Some(mm(crate::cmd::next(&a, &mut args)?)?),
            _ if opts.take(&a, &mut args)? => {}
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ if file.is_none() => file = Some(a),
            _ => return Err(USAGE.into()),
        }
    }
    let Some(file) = file else { return Err(USAGE.into()) };
    body.tall = match (tall, far) {
        (Some(t), Some(f)) => Some((t, f)),
        (None, None) => None,
        _ => return Err("--tall and --min-tall are given together: how high, and how far away".into()),
    };
    let needs_heights = body.tall.is_some() || body.most.is_some();
    if (needs_heights || body.clear.is_some()) && side.is_none() {
        return Err("--probe top or --probe bottom is needed, to know which components stand in the way".into());
    }
    if needs_heights != table.is_some() {
        return Err("--heights goes with --tall and --min-tall, or with --max-height".into());
    }
    let board = crate::pcb::load(file.as_ref())?;
    let mut sources = vec![Source { name: board.name.clone(), sha256: quarter_report::sha256(&board.bytes) }];
    if let Some(t) = &table {
        let (all, bytes) = heights(t, &board)?;
        body.heights = all;
        sources.push(crate::cmd::source(t, &bytes));
    }
    let all = nets(&board);
    // A net with one pad joins nothing, so there is nothing to test on it.
    let connected: Vec<_> = all.iter().filter(|n| n.1 .0 > 1).collect();
    let without = sorted(connected.iter().filter(|n| n.1 .1.is_empty()).map(|n| n.0.clone()));
    let have = connected.len() - without.len();
    let percent = if connected.is_empty() { 0. } else { have as f64 * 100. / connected.len() as f64 };
    let mut verdicts = vec![];
    let mut add = |what: String, found: String, answer: Answer| verdicts.push(Verdict { place: vec!["Board".into()], what, value: None, found, least: None, most: None, unit: String::new(), answer });
    let answer = if connected.is_empty() {
        Answer::NotChecked("The board has no connected net.".into())
    } else if percent + 1e-9 >= need {
        Answer::Held
    } else {
        Answer::Crossed
    };
    add(format!("test points on at least {need} % of the connected nets"), format!("{have} of {} nets, {percent:.1} %", connected.len()), answer);
    for (what, found, answer) in probing(&board, side, apart, clear).into_iter().chain(metal(&board, side, size, edge)).chain(side.map_or(vec![], |bottom| bodies(&board, bottom, &body))) {
        add(what, found, answer);
    }
    let mut rows: Vec<(String, Vec<String>)> = connected.iter().map(|n| (n.0.clone(), n.1 .1.clone())).collect();
    rows.sort_by_key(|r| (!r.1.is_empty(), order(&r.0)));
    let r = Report {
        title: "Test points".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{}: {have} of {} connected nets have a test point.", board.name, connected.len()),
        places: vec!["What".into()],
        limits: verdicts.len(),
        verdicts,
        parts: vec![Part::Table(Table { title: "Test points by net".into(), head: vec!["Net".into(), "Test points".into()], rows: rows.iter().map(|r| vec![r.0.as_str().into(), r.1.join(" ").into()]).collect() })],
        sources,
        last_word: "Test points are found by their reference or footprint name. Probes on component pads and vias are not counted. The body of a component is its courtyard, looked at with --min-body, and its height is the one of your table, looked at with --tall and --max-height; a body that reaches over its courtyard, and leads that stand out on the other side, are not seen. Without these options the room around a test point is measured to pads only. The solder mask is looked at with --min-size only, and the board edge with --min-edge only.".into(),
        ..Report::default()
    };
    let mut words = format!("{}\n{}\n{}", r.headline(), r.summary, crate::cmd::points(&r));
    if !without.is_empty() {
        words += &format!("Nets without a test point: {}.\n", without.join(", "));
    }
    let json = json!({"headline": r.headline(), "exit_code": r.exit_code(), "connected": connected.len(), "with_test_point": have, "percent": percent, "without": without});
    opts.end(&r, &words, &json)
}
