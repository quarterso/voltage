//! `voltage spacing BOARD PAIRS.csv RULES.csv` (row 23): the clearance and the creepage between nets of a board, against what a
//! standard asks for their voltage. The rules are the ones of the person's standard; none is built in.
//!
//! Clearance is the shortest way through air, creepage the shortest way along the surface. On one side of a flat board both are
//! the straight line, unless a slot lies in it: then the way along the surface goes around it (`around`), when the slot is as wide
//! as the standard asks of a groove that counts.

use std::collections::BTreeSet;

use quarter_report::{Answer, Part, Report, Table};

use crate::cmd::{number, verdict};
use crate::around::{along, over, slots, Slots, CHORDS};
use crate::copper::{crossing, layers, on, Piece, Shape};
use crate::pcb::{dist, net_named, Edge, Pcb, P};

pub const USAGE: &str = "usage: voltage spacing BOARD.kicad_pcb PAIRS.csv RULES.csv [--groove MM] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         clearance and creepage between nets for their voltage. PAIRS.csv: Net A,Net B,Volts, the working or peak voltage between them as your standard counts it. More nets stand in one cell with spaces between them, and * under Net B is every other net. RULES.csv: Up to V,Clearance mm,Creepage mm, from your standard, for its pollution degree, material group and altitude. The row with the least voltage that is enough counts. --groove is the least width of a slot that your standard counts for creepage, 1 mm for example: the way then goes around such a slot; without it no slot counts. Fill the zones in KiCad and save before you run it; exit codes: 0 every pair is far enough apart, 2 could not run, 3 one is too near, 5 one could not be checked";

struct Rule {
    volts: f64,
    clearance: f64,
    creepage: f64,
}

/// The least distance on a layer, and where.
struct Near {
    mm: f64,
    layer: String,
    words: String,
    from: P,
    to: P,
    guess: bool,
}

/// Whether a slot, a cut in the outline or a hole without plating lies between two points.
fn parted(board: &Pcb, a: P, b: P) -> bool {
    let edge = board.edges.iter().any(|e| match *e {
        Edge::Line(c, d) => crossing(a, b, c, d).is_some(),
        // Two chords are enough to say that something is there.
        Edge::Arc(c, m, d) => crossing(a, b, c, m).is_some() || crossing(a, b, m, d).is_some(),
        // It crosses the circle when it comes inside and one end is outside: all of a round board lies inside its outline.
        Edge::Circle(c, r) => crate::pcb::to_polygon(c, &[a, b]) < r && dist(a, c).max(dist(b, c)) > r,
    });
    edge || board.feet.iter().flat_map(|f| &f.pads).filter(|p| p.unplated).filter_map(|p| p.drill).any(|(size, at)| crate::pcb::to_polygon(at, &[a, b]) < size.0.max(size.1) / 2.)
}

fn nearest(board: &Pcb, a: &BTreeSet<String>, b: Option<&BTreeSet<String>>, layer: &str) -> Option<Near> {
    let all = on(board, layer);
    let mine: Vec<&Piece> = all.iter().filter(|p| a.contains(&p.net)).collect();
    let others: Vec<&Piece> = all.iter().filter(|p| !a.contains(&p.net) && b.map_or(true, |b| b.contains(&p.net))).collect();
    let mut best: Option<Near> = None;
    for x in &mine {
        for y in &others {
            let most = best.as_ref().map_or(f64::INFINITY, |n| n.mm);
            if let Some((mm, from, to)) = x.shape.apart(&y.shape, most).filter(|d| d.0 < most) {
                let of = |p: &Piece| if p.net.is_empty() { format!("{} (no net)", p.what) } else { format!("{} ({})", p.what, p.net) };
                best = Some(Near { mm, layer: layer.into(), words: format!("{} and {}", of(x), of(y)), from, to, guess: x.shape.guess || y.shape.guess });
            }
        }
    }
    best
}

/// The copper of one of the two sides of a pair on a layer: of the nets `a`, or of the others that it is held against.
fn copper(board: &Pcb, a: &BTreeSet<String>, b: Option<&BTreeSet<String>>, layer: &str, first: bool) -> Vec<Shape> {
    let of = |p: &Piece| if first { a.contains(&p.net) } else { !a.contains(&p.net) && b.map_or(true, |b| b.contains(&p.net)) };
    on(board, layer).into_iter().filter(|p| of(p)).map(|p| p.shape).collect()
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--groove"])?;
    let [board_file, pairs_file, rules_file] = files.as_slice() else { return Err(USAGE.into()) };
    let board = crate::pcb::load(board_file.as_ref())?;
    let groove = match own.get("--groove") {
        Some(v) => Some(v.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.).ok_or("--groove is a width in mm above 0")?),
        None => None,
    };
    let cuts = groove.map_or_else(Slots::default, |g| slots(&board, g));
    let table = crate::table::read(rules_file, &["up to v", "clearance mm", "creepage mm"], &["up to v", "clearance mm", "creepage mm"])?;
    let mut rules: Vec<Rule> = vec![];
    for (i, row) in table.rows.iter().enumerate() {
        let name = format!("row {}", i + 2);
        let cell = |c: &str| number(rules_file, &name, c, table.get(row, c))?.filter(|v| *v > 0.).ok_or_else(|| format!("{rules_file}: {name}: {c} has to be above 0"));
        let r = Rule { volts: cell("up to v")?, clearance: cell("clearance mm")?, creepage: cell("creepage mm")? };
        if r.creepage < r.clearance {
            return Err(format!("{rules_file}: {name}: creepage is never less than clearance"));
        }
        if rules.last().is_some_and(|o| o.volts >= r.volts || o.clearance > r.clearance || o.creepage > r.creepage) {
            return Err(format!("{rules_file}: {name}: voltages and distances have to rise from row to row"));
        }
        rules.push(r);
    }
    let pairs = crate::table::read(pairs_file, &["net a", "net b", "volts"], &["net a", "net b", "volts"])?;
    let mut names: BTreeSet<String> = board.feet.iter().flat_map(|f| &f.pads).map(|p| p.net.clone()).filter(|n| !n.is_empty()).collect();
    names.extend(board.tracks.iter().map(|t| t.net.clone()).chain(board.zoned.iter().cloned()).filter(|n| !n.is_empty()));
    let mut verdicts = vec![];
    let mut rows = vec![];
    for row in &pairs.rows {
        let (one, two) = (pairs.get(row, "net a"), pairs.get(row, "net b"));
        let place = format!("{one} to {two}");
        let volts = number(pairs_file, &place, "volts", pairs.get(row, "volts"))?.filter(|v| *v >= 0.).ok_or_else(|| format!("{pairs_file}: {place}: Volts has to be 0 or more"))?;
        let nets = |cell: &str| -> Result<BTreeSet<String>, String> {
            let all = cell.split_whitespace().map(|n| net_named(&names, n).cloned()).collect::<Result<BTreeSet<_>, _>>().map_err(|e| format!("{pairs_file}: {e}"))?;
            if all.is_empty() { Err(format!("{pairs_file}: a row has an empty net")) } else { Ok(all) }
        };
        let a = nets(one)?;
        let b = if two == "*" { None } else { Some(nets(two)?) };
        if b.as_ref().is_some_and(|b| !a.is_disjoint(b)) {
            return Err(format!("{pairs_file}: {place}: one net is on both sides"));
        }
        let Some(rule) = rules.iter().find(|r| r.volts >= volts) else {
            verdicts.push(verdict(&place, format!("clearance and creepage for {volts} V"), "", Answer::NotChecked(format!("{rules_file} ends below {volts} V."))));
            continue;
        };
        let found: Vec<Near> = layers(&board).iter().filter_map(|l| nearest(&board, &a, b.as_ref(), l)).collect();
        let least = |outer: bool| found.iter().filter(|n| !outer || n.layer == "F.Cu" || n.layer == "B.Cu").min_by(|x, y| x.mm.total_cmp(&y.mm));
        // Why a distance may be shorter on the real board than in the file.
        let empty: Vec<&String> = board.unfilled.iter().filter(|n| a.contains(*n) || b.as_ref().map_or(true, |b| b.contains(*n))).collect();
        let strange = board.feet.iter().find_map(|f| f.pads.iter().find(|p| p.more && !p.reach.is_finite() && (a.contains(&p.net) || b.as_ref().map_or(true, |b| b.contains(&p.net)))).map(|p| format!("{} pad {}", f.reference, p.number)));
        let doubt = if let Some(pad) = strange {
            Some(format!("The shape of {pad} is not understood, so how near its copper comes is not known."))
        } else if !empty.is_empty() {
            Some(format!("A zone on {} has no filled copper in the file. Fill the zones in KiCad and save.", empty.iter().map(|n| if n.is_empty() { "no net" } else { n.as_str() }).collect::<Vec<_>>().join(", ")))
        } else if board.no_width > 0 {
            Some(format!("{} tracks or vias have no width in the file.", board.no_width))
        } else if board.copper_art > 0 {
            Some(format!("{} drawings or texts on copper layers have no net, and are not measured.", board.copper_art))
        } else {
            None
        };
        // From copper on one side over an edge or through a hole to the other side: whether there is any on opposite sides, and
        // why that way may be too short.
        let across = |cuts: &Slots, need: f64| -> Result<(bool, Option<String>), String> {
            let mut faces = false;
            for (one, other) in [("F.Cu", "B.Cu"), ("B.Cu", "F.Cu")] {
                let (x, y) = (copper(&board, &a, b.as_ref(), one, true), copper(&board, &a, b.as_ref(), other, false));
                if x.is_empty() || y.is_empty() {
                    continue;
                }
                faces = true;
                if board.edges.is_empty() || board.unknown_edges > 0 {
                    return Ok((true, Some("The outline of the board is not in the file or not understood, so how long the way over its edge to the other side is, is not known.".into())));
                }
                if let Some((mm, at)) = over(&board, &x.iter().collect::<Vec<_>>(), &y.iter().collect::<Vec<_>>(), cuts, need - 1e-6)? {
                    return Ok((true, Some(format!("Over the edge or hole near {:.2}, {:.2} to the other side the way may be as short as {mm:.3} mm{}.", at.0, at.1, if board.thickness > 0. { "" } else { ", and the file does not say how thick the board is" }))));
                }
            }
            Ok((faces, None))
        };
        // Through air no slot is in the way.
        let none = Slots::default();
        for (what, need, outer) in [("clearance", rule.clearance, false), ("creepage", rule.creepage, true)] {
            let asked = format!("{what} for {volts} V, at least {need} mm");
            let Some(n) = least(outer) else {
                // On opposite sides only, the way over the edges and through the holes is all there is.
                let (words, answer) = match across(if outer { &cuts } else { &none }, need)? {
                    (false, _) => (String::new(), Answer::NotChecked("One of the two has no copper on an outer side, and they share no layer.".into())),
                    (true, Some(why)) => (String::new(), Answer::NotChecked(why)),
                    (true, None) => ("on opposite sides, and far enough over every edge and hole".to_string(), doubt.clone().map_or(Answer::Held, Answer::NotChecked)),
                };
                verdicts.push(verdict(&place, asked, words, answer));
                continue;
            };
            let mut words = format!("{:.3} mm on {}, {}", n.mm, n.layer, n.words);
            let enough = |mm: f64| mm >= need - 1e-6;
            let mut answer = if enough(n.mm) {
                Answer::Held
            } else if n.guess {
                Answer::NotChecked(format!("It reads {:.3} mm, and one of the shapes is not understood or is a via that does not go through.", n.mm))
            } else if !outer || !parted(&board, n.from, n.to) {
                Answer::Crossed
            } else if groove.is_none() {
                Answer::NotChecked(format!("The straight line is {:.3} mm, and a slot, an edge or a hole lies in it. Give --groove, the least width of a slot that your standard counts, to work out the way around it.", n.mm))
            } else {
                // Every outer side on which the straight line is too short, around its slots.
                let (mut low, mut real) = (f64::INFINITY, f64::INFINITY);
                for f in found.iter().filter(|f| (f.layer == "F.Cu" || f.layer == "B.Cu") && !enough(f.mm)) {
                    let (x, y) = (copper(&board, &a, b.as_ref(), &f.layer, true), copper(&board, &a, b.as_ref(), &f.layer, false));
                    let way = along(&x.iter().collect::<Vec<_>>(), &y.iter().collect::<Vec<_>>(), &cuts, need * 3.)?;
                    low = low.min(way.0);
                    real = real.min(way.1);
                }
                if enough(low) {
                    words = format!("at least {low:.3} mm around a slot, {words} in a straight line");
                    Answer::Held
                } else if real * CHORDS < need - 1e-6 && board.unknown_edges == 0 {
                    words = format!("{real:.3} mm around a slot, {words} in a straight line");
                    Answer::Crossed
                } else {
                    Answer::NotChecked(format!("The straight line is {:.3} mm, and a slot, an edge or a hole lies in it. The way around counts for {low:.3} mm at least, and how much more is not known: the slot is narrower than --groove, has a dent, is open to the edge of the board, or is just long enough.", n.mm))
                }
            };
            if answer == Answer::Held {
                if let (_, Some(why)) = across(if outer { &cuts } else { &none }, need)? {
                    answer = Answer::NotChecked(why);
                }
            }
            if answer == Answer::Held {
                answer = doubt.clone().map_or(Answer::Held, Answer::NotChecked);
            }
            verdicts.push(verdict(&place, asked, words, answer));
        }
        for n in &found {
            rows.push(vec![place.as_str().into(), n.layer.as_str().into(), format!("{:.3}", n.mm).into(), format!("{:.2}, {:.2}", (n.from.0 + n.to.0) / 2., (n.from.1 + n.to.1) / 2.).into(), n.words.as_str().into()]);
        }
    }
    let r = Report {
        title: "Clearance and creepage".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} pairs of nets on {}, against {rules_file}.", pairs.rows.len(), board.name),
        places: vec!["Nets".into()],
        limits: verdicts.len(),
        verdicts,
        parts: vec![Part::Table(Table { title: "The nearest copper on each layer".into(), head: ["Nets", "Layer", "mm", "At (mm)", "Between"].map(String::from).into(), rows })],
        sources: vec![crate::cmd::source(&board.name, &board.bytes), crate::cmd::source(pairs_file, &pairs.bytes), crate::cmd::source(rules_file, &table.bytes)],
        last_word: "Only the copper of the board is measured, as if the solder mask insulated nothing. Not looked at: the leads and bodies of parts, screws and the case, a groove that does not go through the board, other metal between the two nets, the insulation between layers, and tolerances of the maker.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, "")
}
