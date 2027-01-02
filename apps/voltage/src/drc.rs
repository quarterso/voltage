//! `voltage drc BOARD RULES.csv` (row 80): the design rules of a board layout. Clearance between nets, track width, holes and their
//! rings, the board edge, parts that lie on each other, and nets that are not joined up.
//!
//! The rules are the ones of the person's board maker; none is built in, and a rule that is not given is Not checked. What is in the
//! file and is not understood (text on copper, a zone without its filled copper, a blind via) leaves its rule open.

use std::collections::{BTreeMap, BTreeSet};

use quarter_report::{Answer, Report};

use crate::cmd::{number, verdict};
use crate::copper::{layers, nearest, numbered, pad, Piece, Shape};
use crate::pcb::{closes, dist, pieces, to_polygon, turned, within, Pad, Pcb, P};

pub const USAGE: &str = "usage: voltage drc BOARD.kicad_pcb RULES.csv [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks the layout of a board against the rules of your board maker. RULES.csv: Rule,Least mm. The rules are clearance (copper of different nets), track (width), drill (hole diameter), ring (copper around a plated hole), hole to hole, and edge (copper to board edge). Without a table row a rule is not checked. Overlapping courtyards and nets that are not connected are always checked. Fill the zones in KiCad and save before you run it; exit codes: 0 every rule is kept, 2 could not run, 3 one is not, 5 something could not be checked";

const RULES: [&str; 6] = ["clearance", "track", "drill", "ring", "hole to hole", "edge"];
/// Millimetres that count as nothing.
const TOUCH: f64 = 1e-6;

fn some(all: &[String]) -> String {
    let more = all.len().saturating_sub(20);
    format!("{}{}", all[..all.len() - more].join("; "), if more > 0 { format!("; and {more} more") } else { String::new() })
}

/// How deep a point lies in the copper of a shape, below 0 outside of it.
fn depth(s: &Shape, p: P) -> f64 {
    let near = s.edges().iter().map(|e| dist(p, nearest(p, e.0, e.1))).fold(f64::INFINITY, f64::min);
    if s.closed && to_polygon(p, &s.points) == 0. { s.radius + near } else { s.radius - near }
}

/// The least copper around the hole of a pad; None when its shape is not understood.
fn ring(p: &Pad) -> Option<f64> {
    let (size, at) = p.drill?;
    let shapes = pad(p);
    if shapes.iter().any(|s| s.guess) {
        return None;
    }
    let (w, h) = (size.0 / 2., size.1 / 2.);
    let r = w.min(h);
    let mut least = f64::INFINITY;
    for k in 0..360 {
        let a = f64::from(k).to_radians();
        // On the rim of a round or a long hole.
        let q = (r * a.cos() + (w - r) * a.cos().signum(), r * a.sin() + (h - r) * a.sin().signum());
        let q = turned(q, p.turn);
        let deep = shapes.iter().map(|s| depth(s, (at.0 + q.0, at.1 + q.1))).fold(f64::NEG_INFINITY, f64::max);
        least = least.min(deep);
    }
    Some(least)
}

/// Sets of things that are joined.
pub(crate) struct Sets(pub(crate) Vec<usize>);

impl Sets {
    pub(crate) fn top(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    pub(crate) fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.top(a), self.top(b));
        self.0[a] = b;
    }
}

/// Whether two touching pieces are joined for certain: an end of one lies in the other, or one is a zone.
fn joined(a: &Piece, b: &Piece) -> bool {
    if a.shape.guess || b.shape.guess {
        return false;
    }
    let zone = |p: &Piece| p.what == "a zone";
    let ends = |p: &Piece| -> Vec<P> {
        if p.shape.closed {
            let n = p.shape.points.len() as f64;
            let sum = p.shape.points.iter().fold((0., 0.), |s, q| (s.0 + q.0, s.1 + q.1));
            vec![(sum.0 / n, sum.1 / n)]
        } else {
            p.shape.points.first().into_iter().chain(p.shape.points.last()).copied().collect()
        }
    };
    let lies = |p: &Piece, other: &Piece| ends(p).into_iter().any(|e| depth(&other.shape, e) > -TOUCH);
    zone(a) || zone(b) || lies(a, b) || lies(b, a)
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn rules(file: &str) -> Result<(BTreeMap<String, f64>, Vec<u8>), String> {
    let table = crate::table::read(file, &["rule", "least mm"], &["rule", "least mm"])?;
    let mut out = BTreeMap::new();
    for row in &table.rows {
        let rule = table.get(row, "rule").to_lowercase();
        if !RULES.contains(&rule.as_str()) {
            return Err(format!("{file}: \"{rule}\" is not one of {}", RULES.join(", ")));
        }
        let least = number(file, &rule, "Least mm", table.get(row, "least mm"))?.filter(|v| *v > 0.).ok_or_else(|| format!("{file}: {rule} needs a distance in mm above 0"))?;
        if out.insert(rule.clone(), least).is_some() {
            return Err(format!("{file}: {rule} is there twice"));
        }
    }
    Ok((out, table.bytes))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, _, opts) = crate::cmd::split(args, USAGE, &[])?;
    let [board_file, rules_file] = files.as_slice() else { return Err(USAGE.into()) };
    let board = crate::pcb::load(board_file.as_ref())?;
    let (rules, rule_bytes) = rules(rules_file)?;
    let verdicts = check(&board, &rules);
    let r = Report {
        title: "Design rules of the layout".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{}: {} parts, {} tracks, {} vias, against {rules_file}.", board.name, board.feet.len(), board.tracks.len(), board.vias.len()),
        places: vec!["Rule".into()],
        limits: verdicts.len(),
        verdicts,
        sources: vec![crate::cmd::source(&board.name, &board.bytes), crate::cmd::source(rules_file, &rule_bytes)],
        last_word: "Distances are from edge to edge in mm. Copper near a hole without plating, rules that hold for one net or one area only, the solder mask (voltage mask), distances for a voltage (voltage spacing) and silkscreen are not in this list. Run KiCad's DRC too before you order.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, "")
}

fn check(board: &Pcb, rules: &BTreeMap<String, f64>) -> Vec<quarter_report::Verdict> {
    let mut out = vec![];
    let mut say = |rule: &str, what: String, bad: Vec<String>, good: String, open: Vec<String>| {
        let answer = if !bad.is_empty() {
            Answer::Crossed
        } else if open.is_empty() {
            Answer::Held
        } else {
            Answer::NotChecked(format!("Not measured: {}.", some(&open)))
        };
        out.push(verdict(rule, what, if bad.is_empty() { good } else { some(&bad) }, answer));
    };
    let absent = |rule: &str| vec![format!("the table has no row for {rule}")];
    let least = |rule: &str| rules.get(rule).copied();
    // What is copper and is not in the shapes.
    let mut hidden: Vec<String> = vec![];
    if board.copper_art > 0 {
        hidden.push(format!("{} drawings or texts on copper layers", board.copper_art));
    }
    if board.no_width > 0 {
        hidden.push(format!("{} tracks or vias without a width in the file", board.no_width));
    }
    if !board.unfilled.is_empty() {
        hidden.push("a zone without filled copper in the file".into());
    }
    let nothing = board.feet.iter().all(|f| f.pads.is_empty()) && board.tracks.is_empty() && board.fills.is_empty();
    if nothing {
        hidden.push("the board has no copper".into());
    }

    let count = board.feet.iter().map(|f| f.pads.len()).sum::<usize>() + board.tracks.len() + board.rings.len() + board.fills.len();
    let (mut sure, mut loose) = (Sets((0..count).collect()), Sets((0..count).collect()));
    let gap = least("clearance");
    let (mut near, mut unsure): (BTreeSet<String>, BTreeSet<String>) = (BTreeSet::new(), BTreeSet::new());
    let edge_rule = least("edge");
    let outline = pieces(&board.edges);
    let (mut over, mut over_open): (BTreeSet<String>, BTreeSet<String>) = (BTreeSet::new(), BTreeSet::new());
    for layer in layers(board) {
        let mut all: Vec<(usize, Piece, (P, P))> = numbered(board, &layer).into_iter().map(|(k, p)| {
            let room = p.shape.room();
            (k, p, room)
        }).collect();
        // From left to right, so that each has to be held only against those that begin before it ends.
        all.sort_by(|a, b| a.2 .0 .0.total_cmp(&b.2 .0 .0));
        let reach = gap.unwrap_or(0.) + TOUCH;
        for (i, a) in all.iter().enumerate() {
            for b in all[i + 1..].iter().take_while(|b| b.2 .0 .0 <= a.2 .1 .0 + reach) {
                if a.0 == b.0 {
                    continue;
                }
                let one = a.1.net == b.1.net && !a.1.net.is_empty();
                let Some((d, at, _)) = a.1.shape.apart(&b.1.shape, reach) else { continue };
                if one {
                    if d <= TOUCH {
                        loose.join(a.0, b.0);
                        if joined(&a.1, &b.1) {
                            sure.join(a.0, b.0);
                        }
                    }
                    continue;
                }
                let Some(want) = gap else { continue };
                if d >= want - TOUCH {
                    continue;
                }
                let words = format!("{} ({}) and {} ({}) {}, {layer} at {:.2}, {:.2}", a.1.what, named(&a.1.net), b.1.what, named(&b.1.net), if d <= TOUCH { "touch".to_string() } else { format!("{d:.3} mm") }, at.0, at.1);
                // Pieces that both have no net may belong together.
                let free = a.1.net.is_empty() && b.1.net.is_empty() && [&a.1, &b.1].iter().any(|p| p.what.starts_with("a "));
                let tie = tied(board, &a.1) || tied(board, &b.1);
                if a.1.shape.guess || b.1.shape.guess || free || tie { unsure.insert(words) } else { near.insert(words) };
            }
            if let Some(want) = edge_rule {
                let d = outline.iter().filter_map(|l| a.1.shape.apart(&Shape { points: vec![l.0, l.1], ..Shape::default() }, want)).map(|x| x.0).fold(f64::INFINITY, f64::min);
                let outside = a.1.shape.points.first().is_some_and(|p| !within(*p, &outline));
                if d < want - TOUCH || outside {
                    let words = format!("{} on {layer} {}", a.1.what, if outside { "outside the board".to_string() } else { format!("{d:.3} mm") });
                    if a.1.shape.guess { over_open.insert(words) } else { over.insert(words) };
                }
            }
        }
    }
    let list = |s: BTreeSet<String>| s.into_iter().collect::<Vec<_>>();
    match gap {
        Some(g) => say("Clearance", format!("copper of different nets at least {g} mm apart"), list(near), "all layers".into(), hidden.iter().cloned().chain(list(unsure)).collect()),
        None => say("Clearance", "copper of different nets apart".into(), vec![], String::new(), absent("clearance")),
    }

    match least("track") {
        Some(w) => {
            let thin: BTreeSet<String> = board.tracks.iter().filter(|t| t.width > 0. && t.width < w - TOUCH).map(|t| format!("{} {} mm on {} at {:.2}, {:.2}", named(&t.net), t.width, t.layer, t.from.0, t.from.1)).collect();
            let mut open = vec![];
            if board.tracks.iter().any(|t| t.width <= 0.) {
                open.push("tracks without a width in the file".to_string());
            }
            if board.tracks.is_empty() {
                open.push("the board has no tracks".into());
            }
            say("Track width", format!("at least {w} mm"), list(thin), format!("{} tracks", board.tracks.len()), open);
        }
        None => say("Track width", "wide enough".into(), vec![], String::new(), absent("track")),
    }

    // Every hole: what it is of, its middle, its two sizes and turn, and the ring around it when it is plated.
    let mut holes: Vec<(String, P, P, f64)> = vec![];
    let (mut rings, mut ring_open, mut hole_open) = (vec![], vec![], vec![]);
    for f in &board.feet {
        for p in &f.pads {
            let what = format!("{} pad {}", f.reference, p.number);
            match p.drill {
                Some((size, at)) if size.0 > 0. && size.1 > 0. => {
                    holes.push((what.clone(), at, size, p.turn));
                    if !p.unplated {
                        match ring(p) {
                            Some(r) => rings.push((what, r)),
                            None => ring_open.push(format!("the ring of {what}, whose shape is not understood")),
                        }
                    }
                }
                _ if p.through || p.unplated => hole_open.push(format!("{what} has no hole size in the file")),
                _ => {}
            }
        }
    }
    for ((_, at, size, _), hole) in board.rings.iter().zip(&board.via_holes) {
        let what = format!("a via at {:.2}, {:.2}", at.0, at.1);
        if *hole > 0. {
            holes.push((what.clone(), *at, (*hole, *hole), 0.));
            if *size > 0. {
                rings.push((what, (size - hole) / 2.));
            } else {
                ring_open.push(format!("{what} has no size in the file"));
            }
        } else {
            hole_open.push(format!("{what} has no hole size in the file"));
        }
    }
    match least("drill") {
        Some(w) => say("Hole size", format!("at least {w} mm"), holes.iter().filter(|h| h.2 .0.min(h.2 .1) < w - TOUCH).map(|h| format!("{} {} mm", h.0, h.2 .0.min(h.2 .1))).collect(), format!("{} holes", holes.len()), hole_open.clone()),
        None => say("Hole size", "large enough".into(), vec![], String::new(), absent("drill")),
    }
    match least("ring") {
        Some(w) => say("Copper ring", format!("at least {w} mm around plated holes"), rings.iter().filter(|r| r.1 < w - TOUCH).map(|r| format!("{} {:.3} mm", r.0, r.1)).collect(), format!("{} plated holes", rings.len()), ring_open.into_iter().chain(hole_open.iter().cloned()).collect()),
        None => say("Copper ring", "wide enough around plated holes".into(), vec![], String::new(), absent("ring")),
    }
    match least("hole to hole") {
        Some(w) => {
            let mut all: Vec<(&String, Shape)> = holes.iter().map(|(what, at, size, turn)| {
                let r = size.0.min(size.1) / 2.;
                let half = turned((size.0 / 2. - r, size.1 / 2. - r), *turn);
                (what, Shape { points: vec![(at.0 - half.0, at.1 - half.1), (at.0 + half.0, at.1 + half.1)], radius: r, ..Shape::default() })
            }).collect();
            all.sort_by(|a, b| a.1.room().0 .0.total_cmp(&b.1.room().0 .0));
            let mut bad = vec![];
            for (i, a) in all.iter().enumerate() {
                let end = a.1.room().1 .0 + w;
                for b in all[i + 1..].iter().take_while(|b| b.1.room().0 .0 <= end) {
                    if let Some((d, ..)) = a.1.apart(&b.1, w).filter(|d| d.0 < w - TOUCH) {
                        bad.push(format!("{} and {} {d:.3} mm", a.0, b.0));
                    }
                }
            }
            say("Hole to hole", format!("at least {w} mm"), bad, format!("{} holes", all.len()), hole_open);
        }
        None => say("Hole to hole", "far enough apart".into(), vec![], String::new(), absent("hole to hole")),
    }

    let mut frame: Vec<String> = vec![];
    if board.unknown_edges > 0 {
        frame.push(format!("{} shapes of the outline", board.unknown_edges));
    }
    if !closes(&outline) {
        frame.push(if outline.is_empty() { "the board has no outline".into() } else { "the outline is not closed".to_string() });
    }
    match edge_rule {
        // Without a closed outline nothing is known to be outside of it.
        Some(w) if frame.is_empty() => say("Board edge", format!("copper at least {w} mm from it"), list(over), "all layers".into(), hidden.iter().cloned().chain(list(over_open)).collect()),
        Some(w) => say("Board edge", format!("copper at least {w} mm from it"), vec![], String::new(), frame),
        None => say("Board edge", "copper far enough from it".into(), vec![], String::new(), absent("edge")),
    }

    let (bad, open) = overlaps(board);
    say("Courtyards", "parts do not overlap".into(), bad, format!("{} parts", board.feet.len()), open);

    // Every pad of a net is joined to the others by copper.
    let mut pads: BTreeMap<&str, Vec<(usize, String)>> = BTreeMap::new();
    let mut k = 0;
    for f in &board.feet {
        for p in &f.pads {
            if !p.net.is_empty() && !p.unplated && (p.front || p.back || p.through) {
                pads.entry(p.net.as_str()).or_default().push((k, format!("{} pad {}", f.reference, p.number)));
            }
            k += 1;
        }
    }
    let (mut apart, mut doubt, mut nets) = (vec![], vec![], 0);
    for (net, all) in pads.iter().filter(|n| n.1.len() > 1) {
        nets += 1;
        let first = all[0].0;
        let off = |s: &mut Sets| all.iter().find(|p| s.top(p.0) != s.top(first)).map(|p| p.1.clone());
        if let Some(who) = off(&mut loose) {
            let words = format!("{net}: {} and {who}", all[0].1);
            if board.unfilled.contains(*net) { doubt.push(format!("{words}, whose zone is not filled")) } else { apart.push(words) }
        } else if let Some(who) = off(&mut sure) {
            doubt.push(format!("{net}: {} and {who} only touch at the side of a track, or by a via that does not go through", all[0].1));
        }
    }
    if board.copper_art > 0 && !apart.is_empty() {
        doubt.append(&mut apart);
    }
    if nets == 0 {
        doubt.push("the board has no net of two pads".into());
    }
    say("Connections", "every net is connected".into(), apart, format!("{nets} nets"), doubt);
    out
}

pub(crate) fn named(net: &str) -> &str {
    if net.is_empty() { "no net" } else { net }
}

/// A pad of a net tie joins two nets on purpose.
fn tied(board: &Pcb, p: &Piece) -> bool {
    p.what.split_once(" pad ").is_some_and(|(r, _)| board.feet.iter().any(|f| f.reference == r && f.package.to_ascii_lowercase().contains("nettie")))
}

/// Parts whose courtyards overlap, and the parts that have none that can be used.
pub(crate) fn overlaps(board: &Pcb) -> (Vec<String>, Vec<String>) {
    let (mut bad, mut open) = (vec![], vec![]);
    let mut all: Vec<(&str, bool, Vec<(P, P)>)> = vec![];
    for f in &board.feet {
        let sides = [(false, pieces(&f.court.0)), (true, pieces(&f.court.1))];
        if f.odd_court > 0 || sides.iter().all(|s| s.1.is_empty()) || sides.iter().any(|s| !s.1.is_empty() && !closes(&s.1)) {
            open.push(format!("{} has no closed courtyard", f.reference));
            continue;
        }
        all.extend(sides.into_iter().filter(|s| !s.1.is_empty()).map(|(back, lines)| (f.reference.as_str(), back, lines)));
    }
    let boxed = |l: &[(P, P)]| l.iter().flat_map(|x| [x.0, x.1]).fold((f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)));
    for (i, a) in all.iter().enumerate() {
        let r = boxed(&a.2);
        for b in all[i + 1..].iter().filter(|b| b.1 == a.1) {
            let s = boxed(&b.2);
            // Courtyards may share a line.
            let slack = 1e-4;
            if r.0 >= s.2 - slack || s.0 >= r.2 - slack || r.1 >= s.3 - slack || s.1 >= r.3 - slack {
                continue;
            }
            if meet(&a.2, &b.2) {
                bad.push(format!("{} and {}", a.0, b.0));
            }
        }
    }
    (bad, open)
}

/// Whether two closed outlines share some area: a point just beside a line of one, on its inner side, lies in the other.
fn meet(a: &[(P, P)], b: &[(P, P)]) -> bool {
    let into = |own: &[(P, P)], other: &[(P, P)]| {
        own.iter().any(|(p, q)| {
            let long = dist(*p, *q);
            if long < 1e-9 {
                return false;
            }
            let off = (-(q.1 - p.1) / long * 1e-4, (q.0 - p.0) / long * 1e-4);
            // Where the lines of the other cross this one, and between those places it is all in or all out.
            let mut cuts = vec![0., 1.];
            for (c, d) in other {
                if let Some(x) = crate::copper::crossing(*p, *q, *c, *d) {
                    cuts.push(dist(*p, x) / long);
                }
            }
            cuts.sort_by(f64::total_cmp);
            cuts.windows(2).filter(|w| (w[1] - w[0]) * long > 2e-4).any(|w| {
                let t = (w[0] + w[1]) / 2.;
                let m = (p.0 + t * (q.0 - p.0), p.1 + t * (q.1 - p.1));
                [1f64, -1.].iter().any(|s| {
                    let e = (m.0 + s * off.0, m.1 + s * off.1);
                    within(e, own) && within(e, other)
                })
            })
        })
    };
    into(a, b) || into(b, a)
}
