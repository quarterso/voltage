//! The checks before an order: the outline, the drills, the narrowest track and gap, the layers that are missing.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::areas::areas;
use crate::copper::{self, Copper};
use crate::excellon::{self, Drills};
use crate::geom::{self, Bounds, P};
use crate::gerber::{self, Aperture, Layer, Shape};
use crate::{Error, Limits};

/// Which side of the board. `Inner(n)` is copper layer n counted from the top, so the first inner layer is 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Top,
    Inner(u16),
    Bottom,
}

/// What a Gerber file is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    Copper(Side),
    /// The lacquer over the copper, with openings where it is soldered.
    Mask(Side),
    /// The print.
    Silk(Side),
    /// Where solder paste goes. Only an assembler needs it.
    Paste(Side),
    /// The edge of the board.
    Outline,
    /// A drawing, a glue layer, or a file whose purpose could not be told.
    Other,
}

impl Role {
    /// From the `.FileFunction` attribute, with the values the Gerber specification lists for it.
    pub fn from_function(f: &str) -> Role {
        let mut parts = f.split(',').map(str::trim);
        let kind = parts.next().unwrap_or("").to_ascii_lowercase();
        let rest: Vec<String> = parts.map(str::to_ascii_lowercase).collect();
        let side = if rest.iter().any(|r| r == "top") {
            Some(Side::Top)
        } else if rest.iter().any(|r| r == "bot") {
            Some(Side::Bottom)
        } else {
            None
        };
        match kind.as_str() {
            "copper" => {
                let n = rest.iter().find_map(|r| r.strip_prefix('l').and_then(|n| n.parse::<u16>().ok()));
                match (side, n) {
                    (Some(s), _) => Role::Copper(s),
                    (None, Some(n)) => Role::Copper(Side::Inner(n)),
                    _ => Role::Other,
                }
            }
            "soldermask" => side.map_or(Role::Other, Role::Mask),
            "legend" => side.map_or(Role::Other, Role::Silk),
            "paste" => side.map_or(Role::Other, Role::Paste),
            "profile" => Role::Outline,
            _ => Role::Other,
        }
    }

    /// From the name of the file, when the file itself does not say. Knows the endings Protel made usual (GTL, GBL,
    /// GTS, GBS, GTO, GBO, GTP, GBP, GKO, GM1, G2...) and the names KiCad gives (F_Cu, In1_Cu, Edge_Cuts...).
    /// An inner layer named `.G2` is taken as copper layer 2, and KiCad's `In1_Cu` also, because it is the second
    /// layer from the top. Altium's `.G1` and `.GP1` give layer 1 here; [`check`] then counts all inner layers one up.
    /// What Altium writes beside the layers of the board is `Other`: the drill drawing and guide (GD1, GG1), the pad masters
    /// (GPT, GPB) and the mechanical layers from the second on (GM2, GM13).
    pub fn from_name(name: &str) -> Option<Role> {
        let lower = name.to_ascii_lowercase();
        let flat: String = lower.chars().map(|c| if c == '.' || c == '-' || c == ' ' { '_' } else { c }).collect();
        for (word, role) in [
            ("f_cu", Role::Copper(Side::Top)),
            ("b_cu", Role::Copper(Side::Bottom)),
            ("f_mask", Role::Mask(Side::Top)),
            ("b_mask", Role::Mask(Side::Bottom)),
            ("f_silk", Role::Silk(Side::Top)),
            ("b_silk", Role::Silk(Side::Bottom)),
            ("f_paste", Role::Paste(Side::Top)),
            ("b_paste", Role::Paste(Side::Bottom)),
            ("edge_cuts", Role::Outline),
        ] {
            if flat.contains(word) {
                return Some(role);
            }
        }
        if let Some(i) = flat.find("_cu") {
            let before = flat.get(..i).unwrap_or("");
            let digits = before.bytes().rev().take_while(u8::is_ascii_digit).count();
            let (stem, number) = before.split_at(before.len() - digits);
            if stem.ends_with("in")
                && let Ok(n) = number.parse::<u16>()
            {
                return Some(Role::Copper(Side::Inner(n.saturating_add(1))));
            }
        }
        let ext = lower.rsplit_once('.').map(|(_, e)| e)?;
        Some(match ext {
            "gtl" => Role::Copper(Side::Top),
            "gbl" => Role::Copper(Side::Bottom),
            "gts" => Role::Mask(Side::Top),
            "gbs" => Role::Mask(Side::Bottom),
            "gto" => Role::Silk(Side::Top),
            "gbo" => Role::Silk(Side::Bottom),
            "gtp" => Role::Paste(Side::Top),
            "gbp" => Role::Paste(Side::Bottom),
            "gko" | "gm1" | "gml" => Role::Outline,
            "gpt" | "gpb" => Role::Other,
            _ if ["gd", "gg", "gm"].iter().any(|p| ext.strip_prefix(p).is_some_and(|n| n.parse::<u16>().is_ok())) => Role::Other,
            _ => {
                let n = ext.strip_prefix("gp").or_else(|| ext.strip_prefix('g'))?.parse::<u16>().ok()?;
                Role::Copper(Side::Inner(n))
            }
        })
    }

    /// The role in plain words.
    pub fn words(&self) -> String {
        let side = |s: &Side| match s {
            Side::Top => "top".to_string(),
            Side::Bottom => "bottom".to_string(),
            Side::Inner(n) => format!("layer {n}"),
        };
        match self {
            Role::Copper(s) => format!("copper, {}", side(s)),
            Role::Mask(s) => format!("solder mask, {}", side(s)),
            Role::Silk(s) => format!("print, {}", side(s)),
            Role::Paste(s) => format!("paste, {}", side(s)),
            Role::Outline => "outline".into(),
            Role::Other => "other".into(),
        }
    }
}

/// The files of one board.
#[derive(Debug, Clone, Default)]
pub struct Board {
    /// Name, purpose and content of each Gerber file.
    pub layers: Vec<(String, Role, Layer)>,
    /// Name and content of each drill file.
    pub drills: Vec<(String, Drills)>,
    /// Files that are Gerber or Excellon and could not be read, and why.
    pub unread: Vec<(String, Error)>,
    /// Files that are neither, by name.
    pub skipped: Vec<String>,
    /// Links and folders in the folder, by name. They were not opened.
    pub not_entered: Vec<String>,
    /// Objects, holes and points that the files taken so far hold together.
    pub held: usize,
    pub limits: Limits,
}

impl Board {
    /// Takes one file by its name and bytes and finds out itself what it is.
    pub fn add(&mut self, name: &str, data: &[u8]) {
        let head = String::from_utf8_lossy(&data[..data.len().min(8192)]).into_owned();
        let gerber = ["%FS", "%MO", "%AD", "%TF", "%AM"].iter().any(|k| head.contains(k)) || head.trim_start().starts_with("G04");
        let excellon = !gerber && (head.lines().any(|l| l.trim() == "M48") || head.lines().any(|l| is_tool(l.trim())));
        if gerber {
            match gerber::read(data, &self.limits) {
                Ok(layer) => {
                    let points: usize = layer.objects.iter().map(|o| if let Shape::Region { contour } = &o.shape { contour.len() } else { 1 }).sum();
                    let macros: usize = layer.apertures.values().map(|a| if let Aperture::Macro { parts, .. } = a { parts.iter().map(gerber::Part::cost).sum() } else { 0 }).sum();
                    if !self.hold(points.saturating_add(macros)) {
                        self.unread.push((name.into(), Error::TooMany("objects in all files together")));
                        return;
                    }
                    let role = layer.file_function.as_deref().map(Role::from_function).filter(|r| *r != Role::Other).or_else(|| Role::from_name(name)).unwrap_or(Role::Other);
                    self.layers.push((name.into(), role, layer));
                }
                Err(e) => self.unread.push((name.into(), e)),
            }
        } else if excellon {
            match excellon::read(data, &self.limits) {
                Ok(d) if self.hold(d.hits.len()) => self.drills.push((name.into(), d)),
                Ok(_) => self.unread.push((name.into(), Error::TooMany("objects in all files together"))),
                Err(e) => self.unread.push((name.into(), e)),
            }
        } else {
            self.skipped.push(name.into());
        }
    }

    /// Counts what one more file holds. All files together may hold four files full of objects and one of points.
    fn hold(&mut self, more: usize) -> bool {
        let sum = self.held.saturating_add(more);
        let fits = sum <= self.limits.objects.saturating_mul(4).saturating_add(self.limits.points);
        if fits {
            self.held = sum;
        }
        fits
    }
}

/// The n of "Copper,Ln,..." in a FileFunction.
fn layer_number(f: &str) -> Option<u16> {
    f.split(',').map(str::trim).find_map(|p| p.strip_prefix(['L', 'l']).and_then(|n| n.parse().ok()))
}

/// Whether a name is one that a layer or a drill file has. A `.txt` can be a drill file or a letter, so it is not one.
fn named_for_a_board(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "gbr" | "ger" | "drl" | "xln" | "exc" | "drd") || Role::from_name(&format!("x.{ext}")).is_some_and(|r| r != Role::Other)
}

/// Whether a file has the name of a mechanical layer that is not taken as the outline: GM2, GM13.
fn mechanical(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    ext.strip_prefix("gm").is_some_and(|n| n.parse::<u16>().is_ok_and(|n| n > 1))
}

fn is_tool(l: &str) -> bool {
    let b = l.as_bytes();
    b.first() == Some(&b'T') && b.get(1).is_some_and(u8::is_ascii_digit) && l.contains('C')
}

/// What the board house allows, in millimetres. Nothing is filled in: the numbers differ from house to house and
/// from price to price, so they come from the page of the one the order goes to. A limit that is `None` is not
/// checked; the measured value is still in the report.
#[derive(Debug, Clone, PartialEq)]
pub struct Rules {
    /// The narrowest track that can be etched, mm.
    pub track_mm: Option<f64>,
    /// The narrowest gap between copper, mm.
    pub gap_mm: Option<f64>,
    /// The smallest drill, mm.
    pub drill_mm: Option<f64>,
    /// The largest drill, mm.
    pub drill_max_mm: Option<f64>,
    /// The least material between two holes, edge to edge, mm.
    pub hole_wall_mm: Option<f64>,
    /// How many copper layers the board is meant to have. Without it, only holes in the numbering are found.
    pub copper_layers: Option<u16>,
    /// The board has no solder mask, so none is missing.
    pub no_mask: bool,
    /// The board has no hole, so no drill file is missing.
    pub no_holes: bool,
    /// Plated half holes on the edge of the board, as a module has them that is soldered down by its edge: how many there
    /// are meant to be, and then their pads may reach over it too. Without it no hole may reach over the edge. Holes that are
    /// not plated never may; three or more small ones in a row are a question.
    pub half_holes: Option<usize>,
    /// Gaps wider than this are not looked for, mm.
    pub look_mm: f64,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { track_mm: None, gap_mm: None, drill_mm: None, drill_max_mm: None, hole_wall_mm: None, copper_layers: None, no_mask: false, no_holes: false, half_holes: None, look_mm: 0.5 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Do not order like this.
    Stop,
    /// Look at it first.
    Warn,
    /// Good to know.
    Note,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub level: Level,
    /// A short fixed word for the kind, for programs: "outline-open", "track-narrow".
    pub code: &'static str,
    /// The file it is about, or empty when it is about the folder.
    pub file: String,
    pub text: String,
    /// Where on the board, mm, when it has a place.
    pub at_mm: Option<P>,
}

/// The edge of the board.
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub file: String,
    /// Every line end meets exactly one other, so the edge is closed loops and nothing else.
    pub closed: bool,
    /// Ends that meet nothing, mm. At most 16 are kept; `open_count` has them all.
    pub open_ends_mm: Vec<P>,
    pub open_count: usize,
    /// Points where more than two lines meet.
    pub branches: usize,
    /// The box around the edge, measured on the middle of its lines, mm.
    pub width_mm: f64,
    pub height_mm: f64,
    /// The area inside the largest loop, mm². Cutouts are not taken off. `None` when there is no closed loop.
    pub area_mm2: Option<f64>,
    /// Closed loops. One is the board; the others are cutouts or further boards.
    pub loops: usize,
    pub bounds: Bounds,
    /// Every closed loop, the largest first.
    rings: Vec<Vec<P>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub file: String,
    pub number: u32,
    pub diameter_mm: f64,
    pub holes: usize,
    pub slots: usize,
    pub plated: Option<bool>,
}

/// All holes of the board.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Holes {
    /// One line for each tool of each file that drills at least once.
    pub tools: Vec<Tool>,
    pub smallest_mm: Option<f64>,
    pub largest_mm: Option<f64>,
    pub holes: usize,
    pub slots: usize,
    /// The least material between two holes or slots, edge to edge, mm. Negative when two overlap. The pieces of one
    /// routed slot count as one. `None` with fewer than two holes or when the search was not finished.
    pub least_wall_mm: Option<f64>,
    pub least_wall_at_mm: Option<P>,
    pub wall_search_complete: bool,
    /// Holes and slots that lie outside every loop of the outline, or have an end there that the edge does not cut.
    pub outside_outline: usize,
    /// Holes and slots that the edge of the board cuts, and that are not allowed as half holes.
    pub over_edge: usize,
    /// Holes that the edge cuts and that [`Rules::half_holes`] allows. Zero without that rule.
    pub half: usize,
    /// Holes and slots inside a loop that lies in another loop: in a cutout, or in one board of a panel.
    pub in_inner_loop: usize,
}

/// Everything the checks found.
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// Worst first.
    pub findings: Vec<Finding>,
    pub outline: Option<Outline>,
    /// Each copper layer by file name.
    pub copper: Vec<(String, Role, Copper)>,
    pub holes: Holes,
    /// Layers a board needs that are not there.
    pub missing: Vec<Role>,
    /// How many copper layers the board is to have: by the rules, or else by the word of the bottom layer. `None` when
    /// nobody says it. Then a missing inner layer may go unseen.
    pub layers_told: Option<u16>,
}

impl Report {
    /// True when nothing says stop.
    pub fn may_order(&self) -> bool {
        !self.findings.iter().any(|f| f.level == Level::Stop)
    }

    /// The findings of one kind.
    pub fn of(&self, code: &str) -> Vec<&Finding> {
        self.findings.iter().filter(|f| f.code == code).collect()
    }

    /// The report as lines of text, for a terminal.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        match &self.outline {
            Some(o) => {
                let area = o.area_mm2.map_or(String::new(), |a| format!(", {a:.1} mm2 inside"));
                out.push(format!("outline   {:.3} x {:.3} mm, {}{area}", o.width_mm, o.height_mm, if o.closed { "closed" } else { "OPEN" }));
            }
            None => out.push("outline   none".into()),
        }
        for (file, role, c) in &self.copper {
            let track = c.smallest_track_mm.map_or("no drawn lines".into(), |t| format!("narrowest track {t:.4} mm"));
            let exact = if c.gap.exact { "" } else { " (not exact)" };
            let gap = match (c.gap.complete, c.gap.smallest_mm) {
                (false, _) => "gap not measured (layer too large)".to_string(),
                (true, Some(g)) => format!("narrowest gap {g:.4} mm{exact}"),
                (true, None) => format!("no gap under {:.3} mm{exact}", c.gap.looked_mm),
            };
            out.push(format!("copper    {} ({file}): {track}, {gap}", role.words()));
        }
        match (self.holes.smallest_mm, self.holes.largest_mm) {
            (Some(a), Some(b)) => out.push(format!("holes     {} holes and {} slots, drills {a:.3} to {b:.3} mm", self.holes.holes, self.holes.slots)),
            _ => out.push("holes     none".into()),
        }
        for t in &self.holes.tools {
            let plated = match t.plated {
                Some(true) => ", plated",
                Some(false) => ", not plated",
                None => "",
            };
            out.push(format!("  T{:<3} {:.3} mm  {} holes, {} slots{plated}  ({})", t.number, t.diameter_mm, t.holes, t.slots, t.file));
        }
        for f in &self.findings {
            let level = match f.level {
                Level::Stop => "STOP",
                Level::Warn => "look",
                Level::Note => "note",
            };
            let at = f.at_mm.map_or(String::new(), |p| format!(" at x {:.3} y {:.3} mm", p.x, p.y));
            let file = if f.file.is_empty() { String::new() } else { format!("{}: ", f.file) };
            out.push(format!("{level}  {file}{}{at}", f.text));
        }
        out
    }
}

/// Line ends closer than this are one point, mm: ten micrometres. Layout programs round the ends of arcs: an outline
/// of KiCad 9 that came with its demos has arcs ending 3.5 micrometres from the lines that go on from them.
pub const JOIN_MM: f64 = 0.01;
/// Copper this far outside the box of the outline is still inside, mm. Layout programs round.
const EDGE_SLACK_MM: f64 = 0.01;

/// A size this little past a limit is on the limit, mm: ten nanometres. Coordinates are rounded to a millionth of a
/// millimetre at best, and 0.006 inch in binary is a hair under 0.1524 mm.
pub const SAME_MM: f64 = 1e-5;
/// Outline edges all holes together are tried against before that check gives up.
const EDGE_WORK: usize = 300_000_000;
/// How far the edge of the board may lie from where it was taken, mm: its line ends were joined, and its arcs are chords.
const EDGE_DOUBT_MM: f64 = JOIN_MM + geom::ARC_TOLERANCE_MM;

/// The holes along which a board is broken out of its panel are drilled on its edge on purpose. They are not plated, no larger
/// than this, mm, no further apart from middle to middle than [`BITE_PITCH_MM`], and beside a straight line by at most [`BITE_LINE_MM`].
/// These sizes are of this crate and of no board house. They only make a question of what would be a stop.
const BITE_MM: f64 = 1.0;
const BITE_PITCH_MM: f64 = 2.0;
const BITE_LINE_MM: f64 = 0.05;
/// With more small holes over the edge than this in one file no row is looked for.
const BITES: usize = 5000;

fn under(size: f64, limit: f64) -> bool {
    size < limit - SAME_MM
}

/// Runs every check over the board.
pub fn check(board: &Board, rules: &Rules) -> Report {
    let mut r = Report::default();
    let mut found: Vec<Finding> = Vec::new();
    let mut say = |level, code, file: &str, text: String, at_mm| found.push(Finding { level, code, file: file.into(), text, at_mm });

    for (file, e) in &board.unread {
        say(Level::Stop, "cannot-read", file, format!("could not be read: {e}"), None);
    }
    for file in board.skipped.iter().filter(|n| named_for_a_board(n)) {
        say(Level::Warn, "not-a-board-file", file, "has the name of a board file, and is neither Gerber nor Excellon".into(), None);
    }
    for file in board.not_entered.iter().filter(|n| named_for_a_board(n)) {
        say(Level::Warn, "not-entered", file, "is a link or a folder, and was not opened".into(), None);
    }
    for (file, role, layer) in &board.layers {
        for n in layer.notes.iter().filter(|n| n.not_read) {
            say(Level::Warn, "not-read", file, format!("{} ({} times). What this report says of the file may not be what the board house sees", n.text, n.times), None);
        }
        if !layer.ended {
            say(Level::Warn, "no-end", file, "has no end of file (M02): it may have been cut off".into(), None);
        }
        if layer.objects.is_empty() {
            // An empty print or paste layer is common. Empty copper or outline is not, and an empty mask is right only
            // when that side has no pad.
            let pads = |side: Side| board.layers.iter().any(|(_, r, l)| *r == Role::Copper(side) && l.objects.iter().any(|o| matches!(o.shape, Shape::Flash { .. })));
            let odd = match role {
                Role::Copper(_) | Role::Outline => true,
                Role::Mask(side) => pads(*side),
                _ => false,
            };
            let level = if odd { Level::Warn } else { Level::Note };
            say(level, "empty", file, "draws nothing".into(), None);
        }
    }
    for (file, d) in &board.drills {
        for n in d.notes.iter().filter(|n| n.not_read) {
            say(Level::Warn, "not-read", file, format!("{} ({} times)", n.text, n.times), None);
        }
        if d.format_assumed {
            let taken = if d.unit == Some(crate::Unit::Mm) { "3 before and 3 after the point" } else { "2 before and 4 after the point" };
            say(Level::Warn, "format-assumed", file, format!("does not say how many digits its coordinates have: {taken} was taken. If the holes lie wrong, this is why"), None);
        }
        if !d.ended {
            say(Level::Warn, "no-end", file, "has no end of program (M30): it may have been cut off".into(), None);
        }
    }

    // Which layers are there.
    let mut have: BTreeMap<Role, Vec<&str>> = BTreeMap::new();
    for (file, role, _) in &board.layers {
        have.entry(*role).or_default().push(file);
    }
    for (role, files) in have.iter().filter(|(role, files)| **role != Role::Other && files.len() > 1) {
        say(Level::Warn, "twice", "", format!("{} files say they are the {}: {}", files.len(), role.words(), files.join(", ")), None);
    }
    for (file, _, layer) in board.layers.iter().filter(|l| l.1 == Role::Other) {
        let said = layer.file_function.as_deref().unwrap_or("").to_ascii_lowercase();
        if said.starts_with("plated") || said.starts_with("nonplated") {
            say(Level::Warn, "drill-as-gerber", file, "has holes written as Gerber, and they are not read".into(), None);
        } else if said.is_empty() && Role::from_name(file) == Some(Role::Other) {
            say(Level::Note, "other-layer", file, "is a drawing or a mechanical layer by its name, and is not checked".into(), None);
        } else if said.is_empty() || said.starts_with("copper") {
            say(Level::Warn, "unknown-layer", file, "is Gerber, and neither the file nor its name says what for".into(), None);
        } else {
            say(Level::Note, "other-layer", file, format!("is not a layer that is checked: {said}"), None);
        }
    }
    let mut missing = Vec::new();
    let has = |role: Role| have.contains_key(&role);
    if !has(Role::Outline) {
        // The edge of the board may be on a mechanical layer with a number of its own, and only a person knows which.
        let maybe: Vec<&str> = board.layers.iter().filter(|l| l.1 == Role::Other && l.2.file_function.is_none() && !l.2.objects.is_empty() && mechanical(&l.0)).map(|l| l.0.as_str()).collect();
        if maybe.is_empty() {
            missing.push((Level::Stop, Role::Outline, "nobody can know where to cut"));
        } else {
            say(Level::Warn, "layer-missing", "", format!("no file is named as the outline. If it is on {}, give that file the ending .gko", maybe.join(" or ")), None);
            r.missing.push(Role::Outline);
        }
    }
    let (top, bottom) = (has(Role::Copper(Side::Top)), has(Role::Copper(Side::Bottom)));
    let mut inner: BTreeSet<u16> = have.keys().filter_map(|r| if let Role::Copper(Side::Inner(n)) = r { Some(*n) } else { None }).collect();
    if inner.contains(&1) {
        // Altium names the first inner layer G1 or GP1. It is the second copper layer, so all move by one.
        inner = inner.iter().map(|n| n.saturating_add(1)).collect();
    }
    if !top && !bottom && inner.is_empty() {
        missing.push((Level::Stop, Role::Copper(Side::Top), "there is no copper layer at all"));
    } else {
        // With inner layers up to n the board has at least n + 1 layers.
        // The bottom layer of a file with attributes says its own number: "Copper,L4,Bot" is the last of four.
        let said = board.layers.iter().filter(|l| l.1 == Role::Copper(Side::Bottom)).find_map(|l| l.2.file_function.as_deref().and_then(layer_number));
        r.layers_told = rules.copper_layers.or(said);
        // A board with copper on one side only is drawn as two layers by most programs, and the bottom says 2.
        if let (Some(n), Some(s)) = (rules.copper_layers, said)
            && n != s
            && !(n == 1 && s == 2)
        {
            say(Level::Stop, "layer-count", "", format!("the bottom layer says that it is copper layer {s}, and the board is to have {n}"), None);
        }
        let wanted = r.layers_told.unwrap_or(inner.iter().max().map_or(0, |n| n.saturating_add(1)));
        let there = inner.len() + usize::from(top) + usize::from(bottom);
        if let Some(n) = rules.copper_layers.filter(|n| there > usize::from(*n)) {
            say(Level::Stop, "layer-extra", "", format!("{there} copper layers are here, and the board is to have {n}"), None);
        }
        if !top && (wanted >= 2 || bottom && rules.copper_layers != Some(1)) {
            missing.push((if wanted >= 2 { Level::Stop } else { Level::Warn }, Role::Copper(Side::Top), "other copper layers are there"));
        }
        if !bottom && wanted >= 2 {
            missing.push((Level::Stop, Role::Copper(Side::Bottom), "the board is to have more than one copper layer"));
        } else if !bottom && rules.copper_layers.is_none() {
            say(Level::Note, "one-sided", "", "only one copper layer is here. Right for a board with one side, wrong otherwise".into(), None);
        }
        for n in 2..wanted.min(64) {
            if !inner.contains(&n) {
                missing.push((Level::Stop, Role::Copper(Side::Inner(n)), "the copper layers around it are there"));
            }
        }
    }
    for side in [Side::Top, Side::Bottom] {
        if !rules.no_mask && has(Role::Copper(side)) && !has(Role::Mask(side)) {
            missing.push((Level::Warn, Role::Mask(side), "without it the copper of that side is covered nowhere, or everywhere"));
        }
    }
    if board.drills.is_empty() && !rules.no_holes {
        say(Level::Warn, "no-drill", "", "no drill file. Right only for a board without any hole".into(), None);
    }
    if !has(Role::Silk(Side::Top)) && !has(Role::Silk(Side::Bottom)) {
        say(Level::Note, "no-print", "", "no print layer".into(), None);
    }
    for (level, role, why) in missing {
        say(level, "layer-missing", "", format!("the {} is missing: {why}", role.words()), None);
        r.missing.push(role);
    }

    // The outline.
    let outline = board.layers.iter().find(|l| l.1 == Role::Outline).and_then(|(file, _, layer)| outline(file, layer));
    if let Some(o) = &outline {
        if !o.closed {
            let level = if o.open_count > 0 || o.loops == 0 { Level::Stop } else { Level::Warn };
            let text = if o.open_count > 0 {
                format!("the outline is not closed: {} line ends meet nothing", o.open_count)
            } else if o.branches > 0 {
                format!("the outline branches: at {} points more than two lines meet", o.branches)
            } else {
                "the outline has no closed loop".to_string()
            };
            say(level, "outline-open", &o.file, text, o.open_ends_mm.first().copied());
        }
        if board.layers.iter().any(|l| l.0 == o.file && l.1 == Role::Outline && l.2.objects.iter().any(|x| !x.dark)) {
            say(Level::Warn, "outline-clear", &o.file, "the outline has clear shapes, and they were taken as lines".into(), None);
        }
        if o.loops > 1 {
            say(Level::Note, "outline-loops", &o.file, format!("the outline has {} closed loops: cutouts, or more than one board", o.loops), None);
        }
    } else if has(Role::Outline) {
        say(Level::Stop, "outline-empty", "", "the outline file has no lines".into(), None);
    }

    // Copper.
    for (file, role, layer) in board.layers.iter().filter(|l| matches!(l.1, Role::Copper(_))) {
        let c = copper::measure(layer, rules.look_mm);
        // What is not exact cannot stop an order either.
        let sure = if c.gap.exact { Level::Stop } else { Level::Warn };
        if let (Some(t), Some(limit)) = (c.smallest_track_mm, rules.track_mm)
            && under(t, limit)
        {
            say(sure, "track-narrow", file, format!("the narrowest track is {t:.4} mm, and the least allowed is {limit:.4} mm"), c.smallest_track_at_mm);
        }
        if let Some(limit) = rules.track_mm.filter(|_| c.regions > 0) {
            // A filled area may be a track, or have a neck. This is a question and no stop: a spike of a pour is found as well.
            let a = areas(layer, limit);
            if a.narrow > 0 {
                say(Level::Warn, "area-narrow", file, format!("has {} filled areas that may be narrower than {limit:.4} mm somewhere, the first", a.narrow), a.at_mm);
            } else if !a.complete {
                say(Level::Warn, "area-not-measured", file, "has filled areas that are too large to look for narrow places in them".into(), None);
            }
        }
        if c.zero_width_draws > 0 {
            say(Level::Note, "zero-width", file, format!("{} lines are drawn with a width of zero and leave no copper", c.zero_width_draws), None);
        }
        if !c.gap.complete {
            say(Level::Warn, "gap-not-measured", file, "the gaps were not measured: the layer is too large for the work limit".into(), None);
        } else {
            if let (Some(g), Some(limit)) = (c.gap.smallest_mm, rules.gap_mm)
                && under(g, limit)
            {
                say(sure, "gap-narrow", file, format!("the narrowest gap is {g:.4} mm, and the least allowed is {limit:.4} mm"), c.gap.at_mm);
            }
            if rules.gap_mm.is_some_and(|limit| limit > c.gap.looked_mm) {
                say(Level::Warn, "gap-look", file, format!("gaps were looked for up to {:.3} mm only, and the limit is wider", c.gap.looked_mm), None);
            }
        }
        if !c.gap.exact {
            say(Level::Warn, "not-exact", file, format!("track and gap are not exact here: {}", c.gap.why.join("; ")), None);
        }
        r.copper.push((file.clone(), *role, c));
    }

    // Holes.
    let mut holes = Holes { wall_search_complete: true, ..Holes::default() };
    let mut cuts: Vec<Cut> = Vec::new();
    let mut edge_work = 0usize;
    let mut inner_at: Option<P> = None;
    // The middle of each half hole and the size of its drill.
    let mut half: Vec<(P, f64)> = Vec::new();
    for (file, d) in &board.drills {
        let mut used: HashMap<u32, (usize, usize)> = HashMap::new();
        let mut undefined = 0usize;
        // Where the piece before ended: a routed slot goes on from there and is one cut with it.
        let mut before: Option<(u32, P)> = None;
        let mut group = cuts.last().map_or(0, |c| c.group + 1);
        // Those that reach over the edge; how many end at it, and the first.
        let mut cut_off: Vec<CutOff> = Vec::new();
        let mut touches: (usize, Option<P>) = (0, None);
        for h in &d.hits {
            let Some(&dia) = d.tools.get(&h.tool) else {
                undefined += 1;
                continue;
            };
            let plated = d.tool_plated.get(&h.tool).copied();
            let e = used.entry(h.tool).or_default();
            if h.to.is_some() {
                e.1 += 1;
            } else {
                e.0 += 1;
            }
            if h.to.is_none() || before != Some((h.tool, h.at)) {
                group += 1;
            }
            before = h.to.map(|to| (h.tool, to));
            let cut = Cut { a: h.at, b: h.to.unwrap_or(h.at), dia, group };
            if let Some(o) = outline.as_ref().filter(|o| o.closed && edge_work <= EDGE_WORK) {
                match lie(&o.rings, &cut, &mut edge_work) {
                    None | Some(Lie::Inside) => {}
                    Some(Lie::Outside) => holes.outside_outline += 1,
                    Some(Lie::Over { half: true, .. }) if rules.half_holes.is_some() && plated != Some(false) => {
                        holes.half += 1;
                        half.push((P::new((cut.a.x + cut.b.x) / 2.0, (cut.a.y + cut.b.y) / 2.0), dia));
                    }
                    Some(Lie::Over { by_mm, at, .. }) => {
                        holes.over_edge += 1;
                        cut_off.push(CutOff { middle: h.at, by_mm, at, bare: plated == Some(false), small: plated == Some(false) && h.to.is_none() && !under(BITE_MM, dia) });
                    }
                    Some(Lie::Touches(at)) => {
                        touches.0 += 1;
                        touches.1.get_or_insert(at);
                    }
                    Some(Lie::InnerLoop) => {
                        holes.in_inner_loop += 1;
                        inner_at.get_or_insert(h.at);
                    }
                }
            }
            cuts.push(cut);
        }
        // How many of them stand in a row as small holes do that a board is broken off along, and the first. Of the others the worst.
        let mut bites: (usize, Option<P>) = (0, None);
        let mut over: (usize, Option<(f64, P)>) = (0, None);
        let mut all_bare = true;
        for (c, row) in cut_off.iter().zip(in_rows(&cut_off)) {
            if row {
                bites.0 += 1;
                bites.1.get_or_insert(c.at);
                continue;
            }
            over.0 += 1;
            all_bare &= c.bare;
            if over.1.is_none_or(|w| c.by_mm > w.0) {
                over.1 = Some((c.by_mm, c.at));
            }
        }
        if let (n, Some(at)) = bites {
            say(Level::Warn, "holes-row-at-edge", file, format!("has {n} small holes in a row that the edge of the board cuts, not plated. That is right where the board is broken off, and wrong for holes that have to stay whole"), Some(at));
        }
        if let (n, Some((by, at))) = over {
            // What is plated, or may be, can be meant. The drill leaves half a barrel, and the board house has to know it.
            let hint = if all_bare { "" } else { " (plated half holes are allowed when you say how many there are, with --half-holes N)" };
            say(Level::Stop, "holes-over-edge", file, format!("has {n} holes that reach over the edge of the board{hint}, the furthest by {by:.3} mm"), Some(at));
        }
        if let (n, Some(at)) = touches {
            say(Level::Warn, "holes-at-edge", file, format!("has {n} holes that end at the edge of the board, closer than the {EDGE_DOUBT_MM:.3} mm to which the edge is known"), Some(at));
        }
        if undefined > 0 {
            say(Level::Stop, "tool-undefined", file, format!("{undefined} holes use a tool that has no diameter"), None);
        }
        for (&number, &diameter_mm) in &d.tools {
            let Some(&(n, slots)) = used.get(&number) else {
                say(Level::Note, "tool-unused", file, format!("tool T{number} ({diameter_mm:.3} mm) drills nothing"), None);
                continue;
            };
            if diameter_mm <= 0.0 {
                say(Level::Stop, "drill-zero", file, format!("tool T{number} has a diameter of zero"), None);
                continue;
            }
            holes.tools.push(Tool { file: file.clone(), number, diameter_mm, holes: n, slots, plated: d.tool_plated.get(&number).copied() });
            holes.holes += n;
            holes.slots += slots;
            holes.smallest_mm = Some(holes.smallest_mm.map_or(diameter_mm, |s: f64| s.min(diameter_mm)));
            holes.largest_mm = Some(holes.largest_mm.map_or(diameter_mm, |s: f64| s.max(diameter_mm)));
            if let Some(limit) = rules.drill_mm.filter(|limit| under(diameter_mm, *limit)) {
                say(Level::Stop, "drill-small", file, format!("tool T{number} is {diameter_mm:.3} mm, and the smallest drill allowed is {limit:.3} mm"), None);
            }
            if let Some(limit) = rules.drill_max_mm.filter(|limit| under(*limit, diameter_mm)) {
                say(Level::Stop, "drill-large", file, format!("tool T{number} is {diameter_mm:.3} mm, and the largest drill allowed is {limit:.3} mm"), None);
            }
        }
        if d.hits.is_empty() {
            say(Level::Note, "empty", file, "drills nothing".into(), None);
        }
    }
    if edge_work > EDGE_WORK {
        say(Level::Warn, "outside-not-measured", "", "not every hole was tried against the outline: too many holes and corners".into(), None);
    } else if let Some(n) = rules.half_holes.filter(|_| outline.as_ref().is_some_and(|o| o.closed)) {
        if n == holes.half {
            say(Level::Note, "half-holes", "", format!("{n} half holes lie on the edge of the board, as you said"), None);
        } else {
            say(Level::Stop, "half-holes-count", "", format!("{} half holes lie on the edge of the board, and there are to be {n}", holes.half), None);
        }
    }
    // Copper beyond the edge. The pads of half holes belong there when the half holes are as many as were said.
    if edge_work > EDGE_WORK || rules.half_holes != Some(holes.half) {
        half.clear();
    }
    let copper_layers = board.layers.iter().filter(|l| matches!(l.1, Role::Copper(_)));
    for ((file, _, layer), (_, _, c)) in copper_layers.zip(&r.copper) {
        let Some(o) = &outline else { break };
        let (mut over, mut whole) = (c.bounds.map_or(0.0, |b| beyond(o, &b)), c.whole);
        if over > EDGE_SLACK_MM && !half.is_empty() {
            // Only the box is asked for, so gaps are looked for as little as can be.
            let rest = copper::measure(&beside_half_holes(layer, &half), 0.0);
            (over, whole) = (rest.bounds.map_or(0.0, |b| beyond(o, &b)), rest.whole);
        }
        if !whole {
            say(Level::Warn, "copper-not-whole", file, "has more edges than the work limit allows, so only a part of its copper was compared with the outline".into(), None);
        }
        if over > EDGE_SLACK_MM {
            say(Level::Warn, "copper-outside", file, format!("copper reaches {over:.3} mm beyond the box around the outline"), None);
        }
    }
    if holes.in_inner_loop > 0 {
        // A panel is drawn the same way as a board with a cutout, and only a person can tell them apart.
        say(Level::Warn, "holes-inner-loop", "", format!("{} holes lie in a loop inside the outline. That is right for a board in a panel, and wrong for a cutout", holes.in_inner_loop), inner_at);
    }
    if holes.outside_outline > 0 {
        say(Level::Stop, "holes-outside", "", format!("{} holes lie outside the outline. Most often the unit or the digits of the drill file were written or read wrong", holes.outside_outline), None);
    }
    match least_wall(&cuts) {
        Some(Some((wall, at))) => {
            holes.least_wall_mm = Some(wall);
            holes.least_wall_at_mm = Some(at);
            if wall < 0.0 {
                let level = if rules.hole_wall_mm.is_some() { Level::Stop } else { Level::Warn };
                say(level, "holes-overlap", "", format!("two holes overlap by {:.3} mm", -wall), Some(at));
            } else if let Some(limit) = rules.hole_wall_mm.filter(|limit| under(wall, *limit)) {
                say(Level::Stop, "hole-wall", "", format!("{wall:.3} mm of board is left between two holes, and the least allowed is {limit:.3} mm"), Some(at));
            }
        }
        Some(None) => {}
        None => {
            holes.wall_search_complete = false;
            say(Level::Warn, "wall-not-measured", "", "the distance between holes was not measured: too many holes close together".into(), None);
        }
    }
    found.sort_by_key(|f| f.level);
    r.findings = found;
    r.holes = holes;
    r.outline = outline;
    r
}

/// How far a box reaches past the box around the outline, mm.
fn beyond(o: &Outline, b: &Bounds) -> f64 {
    (o.bounds.min.x - b.min.x).max(o.bounds.min.y - b.min.y).max(b.max.x - o.bounds.max.x).max(b.max.y - o.bounds.max.y)
}

/// A copper layer without what belongs to its half holes, each given by its middle and the size of its drill: the pads set down
/// on them, which are cut with the board, and the ends of round lines there as far as the drill takes them away whole.
fn beside_half_holes(layer: &Layer, half: &[(P, f64)]) -> Layer {
    let hole = |p: P| half.iter().find(|h| h.0.to(p) <= JOIN_MM);
    // Where a line of this width that ends at `end` still has copper, when it comes from `other`.
    let left = |end: P, other: P, width: f64| {
        let Some((middle, dia)) = hole(end) else { return end };
        let r = dia / 2.0 - middle.to(end);
        if r <= width / 2.0 {
            return end;
        }
        // So far along the line both of its sides lie within the drill.
        let (gone, long) = ((r * r - width * width / 4.0).sqrt(), end.to(other));
        if gone >= long {
            return other;
        }
        P::new(end.x + (other.x - end.x) * gone / long, end.y + (other.y - end.y) * gone / long)
    };
    let mut rest = layer.clone();
    rest.objects.retain_mut(|o| {
        match &mut o.shape {
            Shape::Flash { at, .. } => return hole(*at).is_none(),
            Shape::Draw { from, to, aperture } => {
                if let Some(Aperture::Circle { d_mm }) = layer.apertures.get(&*aperture) {
                    let (a, b) = (*from, *to);
                    (*from, *to) = (left(a, b, *d_mm), left(b, a, *d_mm));
                }
            }
            Shape::Region { .. } => {}
        }
        true
    });
    rest
}

/// One hole, or one piece of a slot, from middle to middle. Pieces with one group are one cut.
struct Cut {
    a: P,
    b: P,
    dia: f64,
    group: usize,
}

/// A hole or a piece of a slot that the edge of the board cuts, and that is no half hole.
struct CutOff {
    middle: P,
    by_mm: f64,
    at: P,
    /// Not plated, by the word of the file.
    bare: bool,
    /// Round, not plated and no larger than [`BITE_MM`].
    small: bool,
}

/// Which of them are small holes that stand in a row: three or more on a straight line, each near the next.
fn in_rows(all: &[CutOff]) -> Vec<bool> {
    let mut row = vec![false; all.len()];
    let small: Vec<usize> = (0..all.len()).filter(|i| all[*i].small).collect();
    if small.len() > BITES {
        return row;
    }
    // Each hole is tried as the middle one of three: its nearest neighbour, and any that lies on the other side of it.
    for &m in &small {
        let p = all[m].middle;
        let near: Vec<(f64, usize)> = small.iter().map(|&i| (p.to(all[i].middle), i)).filter(|n| n.0 > 2.0 * BITE_LINE_MM && n.0 <= BITE_PITCH_MM).collect();
        let Some(&(_, a)) = near.iter().min_by(|x, y| x.0.total_cmp(&y.0)) else { continue };
        for &(_, b) in &near {
            if p.to(geom::nearest(p, all[a].middle, all[b].middle)) <= BITE_LINE_MM {
                (row[a], row[m], row[b]) = (true, true, true);
            }
        }
    }
    row
}

/// How a hole or a piece of a slot lies to the edge of the board.
enum Lie {
    /// All of the drill is on the board.
    Inside,
    /// The drill ends so close to the edge that nobody can say on which side.
    Touches(P),
    /// The edge cuts the drill, which reaches at least this far over it. `half` when each end of it is on the board or cut by the edge.
    Over { by_mm: f64, at: P, half: bool },
    /// Inside a loop that lies in another loop.
    InnerLoop,
    Outside,
}

/// Tries one cut against every loop, with the whole width of its drill. `None` when the work limit ended it.
fn lie(rings: &[Vec<P>], c: &Cut, work: &mut usize) -> Option<Lie> {
    let r = c.dia / 2.0;
    let reach = r + EDGE_DOUBT_MM;
    let lo = P::new(c.a.x.min(c.b.x) - reach, c.a.y.min(c.b.y) - reach);
    let hi = P::new(c.a.x.max(c.b.x) + reach, c.a.y.max(c.b.y) + reach);
    let slot = c.a != c.b;
    // For each end: how many loops are around it, and how far the edge is when it is within reach.
    let (mut depth, mut near) = ([0usize; 2], [f64::INFINITY; 2]);
    // The edge that comes nearest to the middle line of the cut, and where.
    let mut nearest: Option<(f64, P)> = None;
    for ring in rings {
        *work = work.saturating_add(ring.len());
        if *work > EDGE_WORK {
            return None;
        }
        let Some(mut p) = ring.last().copied() else { continue };
        let mut odd = [false; 2];
        let mut ends = [f64::INFINITY; 2];
        let mut here: Option<(f64, P)> = None;
        for &q in ring {
            // The same count of crossings as geom::inside.
            if (p.y > c.a.y) != (q.y > c.a.y) && c.a.x < p.x + (c.a.y - p.y) / (q.y - p.y) * (q.x - p.x) {
                odd[0] = !odd[0];
            }
            if slot && (p.y > c.b.y) != (q.y > c.b.y) && c.b.x < p.x + (c.b.y - p.y) / (q.y - p.y) * (q.x - p.x) {
                odd[1] = !odd[1];
            }
            let apart = p.x < lo.x && q.x < lo.x || p.x > hi.x && q.x > hi.x || p.y < lo.y && q.y < lo.y || p.y > hi.y && q.y > hi.y;
            if !apart {
                let (d, _, at) = geom::seg_dist(c.a, c.b, p, q);
                if here.is_none_or(|h| d < h.0) {
                    here = Some((d, at));
                }
                ends[0] = ends[0].min(c.a.to(geom::nearest(c.a, p, q)));
                ends[1] = ends[1].min(c.b.to(geom::nearest(c.b, p, q)));
            }
            p = q;
        }
        if !slot {
            odd[1] = odd[0];
        }
        if here.is_some_and(|h| h.0 <= reach) {
            // Some programs draw a hole on the outline as well. A loop that the drill takes away whole is no edge.
            *work = work.saturating_add(ring.len());
            if ring.iter().all(|p| p.to(geom::nearest(*p, c.a, c.b)) <= reach) {
                continue;
            }
        }
        for i in 0..2 {
            depth[i] += usize::from(odd[i]);
            near[i] = near[i].min(ends[i]);
        }
        if let Some(h) = here.filter(|h| nearest.is_none_or(|n| h.0 < n.0)) {
            nearest = Some(h);
        }
    }
    if (0..2).any(|i| depth[i] == 0 && near[i] > r) {
        return Some(Lie::Outside);
    }
    if let Some((d, at)) = nearest.filter(|n| n.0 < r - EDGE_DOUBT_MM) {
        // An end on the board reaches over by what is left of its radius, and an end beyond the edge by its whole radius more.
        let mut by_mm = r - d;
        for i in 0..2 {
            if depth[i] % 2 == 0 && near[i].is_finite() {
                by_mm = by_mm.max(r + near[i]);
            }
        }
        return Some(Lie::Over { by_mm, at, half: (0..2).all(|i| depth[i] % 2 == 1 || near[i] <= r) });
    }
    if let Some((_, at)) = nearest.filter(|n| n.0 <= reach) {
        return Some(Lie::Touches(at));
    }
    Some(if depth.iter().any(|d| d % 2 == 0) { Lie::InnerLoop } else { Lie::Inside })
}

/// The least material between two holes or slots: the distance of their middles less both radii. `Some(None)` with
/// fewer than two of them, `None` when the work limit ended the search.
fn least_wall(cuts: &[Cut]) -> Option<Option<(f64, P)>> {
    let mut order: Vec<&Cut> = cuts.iter().collect();
    let left = |c: &Cut| c.a.x.min(c.b.x);
    order.sort_by(|a, b| left(a).total_cmp(&left(b)));
    let widest = cuts.iter().fold(0.0f64, |m, c| m.max(c.dia));
    let mut best: Option<(f64, P)> = None;
    let mut work = 0u64;
    for (i, a) in order.iter().enumerate() {
        for b in &order[i + 1..] {
            // Further to the right than the best wall so far and two of the widest radii, nothing can be nearer.
            if left(b) - a.a.x.max(a.b.x) > best.map_or(f64::INFINITY, |w| w.0.max(0.0)) + widest {
                break;
            }
            work += 1;
            if work > 50_000_000 {
                return None;
            }
            if a.group == b.group {
                continue;
            }
            let (d, p, q) = geom::seg_dist(a.a, a.b, b.a, b.b);
            let wall = d - (a.dia + b.dia) / 2.0;
            if best.is_none_or(|w| wall < w.0) {
                best = Some((wall, P::new((p.x + q.x) / 2.0, (p.y + q.y) / 2.0)));
            }
        }
    }
    Some(best)
}

/// The outline of a board from its layer: the middle lines of what is drawn, or the edges of regions when nothing
/// is drawn. `None` when the layer has neither.
fn outline(file: &str, layer: &Layer) -> Option<Outline> {
    let mut lines: Vec<(P, P)> = layer
        .objects
        .iter()
        .filter_map(|o| match &o.shape {
            Shape::Draw { from, to, .. } if from != to => Some((*from, *to)),
            _ => None,
        })
        .collect();
    if lines.is_empty() {
        for o in &layer.objects {
            if let Shape::Region { contour } = &o.shape {
                let Some(mut a) = contour.last().copied() else { continue };
                for &b in contour {
                    lines.push((a, b));
                    a = b;
                }
            }
        }
    }
    if lines.is_empty() {
        return None;
    }
    // Ends that lie within JOIN_MM of each other become one node. A node is looked for in the nine cells around.
    let mut nodes: Vec<P> = Vec::new();
    let mut grid: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
    let mut node = |p: P| -> u32 {
        let (cx, cy) = ((p.x / JOIN_MM).floor() as i64, (p.y / JOIN_MM).floor() as i64);
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(found) = grid.get(&(cx + dx, cy + dy)).and_then(|c| c.iter().find(|n| nodes[**n as usize].to(p) <= JOIN_MM)) {
                    return *found;
                }
            }
        }
        nodes.push(p);
        grid.entry((cx, cy)).or_default().push(nodes.len() as u32 - 1);
        nodes.len() as u32 - 1
    };
    let mut edges: BTreeSet<(u32, u32)> = BTreeSet::new();
    let mut bounds = None;
    for (a, b) in &lines {
        Bounds::grow(&mut bounds, *a, 0.0);
        Bounds::grow(&mut bounds, *b, 0.0);
        let (na, nb) = (node(*a), node(*b));
        if na != nb {
            edges.insert((na.min(nb), na.max(nb)));
        }
    }
    let bounds = bounds?;
    let mut next: Vec<Vec<u32>> = vec![Vec::new(); nodes.len()];
    for &(a, b) in &edges {
        next[a as usize].push(b);
        next[b as usize].push(a);
    }
    let open: Vec<P> = next.iter().enumerate().filter(|(_, n)| n.len() == 1).map(|(i, _)| nodes[i]).collect();
    let branches = next.iter().filter(|n| n.len() > 2).count();
    // Walk every loop whose nodes all have two lines.
    let mut seen = vec![false; nodes.len()];
    let mut rings: Vec<(f64, Vec<P>)> = Vec::new();
    for start in 0..nodes.len() {
        if seen[start] || next[start].len() != 2 {
            continue;
        }
        let mut pts = vec![nodes[start]];
        seen[start] = true;
        let (mut before, mut at) = (start as u32, next[start][0]);
        let mut closed = false;
        for _ in 0..nodes.len() {
            if at as usize == start {
                closed = true;
                break;
            }
            let n = &next[at as usize];
            if n.len() != 2 || seen[at as usize] {
                break;
            }
            seen[at as usize] = true;
            pts.push(nodes[at as usize]);
            let onward = if n[0] == before { n[1] } else { n[0] };
            before = at;
            at = onward;
        }
        if closed && pts.len() >= 3 {
            rings.push((geom::area_mm2(&pts).abs(), pts));
        }
    }
    rings.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (loops, largest) = (rings.len(), rings.first().map(|r| r.0));
    Some(Outline {
        file: file.into(),
        closed: open.is_empty() && branches == 0 && loops > 0,
        open_count: open.len(),
        open_ends_mm: open.into_iter().take(16).collect(),
        branches,
        width_mm: bounds.width_mm(),
        height_mm: bounds.height_mm(),
        area_mm2: largest,
        loops,
        bounds,
        rings: rings.into_iter().map(|r| r.1).collect(),
    })
}
