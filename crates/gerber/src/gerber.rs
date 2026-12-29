//! A Gerber file (RS-274X, with or without the X2 attributes) as a list of draws, flashes and regions in
//! millimetres. Written after "The Gerber Layer Format Specification" of Ucamco:
//! <https://www.ucamco.com/en/gerber/downloads>.
//!
//! What it reads: the number format (FS), the unit (MO), the apertures C, R, O and P, aperture macros with their
//! arithmetic, lines and arcs (G01, G02, G03, in both quadrant modes), regions (G36, G37), dark and clear (LP), the
//! FileFunction attribute as X2 writes it and as KiCad writes it in a comment, and the old ways of saying things
//! that many programs still write (G54, G70, G71, coordinates without a D code, trailing zeros).
//!
//! What it does not read is written down in [`Layer::notes`] with `not_read` set: step and repeat, block apertures,
//! mirroring, turning and scaling of apertures, the old negative image (IPNEG), and the include of another file, which is never
//! followed.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::geom::{self, P};
use crate::num::{dec, implied, whole};
use crate::{Error, FAR_MM, Limits, Note, Unit, note};

/// One piece of an aperture macro, in millimetres, about the point where the aperture is flashed.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Circle { at: P, d_mm: f64 },
    /// A closed line; the last point joins the first.
    Outline(Vec<P>),
}

impl Part {
    /// How many points it has, a circle counting as one.
    pub(crate) fn cost(&self) -> usize {
        match self {
            Part::Circle { .. } => 1,
            Part::Outline(pts) => pts.len(),
        }
    }
}

/// The shape of the tool that draws. All sizes in millimetres.
#[derive(Debug, Clone, PartialEq)]
pub enum Aperture {
    Circle { d_mm: f64 },
    Rect { x_mm: f64, y_mm: f64 },
    /// A rectangle whose short sides are half circles.
    Obround { x_mm: f64, y_mm: f64 },
    /// A regular polygon in a circle of this diameter, its first corner turned from the x axis by `turn_deg`.
    Polygon { d_mm: f64, corners: u8, turn_deg: f64 },
    /// A macro, worked out with the numbers it was given. `exact` is false when a piece was left out or taken
    /// larger than it is: a piece that clears, a thermal, a moire.
    Macro { name: String, parts: Vec<Part>, exact: bool },
}

impl Aperture {
    /// The width of a line drawn with it, in mm, when that is one number: the diameter of a circle, the short side
    /// of a rectangle or an obround. A rectangle draws this wide only along its long side, so for it the number is
    /// the least it can be.
    pub fn width_mm(&self) -> Option<f64> {
        match self {
            Aperture::Circle { d_mm } => Some(*d_mm),
            Aperture::Rect { x_mm, y_mm } | Aperture::Obround { x_mm, y_mm } => Some(x_mm.min(*y_mm)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// A straight line from point to point with the aperture of this number. Arcs come as many short ones.
    Draw { from: P, to: P, aperture: u32 },
    /// The aperture set down once.
    Flash { at: P, aperture: u32 },
    /// A filled area inside a closed line.
    Region { contour: Vec<P> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    /// Dark adds to the picture. Clear (false) takes away from what is under it.
    pub dark: bool,
    pub shape: Shape,
    /// It came from an arc and is made of chords, so its edge is off by up to [`geom::ARC_TOLERANCE_MM`].
    pub curved: bool,
}

/// One Gerber file, read.
#[derive(Debug, Clone, Default)]
pub struct Layer {
    /// The unit the file was written in. Everything here is millimetres all the same.
    pub unit: Option<Unit>,
    /// Digits before and after the decimal point of a coordinate.
    pub format: Option<(u8, u8)>,
    pub apertures: BTreeMap<u32, Aperture>,
    /// The numbers of the apertures C, R, O and P that have a hole in their middle ("C,3.0X2.0"). [`Aperture`] is their full
    /// shape, so what lies in the hole seems to touch them.
    pub holed: BTreeSet<u32>,
    pub objects: Vec<Object>,
    /// What the file says it is, the text after `.FileFunction,`: "Copper,L1,Top", "Profile,NP".
    pub file_function: Option<String>,
    /// The program that wrote it, if it says.
    pub software: Option<String>,
    /// Arcs in the file, before they became short lines.
    pub arcs: usize,
    /// The file says its image is negative (`.FilePolarity,Negative`): what is drawn is where the material is NOT.
    /// Usual for a solder mask. On a copper layer it turns every measure around.
    pub negative: bool,
    /// The end of file command was there. Without it the file may have been cut off.
    pub ended: bool,
    pub notes: Vec<Note>,
}

/// The longest command between two `%`, bytes. Macros are the long ones.
const EXTENDED: usize = 1 << 20;
/// The longest word outside of them, bytes.
const WORD: usize = 1 << 16;
const MACROS: usize = 4096;
const MACRO_BLOCKS: usize = 4096;

struct State<'a> {
    lim: &'a Limits,
    layer: Layer,
    trailing: bool,
    scale: Option<f64>,
    pos: P,
    mode: u8,
    multi: Option<bool>,
    region: bool,
    contour: Vec<P>,
    /// An arc is part of the contour.
    curved: bool,
    points: usize,
    aperture: Option<u32>,
    dark: bool,
    last_op: u32,
    /// The blocks of each macro, and how many bytes they have together.
    macros: HashMap<String, (Vec<String>, usize)>,
    /// Bytes of macro text worked out so far, over all apertures.
    macro_text: usize,
    /// Corners and circles of all macro apertures so far.
    macro_points: usize,
    blocks: u32,
    done: bool,
}

/// Reads one Gerber file from its bytes. Never opens anything, never panics; a file over a limit or without the
/// lines that give numbers their meaning is refused.
pub fn read(data: &[u8], lim: &Limits) -> Result<Layer, Error> {
    if data.len() > lim.bytes {
        return Err(Error::TooBig { bytes: data.len() as u64, limit: lim.bytes as u64 });
    }
    let mut st = State { lim, layer: Layer::default(), trailing: false, scale: None, pos: P::default(), mode: 1, multi: None, region: false, contour: Vec::new(), curved: false, points: 0, aperture: None, dark: true, last_op: 0, macros: HashMap::new(), macro_text: 0, macro_points: 0, blocks: 0, done: false };
    let mut i = 0;
    let mut seen = false;
    while i < data.len() && !st.done {
        let b = data[i];
        if b == b'%' {
            let end = data[i + 1..].iter().position(|c| *c == b'%').map_or(data.len(), |n| i + 1 + n);
            let body = &data[i + 1..end];
            if body.len() > EXTENDED {
                note(&mut st.layer.notes, true, "a command longer than a megabyte");
            } else {
                st.extended(body)?;
                seen = true;
            }
            i = end + 1;
        } else if b.is_ascii_whitespace() || b == 0 {
            i += 1;
        } else {
            let end = data[i..].iter().position(|c| *c == b'*' || *c == b'%').map_or(data.len(), |n| i + n);
            let word = &data[i..end];
            if word.len() > WORD {
                note(&mut st.layer.notes, true, "a word longer than 64 KiB");
            } else if end == data.len() && data.get(end) != Some(&b'*') && !seen && st.layer.objects.is_empty() {
                // Text without one `*` or `%` in it is not Gerber.
                return Err(Error::NotThis);
            } else {
                st.word(word)?;
            }
            i = if data.get(end) == Some(&b'*') { end + 1 } else { end };
        }
    }
    if st.region {
        st.close_contour()?;
        note(&mut st.layer.notes, true, "a region that was not ended");
    }
    if st.layer.format.is_none() && st.layer.unit.is_none() && st.layer.objects.is_empty() && st.layer.apertures.is_empty() {
        return Err(Error::NotThis);
    }
    Ok(st.layer)
}

fn clean(b: &[u8]) -> String {
    String::from_utf8_lossy(b).chars().filter(|c| *c != '\r' && *c != '\n').collect()
}

impl State<'_> {
    fn odd(&mut self, text: &str) {
        note(&mut self.layer.notes, false, text);
    }
    fn not_read(&mut self, text: &str) {
        note(&mut self.layer.notes, true, text);
    }

    fn extended(&mut self, body: &[u8]) -> Result<(), Error> {
        let text = clean(body);
        let mut blocks = text.split('*').map(str::trim).filter(|b| !b.is_empty());
        let Some(first) = blocks.next() else { return Ok(()) };
        if let Some(name) = first.strip_prefix("AM") {
            let rest: Vec<String> = blocks.by_ref().take(MACRO_BLOCKS).map(String::from).collect();
            if blocks.next().is_some() {
                self.not_read("an aperture macro with more pieces than this reader keeps: left out");
            }
            if self.macros.len() < MACROS && name.len() <= 256 {
                let bytes = rest.iter().map(String::len).sum();
                self.macros.insert(name.trim().to_string(), (rest, bytes));
            } else {
                self.not_read("more aperture macros than this reader keeps");
            }
            return Ok(());
        }
        self.command(first)?;
        for b in blocks {
            self.command(b)?;
        }
        Ok(())
    }

    fn command(&mut self, c: &str) -> Result<(), Error> {
        let rest = |p: &str| c.strip_prefix(p);
        if let Some(r) = rest("FS") {
            return self.format(r);
        }
        if let Some(r) = rest("MO") {
            match r.trim() {
                "MM" => self.unit(Unit::Mm),
                "IN" => self.unit(Unit::Inch),
                _ => self.not_read("a unit that is neither MM nor IN"),
            }
            return Ok(());
        }
        if let Some(r) = rest("AD") {
            return self.define(r);
        }
        if let Some(r) = rest("LP") {
            match r.trim() {
                "D" => self.dark = true,
                "C" => self.dark = false,
                _ => self.not_read("a polarity that is neither dark nor clear"),
            }
            return Ok(());
        }
        if let Some(r) = rest("AB") {
            // The objects of a block are not part of the picture until the block is flashed, and that is not done.
            if r.trim().is_empty() {
                self.blocks = self.blocks.saturating_sub(1);
            } else {
                self.blocks = self.blocks.saturating_add(1);
                self.not_read("block apertures (AB): what they draw is left out");
            }
            return Ok(());
        }
        if let Some(r) = rest("TF") {
            self.attribute(r);
            return Ok(());
        }
        let same = |r: &str, ok: &[&str]| ok.contains(&r.trim());
        let numbers_are = |r: &str, want: f64| r.split(|c: char| c.is_ascii_alphabetic()).filter(|s| !s.is_empty()).all(|s| dec(s) == Some(want));
        let said = match c.get(..2).unwrap_or("") {
            "TA" | "TO" | "TD" | "IN" | "LN" => None,
            "LM" if same(&c[2..], &["N"]) => None,
            "LM" => Some("mirroring of apertures (LM)"),
            "LR" if numbers_are(&c[2..], 0.0) => None,
            "LR" => Some("turning of apertures (LR)"),
            "LS" if numbers_are(&c[2..], 1.0) => None,
            "LS" => Some("scaling of apertures (LS)"),
            "SR" if c.len() == 2 || (c.contains("X1Y") && c.contains("Y1") && numbers_start_one(&c[2..])) => None,
            "SR" => Some("step and repeat (SR): the copies are left out"),
            "IP" if same(&c[2..], &["POS"]) => None,
            "IP" => Some("a negative image (IPNEG)"),
            "OF" if numbers_are(&c[2..], 0.0) => None,
            "OF" => Some("an offset of the whole image (OF)"),
            "SF" if numbers_are(&c[2..], 1.0) => None,
            "SF" => Some("a scale of the whole image (SF)"),
            "MI" if numbers_are(&c[2..], 0.0) => None,
            "MI" => Some("a mirror of the whole image (MI)"),
            "AS" if same(&c[2..], &["AXBY"]) => None,
            "AS" => Some("swapped axes (AS)"),
            "IR" if numbers_are(&c[2..], 0.0) => None,
            "IR" => Some("a turn of the whole image (IR)"),
            "IF" => Some("the include of another file (IF): never followed"),
            _ => {
                self.not_read("a command this reader does not know");
                None
            }
        };
        if let Some(s) = said {
            self.not_read(s);
        }
        Ok(())
    }

    fn unit(&mut self, u: Unit) {
        if self.layer.unit.is_some_and(|o| o != u) {
            self.odd("the unit changes inside the file");
        }
        self.layer.unit = Some(u);
        self.scale = Some(u.mm());
    }

    fn format(&mut self, r: &str) -> Result<(), Error> {
        let b = r.as_bytes();
        let mut i = 0;
        let mut found: Vec<(u8, u8)> = Vec::new();
        while i < b.len() {
            match b[i].to_ascii_uppercase() {
                b'L' => self.trailing = false,
                b'T' => self.trailing = true,
                b'I' => return Err(Error::NotDone("coordinates that count from the last point (incremental)")),
                b'X' | b'Y' => {
                    if let (Some(n), Some(m)) = (b.get(i + 1), b.get(i + 2))
                        && n.is_ascii_digit()
                        && m.is_ascii_digit()
                    {
                        found.push((n - b'0', m - b'0'));
                        i += 2;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        match found.first() {
            Some(f) => {
                if found.iter().any(|o| o != f) {
                    self.not_read("x and y with different number formats: that of x is used");
                }
                self.layer.format = Some(*f);
            }
            None => self.not_read("a number format that cannot be read"),
        }
        Ok(())
    }

    fn attribute(&mut self, r: &str) {
        let r = r.trim();
        if let Some(f) = r.strip_prefix(".FileFunction,") {
            self.layer.file_function = Some(f.chars().take(200).collect());
        } else if let Some(s) = r.strip_prefix(".GenerationSoftware,") {
            self.layer.software = Some(s.chars().take(200).collect());
        } else if r.strip_prefix(".FilePolarity,").is_some_and(|p| p.trim().eq_ignore_ascii_case("negative")) {
            self.layer.negative = true;
        }
    }

    fn define(&mut self, r: &str) -> Result<(), Error> {
        let Some(r) = r.strip_prefix('D') else {
            self.not_read("an aperture without a number");
            return Ok(());
        };
        let digits = r.bytes().take_while(u8::is_ascii_digit).count();
        let (Some(code), rest) = (whole(&r[..digits]), &r[digits..]) else {
            self.not_read("an aperture without a number");
            return Ok(());
        };
        let (name, params) = rest.split_once(',').unwrap_or((rest, ""));
        let name = name.trim();
        let mut nums = Vec::new();
        if params.split(['X', 'x']).filter(|p| !p.trim().is_empty()).count() > 256 {
            self.not_read("an aperture with more than 256 numbers");
        }
        for p in params.split(['X', 'x']).filter(|p| !p.trim().is_empty()).take(256) {
            match dec(p) {
                Some(v) => nums.push(v),
                None => {
                    self.not_read("an aperture whose sizes cannot be read");
                    return Ok(());
                }
            }
        }
        let k = self.scale.ok_or(Error::NoUnit)?;
        let at = |i: usize| nums.get(i).copied();
        let ap = match name {
            "C" => at(0).filter(|d| *d >= 0.0).map(|d| Aperture::Circle { d_mm: d * k }),
            "R" | "O" => match (at(0), at(1)) {
                (Some(x), Some(y)) if x > 0.0 && y > 0.0 => Some(if name == "R" { Aperture::Rect { x_mm: x * k, y_mm: y * k } } else { Aperture::Obround { x_mm: x * k, y_mm: y * k } }),
                _ => None,
            },
            "P" => match (at(0), at(1)) {
                (Some(d), Some(n)) if d > 0.0 && (3.0..=12.0).contains(&n) && n.fract() == 0.0 => Some(Aperture::Polygon { d_mm: d * k, corners: n as u8, turn_deg: at(2).unwrap_or(0.0) }),
                _ => None,
            },
            _ => match self.macros.get(name) {
                Some((blocks, bytes)) => {
                    // A short line can ask for a long macro again and again, so what they cost together is counted.
                    self.macro_text = self.macro_text.saturating_add(*bytes);
                    if self.macro_text > self.lim.bytes {
                        return Err(Error::TooMany("aperture macros to work out"));
                    }
                    let (parts, exact, full) = build(blocks, &nums, k);
                    if !full {
                        self.not_read("an aperture macro with a piece that cannot be read: left out");
                    }
                    self.macro_points = self.macro_points.saturating_add(parts.iter().map(Part::cost).sum());
                    if self.macro_points > self.lim.points {
                        return Err(Error::TooMany("points in aperture macros"));
                    }
                    Some(Aperture::Macro { name: name.chars().take(64).collect(), parts, exact })
                }
                None => None,
            },
        };
        // Behind the sizes of a standard aperture stands its hole: one number, and two in old files.
        let sizes = match name {
            "C" => 1,
            "R" | "O" => 2,
            "P" => 3,
            _ => nums.len(),
        };
        if ap.is_some() && nums.iter().skip(sizes).any(|v| *v != 0.0) {
            // It stays holed when the number is given again without the hole: objects drawn before have it.
            self.layer.holed.insert(code);
        }
        match ap {
            Some(a) => {
                if self.layer.apertures.len() >= self.lim.apertures && !self.layer.apertures.contains_key(&code) {
                    return Err(Error::TooMany("apertures"));
                }
                if code < 10 {
                    self.odd("an aperture with a number under 10");
                }
                if self.layer.apertures.get(&code).is_some_and(|old| *old != a) {
                    // Objects keep the number of their aperture, so those drawn before would change their size.
                    self.not_read("an aperture is defined twice with different shapes: the last one is used for all it draws");
                }
                self.layer.apertures.insert(code, a);
            }
            None => self.not_read("an aperture whose shape cannot be read"),
        }
        Ok(())
    }

    fn comment(&mut self, text: &str) {
        // KiCad writes the attributes of X2 into comments when it is asked for the older format.
        if let Some(i) = text.find("#@!")
            && let Some(r) = text[i + 3..].trim().strip_prefix("TF")
        {
            self.attribute(r);
        }
    }

    fn word(&mut self, w: &[u8]) -> Result<(), Error> {
        let s = clean(w);
        let s = s.trim();
        let b = s.as_bytes();
        if b.is_empty() {
            return Ok(());
        }
        if b.len() >= 2 && b[0].eq_ignore_ascii_case(&b'G') {
            let digits = b[1..].iter().take_while(|c| c.is_ascii_digit()).count();
            if std::str::from_utf8(&b[1..1 + digits]).ok().and_then(whole) == Some(4) {
                self.comment(s);
                return Ok(());
            }
        }
        let (mut x, mut y, mut i_off, mut j_off, mut d) = (None, None, None, None, None);
        let mut i = 0;
        while i < b.len() {
            let c = b[i].to_ascii_uppercase();
            i += 1;
            if c.is_ascii_whitespace() {
                continue;
            }
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || matches!(b[i], b'+' | b'-' | b'.')) {
                i += 1;
            }
            let num = std::str::from_utf8(&b[start..i]).unwrap_or("");
            match c {
                b'G' => match whole(num) {
                    Some(n @ 1..=3) => self.mode = n as u8,
                    Some(36) => {
                        self.region = true;
                        self.contour.clear();
                        self.curved = false;
                    }
                    Some(37) => {
                        self.close_contour()?;
                        self.region = false;
                    }
                    Some(54 | 55 | 90) => {}
                    Some(70) => self.unit(Unit::Inch),
                    Some(71) => self.unit(Unit::Mm),
                    Some(74) => self.multi = Some(false),
                    Some(75) => self.multi = Some(true),
                    Some(91) => return Err(Error::NotDone("coordinates that count from the last point (incremental)")),
                    _ => self.not_read("a G code this reader does not know"),
                },
                b'X' => x = Some(self.coordinate(num)?),
                b'Y' => y = Some(self.coordinate(num)?),
                b'I' => i_off = Some(self.coordinate(num)?),
                b'J' => j_off = Some(self.coordinate(num)?),
                b'D' => d = whole(num),
                b'M' => {
                    if matches!(whole(num), Some(0 | 2)) {
                        self.layer.ended = true;
                        self.done = true;
                        return Ok(());
                    }
                }
                b'N' => {}
                _ => {
                    self.not_read("a word this reader does not know");
                    return Ok(());
                }
            }
        }
        let moved = x.is_some() || y.is_some() || i_off.is_some() || j_off.is_some();
        let op = match d {
            Some(n) if n >= 10 => {
                if !self.layer.apertures.contains_key(&n) {
                    self.not_read("an aperture is used that was never defined");
                }
                self.aperture = Some(n);
                None
            }
            Some(n @ 1..=3) => {
                self.last_op = n;
                Some(n)
            }
            Some(_) => {
                self.not_read("a D code under 10 that is no operation");
                None
            }
            // Coordinates alone repeat the last operation. No longer allowed, still written.
            None if moved && self.last_op != 0 => Some(self.last_op),
            None if moved => {
                self.not_read("coordinates before any operation");
                None
            }
            None => None,
        };
        if let Some(op) = op {
            let target = P::new(x.unwrap_or(self.pos.x), y.unwrap_or(self.pos.y));
            self.operate(op, target, P::new(i_off.unwrap_or(0.0), j_off.unwrap_or(0.0)))?;
        }
        Ok(())
    }

    fn coordinate(&mut self, num: &str) -> Result<f64, Error> {
        let (int, decimals) = self.layer.format.ok_or(Error::NoFormat)?;
        let k = self.scale.ok_or(Error::NoUnit)?;
        let Some(v) = implied(num, int, decimals, self.trailing) else {
            self.not_read("a coordinate that is no number: taken as zero");
            return Ok(0.0);
        };
        let mm = v * k;
        if !mm.is_finite() || mm.abs() > FAR_MM {
            return Err(Error::TooFar);
        }
        Ok(mm)
    }

    fn push(&mut self, shape: Shape, curved: bool) -> Result<(), Error> {
        if self.layer.objects.len() >= self.lim.objects {
            return Err(Error::TooMany("objects"));
        }
        self.layer.objects.push(Object { dark: self.dark, shape, curved });
        Ok(())
    }

    fn close_contour(&mut self) -> Result<(), Error> {
        let mut c = std::mem::take(&mut self.contour);
        let curved = std::mem::take(&mut self.curved);
        if c.len() > 1 && c.first() == c.last() {
            c.pop();
        }
        if c.len() >= 3 && self.blocks == 0 {
            self.push(Shape::Region { contour: c }, curved)?;
        }
        Ok(())
    }

    /// The points of the path from where we are to the target, the target last.
    fn path(&mut self, target: P, off: P) -> Vec<P> {
        if self.mode == 1 {
            return vec![target];
        }
        self.layer.arcs += 1;
        let clockwise = self.mode == 2;
        let multi = self.multi.unwrap_or_else(|| {
            note(&mut self.layer.notes, true, "an arc before G74 or G75: read as G75");
            true
        });
        let from = self.pos;
        let centre = if multi {
            from.add(off)
        } else {
            // One quadrant: the offsets have no sign. The centre is the one of four from which the arc turns at
            // most a quarter and ends on the circle.
            let mut best = (f64::INFINITY, from.add(off));
            for (sx, sy) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                let c = P::new(from.x + sx * off.x.abs(), from.y + sy * off.y.abs());
                let (a0, a1) = ((from.y - c.y).atan2(from.x - c.x), (target.y - c.y).atan2(target.x - c.x));
                let sweep = (if clockwise { a0 - a1 } else { a1 - a0 }).rem_euclid(std::f64::consts::TAU);
                let miss = (from.to(c) - target.to(c)).abs();
                if sweep <= std::f64::consts::FRAC_PI_2 + 1e-6 && miss < best.0 {
                    best = (miss, c);
                }
            }
            best.1
        };
        if (from.to(centre) - target.to(centre)).abs() > 0.01 {
            note(&mut self.layer.notes, true, "an arc whose ends are not at one distance from its centre");
        }
        let mut out = Vec::new();
        geom::arc(from, target, centre, clockwise, multi && from == target, &mut out);
        out
    }

    fn operate(&mut self, op: u32, target: P, off: P) -> Result<(), Error> {
        if self.blocks > 0 {
            self.pos = target;
            return Ok(());
        }
        match op {
            1 if self.region => {
                if self.contour.is_empty() {
                    self.contour.push(self.pos);
                }
                self.curved |= self.mode != 1;
                let pts = self.path(target, off);
                self.points = self.points.saturating_add(pts.len());
                if self.points > self.lim.points {
                    return Err(Error::TooMany("points in regions"));
                }
                self.contour.extend(pts);
            }
            1 => match self.aperture {
                Some(aperture) => {
                    let (mut from, curved) = (self.pos, self.mode != 1);
                    for to in self.path(target, off) {
                        self.push(Shape::Draw { from, to, aperture }, curved)?;
                        from = to;
                    }
                }
                None => self.not_read("a line before any aperture was chosen"),
            },
            2 if self.region => self.close_contour()?,
            2 => {}
            _ if self.region => self.not_read("a flash inside a region"),
            _ => match self.aperture {
                Some(aperture) => self.push(Shape::Flash { at: target, aperture }, false)?,
                None => self.not_read("a flash before any aperture was chosen"),
            },
        }
        self.pos = target;
        Ok(())
    }
}

fn numbers_start_one(r: &str) -> bool {
    // SRX1Y1I..J..: one copy each way is no repeat.
    let b = r.as_bytes();
    let val = |at: usize| -> Option<f64> {
        let rest = r.get(at + 1..)?;
        let n = rest.bytes().take_while(|c| c.is_ascii_digit() || *c == b'.').count();
        dec(rest.get(..n)?)
    };
    let (x, y) = (b.iter().position(|c| *c == b'X'), b.iter().position(|c| *c == b'Y'));
    matches!((x.and_then(val), y.and_then(val)), (Some(a), Some(c)) if a == 1.0 && c == 1.0)
}

// ---------------------------------------------------------------------------------------------------------------
// Aperture macros.

/// Works a macro out with the numbers of one aperture. `k` is millimetres for one unit of the file. The second
/// value is false when a piece was left out or taken larger than it is, and the third when one was left out.
fn build(blocks: &[String], params: &[f64], k: f64) -> (Vec<Part>, bool, bool) {
    let mut vars: HashMap<u32, f64> = params.iter().enumerate().map(|(i, v)| (i as u32 + 1, *v)).collect();
    let (mut parts, mut exact, mut full) = (Vec::new(), true, true);
    let mut points = 0usize;
    for b in blocks {
        let b = b.trim();
        if b.starts_with('0') && !b.starts_with("0,") && b.as_bytes().get(1).is_none_or(|c| !c.is_ascii_digit() && *c != b'.') {
            continue; // a comment
        }
        if let Some(def) = b.strip_prefix('$') {
            if let Some((n, e)) = def.split_once('=')
                && let (Some(n), Some(v)) = (whole(n.trim()), eval(e, &vars))
            {
                if vars.len() < 1024 || vars.contains_key(&n) {
                    vars.insert(n, v);
                } else {
                    // A variable that is not kept would read as zero.
                    full = false;
                }
                continue;
            }
            full = false;
            continue;
        }
        let mut v = Vec::new();
        for field in b.split(',').take(12_000) {
            match eval(field, &vars) {
                Some(x) => v.push(x),
                None => {
                    v.clear();
                    break;
                }
            }
        }
        let at = |i: usize| v.get(i).copied().unwrap_or(0.0);
        let Some(code) = v.first().copied() else {
            full = false;
            continue;
        };
        let scale = |p: P| P::new(p.x * k, p.y * k);
        let mut outline = |pts: Vec<P>, turn: f64, parts: &mut Vec<Part>| {
            points += pts.len();
            if points <= 100_000 && pts.len() >= 3 {
                parts.push(Part::Outline(pts.into_iter().map(|p| scale(p.turn(turn))).collect()));
                true
            } else {
                false
            }
        };
        let kind = if code.fract() == 0.0 { code as i64 } else { -1 };
        // The numbers that the specification lists for this piece, the code among them. A missing one would read as zero,
        // and the piece would be too small or elsewhere without a word. Only a circle may leave out its turn.
        let listed = match kind {
            1 => matches!(v.len(), 5 | 6),
            20 | 2 => v.len() == 8,
            21 | 22 | 5 | 7 => v.len() == 7,
            6 => v.len() == 10,
            4 => (2.0..=5000.0).contains(&at(2)) && at(2).fract() == 0.0 && v.len() == 4 + 2 * (at(2) as usize + 1),
            _ => false,
        };
        // Every piece but the thermal and the moire begins with its exposure: 1 draws, 0 clears.
        if !listed || !matches!(kind, 6 | 7) && at(1) != 0.0 && at(1) != 1.0 {
            full = false;
            continue;
        }
        let clears = at(1) == 0.0;
        match kind {
            7 | 6 => {
                // Thermal: centre, outer diameter. Moire: centre, outer diameter. Taken as the full outer circle.
                exact = false;
                let rot = if kind == 7 { at(6) } else { at(9) };
                parts.push(Part::Circle { at: scale(P::new(at(1), at(2)).turn(rot)), d_mm: at(3).abs() * k });
            }
            _ if clears => exact = false,
            // No size is under zero.
            1 | 20 | 2 | 21 | 22 if at(2) < 0.0 || matches!(kind, 21 | 22) && at(3) < 0.0 => full = false,
            1 => parts.push(Part::Circle { at: scale(P::new(at(3), at(4)).turn(at(5))), d_mm: at(2) * k }),
            20 | 2 => {
                let (w, a, b2) = (at(2), P::new(at(3), at(4)), P::new(at(5), at(6)));
                let l = a.to(b2);
                if l > 0.0 && w > 0.0 {
                    let n = P::new(-(b2.y - a.y) / l * w / 2.0, (b2.x - a.x) / l * w / 2.0);
                    full &= outline(vec![a.add(n), b2.add(n), b2.sub(n), a.sub(n)], at(7), &mut parts);
                }
            }
            21 | 22 => {
                let (w, h) = (at(2), at(3));
                let c = if kind == 21 { P::new(at(4), at(5)) } else { P::new(at(4) + w / 2.0, at(5) + h / 2.0) };
                if w > 0.0 && h > 0.0 {
                    let pts = vec![P::new(c.x - w / 2.0, c.y - h / 2.0), P::new(c.x + w / 2.0, c.y - h / 2.0), P::new(c.x + w / 2.0, c.y + h / 2.0), P::new(c.x - w / 2.0, c.y + h / 2.0)];
                    full &= outline(pts, at(6), &mut parts);
                }
            }
            4 => {
                let n = at(2) as usize;
                // The last point is the first one again. Where it is not, a corner is missing or a number too many.
                if (at(3) - at(3 + 2 * n)).abs().max((at(4) - at(4 + 2 * n)).abs()) * k < 1e-3 {
                    let pts: Vec<P> = (0..n).map(|i| P::new(at(3 + 2 * i), at(4 + 2 * i))).collect();
                    full &= outline(pts, at(3 + 2 * (n + 1)), &mut parts);
                } else {
                    full = false;
                }
            }
            5 => {
                let (n, c, d) = (at(2), P::new(at(3), at(4)), at(5));
                if (3.0..=12.0).contains(&n) && n.fract() == 0.0 && d > 0.0 {
                    let pts = (0..n as usize).map(|i| c.add(P::new(d / 2.0, 0.0).turn(360.0 * i as f64 / n))).collect();
                    full &= outline(pts, at(6), &mut parts);
                } else {
                    full = false;
                }
            }
            _ => full = false,
        }
    }
    let all = parts.len();
    parts.retain(|p| match p {
        Part::Circle { at, d_mm } => at.x.is_finite() && at.y.is_finite() && d_mm.is_finite(),
        Part::Outline(pts) => pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()),
    });
    full &= parts.len() == all;
    (parts, exact && full, full)
}

/// The arithmetic of a macro: numbers, `$n`, plus, minus, `x` for times, `/`, and brackets.
fn eval(text: &str, vars: &HashMap<u32, f64>) -> Option<f64> {
    let b: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if b.is_empty() || b.len() > 4096 {
        return None;
    }
    let mut at = 0;
    let v = sum(&b, &mut at, vars, 0)?;
    (at == b.len() && v.is_finite()).then_some(v)
}

fn sum(b: &[u8], at: &mut usize, vars: &HashMap<u32, f64>, depth: u8) -> Option<f64> {
    let mut v = product(b, at, vars, depth)?;
    while let Some(op @ (b'+' | b'-')) = b.get(*at).copied() {
        *at += 1;
        let r = product(b, at, vars, depth)?;
        v = if op == b'+' { v + r } else { v - r };
    }
    Some(v)
}

fn product(b: &[u8], at: &mut usize, vars: &HashMap<u32, f64>, depth: u8) -> Option<f64> {
    let mut v = atom(b, at, vars, depth)?;
    while let Some(op @ (b'x' | b'X' | b'/')) = b.get(*at).copied() {
        *at += 1;
        let r = atom(b, at, vars, depth)?;
        if op == b'/' && r == 0.0 {
            return None;
        }
        v = if op == b'/' { v / r } else { v * r };
    }
    Some(v)
}

fn atom(b: &[u8], at: &mut usize, vars: &HashMap<u32, f64>, depth: u8) -> Option<f64> {
    if depth > 32 {
        return None;
    }
    match b.get(*at).copied()? {
        b'-' => {
            *at += 1;
            Some(-atom(b, at, vars, depth + 1)?)
        }
        b'+' => {
            *at += 1;
            atom(b, at, vars, depth + 1)
        }
        b'(' => {
            *at += 1;
            let v = sum(b, at, vars, depth + 1)?;
            (b.get(*at) == Some(&b')')).then(|| *at += 1)?;
            Some(v)
        }
        b'$' => {
            let start = *at + 1;
            let n = b.get(start..)?.iter().take_while(|c| c.is_ascii_digit()).count();
            *at = start + n;
            // A variable that was never set is zero, says the specification.
            Some(vars.get(&whole(std::str::from_utf8(b.get(start..start + n)?).ok()?)?).copied().unwrap_or(0.0))
        }
        _ => {
            let start = *at;
            let n = b.get(start..)?.iter().take_while(|c| c.is_ascii_digit() || **c == b'.').count();
            *at = start + n;
            dec(std::str::from_utf8(b.get(start..start + n)?).ok()?)
        }
    }
}
