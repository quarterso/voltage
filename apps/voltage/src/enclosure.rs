//! `voltage enclosure BOARD PARTS.csv CASE` (row 75): whether a board with its components fits into its case, and the board in three dimensions: with
//! `--view` as a page that turns, and with `--stl` for a CAD program.
//!
//! A component is a box: its body from the table, or its courtyard, and its height. The case is the model of a CAD program as STL files, or a table
//! of the free room inside it: one row for all of it and more for places where it is lower. A box that only touches such a place counts there.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;

use quarter_report::{Answer, Report};

use crate::cmd::{number, verdict};
use crate::pcb::{closes, dist, pieces, to_polygon, within, Foot, Pcb, P};
use crate::solid::{self, Block, Shown, Tri, V};

pub const USAGE: &str = "usage: voltage enclosure BOARD.kicad_pcb PARTS.csv CASE.csv|CASE.stl... [--clear MM] [--shift X,Y,Z] [--also BODIES.csv] [--view PAGE.html] [--stl BOARD.stl] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks whether a board fits into its case, and shows it in three dimensions. PARTS.csv: Reference,Height mm and any of Through mm,Opening,X1 mm,Y1 mm,X2 mm,Y2 mm. Height is from the face of the board the component is on, Through how far its leads stand out on the other face, Opening yes for a connector that may reach out of the case, and X1 to Y2 two corners of its body in the coordinates of its footprint; without them the body is the courtyard. CASE.csv: Kind,X1,Y1,X2,Y2,Above mm,Below mm,Hole mm, in the coordinates of the board file: one row inside, the free room of the whole case with its height above the top face of the board and below its bottom face; any number of rows low, places where there is less; and rows screw, with X1 and Y1 and in Hole mm the least hole the board needs there. CASE.stl is the case itself in mm, in the place that the board has in the file of --stl: x as on the board, y the other way round, z 0 at its bottom face; --shift moves the case. One table and any number of STL files, such as a tray and its lid, can stand together. --also names what is in the case beside the components, such as a plug, a cable with its bend or a battery: Name,X1,Y1,X2,Y2,From mm,To mm and Opening, in the coordinates of the board file, with the heights from the top face of the board and below 0 under it. --clear is the least distance to the case on every side. --view writes a page to turn the board with the mouse, with its case; --stl writes the board and the boxes of its components in mm; exit codes: 0 it fits, 2 could not run, 3 it does not, 5 something could not be checked";

/// Left and top, right and bottom.
type Rect = (P, P);

struct Room {
    at: Rect,
    above: f64,
    below: f64,
}

struct Case {
    inside: Room,
    low: Vec<Room>,
    screws: Vec<(P, f64)>,
}

fn case(file: &str) -> Result<(Case, Vec<u8>), String> {
    let table = crate::table::read(file, &["kind", "x1", "y1", "x2", "y2", "above mm", "below mm", "hole mm"], &["kind", "x1", "y1", "x2", "y2", "above mm", "below mm"])?;
    let (mut inside, mut low, mut screws) = (None, vec![], vec![]);
    for (k, r) in table.rows.iter().enumerate() {
        let line = format!("row {}", k + 1);
        let some = |c: &str| number(file, &line, c, table.get(r, c));
        let must = |c: &str| some(c)?.ok_or_else(|| format!("{file}: {line} has no {c}"));
        let kind = table.get(r, "kind").to_lowercase();
        if kind == "screw" {
            screws.push(((must("x1")?, must("y1")?), must("hole mm")?));
            continue;
        }
        let (a, b) = ((must("x1")?, must("y1")?), (must("x2")?, must("y2")?));
        let room = Room { at: ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1))), above: must("above mm")?, below: must("below mm")? };
        if room.above < 0. || room.below < 0. || room.at.0 .0 == room.at.1 .0 || room.at.0 .1 == room.at.1 .1 {
            return Err(format!("{file}: {line} has a height below 0 or no area"));
        }
        match kind.as_str() {
            "inside" if inside.is_none() => inside = Some(room),
            "inside" => return Err(format!("{file} has more than one row inside")),
            "low" => low.push(room),
            k => return Err(format!("{file}: {line}: \"{k}\" is not one of inside, low, screw")),
        }
    }
    Ok((Case { inside: inside.ok_or_else(|| format!("{file} has no row inside"))?, low, screws }, table.bytes))
}

struct Tall {
    height: f64,
    through: Option<f64>,
    opening: bool,
    /// Two corners of its body, in the coordinates of the footprint.
    body: Option<Rect>,
}

/// Something in the case that is no component of the board.
struct Also {
    name: String,
    at: Rect,
    /// From the top face of the board.
    from: f64,
    to: f64,
    opening: bool,
}

fn yes(file: &str, name: &str, cell: &str) -> Result<bool, String> {
    match cell.to_lowercase().as_str() {
        "yes" => Ok(true),
        "" | "no" => Ok(false),
        o => Err(format!("{file}: {name}: Opening is yes or no, not \"{o}\"")),
    }
}

fn others(file: &str) -> Result<(Vec<Also>, Vec<u8>), String> {
    let table = crate::table::read(file, &["name", "x1", "y1", "x2", "y2", "from mm", "to mm", "opening"], &["name", "x1", "y1", "x2", "y2", "from mm", "to mm"])?;
    let mut out: Vec<Also> = vec![];
    for r in &table.rows {
        let name = table.get(r, "name").to_string();
        let must = |c: &str| number(file, &name, c, table.get(r, c))?.ok_or_else(|| format!("{file}: {name} has no {c}"));
        let (a, b): (P, P) = ((must("x1")?, must("y1")?), (must("x2")?, must("y2")?));
        let (from, to) = (must("from mm")?, must("to mm")?);
        let at: Rect = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
        if name.is_empty() || out.iter().any(|o| o.name == name) {
            return Err(format!("{file}: a row has no Name, or {name} is there twice"));
        }
        if from >= to || at.0 .0 >= at.1 .0 || at.0 .1 >= at.1 .1 {
            return Err(format!("{file}: {name} has no room: From mm has to be below To mm, and the corners apart"));
        }
        out.push(Also { opening: yes(file, &name, table.get(r, "opening"))?, name, at, from, to });
    }
    Ok((out, table.bytes))
}

fn parts(file: &str, board: &Pcb) -> Result<(BTreeMap<String, Tall>, Vec<u8>), String> {
    let table = crate::table::read(file, &["reference", "height mm", "through mm", "opening", "x1 mm", "y1 mm", "x2 mm", "y2 mm"], &["reference", "height mm"])?;
    let mut out = BTreeMap::new();
    for r in &table.rows {
        let name = table.get(r, "reference").to_string();
        let cell = |c: &str| number(file, &name, c, table.get(r, c)).and_then(|v| if v.is_some_and(|v| v < 0.) { Err(format!("{file}: {name}: {c} is below 0")) } else { Ok(v) });
        let height = cell("height mm")?.ok_or_else(|| format!("{file}: {name} has no height"))?;
        let opening = yes(file, &name, table.get(r, "opening"))?;
        let corner = |c: &str| number(file, &name, c, table.get(r, c));
        let body: Option<Rect> = match (corner("x1 mm")?, corner("y1 mm")?, corner("x2 mm")?, corner("y2 mm")?) {
            (None, None, None, None) => None,
            (Some(a), Some(b), Some(c), Some(d)) if a != c && b != d => Some(((a.min(c), b.min(d)), (a.max(c), b.max(d)))),
            _ => return Err(format!("{file}: {name}: X1 mm, Y1 mm, X2 mm and Y2 mm are two corners of its body, and all four are needed")),
        };
        if board.feet.iter().filter(|f| f.reference == name).count() != 1 {
            return Err(format!("{file}: the board has no component {name}, or more than one"));
        }
        if out.insert(name.clone(), Tall { height, through: cell("through mm")?, opening, body }).is_some() {
            return Err(format!("{file}: {name} is there twice"));
        }
    }
    Ok((out, table.bytes))
}

fn around(points: impl IntoIterator<Item = P>) -> Option<Rect> {
    let mut all = points.into_iter();
    let first = all.next()?;
    Some(all.fold((first, first), |b, p| ((b.0 .0.min(p.0), b.0 .1.min(p.1)), (b.1 .0.max(p.0), b.1 .1.max(p.1)))))
}

/// The box of a component seen from above: its courtyard, or its pads where it has none.
fn room(f: &Foot) -> Option<Rect> {
    let lines: Vec<(P, P)> = pieces(&f.court.0).into_iter().chain(pieces(&f.court.1)).collect();
    let pads = f.pads.iter().flat_map(crate::copper::pad).flat_map(|s| { let r = s.room(); [r.0, r.1] });
    around(lines.into_iter().flat_map(|l| [l.0, l.1]).chain(pads))
}

/// The corners of a component's body on the board, one after the other.
fn foot(f: &Foot, t: &Tall) -> Option<[P; 4]> {
    let (r, turn, at) = match t.body {
        Some(b) => (b, f.turn, f.at),
        None => (room(f)?, 0., (0., 0.)),
    };
    Some([r.0, (r.1 .0, r.0 .1), r.1, (r.0 .0, r.1 .1)].map(|p| {
        let q = crate::pcb::turned(p, turn);
        (at.0 + q.0, at.1 + q.1)
    }))
}

fn meet(a: &Rect, b: &Rect) -> bool {
    a.0 .0 < b.1 .0 && b.0 .0 < a.1 .0 && a.0 .1 < b.1 .1 && b.0 .1 < a.1 .1
}

/// How far a box stays from the walls of a room; below 0 when it reaches into them.
fn margin(a: &Rect, room: &Rect) -> f64 {
    (a.0 .0 - room.0 .0).min(a.0 .1 - room.0 .1).min(room.1 .0 - a.1 .0).min(room.1 .1 - a.1 .1)
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

/// A case as its CAD program wrote it.
struct Model {
    name: String,
    body: Vec<Tri>,
    closed: bool,
}

/// One thing that has to have room in the case.
struct Thing {
    name: String,
    block: Block,
    /// It may reach out of the case.
    opening: bool,
    /// How much more room it needs below and above.
    under: f64,
    over: f64,
    /// Leads are held against the case, and are not drawn.
    drawn: bool,
}

/// Where a triangle is, in the coordinates of the board file.
fn place(t: &Tri) -> String {
    let m = |k: usize| (t[0][k] + t[1][k] + t[2][k]) / 3.;
    format!("around {:.1}, {:.1} at a height of {:.1} mm", m(0), -m(1), m(2))
}

/// Holds the board and each thing against the models of the case.
fn against(board: &Pcb, outline: &[(P, P)], inner: V, things: &[Thing], models: &[Model], clear: f64) -> Vec<quarter_report::Verdict> {
    let mut out = vec![];
    let all: Vec<Tri> = models.iter().flat_map(|m| m.body.iter().copied()).collect();
    let (low, high) = solid::bounds(&all);
    let open: Vec<&str> = models.iter().filter(|m| !m.closed).map(|m| m.name.as_str()).collect();
    // Nothing touches it: then one point of it tells whether all of it is in the material.
    let air = |p: V| -> Answer {
        if models.iter().any(|m| m.closed && solid::in_material(p, &m.body)) {
            Answer::Crossed
        } else if !open.is_empty() {
            Answer::NotChecked(format!("The surface of {} has gaps, so its inside is not known. Export it as a closed body.", open.join(" and ")))
        } else {
            Answer::Held
        }
    };
    let holes: Vec<(P, f64)> = holes(board, outline);
    let touch = models.iter().find_map(|m| solid::meets_board(outline, &holes, board.thickness, clear, &m.body).map(|t| format!("{} comes too near {}", m.name, place(t))));
    let what = format!("is {clear} mm clear of the case around its edge, and in it");
    let edge = board.bounds().is_some_and(|b| b.0 .0 >= low[0] && b.1 .0 <= high[0] && -b.1 .1 >= low[1] && -b.0 .1 <= high[1] && low[2] <= 0. && high[2] >= board.thickness);
    let (found, answer) = match touch {
        Some(t) => (t, Answer::Crossed),
        None if !edge => ("it reaches out of the case".to_string(), Answer::Crossed),
        None => match air(inner) {
            Answer::Held if !solid::walled(inner, &all) => (String::new(), Answer::NotChecked("The case has no wall on one side of it, so whether the board is in the case is not known.".into())),
            Answer::Crossed => ("it lies in the material of the case".to_string(), Answer::Crossed),
            a => (String::new(), a),
        },
    };
    out.push(verdict("Board", what, found, answer));
    for t in things {
        let b = &t.block;
        let touch = models.iter().find_map(|m| b.meets(clear, t.under, t.over, &m.body).map(|x| format!("{} comes too near {}", m.name, place(x))));
        let inside = b.foot.iter().all(|p| p.0 >= low[0] && p.0 <= high[0] && -p.1 >= low[1] && -p.1 <= high[1]) && b.low >= low[2] && b.high <= high[2];
        let (found, answer) = match touch {
            Some(x) => (x, Answer::Crossed),
            None if !inside && !t.opening => ("it reaches out of the case".to_string(), Answer::Crossed),
            None => match air(b.middle()) {
                Answer::Crossed => ("it lies in the material of the case".to_string(), Answer::Crossed),
                a => (String::new(), a),
            },
        };
        out.push(verdict(&t.name, format!("is {clear} mm clear of the case"), found, answer));
    }
    out
}

/// The round holes that go through the board: middle and size. A slot counts with its narrow side.
fn holes(board: &Pcb, outline: &[(P, P)]) -> Vec<(P, f64)> {
    // A circle of the outline is a hole when the board is outside of it, and not the edge of a round board.
    board.feet.iter().flat_map(|f| &f.pads).filter_map(|p| p.drill).map(|(size, mid)| (mid, size.0.min(size.1))).chain(board.edges.iter().filter_map(|e| match e { crate::pcb::Edge::Circle(c, r) if !within((c.0 + 0.99 * r, c.1), outline) => Some((*c, 2. * r)), _ => None })).collect()
}

/// Writes a new file; one that is there only with --force.
fn write(path: &str, text: &str, force: bool) -> Result<(), String> {
    let mut open = std::fs::OpenOptions::new();
    if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
    open.open(path).and_then(|mut o| o.write_all(text.as_bytes())).map_err(|e| format!("{path} was not written: {e}. A file that is there is replaced with --force only"))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--clear", "--stl", "--view", "--shift", "--also"])?;
    let [board_file, parts_file, cases @ ..] = files.as_slice() else { return Err(USAGE.into()) };
    let (models, tables): (Vec<&String>, Vec<&String>) = cases.iter().partition(|c| c.to_lowercase().ends_with(".stl"));
    if cases.is_empty() || tables.len() > 1 {
        return Err(USAGE.into());
    }
    let clear = own.get("--clear").map_or(Ok(0.), |v| v.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.).ok_or("--clear is a distance in mm"))?;
    if own.get("--view").is_some_and(|v| !v.to_lowercase().ends_with(".html")) {
        return Err("--view is the name of a page, which ends with .html".into());
    }
    let shift: V = match own.get("--shift") {
        None => [0.; 3],
        Some(_) if models.is_empty() => return Err("--shift moves an STL file of the case, and none is given".into()),
        Some(s) => {
            let n: Vec<f64> = s.split(',').filter_map(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite()).collect();
            match n.as_slice() {
                [x, y, z] if s.split(',').count() == 3 => [*x, *y, *z],
                _ => return Err("--shift is three numbers in mm, such as 10,-5,2".into()),
            }
        }
    };
    let board = crate::pcb::load(board_file.as_ref())?;
    let (tall, parts_bytes) = parts(parts_file, &board)?;
    let mut sources = vec![crate::cmd::source(&board.name, &board.bytes), crate::cmd::source(parts_file, &parts_bytes)];
    let room_of: Option<Case> = match tables.first() {
        None => None,
        Some(file) => {
            let (c, bytes) = case(file)?;
            sources.push(crate::cmd::source(file, &bytes));
            Some(c)
        }
    };
    let mut shells: Vec<Model> = vec![];
    for file in models {
        let bytes = quarter_report::read_file(file, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{file} was not opened: {e}"))?;
        let mut body = solid::read_stl(&bytes).map_err(|e| format!("{file}: {e}"))?;
        for p in body.iter_mut().flatten() {
            *p = [p[0] + shift[0], p[1] + shift[1], p[2] + shift[2]];
        }
        sources.push(crate::cmd::source(file, &bytes));
        shells.push(Model { name: file.clone(), closed: solid::closed(&body), body });
    }
    let also: Vec<Also> = match own.get("--also") {
        None => vec![],
        Some(file) => {
            let (all, bytes) = others(file)?;
            sources.push(crate::cmd::source(file, &bytes));
            all
        }
    };
    if board.thickness <= 0. {
        return Err("the board file does not say how thick the board is".into());
    }
    let mut verdicts = vec![];
    let outline = pieces(&board.edges);
    let whole = board.unknown_edges == 0 && closes(&outline);
    if let Some(case) = &room_of {
        // The board itself.
        let edge = board.bounds().map(|b| margin(&b, &case.inside.at));
        verdicts.push(match edge {
            Some(m) if whole => verdict("Board", format!("is at least {clear} mm from the walls"), format!("{m:.2} mm"), if m >= clear - 1e-6 { Answer::Held } else { Answer::Crossed }),
            _ => verdict("Board", format!("is at least {clear} mm from the walls"), "", Answer::NotChecked("Its outline is not closed or not understood.".into())),
        });
        for (at, least) in &case.screws {
            // The hole whose middle is nearest, and what a screw in the place of the case has left of it.
            let best = holes(&board, &outline).into_iter().map(|(mid, size)| (size - 2. * dist(mid, *at), size, dist(mid, *at))).fold(None::<(f64, f64, f64)>, |b, x| if b.is_some_and(|b| b.0 >= x.0) { b } else { Some(x) });
            let what = format!("has a hole of {least} mm at {}, {}", at.0, at.1);
            verdicts.push(match best.filter(|b| b.2 < b.1) {
                None => verdict("Board", what, "there is no hole there", Answer::Crossed),
                Some((free, size, off)) => verdict("Board", what, format!("a hole of {size} mm, {off:.2} mm beside it"), if free >= least - 1e-6 { Answer::Held } else { Answer::Crossed }),
            });
        }
    }
    let mut things: Vec<Thing> = vec![];
    for f in &board.feet {
        let name = if f.reference.is_empty() { "A component" } else { f.reference.as_str() };
        // Holes, marks and test points are no bodies.
        let flat = f.has("exclude_from_bom") && f.has("exclude_from_pos_files");
        let Some(t) = tall.get(&f.reference) else {
            if !flat {
                verdicts.push(verdict(name, "fits into the case", "", Answer::NotChecked("The table has no height for it.".into())));
            }
            continue;
        };
        let Some((corners, r)) = foot(f, t).and_then(|c| Some((c, around(c)?))) else {
            verdicts.push(verdict(name, "fits into the case", "", Answer::NotChecked("It has no courtyard and no pads, so its place is not known.".into())));
            continue;
        };
        // The box of the lines that are understood would be too small. A true body does not need them.
        if t.body.is_none() && f.odd_court > 0 {
            verdicts.push(verdict(name, "fits into the case", "", Answer::NotChecked("Its courtyard has lines that are not understood, so how large it is, is not known.".into())));
            continue;
        }
        let leads = f.pads.iter().any(|p| p.through);
        if let Some(case) = &room_of {
            if !t.opening {
                let m = margin(&r, &case.inside.at);
                verdicts.push(verdict(name, format!("is at least {clear} mm from the walls"), format!("{m:.2} mm"), if m >= clear - 1e-6 { Answer::Held } else { Answer::Crossed }));
            }
            let (above, below) = free(case, &r, clear);
            let (own_side, other) = if f.back { (below, above) } else { (above, below) };
            let left = own_side - t.height;
            verdicts.push(verdict(name, format!("has {clear} mm over it"), format!("{left:.2} mm, {} mm high in {own_side} mm", t.height), if left >= clear - 1e-6 { Answer::Held } else { Answer::Crossed }));
            if let Some(d) = t.through {
                verdicts.push(verdict(name, format!("has {clear} mm under its leads"), format!("{:.2} mm", other - d), if other - d >= clear - 1e-6 { Answer::Held } else { Answer::Crossed }));
            }
        }
        if leads && t.through.is_none() {
            verdicts.push(verdict(name, format!("has {clear} mm under its leads"), "", Answer::NotChecked("It has leads through the board, and Through mm is not given.".into())));
        }
        // From the bottom face at 0 upwards. More room is needed away from the board only.
        let top = board.thickness;
        let (low, high) = if f.back { (-t.height, 0.) } else { (top, top + t.height) };
        things.push(Thing { name: name.into(), block: Block { foot: corners, low, high }, opening: t.opening, under: if f.back { clear } else { 0. }, over: if f.back { 0. } else { clear }, drawn: true });
        let pins = around(f.pads.iter().filter(|p| p.through).flat_map(crate::copper::pad).flat_map(|s| { let r = s.room(); [r.0, r.1] }));
        if let (Some(d), Some(p)) = (t.through.filter(|d| *d > 0.), pins) {
            let (low, high) = if f.back { (top, top + d) } else { (-d, 0.) };
            things.push(Thing { name: format!("{name} leads"), block: Block { foot: [p.0, (p.1 .0, p.0 .1), p.1, (p.0 .0, p.1 .1)], low, high }, opening: t.opening, under: if f.back { 0. } else { clear }, over: if f.back { clear } else { 0. }, drawn: false });
        }
    }
    for a in &also {
        let r = a.at;
        if let Some(case) = &room_of {
            if !a.opening {
                let m = margin(&r, &case.inside.at);
                verdicts.push(verdict(&a.name, format!("is at least {clear} mm from the walls"), format!("{m:.2} mm"), if m >= clear - 1e-6 { Answer::Held } else { Answer::Crossed }));
            }
            let (above, below) = free(case, &r, clear);
            let left = (above - a.to).min(below + board.thickness + a.from);
            verdicts.push(verdict(&a.name, format!("has {clear} mm over and under it"), format!("{left:.2} mm"), if left >= clear - 1e-6 { Answer::Held } else { Answer::Crossed }));
        }
        things.push(Thing { name: a.name.clone(), block: Block { foot: [r.0, (r.1 .0, r.0 .1), r.1, (r.0 .0, r.1 .1)], low: board.thickness + a.from, high: board.thickness + a.to }, opening: a.opening, under: clear, over: clear, drawn: true });
    }
    let mut notes = String::new();
    // The board as a body: for the drawings, and for a point inside of it.
    let plate = loops(&outline).filter(|_| whole).ok_or("the outline of the board is not closed or not understood, so it cannot be drawn").and_then(|l| plate(&l, board.thickness));
    if !shells.is_empty() {
        match &plate {
            Ok((body, _)) => {
                // The middle of its first triangle, halfway up.
                let t = body[0];
                let inner = [(t[0][0] + t[1][0] + t[2][0]) / 3., (t[0][1] + t[1][1] + t[2][1]) / 3., board.thickness / 2.];
                verdicts.extend(against(&board, &outline, inner, &things, &shells, clear));
            }
            Err(_) => verdicts.push(verdict("Board", "is clear of the case", "", Answer::NotChecked("Its outline is not closed or not understood.".into()))),
        }
    }
    if own.contains_key("--stl") || own.contains_key("--view") {
        let (body, cutouts) = plate?;
        let mut shown = vec![Shown { name: "Board".into(), colour: [30, 120, 70], clear: false, body }];
        for t in things.iter().filter(|t| t.drawn && t.block.high > t.block.low) {
            let mut one: Vec<Tri> = vec![];
            upright(&mut one, &t.block.foot, t.block.low, t.block.high).ok_or("a component has no area")?;
            shown.push(Shown { name: t.name.clone(), colour: if also.iter().any(|a| a.name == t.name) { [200, 120, 40] } else { [90, 95, 110] }, clear: false, body: one });
        }
        let drawn = shown.len() - 1;
        if let Some(path) = own.get("--stl") {
            write(path, &stl(shown.iter().flat_map(|s| &s.body)), opts.force)?;
            let _ = writeln!(notes, "Written: {path}, the board and {drawn} bodies on it. Open it in the viewer of your computer or in a CAD program.");
        }
        if let Some(path) = own.get("--view") {
            if let Some(case) = &room_of {
                // Without a model of the case, its free room is what there is to see.
                let (r, mut one) = (case.inside.at, vec![]);
                upright(&mut one, &[r.0, (r.1 .0, r.0 .1), r.1, (r.0 .0, r.1 .1)], -case.inside.below, board.thickness + case.inside.above).ok_or("the case has no area")?;
                shown.push(Shown { name: "Room in the case".into(), colour: [90, 130, 220], clear: true, body: one });
            }
            for m in &mut shells {
                if m.body.len() > 300_000 {
                    let _ = writeln!(notes, "{} has {} triangles, too many for the page, and is not shown there.", m.name, m.body.len());
                } else {
                    shown.push(Shown { name: m.name.clone(), colour: [90, 130, 220], clear: true, body: std::mem::take(&mut m.body) });
                }
            }
            write(path, &solid::page(&board.name, &shown), opts.force)?;
            let _ = writeln!(notes, "Written: {path}, the board with {drawn} bodies on it and its case, to turn with the mouse.");
        }
        if cutouts > 0 {
            let _ = writeln!(notes, "{cutouts} cutouts inside the board are not drawn.");
        }
    }
    let r = Report {
        title: "Fit with the case".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{}: {} components, {} mm thick, against {}.", board.name, board.feet.len(), board.thickness, cases.join(", ")),
        places: vec!["Component".into()],
        limits: verdicts.len(),
        verdicts,
        sources,
        last_word: "A component is an upright box: the body of your table, or its courtyard. One that is in neither the BOM nor the position files, and that your table does not name, is taken for flat. A plug or a cable is checked when --also names it. How the board gets into the case, and whether components touch each other, are not in it. Heights are those of your table; add the tolerance of the case to --clear.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &notes)
}

/// The least height above and below the board at the places that a box is in.
fn free(case: &Case, r: &Rect, clear: f64) -> (f64, f64) {
    let near: Rect = ((r.0 .0 - clear, r.0 .1 - clear), (r.1 .0 + clear, r.1 .1 + clear));
    let least = |of: &dyn Fn(&Room) -> f64| case.low.iter().filter(|l| meet(&near, &l.at)).map(of).fold(of(&case.inside), f64::min);
    (least(&|x| x.above), least(&|x| x.below))
}

/// The closed lines of an outline, each point once. None when a line goes on in two ways.
fn loops(lines: &[(P, P)]) -> Option<Vec<Vec<P>>> {
    let near = |a: P, b: P| dist(a, b) < 1e-2;
    let mut left: Vec<(P, P)> = lines.iter().copied().filter(|l| dist(l.0, l.1) > 1e-6).collect();
    let mut out = vec![];
    while let Some((a, b)) = left.pop() {
        let mut chain = vec![a, b];
        while !near(chain[0], chain[chain.len() - 1]) {
            let last = chain[chain.len() - 1];
            // The nearest end goes on; steps of small arcs are short too.
            let next = left.iter().enumerate().flat_map(|(i, l)| [(i, l.1, dist(l.0, last)), (i, l.0, dist(l.1, last))]).min_by(|x, y| x.2.total_cmp(&y.2)).filter(|n| n.2 < 1e-2)?;
            left.swap_remove(next.0);
            chain.push(next.1);
        }
        chain.pop();
        if chain.len() > 2 {
            out.push(chain);
        }
    }
    Some(out)
}

fn area(p: &[P]) -> f64 {
    (0..p.len()).map(|i| p[i].0 * p[(i + 1) % p.len()].1 - p[(i + 1) % p.len()].0 * p[i].1).sum::<f64>() / 2.
}

/// A polygon as triangles, by cutting off one ear after the other. Its points go around with a positive area.
fn ears(points: &[P]) -> Option<Vec<[P; 3]>> {
    let cross = |a: P, b: P, c: P| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let mut left = points.to_vec();
    let mut out = vec![];
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|i| {
            let (a, b, c) = (left[(i + n - 1) % n], left[*i], left[(i + 1) % n]);
            cross(a, b, c) > 1e-12 && left.iter().all(|p| *p == a || *p == b || *p == c || !(cross(a, b, *p) >= 0. && cross(b, c, *p) >= 0. && cross(c, a, *p) >= 0.))
        });
        match ear {
            Some(i) => {
                out.push([left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
                left.remove(i);
            }
            None => {
                // Points on one line have no ear of their own.
                let flat = (0..n).find(|i| cross(left[(i + n - 1) % n], left[*i], left[(i + 1) % n]).abs() <= 1e-12)?;
                left.remove(flat);
            }
        }
    }
    out.push([left[0], left[1], left[2]]);
    Some(out)
}

/// One upright body: its foot on the board, and from where to where it goes up. y goes up in the file and down on the board.
fn upright(out: &mut Vec<Tri>, foot: &[P], low: f64, high: f64) -> Option<()> {
    let mut foot: Vec<P> = foot.iter().map(|p| (p.0, -p.1)).collect();
    if area(&foot) < 0. {
        foot.reverse();
    }
    for [a, b, c] in ears(&foot)? {
        out.push([[a.0, a.1, high], [b.0, b.1, high], [c.0, c.1, high]]);
        out.push([[a.0, a.1, low], [c.0, c.1, low], [b.0, b.1, low]]);
    }
    for i in 0..foot.len() {
        let (a, b) = (foot[i], foot[(i + 1) % foot.len()]);
        out.push([[a.0, a.1, low], [b.0, b.1, low], [b.0, b.1, high]]);
        out.push([[a.0, a.1, low], [b.0, b.1, high], [a.0, a.1, high]]);
    }
    Some(())
}

/// Triangles as an STL file.
fn stl<'t>(all: impl Iterator<Item = &'t Tri>) -> String {
    let mut out = String::from("solid board\n");
    for [a, b, c] in all {
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let n: V = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let long = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-30);
        let _ = writeln!(out, "facet normal {:.6} {:.6} {:.6}\nouter loop", n[0] / long, n[1] / long, n[2] / long);
        for p in [a, b, c] {
            let _ = writeln!(out, "vertex {:.5} {:.5} {:.5}", p[0], p[1], p[2]);
        }
        let _ = writeln!(out, "endloop\nendfacet");
    }
    out += "endsolid board\n";
    out
}

/// The board as a body, and how many cutouts are not in it.
fn plate(loops: &[Vec<P>], thick: f64) -> Result<(Vec<Tri>, usize), &'static str> {
    // What lies in another loop is a cutout. A panel can have more than one board.
    let outer: Vec<&Vec<P>> = loops.iter().enumerate().filter(|(i, l)| loops.iter().enumerate().filter(|(k, o)| k != i && to_polygon(l[0], o) == 0.).count() % 2 == 0).map(|x| x.1).collect();
    let mut out: Vec<Tri> = vec![];
    for l in &outer {
        upright(&mut out, l, 0., thick).ok_or("the outline of the board crosses itself, so it cannot be drawn")?;
    }
    if out.is_empty() {
        return Err("the outline of the board has no area");
    }
    Ok((out, loops.len() - outer.len()))
}
