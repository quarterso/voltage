//! `voltage board BOARD.kicad_pcb [COMMAND]...`: a board layout that is changed: components moved, rotated and put on the other side,
//! copper tracks and vias drawn and deleted. The window uses the same [`Editor`], so that a press and a command do the same.
//!
//! The text of the file is the document ([`Layout`]), and what nobody changed stays byte for byte. After each change the board is read
//! again from that text, so what is shown is what KiCad will read. A track that would touch the copper of another net is refused.
//! What is still to be connected, and what touches and must not, is worked out by [`look`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use quarter_board::layout::Layout;
use quarter_board::mine;
use serde_json::json;

use crate::arrange::{is_locked, short};
use crate::copper::{nearest, pad, track, Shape};
use crate::drc::Sets;
use crate::pcb::{dist, net_named, turned, Pcb, P};

pub const USAGE: &str = "usage: voltage board BOARD.kicad_pcb [COMMAND]... [--to COPY.kicad_pcb] [--json]\n         edits a board layout, and lists what is not connected yet. Commands: \"move R1 to 12.5,30\", \"move R1 by 1,0\", \"rotate R1 90\", \"rotate R1 to 90\", \"flip R1\" (to the other side), \"track R1.2 C1.1\", \"track R1.2 15,20 C1.1 on B.Cu width 0.3\", \"via 15,20\", \"delete track 14,20\", \"delete track 14,20 on B.Cu\", \"delete via 15,20\", \"delete net VIN\" (its tracks and vias). Positions are x,y in mm as KiCad shows them, angles in degrees counterclockwise. - reads commands from standard input, one per line. All commands are done, or none. A track that would touch a different net is refused. The file is changed in place, and the board as it was is kept as BOARD.kicad_pcb.before; --to saves to a copy and leaves the file unchanged. Clearance, track width and via size are those of the net class Default in the .kicad_pro beside the board, or 0.2, 0.2 and 0.6 with a 0.3 hole (mm). Copper zones are not filled again: press B in KiCad. Without a command nothing is written; exit codes: 0 done, 2 refused and nothing written";

/// Millimetres that count as nothing.
const TOUCH: f64 = 1e-6;
/// No board is larger, in mm.
const FAR: f64 = 5000.;

/// Something that is picked on the board, by its number among its kind in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Thing {
    Foot(usize),
    Track(usize),
    Via(usize),
}

/// What new copper has to keep, in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rules {
    pub clearance: f64,
    pub width: f64,
    pub via: f64,
    pub hole: f64,
}

impl Default for Rules {
    /// As in a new project of KiCad.
    fn default() -> Rules {
        Rules { clearance: 0.2, width: 0.2, via: 0.6, hole: 0.3 }
    }
}

impl Rules {
    /// Those of the net class Default in the project beside a board.
    pub fn beside(board: &Path) -> Rules {
        std::fs::read_to_string(board.with_extension("kicad_pro")).map(|t| Rules::of(&t)).unwrap_or_default()
    }

    fn of(project: &str) -> Rules {
        let mut r = Rules::default();
        let v: serde_json::Value = serde_json::from_str(project).unwrap_or_default();
        let class = v["net_settings"]["classes"].as_array().and_then(|a| a.iter().find(|c| c["name"] == "Default"));
        if let Some(c) = class {
            for (name, to) in [("clearance", &mut r.clearance), ("track_width", &mut r.width), ("via_diameter", &mut r.via), ("via_drill", &mut r.hole)] {
                if let Some(x) = c[name].as_f64().filter(|x| *x > 0. && *x < 100.) {
                    *to = x;
                }
            }
        }
        if let Some(least) = v["board"]["design_settings"]["rules"]["min_clearance"].as_f64().filter(|x| *x < 100.) {
            r.clearance = r.clearance.max(least);
        }
        r
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Of {
    /// The component, and the pad of it.
    Pad(usize, usize),
    Via(usize),
    Track(usize),
    Fill,
}

/// The copper layers that a piece is on.
#[derive(Debug, Clone, PartialEq)]
enum On {
    One(String),
    Sides { front: bool, back: bool, inner: bool },
}

impl On {
    fn has(&self, layer: &str) -> bool {
        match self {
            On::One(l) => l == layer,
            On::Sides { front, back, inner } => match layer { "F.Cu" => *front, "B.Cu" => *back, _ => *inner },
        }
    }

    fn meets(&self, other: &On) -> bool {
        match (self, other) {
            (On::One(l), o) | (o, On::One(l)) => o.has(l),
            (On::Sides { front: a, back: b, inner: c }, On::Sides { front: x, back: y, inner: z }) => *a && *x || *b && *y || *c && *z,
        }
    }
}

const ALL: On = On::Sides { front: true, back: true, inner: true };

#[derive(Debug, Clone)]
struct Piece {
    of: Of,
    net: String,
    on: On,
    shape: Shape,
    room: (P, P),
    /// Where something can be connected to it.
    ends: Vec<P>,
}

fn close(a: &(P, P), b: &(P, P), by: f64) -> bool {
    a.0 .0 <= b.1 .0 + by && b.0 .0 <= a.1 .0 + by && a.0 .1 <= b.1 .1 + by && b.0 .1 <= a.1 .1 + by
}

fn dot(at: P, radius: f64) -> Shape {
    Shape { points: vec![at], radius, ..Shape::default() }
}

/// All copper of a board, and its holes without copper.
fn pieces(b: &Pcb) -> (Vec<Piece>, Vec<(String, Shape)>) {
    let (mut out, mut holes) = (vec![], vec![]);
    let mut add = |of, net: &str, on, shape: Shape, ends| out.push(Piece { of, net: net.into(), on, room: shape.room(), shape, ends });
    for (i, f) in b.feet.iter().enumerate() {
        for (k, p) in f.pads.iter().enumerate() {
            if let (true, Some((size, at))) = (p.unplated, p.drill) {
                let r = size.0.min(size.1) / 2.;
                let half = turned((size.0 / 2. - r, size.1 / 2. - r), p.turn);
                holes.push((f.reference.clone(), Shape { points: vec![(at.0 - half.0, at.1 - half.1), (at.0 + half.0, at.1 + half.1)], radius: r, ..Shape::default() }));
                if size.0 >= p.size.0 && size.1 >= p.size.1 {
                    continue;
                }
            }
            for shape in pad(p) {
                add(Of::Pad(i, k), &p.net, On::Sides { front: p.front, back: p.back, inner: p.through }, shape, vec![p.mid]);
            }
        }
    }
    for (i, t) in b.tracks.iter().enumerate() {
        add(Of::Track(i), &t.net, On::One(t.layer.clone()), track(t), vec![t.from, t.to]);
    }
    for (i, (net, at, size, _)) in b.rings.iter().enumerate() {
        add(Of::Via(i), net, ALL, dot(*at, size / 2.), vec![*at]);
    }
    for (net, layer, points, wide) in &b.fills {
        add(Of::Fill, net, On::One(layer.clone()), Shape { points: points.clone(), closed: true, radius: wide / 2., guess: false }, vec![]);
    }
    (out, holes)
}

fn called(net: &str) -> &str {
    if net.is_empty() { "no net" } else { net }
}

fn says(b: &Pcb, p: &Piece) -> String {
    let what = match p.of {
        Of::Pad(f, k) => format!("{} pad {}", b.feet[f].reference, b.feet[f].pads[k].number),
        Of::Track(_) => "a track".into(),
        Of::Via(_) => "a via".into(),
        Of::Fill => "a zone".into(),
    };
    format!("{what} ({})", called(&p.net))
}

/// One end of a missing connection.
#[derive(Debug, Clone, PartialEq)]
pub struct End {
    pub at: P,
    /// "R1 pad 2", or what copper it is.
    pub what: String,
    /// The component, when it is a pad.
    pub foot: Option<usize>,
}

/// A connection of a net that no copper makes yet, between the two nearest places.
#[derive(Debug, Clone, PartialEq)]
pub struct Air {
    pub net: String,
    pub from: End,
    pub to: End,
}

impl Air {
    pub fn text(&self) -> String {
        format!("{}: {} to {}", self.net, self.from.what, self.to.what)
    }
}

/// What is still open on a board.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub airs: Vec<Air>,
    /// Copper of different nets that touches, and where.
    pub shorts: Vec<(String, P)>,
    /// Components that lie on each other.
    pub overlaps: Vec<String>,
    /// What these lists do not know: a sentence for pads and one for vias.
    pub unsure: Vec<String>,
}

pub fn look(b: &Pcb) -> State {
    let (all, _) = pieces(b);
    State { airs: airs(b, &all), shorts: shorts(b, &all), overlaps: crate::drc::overlaps(b).0, unsure: unsure(b) }
}

/// The pads with copper that is not understood, and the vias that are taken as going through all layers and do not.
fn unsure(b: &Pcb) -> Vec<String> {
    let some = |all: &[String]| format!("{}{}", all[..all.len().min(20)].join("; "), if all.len() > 20 { format!("; and {} more", all.len() - 20) } else { String::new() });
    let mut pads: Vec<String> = b.feet.iter().flat_map(|f| f.pads.iter().filter(|p| p.more && (p.front || p.back || p.through)).map(move |p| format!("{} pad {}", f.reference, p.number).trim_end().to_string())).collect();
    pads.dedup();
    let vias: Vec<String> = b.rings.iter().filter(|v| !v.3).map(|v| place(v.1)).collect();
    let mut out = vec![];
    if !pads.is_empty() {
        out.push(format!("Not checked: pads with copper of a shape that is not understood: {}. What touches that copper can be missing here.", some(&pads)));
    }
    if !vias.is_empty() {
        out.push(format!("Not checked: vias that do not go through all layers, at {}. They are taken as if they did, so connections and short circuits there can be wrong.", some(&vias)));
    }
    out
}

/// Whether two pieces of one net are connected: an end of one lies on the other. A zone counts where it touches.
fn meet(a: &Piece, b: &Piece) -> bool {
    if !a.on.meets(&b.on) || !close(&a.room, &b.room, TOUCH) || a.shape.guess || b.shape.guess {
        return false;
    }
    let on = |ends: &[P], s: &Shape| ends.iter().any(|e| dot(*e, 0.).apart(s, TOUCH).is_some());
    if a.of == Of::Fill || b.of == Of::Fill { a.shape.apart(&b.shape, TOUCH).is_some() } else { on(&a.ends, &b.shape) || on(&b.ends, &a.shape) }
}

fn airs(b: &Pcb, all: &[Piece]) -> Vec<Air> {
    let mut nets: BTreeMap<&str, Vec<&Piece>> = BTreeMap::new();
    all.iter().filter(|p| !p.net.is_empty()).for_each(|p| nets.entry(&p.net).or_default().push(p));
    let mut out = vec![];
    for (net, own) in nets {
        let mut set = Sets((0..own.len()).collect());
        for i in 0..own.len() {
            for k in i + 1..own.len() {
                let one = own[i].of == own[k].of && own[i].of != Of::Fill;
                if set.top(i) != set.top(k) && (one || meet(own[i], own[k])) {
                    set.join(i, k);
                }
            }
        }
        // Only what a pad hangs on has to be connected. A track that ends nowhere does not.
        let group: Vec<usize> = (0..own.len()).map(|i| set.top(i)).collect();
        let wanted: BTreeSet<usize> = own.iter().zip(&group).filter(|(p, _)| matches!(p.of, Of::Pad(..))).map(|(_, g)| *g).collect();
        if wanted.len() < 2 {
            continue;
        }
        let spots: Vec<(usize, P, &Piece)> = own.iter().zip(&group).filter(|(_, g)| wanted.contains(*g)).flat_map(|(p, g)| p.ends.iter().map(move |e| (*g, *e, *p))).collect();
        // The shortest lines that connect all groups: from the first group on, always the nearest one that is not connected yet.
        let mut near: Vec<(f64, usize)> = vec![(f64::INFINITY, 0); spots.len()];
        let mut done = BTreeSet::new();
        let mut next = spots[0].0;
        loop {
            done.insert(next);
            for (i, s) in spots.iter().enumerate().filter(|(_, s)| s.0 == next) {
                for (k, o) in spots.iter().enumerate().filter(|(_, o)| !done.contains(&o.0)) {
                    let d = dist(s.1, o.1);
                    if d < near[k].0 {
                        near[k] = (d, i);
                    }
                }
            }
            let Some(k) = (0..spots.len()).filter(|k| !done.contains(&spots[*k].0)).min_by(|a, b| near[*a].0.total_cmp(&near[*b].0)) else { break };
            let end = |s: &(usize, P, &Piece)| End {
                at: s.1,
                what: match s.2.of { Of::Pad(f, k) => format!("{} pad {}", b.feet[f].reference, b.feet[f].pads[k].number), Of::Via(_) => "a via".into(), _ => "a track".into() },
                foot: if let Of::Pad(f, _) = s.2.of { Some(f) } else { None },
            };
            out.push(Air { net: net.into(), from: end(&spots[near[k].1]), to: end(&spots[k]) });
            next = spots[k].0;
        }
    }
    out
}

fn shorts(b: &Pcb, all: &[Piece]) -> Vec<(String, P)> {
    // The copper of a zone keeps its distance when KiCad fills it, and until then it is that of the board before the change.
    let mut own: Vec<&Piece> = all.iter().filter(|p| p.of != Of::Fill && !p.shape.guess).collect();
    own.sort_by(|a, b| a.room.0 .0.total_cmp(&b.room.0 .0));
    let tie = |p: &Piece| matches!(p.of, Of::Pad(f, _) if b.feet[f].package.to_ascii_lowercase().contains("nettie"));
    let mut out: Vec<(String, P)> = vec![];
    for (i, x) in own.iter().enumerate() {
        for y in own[i + 1..].iter().take_while(|y| y.room.0 .0 <= x.room.1 .0) {
            let same = x.net == y.net || matches!((x.of, y.of), (Of::Pad(a, _), Of::Pad(b, _)) if a == b);
            if same || !x.on.meets(&y.on) || !close(&x.room, &y.room, 0.) || tie(x) || tie(y) {
                continue;
            }
            if let Some((_, at, _)) = x.shape.apart(&y.shape, TOUCH) {
                let text = format!("{} touches {}", says(b, x), says(b, y));
                if !out.iter().any(|o| o.0 == text && dist(o.1, at) < 0.01) {
                    out.push((text, at));
                }
            }
        }
    }
    out
}

/// A place on the steps of the file, which are 1 nm.
fn even(p: P) -> P {
    let r = |v: f64| (v * 1e6).round() / 1e6;
    (r(p.0), r(p.1))
}

pub fn place(p: P) -> String {
    format!("{},{}", short(p.0), short(p.1))
}

/// Without the corners that are none: on a straight line, or twice the same place.
fn simple(way: &[P]) -> Vec<P> {
    let mut out: Vec<P> = vec![];
    for p in way.iter().map(|p| even(*p)) {
        if out.last().is_some_and(|l| dist(*l, p) < TOUCH) {
            continue;
        }
        if let [.., a, m] = out[..] {
            let (u, v) = ((m.0 - a.0, m.1 - a.1), (p.0 - m.0, p.1 - m.1));
            if (u.0 * v.1 - u.1 * v.0).abs() < 1e-9 && u.0 * v.0 + u.1 * v.1 > 0. {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

/// A board that is open to be changed.
pub struct Editor {
    file: Layout,
    pub pcb: Arc<Pcb>,
    pub rules: Rules,
    /// The copper layers from the front to the back.
    pub layers: Vec<String>,
    pieces: Vec<Piece>,
    holes: Vec<(String, Shape)>,
    /// The room that each component takes: its courtyard, or else its pads.
    pub rooms: Vec<(P, P)>,
    /// The zones of the file were filled before other copper came there.
    old_fill: bool,
}

impl Editor {
    pub fn read(bytes: &[u8], rules: Rules) -> Result<Editor, String> {
        let file = Layout::read(bytes)?;
        if let Some(why) = file.doc().locked() {
            return Err(why.into());
        }
        let layers = file.copper();
        let mut e = Editor { file, pcb: Arc::default(), rules, layers, pieces: vec![], holes: vec![], rooms: vec![], old_fill: false };
        e.again()?;
        e.old_fill = crate::copper::overrun(&e.pcb).is_some();
        Ok(e)
    }

    pub fn open(path: &Path) -> Result<Editor, String> {
        let bytes = quarter_report::read_file(path, 200_000_000).map_err(|e| e.to_string())?;
        Editor::read(&bytes, Rules::beside(path))
    }

    /// Reads the board from its text, after every change of it.
    fn again(&mut self) -> Result<(), String> {
        let b = crate::pcb::read(self.file.doc().text())?;
        (self.pieces, self.holes) = pieces(&b);
        self.rooms = b.feet.iter().enumerate().map(|(i, f)| {
            let court = crate::pcb::pieces(&f.court.0).into_iter().chain(crate::pcb::pieces(&f.court.1)).flat_map(|l| [l.0, l.1]).map(|p| (p, p));
            let pads = self.pieces.iter().filter(|p| matches!(p.of, Of::Pad(k, _) if k == i)).map(|p| p.room);
            let join = |a: (P, P), b: (P, P)| ((a.0 .0.min(b.0 .0), a.0 .1.min(b.0 .1)), (a.1 .0.max(b.1 .0), a.1 .1.max(b.1 .1)));
            court.reduce(join).or_else(|| pads.reduce(join)).unwrap_or(((f.at.0 - 0.5, f.at.1 - 0.5), (f.at.0 + 0.5, f.at.1 + 0.5)))
        }).collect();
        self.pcb = Arc::new(b);
        Ok(())
    }

    pub fn doc(&self) -> &quarter_board::Doc {
        self.file.doc()
    }

    pub fn undo(&mut self) -> bool {
        self.file.undo() && self.again().is_ok()
    }

    pub fn redo(&mut self) -> bool {
        self.file.redo() && self.again().is_ok()
    }

    pub fn go_to(&mut self, count: usize) -> bool {
        self.file.go_to(count) && self.again().is_ok()
    }

    /// The text that was not saved last time, as one step.
    pub fn bring_back(&mut self, text: &str) -> Result<(), String> {
        crate::pcb::read(text)?;
        self.file.bring_back(text)?;
        self.again()
    }

    pub fn keep(&mut self, to: &Path, from: Option<&Path>) -> Result<Vec<String>, String> {
        self.file.keep(to, from)
    }

    /// The zones are filled as they were before the changes of this session, or of one before it. Without a step the board is the one
    /// that was read, so that is looked at only once.
    pub fn stale(&self) -> bool {
        !self.pcb.fills.is_empty() && (self.old_fill || !self.file.doc().steps().0.is_empty())
    }

    /// One step. A board that cannot be read again, or that is not what was asked for, is taken back.
    fn change(&mut self, said: &str, cuts: crate::block::Cuts, tracks: &[String], right: impl FnOnce(&Pcb) -> bool) -> Result<(), String> {
        self.file.change(said, cuts, tracks)?;
        let bad = match self.again() {
            Ok(()) => {
                if right(&self.pcb) {
                    return Ok(());
                }
                "the board would not be read back as it was asked for, so nothing was changed".to_string()
            }
            Err(e) => format!("the board would not be read again, so nothing was changed: {e}"),
        };
        self.file.take_back();
        self.again()?;
        Err(bad)
    }

    /// Puts a component at a place and an angle, on the other side when `flips`. False when it is there already.
    pub fn put(&mut self, i: usize, at: P, turn: f64, flips: bool) -> Result<bool, String> {
        let old = self.pcb.feet.get(i).ok_or("there is no such component")?.clone();
        if !(at.0.abs() <= FAR && at.1.abs() <= FAR && turn.is_finite()) {
            return Err("a place is x,y in mm and at most 5 m away, and an angle is in degrees".into());
        }
        let at = even(at);
        // From -180 to 180, as KiCad has it for a footprint.
        let turn = 180. - (180. - turn).rem_euclid(360.);
        let (moves, turns) = (dist(at, old.at) > TOUCH, (turn - old.turn).rem_euclid(360.) > TOUCH);
        if !moves && !turns && !flips {
            return Ok(false);
        }
        let mut cuts = vec![];
        {
            let root = self.doc().root();
            let f = root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module")).nth(i).ok_or("there is no such component")?;
            crate::arrange::put(f, &old, at, turn, flips, &mut cuts)?;
        }
        let mut said = vec![];
        if flips {
            said.push(format!("flip {}", old.reference));
        }
        if moves {
            said.push(format!("move {} to {}", old.reference, place(at)));
        }
        if turns && !flips {
            said.push(format!("rotate {} to {}", old.reference, short(turn)));
        }
        self.change(&said.join(", "), cuts, &[], |b| b.feet.get(i).is_some_and(|n| crate::flip::follows(n, &old, at, turn, flips)))?;
        Ok(true)
    }

    /// The copper at a place: a pad before a via before a track. A zone is none.
    fn at(&self, at: P, layer: Option<&str>) -> Option<&Piece> {
        let d = dot(at, 0.);
        let there = self.pieces.iter().filter(|p| p.of != Of::Fill && layer.map_or(true, |l| p.on.has(l)) && close(&p.room, &(at, at), TOUCH) && d.apart(&p.shape, TOUCH).is_some());
        there.min_by_key(|p| match p.of { Of::Pad(..) => 0, Of::Via(_) => 1, _ => 2 })
    }

    /// The net of the copper at a place.
    pub fn net_at(&self, at: P, layer: &str) -> Option<&str> {
        self.at(at, Some(layer)).map(|p| p.net.as_str())
    }

    /// What of another net new copper would come nearer to than the clearance: how near, and what it is.
    fn clash(&self, shape: &Shape, on: &On, net: &str) -> Option<(f64, String)> {
        let reach = (self.rules.clearance - TOUCH).max(TOUCH);
        let room = shape.room();
        let mut best: Option<(f64, String)> = None;
        let mut hold = |d: f64, what: &dyn Fn() -> String| {
            if best.as_ref().map_or(true, |b| d < b.0) {
                best = Some((d, what()));
            }
        };
        for p in self.pieces.iter().filter(|p| p.of != Of::Fill && p.net != net && !p.shape.guess && p.on.meets(on) && close(&p.room, &room, reach)) {
            if let Some((d, ..)) = shape.apart(&p.shape, reach) {
                hold(d, &|| says(&self.pcb, p));
            }
        }
        for (name, hole) in &self.holes {
            if let Some((d, ..)) = shape.apart(hole, reach) {
                hold(d, &|| format!("the hole of {name}"));
            }
        }
        best
    }

    /// The same as an error when they touch, and as a warning when they are only too near.
    fn free(&self, what: &str, shapes: &[Shape], on: &On, net: &str) -> Result<Option<String>, String> {
        let worst = shapes.iter().filter_map(|s| self.clash(s, on, net)).min_by(|a, b| a.0.total_cmp(&b.0));
        match worst {
            Some((d, other)) if d <= TOUCH => Err(format!("{what} would touch {other}")),
            Some((d, other)) => Ok(Some(format!("{what} is {d:.3} mm from {other}. The clearance is {} mm", self.rules.clearance))),
            None => Ok(None),
        }
    }

    fn legs(way: &[P], width: f64) -> Vec<Shape> {
        way.windows(2).map(|w| Shape { points: w.to_vec(), radius: width / 2., ..Shape::default() }).collect()
    }

    /// From one place to another with one corner of 45 degrees, on the side where nothing is in the way.
    pub fn bend(&self, a: P, b: P, layer: &str, width: f64, net: &str) -> Vec<P> {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let m = dx.abs().min(dy.abs());
        if m < TOUCH || (dx.abs() - dy.abs()).abs() < TOUCH {
            return vec![a, b];
        }
        let d = (m * dx.signum(), m * dy.signum());
        let ways = [vec![a, (b.0 - d.0, b.1 - d.1), b], vec![a, (a.0 + d.0, a.1 + d.1), b]].map(|w| w.into_iter().map(even).collect::<Vec<P>>());
        let blocked = |w: &[P]| self.try_way(w, layer, width, net).is_err();
        let [first, second] = ways;
        if blocked(&first) && !blocked(&second) { second } else { first }
    }

    /// Whether a track along these places can be drawn: an error when it would touch another net, and what is too near.
    pub fn try_way(&self, way: &[P], layer: &str, width: f64, net: &str) -> Result<Option<String>, String> {
        self.free("The track", &Self::legs(way, width), &On::One(layer.into()), net)
    }

    /// Draws a track along these places. Its net is that of the copper at its ends. Gives back what is too near, if anything is.
    pub fn track(&mut self, way: &[P], layer: &str, width: Option<f64>) -> Result<Option<String>, String> {
        let way = simple(way);
        let width = width.unwrap_or(self.rules.width);
        if !(width >= 0.01 && width <= 100.) {
            return Err("the width of a track is from 0.01 to 100 mm".into());
        }
        if !self.layers.iter().any(|l| l == layer) {
            return Err(format!("the board has no copper layer {layer}. It has {}", self.layers.join(", ")));
        }
        let (first, last) = match way.as_slice() {
            [a, .., b] => (*a, *b),
            _ => return Err("a track needs two different places".into()),
        };
        if way.iter().any(|p| !(p.0.abs() <= FAR && p.1.abs() <= FAR)) {
            return Err("a place is x,y in mm and at most 5 m away".into());
        }
        let ends: Vec<&Piece> = [first, last].iter().filter_map(|p| self.at(*p, Some(layer))).collect();
        if let Some(p) = ends.iter().find(|p| p.net.is_empty()) {
            return Err(format!("{} has no net, so a track there connects nothing", says(&self.pcb, p).trim_end_matches(" (no net)")));
        }
        let net = match ends.as_slice() {
            [] => return Err(format!("a track starts or ends at a pad, a track or a via on {layer}")),
            [a, b] if a.net != b.net => return Err(format!("{} and {} are on different nets", says(&self.pcb, a), says(&self.pcb, b))),
            [a, ..] => a.net.clone(),
        };
        let same = |a: P, b: P| dist(a, b) < TOUCH;
        if way.len() == 2 && self.pcb.tracks.iter().any(|t| t.layer == layer && t.mid.is_none() && (same(t.from, first) && same(t.to, last) || same(t.from, last) && same(t.to, first))) {
            return Err("there is a track already".into());
        }
        let near = self.try_way(&way, layer, width, &net)?;
        let on = self.file.net(&net)?;
        let new: Vec<String> = way.windows(2).map(|w| format!("(segment (start {} {}) (end {} {}) (width {}) (layer \"{layer}\") {on} {})", short(w[0].0), short(w[0].1), short(w[1].0), short(w[1].1), short(width), self.file.id())).collect();
        let said = format!("track {} on {layer} width {}", way.iter().map(|p| place(*p)).collect::<Vec<_>>().join(" "), short(width));
        let count = self.pcb.tracks.len() + new.len();
        self.change(&said, vec![], &new, |b| b.tracks.len() == count && b.tracks.iter().filter(|t| t.net == net).count() >= way.len() - 1)?;
        Ok(near)
    }

    /// Puts a via through all layers on the copper at a place.
    pub fn via(&mut self, at: P) -> Result<Option<String>, String> {
        let at = even(at);
        let net = match self.at(at, None) {
            None => return Err("a via goes on a pad or a track".into()),
            Some(p) if p.net.is_empty() => return Err(format!("{} has no net, so a via there connects nothing", says(&self.pcb, p).trim_end_matches(" (no net)"))),
            Some(p) if matches!(p.of, Of::Via(_)) || matches!(p.of, Of::Pad(f, k) if self.pcb.feet[f].pads[k].drill.is_some()) => return Err(format!("{} connects all layers there already", says(&self.pcb, p))),
            Some(p) => p.net.clone(),
        };
        if self.layers.len() < 2 {
            return Err("the board has one copper layer".into());
        }
        let near = self.free("The via", &[dot(at, self.rules.via / 2.)], &ALL, &net)?;
        let new = format!("(via (at {} {}) (size {}) (drill {}) (layers \"F.Cu\" \"B.Cu\") {} {})", short(at.0), short(at.1), short(self.rules.via), short(self.rules.hole), self.file.net(&net)?, self.file.id());
        let count = self.pcb.vias.len() + 1;
        self.change(&format!("via {}", place(at)), vec![], &[new], |b| b.vias.len() == count && b.vias.iter().any(|v| v.0 == net && dist(v.1, at) < TOUCH))?;
        Ok(near)
    }

    /// Deletes tracks and vias.
    pub fn delete(&mut self, what: &BTreeSet<Thing>) -> Result<(), String> {
        if what.iter().any(|t| matches!(t, Thing::Foot(_))) {
            return Err("a component is deleted in the schematic. On the board, tracks and vias are deleted".into());
        }
        let (tracks, vias) = (what.iter().filter(|t| matches!(t, Thing::Track(_))).count(), what.iter().filter(|t| matches!(t, Thing::Via(_))).count());
        if what.is_empty() {
            return Err("nothing to delete".into());
        }
        let mut cuts = vec![];
        {
            let root = self.doc().root();
            let (mut t, mut v) = (0, 0);
            for n in root.items() {
                let me = match n.name() {
                    "segment" | "arc" => {
                        t += 1;
                        Thing::Track(t - 1)
                    }
                    "via" => {
                        v += 1;
                        Thing::Via(v - 1)
                    }
                    _ => continue,
                };
                if what.contains(&me) {
                    if is_locked(n) {
                        return Err(format!("the {} is locked. Unlock it in KiCad first", if matches!(me, Thing::Via(_)) { "via" } else { "track" }));
                    }
                    cuts.push((self.file.whole(n.place()), String::new()));
                }
            }
        }
        let said = match what.iter().next() {
            Some(Thing::Track(i)) if what.len() == 1 => {
                let t = self.pcb.tracks.get(*i).ok_or("there is no such track")?;
                format!("delete track {} on {}", place(even(t.mid.unwrap_or(((t.from.0 + t.to.0) / 2., (t.from.1 + t.to.1) / 2.)))), t.layer)
            }
            Some(Thing::Via(i)) if what.len() == 1 => format!("delete via {}", place(self.pcb.vias.get(*i).ok_or("there is no such via")?.1)),
            _ => {
                let many = |n: usize, one: &str| (n > 0).then(|| format!("{n} {one}{}", if n == 1 { "" } else { "s" }));
                format!("delete {}", many(tracks, "track").into_iter().chain(many(vias, "via")).collect::<Vec<_>>().join(", "))
            }
        };
        let left = (self.pcb.tracks.len() - tracks, self.pcb.vias.len() - vias);
        self.change(&said, cuts, &[], |b| (b.tracks.len(), b.vias.len()) == left)
    }

    /// What a person points at, on the layers that are shown. A pad and the room of a component mean the component.
    pub fn under(&self, at: P, near: f64, seen: &dyn Fn(&str) -> bool) -> Option<Thing> {
        let shown = |on: &On| self.layers.iter().any(|l| on.has(l) && seen(l));
        let hit = |p: &&Piece, by: f64| shown(&p.on) && close(&p.room, &(at, at), by) && dot(at, 0.).apart(&p.shape, by).is_some();
        let own = |k: fn(&Of) -> bool| self.pieces.iter().filter(move |p| k(&p.of));
        if let Some(Of::Via(i)) = own(|o| matches!(o, Of::Via(_))).find(|p| hit(p, 0.)).map(|p| p.of) {
            return Some(Thing::Via(i));
        }
        if let Some(Of::Pad(f, _)) = own(|o| matches!(o, Of::Pad(..))).find(|p| hit(p, 0.)).map(|p| p.of) {
            return Some(Thing::Foot(f));
        }
        // The front lies on top, and of two on one layer the one whose middle is nearer.
        let line = |p: &Piece| p.shape.edges().iter().map(|e| dist(at, nearest(at, e.0, e.1))).fold(f64::INFINITY, f64::min);
        let depth = |p: &Piece| self.layers.iter().position(|l| p.on.has(l)).unwrap_or(0);
        if let Some(Of::Track(i)) = own(|o| matches!(o, Of::Track(_))).filter(|p| hit(p, near)).min_by(|a, b| depth(a).cmp(&depth(b)).then(line(a).total_cmp(&line(b)))).map(|p| p.of) {
            return Some(Thing::Track(i));
        }
        let size = |r: &(P, P)| (r.1 .0 - r.0 .0) * (r.1 .1 - r.0 .1);
        self.rooms.iter().enumerate().filter(|(i, r)| close(r, &(at, at), 0.) && seen(if self.pcb.feet[*i].back { "B.Cu" } else { "F.Cu" })).min_by(|a, b| size(a.1).total_cmp(&size(b.1))).map(|(i, _)| Thing::Foot(i))
    }

    /// Where a press of the track tool goes: the copper of the net that is near, or else a step of the grid. With the copper, its name.
    pub fn catch(&self, at: P, near: f64, layer: &str, net: Option<&str>, grid: f64) -> (P, Option<String>) {
        let mut best: Option<((u8, f64), P, &Piece)> = None;
        for p in self.pieces.iter().filter(|p| p.of != Of::Fill && !p.net.is_empty() && p.on.has(layer) && net.map_or(true, |n| p.net == n) && close(&p.room, &(at, at), near)) {
            let Some((d, ..)) = dot(at, 0.).apart(&p.shape, near) else { continue };
            let found = match p.of {
                Of::Pad(..) => ((0, d), p.ends[0]),
                Of::Via(_) => ((1, d), p.ends[0]),
                _ => match p.ends.iter().map(|e| (dist(at, *e), *e)).min_by(|a, b| a.0.total_cmp(&b.0)) {
                    Some((d, e)) if d <= near => ((2, d), e),
                    // In the middle of a track, which gets a branch there.
                    _ => match p.shape.edges().iter().map(|e| nearest(at, e.0, e.1)).min_by(|a, b| dist(at, *a).total_cmp(&dist(at, *b))) {
                        Some(e) => ((3, d), e),
                        None => continue,
                    },
                },
            };
            if best.as_ref().map_or(true, |b| found.0 .0 < b.0 .0 || found.0 .0 == b.0 .0 && found.0 .1 < b.0 .1) {
                best = Some((found.0, found.1, p));
            }
        }
        match best {
            Some((_, e, p)) => (even(e), Some(says(&self.pcb, p))),
            None => (snap(at, grid), None),
        }
    }

    /// The copper of a component as it would lie at a place and an angle: outlines, and how far the copper goes around each.
    pub fn ghost(&self, i: usize, at: P, turn: f64) -> Vec<Shape> {
        let Some(f) = self.pcb.feet.get(i) else { return vec![] };
        let to = |p: P| {
            let r = turned((p.0 - f.at.0, p.1 - f.at.1), turn - f.turn);
            (at.0 + r.0, at.1 + r.1)
        };
        self.pieces.iter().filter(|p| matches!(p.of, Of::Pad(k, _) if k == i) && !p.shape.guess).map(|p| Shape { points: p.shape.points.iter().map(|q| to(*q)).collect(), ..p.shape.clone() }).collect()
    }

    fn foot(&self, name: &str) -> Result<usize, String> {
        let all: Vec<usize> = self.pcb.feet.iter().enumerate().filter(|f| f.1.reference == name).map(|f| f.0).collect();
        match all.as_slice() {
            [one] => Ok(*one),
            [] => Err(format!("the board has no component {name}")),
            many => Err(format!("the board has {} components {name}. Give each its own reference first", many.len())),
        }
    }

    /// A place in the words of a command: "12.5,30", or the pad "R1.2".
    fn spot(&self, word: &str) -> Result<(P, Option<bool>), String> {
        if let Some((x, y)) = word.split_once(',') {
            return Ok((pair(x, y).ok_or_else(|| format!("{word} is not a position x,y in mm"))?, None));
        }
        let (name, number) = word.rsplit_once('.').ok_or_else(|| format!("{word} is neither a pad such as R1.2 nor a position x,y"))?;
        let f = &self.pcb.feet[self.foot(name)?];
        let p = f.pads.iter().find(|p| p.number == number).ok_or_else(|| format!("{name} has no pad {number}"))?;
        // Whether it is on the back only.
        Ok((p.mid, Some(p.back && !p.front)))
    }

    /// Does one command, and gives back what a person should look at.
    pub fn say(&mut self, line: &str) -> Result<Option<String>, String> {
        let mut words: Vec<&str> = line.split_whitespace().collect();
        let mut after = |name: &str| -> Result<Option<String>, String> {
            let Some(i) = words.iter().position(|w| *w == name) else { return Ok(None) };
            if i + 1 >= words.len() {
                return Err(format!("\"{name}\" needs a word behind it"));
            }
            let v = words[i + 1].to_string();
            words.drain(i..i + 2);
            Ok(Some(v))
        };
        let (layer, width) = (after("on")?, after("width")?);
        let kind = words.first().copied().unwrap_or("");
        if width.is_some() && kind != "track" || layer.is_some() && kind != "track" && !matches!(words.as_slice(), ["delete", "track", _]) {
            return Err(format!("\"{line}\" has words that do not belong to it"));
        }
        let done = |r: Result<bool, String>| r.map(|moved| (!moved).then(|| "It is there already.".to_string()));
        match words.as_slice() {
            ["move", name, how @ ("to" | "by"), at] => {
                let i = self.foot(name)?;
                let (x, y) = at.split_once(',').and_then(|(x, y)| pair(x, y)).ok_or_else(|| format!("{at} is not x,y in mm"))?;
                let f = &self.pcb.feet[i];
                let (to, turn) = (if *how == "by" { (f.at.0 + x, f.at.1 + y) } else { (x, y) }, f.turn);
                done(self.put(i, to, turn, false))
            }
            ["rotate", name, rest @ ..] if matches!(rest, [_] | ["to", _]) => {
                let i = self.foot(name)?;
                let word = rest[rest.len() - 1];
                let deg = word.parse::<f64>().ok().filter(|d| d.is_finite()).ok_or_else(|| format!("{word} is not an angle in degrees"))?;
                let f = &self.pcb.feet[i];
                let (at, turn) = (f.at, if rest.len() == 2 { deg } else { f.turn + deg });
                done(self.put(i, at, turn, false))
            }
            ["flip", name] => {
                let i = self.foot(name)?;
                let f = &self.pcb.feet[i];
                let (at, turn) = (f.at, -f.turn);
                done(self.put(i, at, turn, true))
            }
            ["track", from, rest @ ..] if !rest.is_empty() => {
                let first = self.spot(from)?;
                let mut way = vec![first.0];
                let mut back = first.1;
                for w in rest {
                    let s = self.spot(w)?;
                    back = back.or(s.1);
                    way.push(s.0);
                }
                let layer = layer.unwrap_or_else(|| if back == Some(true) { "B.Cu" } else { "F.Cu" }.to_string());
                let width = width.map(|w| w.parse::<f64>().map_err(|_| format!("{w} is not a width in mm"))).transpose()?;
                // Between two places the corner is found. With corners given, it goes as they say.
                if let [a, b] = way[..] {
                    let net = self.net_at(a, &layer).or(self.net_at(b, &layer)).unwrap_or("").to_string();
                    way = self.bend(a, b, &layer, width.unwrap_or(self.rules.width), &net);
                }
                self.track(&way, &layer, width)
            }
            ["via", at] => {
                let at = self.spot(at)?.0;
                self.via(at)
            }
            ["delete", "track", at] => {
                let at = self.spot(at)?.0;
                let on = |i: usize| layer.as_ref().map_or(true, |l| self.pcb.tracks[i].layer == *l);
                let all: Vec<Thing> = self.pieces.iter().filter_map(|p| if let Of::Track(i) = p.of { (on(i) && dot(at, 0.).apart(&p.shape, TOUCH).is_some()).then_some(Thing::Track(i)) } else { None }).collect();
                match all.as_slice() {
                    [one] => self.delete(&[*one].into()).map(|()| None),
                    [] => Err(format!("there is no track at {}", place(at))),
                    many => Err(format!("{} tracks meet at {}. Name a place that only one of them is at, or its layer with \"on B.Cu\"", many.len(), place(at))),
                }
            }
            ["delete", "via", at] => {
                let at = self.spot(at)?.0;
                let i = self.pcb.rings.iter().position(|v| dist(v.1, at) <= v.2 / 2. + TOUCH).ok_or_else(|| format!("there is no via at {}", place(at)))?;
                self.delete(&[Thing::Via(i)].into()).map(|()| None)
            }
            ["delete", "net", name] => {
                let nets: Vec<String> = self.pieces.iter().filter(|p| !p.net.is_empty()).map(|p| p.net.clone()).collect();
                let net = net_named(&nets, name)?;
                let all: BTreeSet<Thing> = self.pieces.iter().filter(|p| p.net == *net).filter_map(|p| match p.of { Of::Track(i) => Some(Thing::Track(i)), Of::Via(i) => Some(Thing::Via(i)), _ => None }).collect();
                if all.is_empty() {
                    return Err(format!("{net} has no tracks and no vias"));
                }
                self.delete(&all).map(|()| None)
            }
            _ => Err(format!("\"{line}\" is not a command. Commands: move, rotate, flip, track, via, delete")),
        }
    }
}

fn pair(x: &str, y: &str) -> Option<P> {
    let n = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() <= FAR);
    Some((n(x)?, n(y)?))
}

pub fn snap(at: P, grid: f64) -> P {
    even(((at.0 / grid).round() * grid, (at.1 / grid).round() * grid))
}

/// The example board: a small two-layer board with half of its connections drawn.
pub const SAMPLE: &str = include_str!("../examples/board/sensor-supply.kicad_pcb");

/// Writes the example into a folder of its own. One that is there already is left as it is, with what somebody did in it.
pub fn put_sample(place: &Path) -> Result<PathBuf, String> {
    let folder = place.join("board-layout-example");
    let failed = |e: std::io::Error| format!("The example could not be written into {}: {e}", folder.display());
    std::fs::create_dir_all(&folder).map_err(failed)?;
    let board = folder.join("sensor-supply.kicad_pcb");
    if !board.exists() {
        std::fs::write(&board, SAMPLE).map_err(failed)?;
    }
    Ok(board)
}

/// The command of [`crate::rows_b`].
pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (mut file, mut to, mut json, mut lines) = (None, None, false, vec![]);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--json" => json = true,
            "-" => {
                for l in std::io::stdin().lines() {
                    lines.push(l.map_err(|e| format!("could not read standard input: {e}"))?);
                }
            }
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ if file.is_none() => file = Some(a),
            _ => lines.push(a),
        }
    }
    lines.retain(|l| !l.trim().is_empty() && !l.trim_start().starts_with("//"));
    let file = file.ok_or(USAGE)?;
    let absolute = |p: PathBuf| std::path::absolute(&p).unwrap_or(p);
    let (path, to) = (absolute(PathBuf::from(&file)), to.map(absolute));
    if [Some(&path), to.as_ref()].into_iter().flatten().any(|p| !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("kicad_pcb"))) {
        return Err("a board is a .kicad_pcb file".into());
    }
    // Held from before it is read until it is written, so that of many runs at once none writes over another.
    let writes = !lines.is_empty() || to.is_some();
    let turn = if writes { Some(mine::hold(&path)?) } else { None };
    let mut e = Editor::open(&path).map_err(|e| format!("could not open {file}: {e}"))?;
    let mut done = vec![];
    for (k, l) in lines.iter().enumerate() {
        let note = e.say(l).map_err(|e| format!("command {} failed ({l}): {}. File not changed", k + 1, e.trim_end_matches('.')))?;
        done.push((l.clone(), note));
    }
    let mut notes = vec![];
    let saved = to.as_ref().unwrap_or(&path);
    if writes {
        notes = e.keep(saved, Some(&path)).map_err(|e| format!("file not changed. {e}"))?;
    }
    drop(turn);
    if e.stale() {
        notes.push(STALE.into());
    }
    let s = look(&e.pcb);
    let (b, name) = (&e.pcb, saved.display().to_string());
    if json {
        let v = json!({
            "file": name, "saved": writes,
            "done": done.iter().map(|(c, n)| json!({"command": c, "note": n})).collect::<Vec<_>>(),
            "components": b.feet.iter().map(|f| json!({"reference": f.reference, "value": f.value, "x_mm": f.at.0, "y_mm": f.at.1, "angle": f.turn, "side": if f.back { "back" } else { "front" }})).collect::<Vec<_>>(),
            "layers": e.layers, "tracks": b.tracks.len(), "vias": b.vias.len(),
            "unconnected": s.airs.iter().map(|a| json!({"net": a.net, "from": a.from.what, "from_mm": [a.from.at.0, a.from.at.1], "to": a.to.what, "to_mm": [a.to.at.0, a.to.at.1]})).collect::<Vec<_>>(),
            "short_circuits": s.shorts.iter().map(|x| json!({"what": x.0, "at_mm": [x.1 .0, x.1 .1]})).collect::<Vec<_>>(),
            "overlaps": s.overlaps, "not_checked": s.unsure, "notes": notes,
        });
        println!("{v:#}");
        return Ok(0);
    }
    for (c, n) in &done {
        println!("Done: {c}{}", n.as_ref().map_or(String::new(), |n| format!("\n  Note: {}.", n.trim_end_matches('.'))));
    }
    if writes {
        println!("Saved {name}.");
    }
    notes.iter().for_each(|n| println!("{n}"));
    println!("{} components, {} tracks, {} vias, {} copper layers.", b.feet.len(), b.tracks.len(), b.vias.len(), e.layers.len());
    list("Not connected", &s.airs.iter().map(Air::text).collect::<Vec<_>>());
    list("Short circuits", &s.shorts.iter().map(|x| format!("{} at {:.2}, {:.2}", x.0, x.1 .0, x.1 .1)).collect::<Vec<_>>());
    list("Components on each other", &s.overlaps);
    s.unsure.iter().for_each(|u| println!("{u}"));
    println!("Run KiCad's DRC before you order.");
    Ok(0)
}

/// Said when a board with filled zones was changed.
pub const STALE: &str = "The copper zones are filled as before the change. Press B in KiCad to fill them again.";

fn list(title: &str, all: &[String]) {
    println!("{title}: {}", all.len());
    all.iter().take(40).for_each(|l| println!("  {l}"));
    if all.len() > 40 {
        println!("  and {} more; --json has them all", all.len() - 40);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_has_only_its_corners() {
        assert_eq!(simple(&[(0., 0.), (1., 0.), (1., 0.), (3., 0.), (4., 1.), (5., 2.), (5., 4.)]), [(0., 0.), (3., 0.), (5., 2.), (5., 4.)]);
        // Straight back is a corner.
        assert_eq!(simple(&[(0., 0.), (2., 0.), (1., 0.)]).len(), 3);
    }

    #[test]
    fn the_rules_are_those_of_the_project() {
        let r = Rules::of(r#"{"board": {"design_settings": {"rules": {"min_clearance": 0.12}}}, "net_settings": {"classes": [{"name": "Power", "track_width": 2}, {"name": "Default", "clearance": 0.1, "track_width": 0.15, "via_diameter": 0.5, "via_drill": 0.25}]}}"#);
        assert_eq!(r, Rules { clearance: 0.12, width: 0.15, via: 0.5, hole: 0.25 });
        assert_eq!(Rules::of("no project"), Rules::default());
    }
}
