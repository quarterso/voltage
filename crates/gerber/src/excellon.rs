//! A drill file in the Excellon format, as layout programs write it: tools with their diameters, and where each
//! one goes down. All in millimetres once read.
//!
//! Written after the format as Excellon published it (kept at
//! <https://web.archive.org/web/20071030075236/http://www.excellon.com/manuals/program.htm>) and after the subset
//! Ucamco named XNC (<https://www.ucamco.com/en/gerber/downloads>, "XNC format specification").
//!
//! Two things in these files are easy to read wrong, and both are said out loud in [`Drills`]:
//!
//! - `INCH,LZ` means the zeros at the FRONT are written and those at the end are dropped. `TZ` is the other way
//!   round. (In Gerber the letter L means the opposite.)
//! - A file may leave out how many digits its coordinates have. Then this reader takes what the format says is the
//!   rule, 2 before and 4 after the point in inches and 3 and 3 in millimetres, and sets `format_assumed`.

use std::collections::BTreeMap;

use crate::geom::P;
use crate::num::{dec, implied, whole};
use crate::{Error, FAR_MM, Limits, Note, Unit, note};

/// One place where a tool goes down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// The number of the tool, as in [`Drills::tools`].
    pub tool: u32,
    /// The centre of the hole, mm.
    pub at: P,
    /// For a slot: the centre of its other end, mm.
    pub to: Option<P>,
}

/// One drill file, read.
#[derive(Debug, Clone, Default)]
pub struct Drills {
    /// The unit of the file. `None` when it does not say; inches are taken then, as the format rules.
    pub unit: Option<Unit>,
    /// Tool number to diameter in mm.
    pub tools: BTreeMap<u32, f64>,
    pub hits: Vec<Hit>,
    /// Whether the holes get copper inside, if the file says (KiCad and Altium write it in a comment). `None` also
    /// when the file says both, one for some tools and one for others: then [`Drills::tool_plated`] has them apart.
    pub plated: Option<bool>,
    /// The same for each tool. A tool of which it is not known is not in it.
    pub tool_plated: BTreeMap<u32, bool>,
    /// Coordinates without a decimal point were read with digits the file did not give.
    pub format_assumed: bool,
    /// The end of program (M30) was there.
    pub ended: bool,
    pub notes: Vec<Note>,
}

/// Reads one drill file from its bytes. Never opens anything, never panics.
pub fn read(data: &[u8], lim: &Limits) -> Result<Drills, Error> {
    if data.len() > lim.bytes {
        return Err(Error::TooBig { bytes: data.len() as u64, limit: lim.bytes as u64 });
    }
    let mut d = Drills::default();
    let mut st = St { header: false, format: None, leading_kept: None, tool: None, pos: P::default(), routing: false, down: false, implied_used: false, lines_known: 0, plated_both: false, body: false, mark: None, marks: BTreeMap::new(), late: [false; 2], loose: false };
    for raw in data.split(|c| *c == b'\n') {
        if raw.len() > 1024 {
            note(&mut d.notes, true, "a line longer than 1024 bytes");
            continue;
        }
        let line = String::from_utf8_lossy(raw);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if st.line(line, &mut d, lim)? {
            break;
        }
    }
    if st.lines_known == 0 {
        return Err(Error::NotThis);
    }
    d.format_assumed = st.implied_used && st.format.is_none();
    if st.implied_used && st.leading_kept.is_none() {
        note(&mut d.notes, true, "the file does not say which zeros it drops: those at the front were taken");
    }
    if d.unit.is_none() && !d.hits.is_empty() {
        note(&mut d.notes, true, "the file does not say its unit: inches were taken");
    }
    // What is said of a tool goes before what is said of the file, and a word in the body that says otherwise leaves it open.
    for n in d.tools.keys() {
        let said = match st.marks.get(n) {
            Some([true, true]) => None,
            Some([_, yes]) => Some(*yes),
            None => d.plated.filter(|yes| *yes || !st.loose),
        };
        if let Some(yes) = said.filter(|yes| !st.late[usize::from(!*yes)]) {
            d.tool_plated.insert(*n, yes);
        }
    }
    // The file as a whole is one or the other only when all of its tools are.
    if let Some(n) = d.tools.keys().next() {
        let first = d.tool_plated.get(n).copied();
        d.plated = if d.tools.keys().all(|n| d.tool_plated.get(n).copied() == first) { first } else { None };
    }
    Ok(d)
}

struct St {
    header: bool,
    /// Digits before and after the point, when the file gives them.
    format: Option<(u8, u8)>,
    /// `LZ`: the zeros at the front are written, so the digits stand at the left.
    leading_kept: Option<bool>,
    tool: Option<u32>,
    pos: P,
    routing: bool,
    down: bool,
    implied_used: bool,
    lines_known: u32,
    plated_both: bool,
    /// The header has ended.
    body: bool,
    /// Whether the tools that are defined from here on are plated, by the last comment about it.
    mark: Option<bool>,
    /// What was said of each tool when it was defined: not plated, plated.
    marks: BTreeMap<u32, [bool; 2]>,
    /// What was said after the tools were defined: not plated, plated.
    late: [bool; 2],
    /// Free text calls some holes plated.
    loose: bool,
}

impl St {
    /// True when the program has ended.
    fn line(&mut self, line: &str, d: &mut Drills, lim: &Limits) -> Result<bool, Error> {
        if let Some(c) = line.strip_prefix(';') {
            self.comment(c, d);
            return Ok(false);
        }
        let upper = line.to_ascii_uppercase();
        let l = upper.as_str();
        let known = match l {
            "M48" => {
                self.header = true;
                self.body = false;
                true
            }
            "%" | "M95" => {
                self.header = false;
                self.body = true;
                true
            }
            "M30" | "M00" => {
                d.ended = true;
                self.lines_known += 1;
                return Ok(true);
            }
            "M71" => {
                d.unit = Some(Unit::Mm);
                true
            }
            "M72" => {
                d.unit = Some(Unit::Inch);
                true
            }
            "M15" => {
                self.down = true;
                true
            }
            "M16" | "M17" => {
                self.down = false;
                true
            }
            "G90" => true,
            "G05" | "G81" => {
                self.routing = false;
                self.down = false;
                true
            }
            "G91" | "ICI" | "ICI,ON" => return Err(Error::NotDone("coordinates that count from the last point (incremental)")),
            "FMAT,2" | "ICI,OFF" => true,
            "FMAT,1" => {
                note(&mut d.notes, true, "format 1, whose codes mean other things");
                true
            }
            _ => false,
        };
        if known {
            self.lines_known += 1;
            return Ok(false);
        }
        if l.starts_with("METRIC") || l.starts_with("INCH") {
            self.lines_known += 1;
            d.unit = Some(if l.starts_with("METRIC") { Unit::Mm } else { Unit::Inch });
            for part in l.split(',').skip(1) {
                match part.trim() {
                    "LZ" => self.leading_kept = Some(true),
                    "TZ" => self.leading_kept = Some(false),
                    p => {
                        // The digits as a picture: 000.000
                        if let Some((a, b)) = p.split_once('.')
                            && !a.is_empty()
                            && a.len() <= 6
                            && !b.is_empty()
                            && b.len() <= 6
                            && p.bytes().all(|c| c == b'0' || c == b'.')
                        {
                            self.format = Some((a.len() as u8, b.len() as u8));
                        }
                    }
                }
            }
            return Ok(false);
        }
        let b = l.as_bytes();
        if b[0] == b'T' && b.get(1).is_some_and(u8::is_ascii_digit) {
            self.lines_known += 1;
            // What stands behind a semicolon is a remark.
            let l = l.split(';').next().unwrap_or(l);
            self.tool_line(l, d, lim)?;
            // A hole on the same line is drilled with this tool.
            if words(l).any(|w| matches!(w.0, b'X' | b'Y' | b'G' | b'M')) {
                return self.motion(l, d, lim);
            }
            return Ok(false);
        }
        if b[0] == b'R' && b.get(1).is_some_and(u8::is_ascii_digit) {
            note(&mut d.notes, true, "a repeat (R): the repeated holes are left out");
            return Ok(false);
        }
        if !matches!(b[0], b'X' | b'Y' | b'G' | b'M') {
            // Header words that change no hole: VER, DETECT, ATC, and whatever else a program adds.
            if !self.header {
                note(&mut d.notes, true, "a line this reader does not know: left out");
            }
            return Ok(false);
        }
        self.motion(l, d, lim)
    }

    fn comment(&mut self, c: &str, d: &mut Drills) {
        let u = c.to_ascii_uppercase();
        let squeezed: String = u.chars().filter(|c| !c.is_whitespace()).collect();
        let word = |v: &str| if v.starts_with("NONPLATED") { Some(false) } else { v.starts_with("PLATED").then_some(true) };
        if let Some((_, v)) = squeezed.split_once("APERFUNCTION,") {
            // KiCad: ; #@! TA.AperFunction,Plated,PTH,ViaDrill   It is of the tools that follow, and not of the file.
            self.from_here(d, word(v));
        } else if squeezed.starts_with("#@!TD") {
            self.mark = None;
        } else if let Some((_, v)) = squeezed.split_once("FILEFUNCTION,") {
            if let Some(yes) = word(v) {
                self.plated(d, yes);
            } else if v.starts_with("MIXEDPLATING") {
                self.plated_both = true;
                d.plated = None;
            }
        } else if squeezed.contains("TYPE=NON_PLATED") || squeezed.contains("TYPE=NONPLATED") {
            self.kind(d, false);
        } else if squeezed.contains("TYPE=PLATED") {
            self.kind(d, true);
        } else {
            // Free text. It may be of the file or of some tools, so beside any other word it leaves the tools open. Some
            // programs write a line for each tool here, with PLATED or NON_PLATED in it.
            let rest = squeezed.replace("NON_PLATED", "").replace("NONPLATED", "").replace("NPTH", "");
            self.loose |= rest.contains("PLATED");
            if rest.len() < squeezed.len() {
                self.from_here(d, Some(false));
                self.mark = None;
                self.plated(d, false);
            }
        }
        // Altium: ;FILE_FORMAT=4:4   KiCad: ; FORMAT={3:3/ absolute / metric / suppress leading zeros}
        let pair = squeezed.strip_prefix("FILE_FORMAT=").or_else(|| squeezed.strip_prefix("FORMAT={"));
        if let Some((a, rest)) = pair.and_then(|p| p.split_once(':')) {
            let b: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if let (Some(a), Some(b)) = (whole(a), whole(&b))
                && (1..=6).contains(&a)
                && (1..=6).contains(&b)
            {
                self.format = Some((a as u8, b as u8));
            }
        }
        if squeezed.starts_with("FORMAT={") {
            if squeezed.contains("SUPPRESSLEADINGZEROS") {
                self.leading_kept = Some(false);
            } else if squeezed.contains("SUPPRESSTRAILINGZEROS") {
                self.leading_kept = Some(true);
            }
        }
    }

    /// A word about the tools that are defined after it.
    fn from_here(&mut self, d: &Drills, yes: Option<bool>) {
        self.mark = yes;
        if let Some(yes) = yes.filter(|_| self.body || !d.hits.is_empty()) {
            self.late[usize::from(yes)] = true;
        }
    }

    /// A word about what follows it, as Altium writes it. When it is the only one, and first, it is of the whole file.
    fn kind(&mut self, d: &mut Drills, yes: bool) {
        self.from_here(d, Some(yes));
        // Tools or holes that came before the first such word are not meant by it.
        self.plated_both |= d.plated.is_none() && (!d.hits.is_empty() || !self.body && !d.tools.is_empty());
        self.plated(d, yes);
    }

    fn plated(&mut self, d: &mut Drills, yes: bool) {
        self.plated_both |= d.plated == Some(!yes);
        d.plated = if self.plated_both { None } else { Some(yes) };
    }

    fn mm(&mut self, d: &Drills, num: &str) -> Option<f64> {
        let unit = d.unit.unwrap_or(Unit::Inch);
        // Zero is zero with any number of digits.
        if !num.contains('.') && num.bytes().any(|c| matches!(c, b'1'..=b'9')) {
            self.implied_used = true;
        }
        let (int, decimals) = self.format.unwrap_or(match unit {
            Unit::Inch => (2, 4),
            Unit::Mm => (3, 3),
        });
        implied(num, int, decimals, self.leading_kept.unwrap_or(false)).map(|v| v * unit.mm())
    }

    fn tool_line(&mut self, l: &str, d: &mut Drills, lim: &Limits) -> Result<(), Error> {
        let mut number = None;
        let mut diameter = None;
        for (letter, num) in words(l) {
            match letter {
                b'T' => number = tool_number(num),
                b'C' => {
                    // A diameter is written with its point. Without one it would be a guess, so it is not taken.
                    diameter = Some(if num.contains('.') { dec(num).map(|v| v * d.unit.unwrap_or(Unit::Inch).mm()) } else { None });
                }
                _ => {}
            }
        }
        let Some(n) = number else {
            note(&mut d.notes, true, "a tool whose number cannot be read");
            return Ok(());
        };
        match diameter {
            Some(Some(mm)) if mm.is_finite() && (0.0..=FAR_MM).contains(&mm) => {
                if d.unit.is_none() {
                    note(&mut d.notes, true, "a tool size before the unit was given: inches were taken");
                }
                if d.tools.len() >= lim.apertures && !d.tools.contains_key(&n) {
                    return Err(Error::TooMany("tools"));
                }
                if let Some(yes) = self.mark {
                    self.marks.entry(n).or_default()[usize::from(yes)] = true;
                }
                if d.tools.insert(n, mm).is_some_and(|old| old != mm) {
                    note(&mut d.notes, true, "a tool is defined twice with different diameters: the last one is used for all its holes");
                }
            }
            Some(_) => note(&mut d.notes, true, "a tool whose diameter cannot be read"),
            None => {}
        }
        if !self.header || diameter.is_none() {
            self.tool = (n != 0).then_some(n);
        }
        Ok(())
    }

    fn motion(&mut self, l: &str, d: &mut Drills, lim: &Limits) -> Result<bool, Error> {
        let (mut x, mut y) = (None, None);
        let mut first: Option<P> = None;
        let mut g = None;
        let mut slot = false;
        let mut pattern = false;
        for (letter, num) in words(l) {
            match letter {
                b'X' | b'Y' => {
                    let Some(v) = self.mm(d, num) else {
                        note(&mut d.notes, true, "a coordinate that is no number: the line is left out");
                        return Ok(false);
                    };
                    if !v.is_finite() || v.abs() > FAR_MM {
                        return Err(Error::TooFar);
                    }
                    if letter == b'X' { x = Some(v) } else { y = Some(v) }
                }
                b'G' => match whole(num) {
                    Some(85) => {
                        first = Some(P::new(x.take().unwrap_or(self.pos.x), y.take().unwrap_or(self.pos.y)));
                        slot = true;
                    }
                    Some(91) => return Err(Error::NotDone("coordinates that count from the last point (incremental)")),
                    n => g = n,
                },
                b'M' => {
                    if matches!(whole(num), Some(30 | 0)) {
                        d.ended = true;
                        return Ok(true);
                    }
                    pattern = true;
                }
                // A tool beside a hole is chosen before the hole is drilled, wherever it is on the line.
                b'T' => match tool_number(num) {
                    Some(n) => self.tool = (n != 0).then_some(n),
                    None => {
                        note(&mut d.notes, true, "a tool whose number cannot be read: the line is left out");
                        return Ok(false);
                    }
                },
                // Centre or radius of a routed arc, feed and speed: they move no hole.
                b'I' | b'J' | b'A' | b'F' | b'S' => {}
                _ => {
                    note(&mut d.notes, true, "a line with a letter this reader does not know: left out");
                    return Ok(false);
                }
            }
        }
        self.lines_known += 1;
        let moved = x.is_some() || y.is_some();
        // M02X..Y.. repeats a pattern, M97 and M98 write text, G93 moves zero, G84 cuts a circle: the numbers beside
        // such a code are not the place of a hole.
        if moved && (pattern || !matches!(g, None | Some(0 | 1 | 2 | 3 | 5 | 40 | 41 | 42 | 81 | 90))) {
            note(&mut d.notes, true, "a code with coordinates that this reader does not carry out (a pattern, a moved zero, a circle, text): left out");
            return Ok(false);
        }
        let from = first.unwrap_or(self.pos);
        let target = P::new(x.unwrap_or(from.x), y.unwrap_or(from.y));
        match g {
            Some(0) => self.routing = true,
            Some(5 | 81) => self.routing = false,
            Some(2 | 3) => note(&mut d.notes, true, "a routed arc: taken as a straight slot"),
            _ => {}
        }
        if !moved && !slot {
            return Ok(false);
        }
        let hit = if slot {
            Some((from, Some(target)))
        } else if self.routing {
            // G00 moves with the tool up. Anything else in routing mode cuts when the tool is down.
            (g != Some(0) && self.down && self.pos != target).then_some((self.pos, Some(target)))
        } else {
            Some((target, None))
        };
        self.pos = target;
        if let Some((at, to)) = hit {
            match self.tool {
                Some(tool) => {
                    if d.hits.len() >= lim.objects {
                        return Err(Error::TooMany("holes"));
                    }
                    d.hits.push(Hit { tool, at, to });
                }
                None => note(&mut d.notes, true, "a hole before any tool was chosen: left out"),
            }
        }
        Ok(false)
    }
}

/// The number of a tool. It may be written with zeros at the front, and T0 is no tool.
fn tool_number(num: &str) -> Option<u32> {
    let short = num.trim_start_matches('0');
    if short.is_empty() && !num.is_empty() { Some(0) } else { whole(short) }
}

/// A line as letters with the number that follows each.
fn words(l: &str) -> impl Iterator<Item = (u8, &str)> {
    let b = l.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b',') {
            i += 1;
        }
        let letter = *b.get(i)?;
        i += 1;
        let start = i;
        while i < b.len() && (b[i].is_ascii_digit() || matches!(b[i], b'+' | b'-' | b'.')) {
            i += 1;
        }
        // Only ASCII was stepped over, so both ends lie between characters unless the letter was not ASCII.
        Some((letter, l.get(start..i).unwrap_or("")))
    })
}
