//! `voltage gerber BOARD.kicad_pcb --out FOLDER` (row 90): the Gerber files (RS-274X with the X2 attributes for the function of
//! each layer) and the Excellon drill files that a board house makes a board from.
//!
//! What would change copper, holes or the outline and is not understood stops the whole command, and nothing is written. What
//! is missing on silkscreen, mask or paste is said, and the command does not end with 0. Millimetres, y up, from the page origin.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use quarter_board::node::{parse, Node};

use crate::copper::{self, Shape};
use crate::pcb::{arc, dist, turned, Edge, Foot, Pad, Pcb, P};

pub const USAGE: &str = "usage: voltage gerber BOARD.kicad_pcb --out FOLDER\n         the Gerber files of every copper layer, the solder mask, the paste, the silkscreen and the outline, and the drill files of plated and unplated holes, into a new or empty folder. Fill the zones in KiCad and save before you run it. Blind vias, unfilled zones, text on copper and an outline that is not closed are refused. Look at the files in a Gerber viewer before you order; exit codes: 0 written, 2 refused and nothing written, 5 written, and something on silkscreen, mask or paste is not in it";

/// One Gerber file on its way.
#[derive(Default)]
struct Gerber {
    tools: Vec<String>,
    body: String,
    now: usize,
}

fn xy(p: P) -> String {
    let whole = |v: f64| (v * 1e6).round() as i64;
    format!("X{}Y{}", whole(p.0), whole(-p.1))
}

impl Gerber {
    fn tool(&mut self, what: String) {
        let k = self.tools.iter().position(|t| *t == what).unwrap_or_else(|| {
            self.tools.push(what);
            self.tools.len() - 1
        });
        if self.now != k + 10 {
            self.now = k + 10;
            let _ = writeln!(self.body, "D{}*", self.now);
        }
    }

    fn flash(&mut self, tool: String, at: P) {
        self.tool(tool);
        let _ = writeln!(self.body, "{}D03*", xy(at));
    }

    fn line(&mut self, points: &[P], closed: bool, wide: f64) {
        self.tool(format!("C,{wide:.6}"));
        self.way(points, closed);
    }

    fn way(&mut self, points: &[P], closed: bool) {
        for (k, p) in points.iter().chain(points.first().filter(|_| closed)).enumerate() {
            let _ = writeln!(self.body, "{}D0{}*", xy(*p), if k == 0 { 2 } else { 1 });
        }
    }

    fn shape(&mut self, s: &Shape) {
        match s.points.as_slice() {
            [] => {}
            [one] => self.flash(format!("C,{:.6}", 2. * s.radius), *one),
            all => {
                if s.closed {
                    self.body += "G36*\n";
                    self.way(all, true);
                    self.body += "G37*\n";
                }
                if s.radius > 0. {
                    self.line(all, s.closed, 2. * s.radius);
                }
            }
        }
    }

    /// A pad, larger by a margin on every side. Round, square and long ones that stand straight are flashed.
    fn pad(&mut self, p: &Pad, margin: f64) {
        let (w, h) = (p.size.0 + 2. * margin, p.size.1 + 2. * margin);
        let turn = p.turn.rem_euclid(180.);
        let straight = turn < 1e-6 || turn > 180. - 1e-6;
        let (x, y) = if straight { (w, h) } else { (h, w) };
        match p.shape.as_str() {
            "circle" => self.flash(format!("C,{w:.6}"), p.mid),
            "rect" if straight || (turn - 90.).abs() < 1e-6 => self.flash(format!("R,{x:.6}X{y:.6}"), p.mid),
            "oval" if straight || (turn - 90.).abs() < 1e-6 => self.flash(format!("O,{x:.6}X{y:.6}"), p.mid),
            // A rectangle keeps its corners when it grows; every other shape grows round.
            "rect" => copper::pad(&Pad { size: (w, h), ..p.clone() }).iter().for_each(|s| self.shape(s)),
            _ => copper::pad(p).into_iter().for_each(|s| self.shape(&Shape { radius: s.radius + margin, ..s })),
        }
    }

    fn file(&self, function: &str, polarity: &str) -> String {
        let mut o = format!("%TF.GenerationSoftware,Quarter,Voltage,{}*%\n%TF.SameCoordinates,Original*%\n%TF.FileFunction,{function}*%\n", env!("CARGO_PKG_VERSION"));
        if !polarity.is_empty() {
            let _ = writeln!(o, "%TF.FilePolarity,{polarity}*%");
        }
        o += "%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n";
        for (k, t) in self.tools.iter().enumerate() {
            let _ = writeln!(o, "%ADD{}{t}*%", k + 10);
        }
        o + &self.body + "M02*\n"
    }
}

/// The points of an arc, a chord for each half degree.
fn bend(a: P, m: P, b: P) -> Vec<P> {
    let Some((c, r, from, sweep)) = arc(a, m, b) else { return vec![a, m, b] };
    let n = (sweep.abs() / 0.5f64.to_radians()).ceil().max(1.) as usize;
    (0..=n).map(|i| from + sweep * i as f64 / n as f64).map(|t| (c.0 + r * t.cos(), c.1 + r * t.sin())).collect()
}

fn circle(c: P, r: f64) -> Vec<P> {
    (0..=720).map(|k| (f64::from(k) * 0.5).to_radians()).map(|t| (c.0 + r * t.cos(), c.1 + r * t.sin())).collect()
}

/// The strokes of a letter on a field 4 wide and 6 high, y down: two digits a point.
fn letter(c: char) -> Option<&'static str> {
    Some(match c.to_ascii_uppercase() {
        ' ' => "",
        'A' => "0602204246 0444",
        'B' => "06003041423303 3344453606",
        'C' => "4130100105163645",
        'D' => "00304145360600",
        'E' => "40000646 0333",
        'F' => "400006 0333",
        'G' => "41301001051636454323",
        'H' => "0006 4046 0343",
        'I' => "1030 2026 1636",
        'J' => "4045361605",
        'K' => "0006 4004 1346",
        'L' => "000646",
        'M' => "0600234046",
        'N' => "06004640",
        'O' => "103041453616050110",
        'P' => "06003041423303",
        'Q' => "103041453616050110 2446",
        'R' => "06003041423303 2346",
        'S' => "413010010213334445361605",
        'T' => "0040 2026",
        'U' => "000516364540",
        'V' => "002640",
        'W' => "0016233640",
        'X' => "0046 4006",
        'Y' => "002340 2326",
        'Z' => "00400646",
        '0' => "103041453616050110 0541",
        '1' => "112026 1636",
        '2' => "01103041420646",
        '3' => "0110304142334445361605 1333",
        '4' => "36300444",
        '5' => "4000033344453606",
        '6' => "4130100105163645443303",
        '7' => "004016",
        '8' => "13020110304142331304051636454433",
        '9' => "0516364541301001021343",
        '-' => "0343",
        '+' => "0343 2125",
        '_' => "0646",
        '.' => "2626",
        ',' => "2516",
        ':' => "2222 2525",
        '/' => "0640",
        '=' => "0242 0444",
        '(' => "30212536",
        ')' => "10212516",
        '>' => "014305",
        '<' => "410345",
        '*' => "1135 3115 0343",
        '#' => "1016 3036 0242 0444",
        '%' => "0640 0111 3545",
        _ => return None,
    })
}

/// A text as strokes, None when it cannot be drawn. `words` is what stands there.
fn text(n: &Node, words: &str, upright: bool) -> Option<Vec<Shape>> {
    let font = n.one("effects")?.one("font")?;
    let number = |n: &Node, i: usize| n.at(i).parse::<f64>().ok().filter(|v| v.is_finite());
    let size = font.one("size")?;
    let (high, wide) = (number(size, 1)?, number(size, 2)?);
    let thick = font.one("thickness").map_or(Some(high * 0.15), |t| number(t, 1)).filter(|t| *t > 0.)?;
    if n.one("layer").is_some_and(|l| l.items().iter().any(|x| x.is_word("knockout"))) || font.one("face").is_some() || !(high > 0. && wide > 0.) {
        return None;
    }
    let at = n.one("at")?;
    let place = (number(at, 1)?, number(at, 2)?);
    let just: Vec<&str> = n.one("effects")?.all("justify").flat_map(|j| j.items().iter().skip(1).map(|x| x.text())).collect();
    let has = |w: &str| just.contains(&w);
    let mut turn = number(at, 3).unwrap_or(0.).rem_euclid(360.);
    // KiCad turns the text of a footprint so that it can be read. In the middle of its place that moves nothing.
    if upright && turn > 90. && turn <= 270. && !["left", "right", "top", "bottom"].iter().any(|j| has(j)) {
        turn -= 180.;
    }
    let (sx, sy) = (wide * 0.7 / 4., high / 6.);
    let rows: Vec<&str> = words.split('\n').collect();
    let pitch = high * 1.6;
    let tall = high + pitch * (rows.len() - 1) as f64;
    let top = if has("top") { 0. } else if has("bottom") { -tall } else { -tall / 2. };
    let mut out = vec![];
    for (r, row) in rows.iter().enumerate() {
        let long = (row.chars().count() as f64 * 6. - 2.).max(0.) * sx;
        let left = if has("left") { 0. } else if has("right") { -long } else { -long / 2. };
        for (k, c) in row.chars().enumerate() {
            for line in letter(c)?.split(' ').filter(|l| !l.is_empty()) {
                let d = line.as_bytes();
                let points = d.chunks(2).map(|p| {
                    let x = left + (k as f64 * 6. + f64::from(p[0] - b'0')) * sx;
                    let y = top + r as f64 * pitch + f64::from(p[1] - b'0') * sy;
                    let q = turned((if has("mirror") { -x } else { x }, y), turn);
                    (place.0 + q.0, place.1 + q.1)
                }).collect();
                out.push(Shape { points, closed: false, radius: thick / 2., guess: false });
            }
        }
    }
    Some(out)
}

/// A line, a rectangle, a circle, an arc or a polygon that is drawn on a layer. None when it is not understood.
pub(crate) fn drawing(n: &Node, place: &dyn Fn(P) -> P) -> Option<Vec<Shape>> {
    let number = |n: &Node, i: usize| n.at(i).parse::<f64>().ok().filter(|v| v.is_finite());
    let point = |name: &str| n.one(name).and_then(|c| Some((number(c, 1)?, number(c, 2)?)));
    let stroke = n.one("stroke");
    if stroke.and_then(|s| s.one("type")).is_some_and(|t| !matches!(t.at(1), "solid" | "default")) {
        return None;
    }
    let wide = stroke.and_then(|s| s.one("width")).or_else(|| n.one("width")).and_then(|w| number(w, 1)).unwrap_or(0.);
    let kind = n.name().trim_start_matches("gr_").trim_start_matches("fp_");
    let filled = match n.one("fill").map(|f| f.at(1)) {
        None => kind == "poly",
        Some("solid" | "yes") => true,
        Some("none" | "no") => false,
        Some(_) => return None,
    };
    if wide < 0. || wide == 0. && !filled {
        return None;
    }
    let radius = wide / 2.;
    let closed = |mut points: Vec<P>| {
        if !filled {
            points.push(points[0]);
        }
        vec![Shape { points, closed: filled, radius, guess: false }]
    };
    let open = |points: Vec<P>| vec![Shape { points, closed: false, radius, guess: false }];
    Some(match kind {
        "line" if wide > 0. => open(vec![place(point("start")?), place(point("end")?)]),
        "arc" if wide > 0. => open(bend(place(point("start")?), place(point("mid")?), place(point("end")?))),
        "rect" if n.one("radius").is_none() => {
            let (a, b) = (point("start")?, point("end")?);
            closed([a, (b.0, a.1), b, (a.0, b.1)].map(place).to_vec())
        }
        "circle" => {
            let (c, e) = (point("center")?, point("end")?);
            let r = dist(c, e);
            if filled { vec![Shape { points: vec![place(c)], closed: false, radius: r + radius, guess: false }] } else { open(circle(place(c), r)) }
        }
        "poly" => {
            let mut points = vec![];
            for p in n.one("pts")?.items().iter().skip(1) {
                if p.name() != "xy" {
                    return None;
                }
                points.push(place((number(p, 1)?, number(p, 2)?)));
            }
            if points.len() < 3 {
                return None;
            }
            closed(points)
        }
        _ => return None,
    })
}

/// Everything that is drawn on a layer, by the board and by its footprints, and what of it is not understood.
fn art(root: &Node, board: &Pcb, layer: &str, small: &mut usize) -> (Vec<Shape>, Vec<String>) {
    let (mut out, mut odd) = (vec![], vec![]);
    let on = |n: &Node| n.all("layer").chain(n.all("layers")).any(|l| l.items().iter().skip(1).any(|x| x.text() == layer));
    let mut one = |n: &Node, foot: Option<&Foot>| {
        let name = n.name();
        if !on(n) || n.hidden() || matches!(name, "layers" | "zone" | "segment" | "arc" | "via" | "pad" | "footprint" | "module" | "generated") {
            return;
        }
        let made = if matches!(name, "gr_text" | "fp_text" | "property") {
            let words = n.at(if name == "gr_text" { 1 } else { 2 });
            let words = foot.map_or(words.to_string(), |f| words.replace("${REFERENCE}", &f.reference).replace("%R", &f.reference).replace("${VALUE}", &f.value).replace("%V", &f.value));
            if words.is_empty() {
                return;
            }
            *small += usize::from(words.chars().any(|c| c.is_ascii_lowercase()));
            // The place of a text in a footprint is told from the footprint, and its angle from the page.
            let shapes = text(n, &words, foot.is_some() && !n.one("at").is_some_and(|a| a.at(4) == "unlocked") && !n.yes("unlocked"));
            shapes.map(|all| match foot {
                None => all,
                Some(f) => {
                    let at = n.one("at").map_or((0., 0.), |a| (a.at(1).parse().unwrap_or(0.), a.at(2).parse().unwrap_or(0.)));
                    let to = turned(at, f.turn);
                    let by = (f.at.0 + to.0 - at.0, f.at.1 + to.1 - at.1);
                    all.into_iter().map(|s| Shape { points: s.points.iter().map(|p| (p.0 + by.0, p.1 + by.1)).collect(), ..s }).collect()
                }
            }).ok_or_else(|| format!("the text \"{words}\""))
        } else {
            let place = |p: P| match foot {
                None => p,
                Some(f) => {
                    let r = turned(p, f.turn);
                    (f.at.0 + r.0, f.at.1 + r.1)
                }
            };
            drawing(n, &place).ok_or_else(|| format!("a {name}{}", foot.map_or(String::new(), |f| format!(" of {}", f.reference))))
        };
        match made {
            Ok(s) => out.extend(s),
            Err(e) => odd.push(e),
        }
    };
    root.items().iter().for_each(|n| one(n, None));
    let feet = root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module"));
    for (n, f) in feet.zip(&board.feet) {
        n.items().iter().for_each(|x| one(x, Some(f)));
    }
    (out, odd)
}

/// F.Cu, the inner layers in their order, B.Cu.
fn stack(root: &Node) -> Vec<String> {
    let place = |l: &str| match l {
        "F.Cu" => 0,
        "B.Cu" => u32::MAX,
        l => l.trim_start_matches("In").trim_end_matches(".Cu").parse().unwrap_or(u32::MAX - 1),
    };
    let mut all: Vec<String> = root.one("layers").map_or(vec![], |l| l.items().iter().skip(1).map(|n| n.at(1).to_string()).filter(|n| n.ends_with(".Cu")).collect());
    all.sort_by_key(|l| place(l));
    all
}

/// Whether anything in the file has this name, and does not say no.
fn any(n: &Node, name: &str) -> bool {
    n.items().iter().any(|x| x.name() == name && x.at(1) != "no" || any(x, name))
}

/// What stops the command: the board would not be the one in the file.
fn stops(root: &Node, board: &Pcb, layers: &[String]) -> Vec<String> {
    let mut out = vec![];
    if layers.first().map(String::as_str) != Some("F.Cu") || layers.last().map(String::as_str) != Some("B.Cu") {
        out.push("the board has no F.Cu and B.Cu in its list of layers".to_string());
    }
    if board.edges.is_empty() || board.unknown_edges > 0 {
        out.push("the outline is missing or has shapes that are not understood".into());
    }
    let mut ends: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    for e in &board.edges {
        if let Edge::Line(a, b) | Edge::Arc(a, _, b) = *e {
            [a, b].iter().for_each(|p| *ends.entry(((p.0 * 1e3).round() as i64, (p.1 * 1e3).round() as i64)).or_default() += 1);
        }
    }
    if let Some((p, _)) = ends.iter().find(|e| *e.1 != 2) {
        out.push(format!("the outline is not closed at {}, {}", p.0 as f64 / 1e3, p.1 as f64 / 1e3));
    }
    if !board.unfilled.is_empty() {
        out.push("a zone has no filled copper. Fill the zones in KiCad and save".into());
    }
    if let Some(place) = copper::overrun(board) {
        out.push(format!("a zone is filled over copper of another net. Fill the zones in KiCad and save: {place}"));
    }
    if board.no_width > 0 {
        out.push(format!("{} tracks or vias have no width", board.no_width));
    }
    if board.rings.iter().any(|v| !v.3) {
        out.push("a via does not go through the whole board".into());
    }
    if let Some((f, p)) = board.feet.iter().flat_map(|f| f.pads.iter().map(move |p| (f, p))).find(|(_, p)| p.more) {
        out.push(format!("the copper of {} pad {} is not understood", f.reference, p.number));
    }
    if board.feet.iter().flat_map(|f| &f.pads).any(|p| p.through && p.drill.is_none()) {
        out.push("a pad through the board has no hole".into());
    }
    // Only the outer layers and "all" are read of the layers of a pad.
    let mut pads = root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module")).flat_map(|f| f.all("pad"));
    if pads.any(|p| {
        let on: Vec<&str> = p.one("layers").map_or(vec![], |l| l.items().iter().skip(1).map(|x| x.text()).collect());
        on.iter().any(|l| l.starts_with("In") && l.ends_with(".Cu")) || layers.len() > 2 && p.at(2) == "thru_hole" && !on.contains(&"*.Cu")
    }) {
        out.push("a pad is on some of the inner layers only".into());
    }
    for (name, why) in [("remove_unused_layers", "pads or vias leave out inner layers"), ("padstack", "a pad or via has another shape on each layer"), ("backdrill", "a hole is drilled from the back"), ("tertiary_drill", "a hole is drilled twice"), ("chamfer", "a pad has corners that are cut off")] {
        if any(root, name) {
            out.push(why.to_string());
        }
    }
    if root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module")).flat_map(|f| f.all("zone")).any(|z| z.one("keepout").is_none()) {
        out.push("a footprint has a copper zone of its own".into());
    }
    if layers.len() > 2 && board.feet.iter().flat_map(|f| &f.pads).any(|p| p.unplated && p.drill.is_some_and(|d| d.0 .0 < p.size.0 || d.0 .1 < p.size.1)) {
        out.push("an unplated hole has copper around it, and the inner layers of it are not understood".into());
    }
    if let Some(t) = board.tracks.iter().find(|t| !layers.contains(&t.layer)) {
        out.push(format!("a track is on the layer {}, which the board does not have", t.layer));
    }
    if root.items().iter().any(|n| matches!(n.name(), "segment" | "arc") && n.one("layers").is_some()) {
        out.push("a track is open in the solder mask".into());
    }
    for l in layers {
        out.extend(art(root, board, l, &mut 0).1.into_iter().map(|w| format!("{w} on {l} is not understood")));
    }
    out
}

pub(crate) struct Hole {
    pub size: P,
    pub at: P,
    pub turn: f64,
}

/// The plated holes, of pads and vias, and the unplated ones.
pub(crate) fn holes(root: &Node, board: &Pcb) -> Result<(Vec<Hole>, Vec<Hole>), String> {
    let (mut plated, mut bare) = (vec![], vec![]);
    for p in board.feet.iter().flat_map(|f| &f.pads) {
        if let Some((size, at)) = p.drill {
            let list = if p.unplated { &mut bare } else { &mut plated };
            list.push(Hole { size, at, turn: p.turn });
        }
    }
    for v in root.all("via") {
        let number = |n: &Node, i: usize| n.at(i).parse::<f64>().ok().filter(|v| v.is_finite());
        let made = v.one("drill").and_then(|d| number(d, 1)).filter(|d| *d > 0.).zip(v.one("at").and_then(|a| Some((number(a, 1)?, number(a, 2)?))));
        let (d, at) = made.ok_or("a via has no drill in the file")?;
        plated.push(Hole { size: (d, d), at, turn: 0. });
    }
    if plated.iter().chain(&bare).any(|h: &Hole| !(h.size.0 >= 0.001 && h.size.1 >= 0.001)) {
        return Err("a hole has no size".into());
    }
    Ok((plated, bare))
}

/// An Excellon file: round holes, and slots with G85 from one end to the other.
fn drills(holes: &[&Hole], kind: &str) -> String {
    let mut by: BTreeMap<i64, Vec<&Hole>> = BTreeMap::new();
    holes.iter().for_each(|h| by.entry((h.size.0.min(h.size.1) * 1e3).round() as i64).or_default().push(*h));
    let mut o = format!("M48\n; Voltage {}\n; #@! TF.FileFunction,{kind}\n; FORMAT={{-:-/ absolute / metric / decimal}}\nFMAT,2\nMETRIC\n", env!("CARGO_PKG_VERSION"));
    for (k, size) in by.keys().enumerate() {
        let _ = writeln!(o, "T{}C{:.3}", k + 1, *size as f64 / 1e3);
    }
    o += "%\nG90\nG05\n";
    let place = |p: P| format!("X{:.4}Y{:.4}", p.0, -p.1).replace("X-0.0000", "X0.0000").replace("Y-0.0000", "Y0.0000");
    for (k, all) in by.values().enumerate() {
        let _ = writeln!(o, "T{}", k + 1);
        for h in all {
            let (w, l) = (h.size.0, h.size.1);
            if (w - l).abs() < 1e-6 {
                let _ = writeln!(o, "{}", place(h.at));
                continue;
            }
            let half = if w > l { ((w - l) / 2., 0.) } else { (0., (l - w) / 2.) };
            let r = turned(half, h.turn);
            let _ = writeln!(o, "{}G85{}", place((h.at.0 - r.0, h.at.1 - r.1)), place((h.at.0 + r.0, h.at.1 + r.1)));
        }
    }
    o + "M30\n"
}

/// The files with their names, and what is missing in them. Err when nothing may be written.
fn files(root: &Node, board: &Pcb, stem: &str) -> Result<(Vec<(String, String)>, Vec<String>, String), String> {
    let layers = stack(root);
    let stop = stops(root, board, &layers);
    if !stop.is_empty() {
        return Err(format!("nothing was written: {}", stop.into_iter().collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join("; ")));
    }
    let (mut out, mut odd, mut small) = (vec![], vec![], 0);
    let pads: Vec<&Pad> = board.feet.iter().flat_map(|f| &f.pads).collect();
    let mut name = |layer: &str, function: &str, polarity: &str, g: &Gerber| out.push((format!("{stem}-{}.gbr", layer.replace('.', "_")), g.file(function, polarity)));
    let last = layers.len() - 1;
    for (k, l) in layers.iter().enumerate() {
        let mut g = Gerber::default();
        for (_, _, points, wide) in board.fills.iter().filter(|f| f.1 == *l) {
            g.shape(&Shape { points: points.clone(), closed: true, radius: wide / 2., guess: false });
        }
        for p in &pads {
            let bare = p.unplated && p.drill.is_some_and(|d| d.0 .0 >= p.size.0 && d.0 .1 >= p.size.1);
            let here = if k == 0 { p.front } else if k == last { p.back } else { p.through };
            if here && !bare {
                g.pad(p, 0.);
            }
        }
        for t in board.tracks.iter().filter(|t| t.layer == *l) {
            g.line(&t.mid.map_or(vec![t.from, t.to], |m| bend(t.from, m, t.to)), false, t.width);
        }
        for (_, at, size, _) in &board.rings {
            g.flash(format!("C,{size:.6}"), *at);
        }
        art(root, board, l, &mut 0).0.iter().for_each(|s| g.shape(s));
        name(l, &format!("Copper,L{},{}", k + 1, if k == 0 { "Top" } else if k == last { "Bot" } else { "Inr" }), "Positive", &g);
    }
    let paste: Vec<Vec<bool>> = ["F.Paste", "B.Paste"].iter().map(|side| {
        root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module")).flat_map(|f| f.all("pad")).map(|p| p.one("layers").is_some_and(|l| l.items().iter().skip(1).any(|x| x.text() == *side || x.text() == "*.Paste" || x.text() == "F&B.Paste"))).collect()
    }).collect();
    let owners: Vec<&Foot> = board.feet.iter().flat_map(|f| f.pads.iter().map(move |_| f)).collect();
    for (back, side, word) in [(false, "F", "Top"), (true, "B", "Bot")] {
        for (kind, function, polarity) in [("Mask", "Soldermask", "Negative"), ("Paste", "Paste", "Positive"), ("SilkS", "Legend", "Positive")] {
            let layer = format!("{side}.{kind}");
            let mut g = Gerber::default();
            for (k, p) in pads.iter().enumerate() {
                let open = if back { p.mask.1 } else { p.mask.0 };
                let margin = match kind {
                    "Mask" if open => p.mask_margin.or(owners[k].mask_margin).unwrap_or(board.mask_margin),
                    "Paste" if paste[usize::from(back)].get(k) == Some(&true) => 0.,
                    _ => continue,
                };
                if margin < 0. {
                    odd.push(format!("{layer}: {} pad {} has an opening smaller than its pad", owners[k].reference, p.number));
                } else {
                    g.pad(p, margin);
                }
            }
            for f in board.fills.iter().filter(|f| f.1 == layer) {
                g.shape(&Shape { points: f.2.clone(), closed: true, radius: f.3 / 2., guess: false });
            }
            let (shapes, not) = art(root, board, &layer, &mut small);
            shapes.iter().for_each(|s| g.shape(s));
            odd.extend(not.into_iter().map(|w| format!("{layer}: {w} is not understood")));
            name(&layer, &format!("{function},{word}"), polarity, &g);
        }
    }
    let nonzero = |n: &Node| n.at(1).parse::<f64>().map_or(true, |v| v != 0.);
    if some(root, &["solder_paste_margin", "solder_paste_ratio", "solder_paste_margin_ratio", "pad_to_paste_clearance", "pad_to_paste_clearance_ratio"], &nonzero) {
        odd.push("the paste has a margin in the board, and the paste files have the whole pad".into());
    }
    if some(root, &["solder_mask_min_width"], &nonzero) {
        odd.push("the board asks to join mask openings with a narrow web between them, and the mask files keep the web".into());
    }
    if board.open_vias {
        odd.push("the board leaves vias open in the solder mask, and the mask files cover them".into());
    }
    let mut g = Gerber::default();
    for e in &board.edges {
        match *e {
            Edge::Line(a, b) => g.line(&[a, b], false, 0.1),
            Edge::Arc(a, m, b) => g.line(&bend(a, m, b), false, 0.1),
            Edge::Circle(c, r) => g.line(&circle(c, r), false, 0.1),
        }
    }
    name("Edge.Cuts", "Profile,NP", "", &g);
    let (plated, bare) = holes(root, board).map_err(|e| format!("nothing was written: {e}"))?;
    let said = format!("{} plated and {} unplated holes", plated.len(), bare.len());
    out.push((format!("{stem}-PTH.drl"), drills(&plated.iter().collect::<Vec<_>>(), &format!("Plated,1,{},PTH", layers.len()))));
    out.push((format!("{stem}-NPTH.drl"), drills(&bare.iter().collect::<Vec<_>>(), &format!("NonPlated,1,{},NPTH", layers.len()))));
    if small > 0 {
        odd.push(format!("{small} texts have small letters, which are drawn as capitals: 5m reads 5M"));
    }
    Ok((out, odd, said))
}

/// Whether one of these is anywhere in the file and is what is asked.
fn some(n: &Node, names: &[&str], is: &dyn Fn(&Node) -> bool) -> bool {
    n.items().iter().any(|x| names.contains(&x.name()) && is(x) || some(x, names, is))
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (given, own, opts) = crate::cmd::split(args.into_iter(), USAGE, &["--out"])?;
    let ([file], Some(folder)) = (given.as_slice(), own.get("--out")) else { return Err(USAGE.into()) };
    if opts.json || opts.force || !opts.to.is_empty() || !opts.company.is_empty() {
        return Err(USAGE.into());
    }
    let board = crate::pcb::load(file.as_ref())?;
    let raw = String::from_utf8(board.bytes.clone()).map_err(|_| format!("{file} is not UTF-8 text"))?;
    let root = parse(&raw).map_err(|e| format!("{file}: {e}"))?;
    let stem = board.name.trim_end_matches(".kicad_pcb").to_string();
    let (all, odd, said) = files(&root, &board, &stem).map_err(|e| format!("{file}: {e}"))?;
    let folder = PathBuf::from(folder);
    std::fs::create_dir_all(&folder).map_err(|e| format!("{} was not made: {e}", folder.display()))?;
    // Old files beside new ones would be sent to the board house together.
    if std::fs::read_dir(&folder).map_err(|e| format!("{} was not read: {e}", folder.display()))?.next().is_some() {
        return Err(format!("{} is not empty, and nothing was written. Name a new folder", folder.display()));
    }
    for (name, text) in &all {
        std::fs::write(folder.join(name), text).map_err(|e| format!("{name} was not written: {e}. Do not use what is in {}", folder.display()))?;
        println!("{name}");
    }
    println!("{} files in {}, {said}. Millimetres, y up, from the page origin, as the placement file of voltage place.", all.len(), folder.display());
    println!("Text is drawn with letters of Voltage and not with those of KiCad. Look at every file in a Gerber viewer before you order.");
    odd.iter().for_each(|o| println!("[not checked] {o}."));
    Ok(if odd.is_empty() { 0 } else { 5 })
}
