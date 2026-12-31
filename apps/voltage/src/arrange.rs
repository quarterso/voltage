//! `voltage arrange BOARD PLACES.csv --to NEW.kicad_pcb` (row 77): the components of a board go to the places of a table, and the result is
//! judged: courtyards that overlap, parts over the board edge, and parts that have to be near a pin.
//!
//! Only the footprints that the table names are changed in the file: their place, their angle, and their side (`flip.rs`).

use std::collections::{BTreeMap, BTreeSet};

use quarter_board::node::{parse, Node};
use quarter_report::{Answer, Report};

use crate::block::{cut, Cuts};
use crate::cmd::{number, verdict};
use crate::pcb::{closes, dist, pieces, within, Foot, Pcb, P};

pub const USAGE: &str = "usage: voltage arrange BOARD.kicad_pcb PLACES.csv [--to NEW.kicad_pcb] [--edge MM] [--json] [--force]\n         places components and judges the placement. PLACES.csv: Reference and any of X mm,Y mm,Turn,Side,Near,Within mm. X and Y are the place of the footprint as KiCad shows it, Turn its angle in degrees; an empty cell stays as it is. Side is top or bottom: a component on the other side is mirrored to it, as F does in KiCad, and with an empty Turn its angle a becomes -a. Near is a pin (U1.8) that a pad of the component on the same net has to be near, Within how near in mm, from middle to middle. --edge is the least distance of a courtyard from the board edge. Without --to nothing is written and the board is judged as it is; exit codes: 0 the placement is good, 2 not done, 3 parts overlap, are off the board or too far away, 5 something could not be checked";

struct Place {
    at: Option<P>,
    turn: Option<f64>,
    back: Option<bool>,
    near: Option<(String, f64)>,
}

fn places(file: &str) -> Result<(BTreeMap<String, Place>, Vec<u8>), String> {
    let table = crate::table::read(file, &["reference", "x mm", "y mm", "turn", "side", "near", "within mm"], &["reference"])?;
    let mut out = BTreeMap::new();
    for r in &table.rows {
        let name = table.get(r, "reference").to_string();
        let cell = |c: &str| number(file, &name, c, table.get(r, c));
        let at = match (cell("x mm")?, cell("y mm")?) {
            (Some(x), Some(y)) => Some((x, y)),
            (None, None) => None,
            _ => return Err(format!("{file}: {name} has X or Y, and both are needed")),
        };
        let turn = cell("turn")?;
        if turn.is_some_and(|t| t.abs() > 360.) || at.is_some_and(|p| p.0.abs() > 5000. || p.1.abs() > 5000.) {
            return Err(format!("{file}: {name} is turned by more than 360 degrees or is more than 5 m away"));
        }
        let back = match table.get(r, "side").to_lowercase().as_str() {
            "" => None,
            "top" => Some(false),
            "bottom" => Some(true),
            s => return Err(format!("{file}: {name}: the side \"{s}\" is neither top nor bottom")),
        };
        let near = match (table.get(r, "near"), cell("within mm")?) {
            ("", None) => None,
            (pin, Some(mm)) if pin.contains('.') && mm > 0. => Some((pin.to_string(), mm)),
            _ => return Err(format!("{file}: {name}: Near is a pin such as U1.8, and Within mm has to be above 0")),
        };
        if name.is_empty() || out.insert(name.clone(), Place { at, turn, back, near }).is_some() {
            return Err(format!("{file}: a row has no reference, or {name} is there twice"));
        }
    }
    Ok((out, table.bytes))
}

/// A number as KiCad writes it: at most six places behind the point.
pub(crate) fn short(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn reference(f: &Node) -> String {
    f.all("property").find(|p| p.at(1) == "Reference").map(|p| p.at(2).to_string()).or_else(|| f.all("fp_text").find(|t| t.at(1) == "reference").map(|t| t.at(2).to_string())).unwrap_or_default()
}

/// The angle of an "(at x y angle)" changed by so much, from 0 to 360.
pub(crate) fn turned(at: &Node, by: f64, cuts: &mut Cuts) -> Result<(), String> {
    let old = match at.at(3) {
        "" | "unlocked" => 0.,
        a => a.parse::<f64>().map_err(|_| format!("an angle of the board is not a number: {a}"))?,
    };
    let new = short((old + by).rem_euclid(360.));
    match at.items().get(3).filter(|_| at.at(3) != "unlocked") {
        Some(n) => cuts.push((n.place(), new)),
        None => {
            let end = at.items()[2].place().end;
            cuts.push((end..end, format!(" {new}")));
        }
    }
    Ok(())
}

/// Where a component goes: its place, its angle, and whether it changes its side.
fn goal(p: &Place, foot: &Foot) -> (P, f64, bool) {
    let flips = p.back.is_some_and(|b| b != foot.back);
    (p.at.unwrap_or(foot.at), p.turn.unwrap_or(if flips { -foot.turn } else { foot.turn }), flips)
}

/// Whether KiCad keeps this from being changed by accident.
pub(crate) fn is_locked(n: &Node) -> bool {
    n.items().iter().any(|i| i.is_word("locked")) || n.one("locked").is_some_and(|l| l.at(1) != "no")
}

/// The changes that bring one footprint to a place, an angle and, with `flips`, to the other side of the board.
pub(crate) fn put(f: &Node, foot: &Foot, to: P, turn: f64, flips: bool, cuts: &mut Cuts) -> Result<(), String> {
    let name = reference(f);
    let at = f.one("at").ok_or_else(|| format!("{name} has no place in the file"))?;
    let by = (turn - foot.turn).rem_euclid(360.);
    if is_locked(f) {
        return Err(format!("{name} is locked on the board. Unlock it in KiCad first"));
    }
    if f.one("zone").is_some() {
        return Err(format!("{name} has a zone or a keepout area of its own, which Voltage does not move. Move it in KiCad"));
    }
    for (k, v) in [(1, to.0), (2, to.1)] {
        cuts.push((at.items().get(k).ok_or("a place has no number")?.place(), short(v)));
    }
    if by != 0. {
        turned(at, by, cuts)?;
    }
    if flips {
        crate::flip::flip(f, (foot.turn, turn), cuts).map_err(|e| format!("{name} has {e}, which Voltage does not mirror. Change its side in KiCad (F)"))?;
    } else if by != 0. {
        // The angles of pads and texts in the file are those on the board.
        for n in f.items().iter().filter(|n| matches!(n.name(), "pad" | "fp_text" | "property" | "fp_text_box")) {
            if let Some(a) = n.one("at") {
                turned(a, by, cuts)?;
            }
        }
    }
    Ok(())
}

/// The board with its components at their new places.
fn arrange(text: &str, board: &Pcb, places: &BTreeMap<String, Place>) -> Result<(String, Vec<String>), String> {
    let root = parse(text)?;
    let mut cuts: Cuts = vec![];
    let mut moved = vec![];
    for (f, foot) in root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module")).zip(&board.feet) {
        let name = reference(f);
        let Some(p) = places.get(&name) else { continue };
        let (to, turn, flips) = goal(p, foot);
        let by = (turn - foot.turn).rem_euclid(360.);
        if !flips && dist(to, foot.at) < 1e-9 && by.abs() < 1e-9 {
            continue;
        }
        put(f, foot, to, turn, flips, &mut cuts)?;
        moved.push(name);
    }
    Ok((cut(text, cuts), moved))
}

/// Whether two lines cross in the middle of both. Lines that only touch do not.
pub(crate) fn through(a: (P, P), b: (P, P)) -> bool {
    let side = |l: (P, P), p: P| (l.1 .0 - l.0 .0) * (p.1 - l.0 .1) - (l.1 .1 - l.0 .1) * (p.0 - l.0 .0);
    let apart = |x: f64, y: f64| x.min(y) < -1e-6 && x.max(y) > 1e-6;
    apart(side(a, b.0), side(a, b.1)) && apart(side(b, a.0), side(b, a.1))
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut files, mut to, mut edge, mut opts) = (vec![], None, None, crate::cmd::Opts::default());
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = Some(crate::cmd::next(&a, &mut args)?),
            "--edge" => edge = Some(crate::cmd::next(&a, &mut args)?.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.).ok_or("--edge is a distance in mm")?),
            "--json" => opts.json = true,
            "--force" => opts.force = true,
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ => files.push(a),
        }
    }
    let [file, places_file] = files.as_slice() else { return Err(USAGE.into()) };
    if to.as_ref().is_some_and(|t| !t.ends_with(".kicad_pcb")) {
        return Err("--to is the name of a new board, which ends with .kicad_pcb".into());
    }
    let old = crate::pcb::load(file.as_ref())?;
    let (places, bytes) = places(places_file)?;
    for (name, p) in &places {
        let feet: Vec<_> = old.feet.iter().filter(|f| f.reference == *name).collect();
        let [f] = feet.as_slice() else { return Err(format!("the board has {} components {name}", feet.len())) };
        if to.is_none() && goal(p, f).2 {
            return Err(format!("{name} is on the {} of the board, and --to does not say where the board with its side changed goes", if f.back { "bottom" } else { "top" }));
        }
        if to.is_none() && (p.at.is_some() || p.turn.is_some()) {
            return Err("the table has places, and --to does not say where the new board goes".into());
        }
    }
    let mut notes = String::new();
    let board = match &to {
        None => old,
        Some(to) => {
            let text = String::from_utf8(old.bytes.clone()).map_err(|_| format!("{file} is not UTF-8 text"))?;
            let (new, moved) = arrange(&text, &old, &places)?;
            let mut now = crate::pcb::read(&new).map_err(|e| format!("the board would not be read again, so nothing was written: {e}"))?;
            // Read back: what the table names is where it says, and everything else where it was.
            let right = now.feet.len() == old.feet.len() && now.tracks.len() == old.tracks.len() && now.feet.iter().zip(&old.feet).all(|(n, o)| {
                let (at, turn, flips) = places.get(&o.reference).map_or((o.at, o.turn, false), |p| goal(p, o));
                crate::flip::follows(n, o, at, turn, flips)
            });
            if !right {
                return Err("the board would not be read back as it was asked for, so nothing was written".into());
            }
            let mut open = std::fs::OpenOptions::new();
            if opts.force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
            open.open(to).and_then(|mut o| std::io::Write::write_all(&mut o, new.as_bytes())).map_err(|e| format!("{to} was not written: {e}. A file that is there is replaced with --force only"))?;
            notes += &format!("Written: {to}, read back. Moved: {}.\n", if moved.is_empty() { "nothing".to_string() } else { moved.join(", ") });
            let nets: BTreeSet<&str> = old.feet.iter().filter(|f| moved.contains(&f.reference)).flat_map(|f| &f.pads).map(|p| p.net.as_str()).filter(|n| !n.is_empty() && old.tracks.iter().any(|t| t.net == *n)).collect();
            if !nets.is_empty() {
                notes += &format!("Tracks stay where they are, so look at those of {}. Fill the zones again.\n", nets.into_iter().collect::<Vec<_>>().join(", "));
            }
            let sides: Vec<&str> = old.feet.iter().zip(&now.feet).filter(|(o, n)| o.back != n.back).map(|(o, _)| o.reference.as_str()).collect();
            if !sides.is_empty() {
                notes += &format!("On the other side now: {}.\n", sides.join(", "));
            }
            now.name = to.clone();
            now.bytes = new.into_bytes();
            now
        }
    };
    let r = judged(&board, &places, edge, places_file, &bytes);
    crate::cmd::finish(&opts, &r, &notes)
}

fn judged(board: &Pcb, places: &BTreeMap<String, Place>, edge: Option<f64>, file: &str, bytes: &[u8]) -> Report {
    let mut verdicts = vec![];
    let (over, open) = crate::drc::overlaps(board);
    let some = |v: &[String]| v.join("; ");
    verdicts.push(verdict("Board", "components do not overlap", some(&over), if !over.is_empty() { Answer::Crossed } else if open.is_empty() { Answer::Held } else { Answer::NotChecked(format!("{}.", some(&open))) }));

    // Off the board, or too near to its edge: by the courtyard, and by the pads where there is none.
    let outline = pieces(&board.edges);
    let mut off = vec![];
    for f in &board.feet {
        let court: Vec<(P, P)> = pieces(&f.court.0).into_iter().chain(pieces(&f.court.1)).collect();
        let points: Vec<P> = if court.is_empty() { f.pads.iter().flat_map(crate::copper::pad).flat_map(|s| s.points).collect() } else { court.iter().map(|l| l.0).collect() };
        // An edge or a cutout can also run through a component whose corners are all on the board.
        let closed = closes(&court);
        let cutout = || outline.iter().any(|o| closed && within(o.0, &court) && court.iter().all(|l| dist(o.0, crate::copper::nearest(o.0, l.0, l.1)) > 1e-6) || court.iter().any(|l| through(*l, *o)));
        if points.iter().any(|p| !within(*p, &outline)) || cutout() {
            off.push(format!("{} is over the edge", f.reference));
        } else if let Some(least) = edge {
            let near = court.iter().flat_map(|l| outline.iter().map(move |o| crate::copper::lines(*l, *o).0)).fold(f64::INFINITY, f64::min);
            if near < least - 1e-6 {
                off.push(format!("{} is {near:.3} mm from it", f.reference));
            }
        }
    }
    let what = edge.map_or("components are on the board".to_string(), |e| format!("components are at least {e} mm from the board edge"));
    let answer = if board.unknown_edges > 0 || !closes(&outline) {
        Answer::NotChecked("The outline of the board is not closed or not understood.".into())
    } else if !off.is_empty() {
        Answer::Crossed
    } else if edge.is_some() && !open.is_empty() {
        Answer::NotChecked(format!("{}.", some(&open)))
    } else {
        Answer::Held
    };
    verdicts.push(verdict("Board", what, if matches!(answer, Answer::Crossed) { some(&off) } else { String::new() }, answer));

    for (name, p) in places {
        let Some((pin, most)) = &p.near else { continue };
        let what = format!("is within {most} mm of {pin}");
        let (part, number) = pin.rsplit_once('.').unwrap_or((pin.as_str(), ""));
        let pads = |r: &str| board.feet.iter().filter(|f| f.reference == r).flat_map(|f| &f.pads).collect::<Vec<_>>();
        let targets: Vec<_> = pads(part).into_iter().filter(|q| q.number == number && !q.net.is_empty()).collect();
        let mine = pads(name);
        let best = targets.iter().flat_map(|t| mine.iter().filter(move |m| m.net == t.net).map(move |m| dist(m.mid, t.mid))).fold(f64::INFINITY, f64::min);
        let (found, answer) = if targets.is_empty() {
            (String::new(), Answer::NotChecked(format!("The board has no pad {pin} with a net.")))
        } else if best.is_infinite() {
            (String::new(), Answer::NotChecked(format!("{name} has no pad on the net of {pin}.")))
        } else {
            (format!("{best:.2} mm"), if best <= most + 1e-6 { Answer::Held } else { Answer::Crossed })
        };
        verdicts.push(verdict(name, what, found, answer));
    }
    Report {
        title: "Placement".into(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{}: {} components, {} in {file}.", board.name, board.feet.len(), places.len()),
        places: vec!["Component".into()],
        limits: verdicts.len(),
        verdicts,
        sources: vec![crate::cmd::source(&board.name, &board.bytes), crate::cmd::source(file, bytes)],
        last_word: "The room a component needs is its courtyard. Its height, heat and the ways of the tracks are not in this judgement.".into(),
        ..Report::default()
    }
}
