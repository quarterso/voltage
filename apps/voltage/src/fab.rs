//! `voltage fab BOARD.kicad_pcb HOUSE.csv` (row 95): the board held against what the board house can make, what the assembly
//! house can place and what the test needs: DFM, DFA and DFT. Every limit comes from the houses, and none is built in.

use quarter_board::node::{parse, Node};
use quarter_report::{Answer, Verdict};

use crate::copper::{layers, on, track, Piece, Shape};
use crate::gerber::{drawing, holes, Hole};
use crate::pcb::{closes, pieces, turned, within, Edge, Pcb, Track, P};

pub const USAGE: &str = "usage: voltage fab BOARD.kicad_pcb HOUSE.csv [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         the review for fabrication, assembly and test before you order. HOUSE.csv: Rule,Value,From, with the numbers of your board house and assembly house, in mm. From says where a number is from. Rules: track width, clearance, annular ring, drill, hole to hole, copper to edge, part spacing (between courtyards) as the least; aspect ratio (thickness to drill), copper layers as the most; fiducials (on each side with SMD parts) and test point coverage (percent of the connected nets) as the least. A rule that is not in the table is Not checked. Fill the zones in KiCad and save before you run it; exit codes: 0 the board keeps every rule, 2 could not run, 3 it breaks one, 5 one was not checked";

/// The rule, the part of the review, and its unit.
const RULES: [(&str, &str, &str); 11] = [
    ("track width", "DFM", "mm"),
    ("clearance", "DFM", "mm"),
    ("annular ring", "DFM", "mm"),
    ("drill", "DFM", "mm"),
    ("hole to hole", "DFM", "mm"),
    ("copper to edge", "DFM", "mm"),
    ("aspect ratio", "DFM", ""),
    ("copper layers", "DFM", ""),
    ("part spacing", "DFA", "mm"),
    ("fiducials", "DFA", ""),
    ("test point coverage", "DFT", "%"),
];

/// What was measured: the number with the words of where it is, or why nobody can say. A doubt leaves a pass open.
struct Found {
    value: Option<f64>,
    place: String,
    doubt: Vec<String>,
}

impl Found {
    fn none(why: &str) -> Found {
        Found { value: None, place: String::new(), doubt: vec![why.into()] }
    }
}

fn least(all: impl Iterator<Item = (f64, String)>, doubt: Vec<String>) -> Found {
    match all.min_by(|a, b| a.0.total_cmp(&b.0)) {
        Some((v, place)) => Found { value: Some(v), place, doubt },
        None => Found { value: None, place: String::new(), doubt: if doubt.is_empty() { vec!["the board has none".into()] } else { doubt } },
    }
}

/// The least plated drill of the board.
pub(crate) fn smallest_drill(plated: &[Hole]) -> Option<f64> {
    plated.iter().map(|h| h.size.0.min(h.size.1)).min_by(f64::total_cmp)
}

fn one_net(a: &Piece, b: &Piece) -> bool {
    a.net == b.net && (!a.net.is_empty() || a.what == b.what)
}

/// The least distance between copper of two nets, as far as `within`, on any layer.
pub(crate) fn clearance(board: &Pcb, within: f64) -> (Option<(f64, String)>, bool) {
    let (mut best, mut guess): (Option<(f64, String)>, bool) = (None, false);
    for layer in layers(board) {
        let all = on(board, &layer);
        for (i, a) in all.iter().enumerate() {
            for b in all[i + 1..].iter().filter(|b| !one_net(a, b)) {
                let most = best.as_ref().map_or(within, |x| x.0);
                let Some((d, ..)) = a.shape.apart(&b.shape, most) else { continue };
                if a.shape.guess || b.shape.guess {
                    guess = true;
                } else if best.as_ref().map_or(true, |x| d < x.0) {
                    best = Some((d, format!("{} and {} on {layer}", a.what, b.what)));
                }
            }
        }
    }
    (best, guess)
}

/// A board without any copper, on which no distance can be wrong. Copper that is there and cannot be measured has its own words.
fn bare_of_copper(board: &Pcb) -> bool {
    doubts(board).is_empty() && layers(board).iter().all(|l| on(board, l).is_empty())
}

/// Why the copper in the file may not be all of it.
fn doubts(board: &Pcb) -> Vec<String> {
    let mut out = vec![];
    if !board.unfilled.is_empty() {
        out.push("a zone has no filled copper in the file".into());
    }
    if board.no_width > 0 {
        out.push(format!("{} tracks or vias have no width", board.no_width));
    }
    if board.copper_art > 0 {
        out.push(format!("{} drawings or texts on copper layers are not measured", board.copper_art));
    }
    out
}

fn at(p: P) -> String {
    format!("at {:.2}, {:.2}", p.0, p.1)
}

/// The ring of copper around every plated hole.
fn rings(board: &Pcb, vias: &[Hole]) -> Found {
    let mut doubt = vec![];
    let mut all = vec![];
    for f in &board.feet {
        for p in f.pads.iter().filter(|p| !p.unplated) {
            let Some((d, middle)) = p.drill else { continue };
            if p.more || p.shape == "custom" {
                doubt.push(format!("the copper of {} pad {} is not understood", f.reference, p.number));
                continue;
            }
            // A hole that is not in the middle of its pad has less copper on one side, along each side of the pad on its own.
            let off = turned((p.mid.0 - middle.0, p.mid.1 - middle.1), -p.turn);
            let ring = ((p.size.0 - d.0) / 2. - off.0.abs()).min((p.size.1 - d.1) / 2. - off.1.abs());
            all.push((ring, format!("{} pad {}", f.reference, p.number)));
        }
    }
    for (ring, via) in board.rings.iter().zip(vias) {
        all.push(((ring.2 - via.size.0) / 2., format!("a via {}", at(ring.1))));
    }
    least(all.into_iter(), doubt)
}

fn hole_shape(h: &Hole) -> Shape {
    let (w, l) = h.size;
    let half = if w > l { ((w - l) / 2., 0.) } else { (0., (l - w) / 2.) };
    let r = turned(half, h.turn);
    Shape { points: vec![(h.at.0 - r.0, h.at.1 - r.1), (h.at.0 + r.0, h.at.1 + r.1)], closed: false, radius: w.min(l) / 2., guess: false }
}

fn between_holes(all: &[&Hole]) -> Found {
    if all.len() < 2 {
        return Found::none(if all.is_empty() { "the board has none" } else { "the board has only one hole" });
    }
    let shapes: Vec<Shape> = all.iter().map(|h| hole_shape(h)).collect();
    let mut found = vec![];
    for (i, a) in shapes.iter().enumerate() {
        for (k, b) in shapes.iter().enumerate().skip(i + 1) {
            if let Some((d, ..)) = a.apart(b, 5.) {
                found.push((d, format!("{} and {}", at(all[i].at), at(all[k].at))));
            }
        }
    }
    if found.is_empty() {
        // Further apart than anybody asks.
        found.push((5., "every two holes, or more".into()));
    }
    least(found.into_iter(), vec![])
}

fn to_edge(board: &Pcb) -> Found {
    if board.edges.is_empty() || board.unknown_edges > 0 {
        return Found::none("the outline is missing or has shapes that are not understood");
    }
    if bare_of_copper(board) {
        return Found::none("the board has no copper");
    }
    let line = |from: P, mid: Option<P>, to: P| track(&Track { net: String::new(), layer: String::new(), width: 0., from, mid, to });
    let edges: Vec<Shape> = board.edges.iter().flat_map(|e| match *e {
        Edge::Line(a, b) => vec![line(a, None, b)],
        Edge::Arc(a, m, b) => vec![line(a, Some(m), b)],
        Edge::Circle(c, r) => vec![line((c.0 - r, c.1), Some((c.0, c.1 - r)), (c.0 + r, c.1)), line((c.0 + r, c.1), Some((c.0, c.1 + r)), (c.0 - r, c.1))],
    }).collect();
    let mut doubt = doubts(board);
    let outline = pieces(&board.edges);
    let closed = closes(&outline);
    let mut best = (5., "all copper, or more".to_string());
    for layer in layers(board) {
        for p in on(board, &layer) {
            // Copper beside the board is far from its edge too, and is no pass.
            if closed && p.shape.points.first().is_some_and(|q| !within(*q, &outline)) {
                best = (0., format!("{} on {layer}, outside the board", p.what));
                continue;
            }
            for e in &edges {
                if let Some((d, ..)) = p.shape.apart(e, best.0) {
                    if p.shape.guess {
                        doubt.push(format!("the copper of {} is not understood", p.what));
                    } else if d < best.0 {
                        best = (d, format!("{} on {layer}", p.what));
                    }
                }
            }
        }
    }
    doubt.dedup();
    least(std::iter::once(best), doubt)
}

/// The least distance between the courtyards of two parts on one side.
fn parts(root: &Node, board: &Pcb) -> Found {
    let mut doubt = vec![];
    let mut yards: Vec<(String, bool, Vec<Shape>)> = vec![];
    let feet = root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module"));
    for (n, f) in feet.zip(&board.feet) {
        if f.pads.is_empty() {
            continue;
        }
        let layer = if f.back { "B.CrtYd" } else { "F.CrtYd" };
        let place = |p: P| {
            let r = turned(p, f.turn);
            (f.at.0 + r.0, f.at.1 + r.1)
        };
        let mine: Vec<Option<Vec<Shape>>> = n.items().iter().filter(|x| x.name().starts_with("fp_") && x.one("layer").is_some_and(|l| l.at(1) == layer)).map(|x| drawing(x, &place)).collect();
        if mine.is_empty() || mine.iter().any(Option::is_none) {
            doubt.push(format!("{} has no courtyard that is understood", if f.reference.is_empty() { f.package.as_str() } else { f.reference.as_str() }));
            continue;
        }
        // The line of a courtyard has a width only to be seen: its middle is the courtyard.
        yards.push((f.reference.clone(), f.back, mine.into_iter().flatten().flatten().map(|s| Shape { radius: if s.points.len() == 1 { s.radius } else { 0. }, ..s }).collect()));
    }
    let room = |all: &[Shape]| all.iter().flat_map(|s| s.points.iter().map(move |p| (p, s.radius))).fold((f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY), |b, (p, r)| (b.0.min(p.0 - r), b.1.min(p.1 - r), b.2.max(p.0 + r), b.3.max(p.1 + r)));
    let mut best = (5., "every two parts, or more".to_string());
    for (i, a) in yards.iter().enumerate() {
        for b in yards[i + 1..].iter().filter(|b| b.1 == a.1) {
            for x in &a.2 {
                for y in &b.2 {
                    if let Some((d, ..)) = x.apart(y, best.0).filter(|d| d.0 < best.0) {
                        best = (d, format!("{} and {}", a.0, b.0));
                    }
                }
            }
            // One inside the other has room around it, and is still no place for a part.
            let (p, q) = (room(&a.2), room(&b.2));
            let inside = |p: &(f64, f64, f64, f64), q: &(f64, f64, f64, f64)| p.0 >= q.0 && p.1 >= q.1 && p.2 <= q.2 && p.3 <= q.3;
            if inside(&p, &q) || inside(&q, &p) {
                doubt.push(format!("{} and {} lie one inside the other", a.0, b.0));
            }
        }
    }
    if yards.len() < 2 && doubt.is_empty() {
        doubt.push("the board has fewer than two parts".into());
    }
    least(std::iter::once(best), doubt)
}

fn measure(rule: &str, limit: f64, root: &Node, board: &Pcb, plated: &[Hole], bare: &[Hole]) -> Found {
    let through = plated.len() - board.rings.len().min(plated.len());
    match rule {
        "track width" => least(board.tracks.iter().map(|t| (t.width, format!("{} on {}", at(t.from), t.layer))), if board.no_width > 0 { vec!["a track has no width".into()] } else { vec![] }),
        "clearance" if bare_of_copper(board) => Found::none("the board has no copper"),
        "clearance" => {
            let (best, guess) = clearance(board, limit);
            let mut doubt = doubts(board);
            if guess {
                doubt.push("copper that is not understood comes near other copper".into());
            }
            // Nothing nearer than the limit: the limit itself is what is known.
            let (v, place) = best.unwrap_or((limit, "every two nets, or more".into()));
            Found { value: Some(v), place, doubt }
        }
        "annular ring" => rings(board, &plated[through..]),
        "drill" => least(plated.iter().chain(bare).map(|h| (h.size.0.min(h.size.1), at(h.at))), vec![]),
        "hole to hole" => between_holes(&plated.iter().chain(bare).collect::<Vec<_>>()),
        "copper to edge" => to_edge(board),
        "aspect ratio" => match smallest_drill(plated) {
            _ if board.thickness <= 0. => Found::none("the board file has no thickness"),
            None => Found::none("the board has no plated hole"),
            Some(d) => Found { value: Some(board.thickness / d), place: format!("{} mm through a hole of {d} mm", board.thickness), doubt: vec![] },
        },
        "copper layers" => Found { value: Some(board.copper as f64), place: String::new(), doubt: vec![] },
        "part spacing" => parts(root, board),
        "fiducials" => {
            let count = |back: bool| board.feet.iter().filter(|f| f.back == back && f.package.to_lowercase().contains("fiducial")).count();
            let sides = [(false, "top"), (true, "bottom")].into_iter().filter(|(back, _)| board.feet.iter().any(|f| f.back == *back && f.has("smd") && !f.has("dnp") && !f.package.to_lowercase().contains("fiducial")));
            least(sides.map(|(back, word)| (count(back) as f64, format!("on the {word}"))), vec![])
        }
        _ => match crate::testpoints::coverage(board) {
            (0, _) => Found::none("the board has no connected net"),
            (all, have) => Found { value: Some(have as f64 * 100. / all as f64), place: format!("{have} of {all} nets"), doubt: vec![] },
        },
    }
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (files, _, opts) = crate::cmd::split(args.into_iter(), USAGE, &[])?;
    let [file, house] = files.as_slice() else { return Err(USAGE.into()) };
    let board = crate::pcb::load(file.as_ref())?;
    let raw = String::from_utf8(board.bytes.clone()).map_err(|_| format!("{file} is not UTF-8 text"))?;
    let root = parse(&raw).map_err(|e| format!("{file}: {e}"))?;
    let (plated, bare) = holes(&root, &board).map_err(|e| format!("{file}: {e}"))?;
    let table = crate::table::read(house, &["rule", "value", "from"], &["rule", "value", "from"])?;
    let mut given: Vec<(String, f64, String)> = vec![];
    for r in &table.rows {
        let rule = table.get(r, "rule").to_lowercase();
        if !RULES.iter().any(|x| x.0 == rule) {
            return Err(format!("{house}: \"{rule}\" is not one of {}", RULES.map(|x| x.0).join(", ")));
        }
        if given.iter().any(|g| g.0 == rule) {
            return Err(format!("{house}: {rule} has two rows"));
        }
        let v = crate::rows_b::needed(house, &rule, "Value", table.get(r, "value"))?;
        if v <= 0. {
            return Err(format!("{house}: {rule} has to be above 0"));
        }
        if v > 5. && RULES.iter().any(|x| x.0 == rule && x.2 == "mm") {
            return Err(format!("{house}: {rule} is over 5 mm, and distances are measured up to 5 mm only"));
        }
        given.push((rule, v, table.get(r, "from").to_string()));
    }
    let mut verdicts = vec![];
    let mut sources = vec![];
    for (rule, part, unit) in RULES {
        let blank = |why: String| Verdict { place: vec![part.into()], what: rule.into(), value: None, found: String::new(), least: None, most: None, unit: unit.into(), answer: Answer::NotChecked(why) };
        let Some((_, limit, from)) = given.iter().find(|g| g.0 == rule) else {
            verdicts.push(blank(format!("{house} has no number for it. Ask the house.")));
            continue;
        };
        if from.is_empty() {
            verdicts.push(blank("Nobody says where its number is from.".into()));
            continue;
        }
        sources.push(format!("{rule}: {from}\n"));
        let f = measure(rule, *limit, &root, &board, &plated, &bare);
        let most = matches!(rule, "aspect ratio" | "copper layers");
        let Some(v) = f.value else {
            verdicts.push(blank(format!("Not measured: {}.", f.doubt.join("; "))));
            continue;
        };
        let (lo, hi) = if most { (None, Some(*limit)) } else { (Some(*limit), None) };
        // The file has 6 digits behind the point: less than a millionth of a millimetre is no difference.
        let kept = if most { v <= limit + 1e-6 } else { v >= limit - 1e-6 };
        let answer = if !kept { Answer::Crossed } else if f.doubt.is_empty() { Answer::Held } else { Answer::NotChecked(format!("Not measured: {}.", f.doubt.iter().take(10).cloned().collect::<Vec<_>>().join("; "))) };
        let number = format!("{:.3}", v).trim_end_matches('0').trim_end_matches('.').to_string();
        let shown = format!("{number} {unit}");
        let found = if f.place.is_empty() { shown.trim_end().to_string() } else { format!("{}, {}", shown.trim_end(), f.place) };
        verdicts.push(Verdict { place: vec![part.into()], what: rule.into(), value: Some(v), found, least: lo, most: hi, unit: unit.into(), answer });
    }
    let mut r = crate::rows_b::report("Review for fabrication, assembly and test", &opts, format!("{}: {} parts, {} holes, {} copper layers.", board.name, board.feet.len(), plated.len() + bare.len(), board.copper), "Review", verdicts);
    r.sources = vec![crate::cmd::source(&board.name, &board.bytes), crate::cmd::source(house, &table.bytes)];
    r.how = vec!["The least distance between two shapes of copper, holes or courtyards, edge to edge, on every layer. 5 mm or more is not measured further.".into()];
    r.last_word = "Not in it: narrow necks of a zone, copper beside a hole without plating, solder mask (voltage mask), probe access (voltage testpoints), the height of parts, and how a panel is cut. The house has the last word on its own limits.".into();
    let words = format!("{}\n{}\n{}{}", r.headline(), r.summary, crate::cmd::lines(&r), sources.concat());
    let json = serde_json::json!({"headline": r.headline(), "exit_code": r.exit_code(), "rows": r.verdicts.iter().map(|v| serde_json::json!({"part": v.place.join(" "), "rule": v.what, "value": v.value, "found": v.found, "verdict": v.answer.word(), "why": v.answer.why()})).collect::<Vec<_>>()});
    opts.end(&r, &words, &json)
}
