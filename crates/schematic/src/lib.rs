//! Circuit drawings. The file is LTspice's own `.asc`: plain text that works with Git, so a circuit made there opens
//! here and goes back. What this crate does not know in a file is kept as it was, line by line.

mod net;
pub mod parts;

pub use net::{LIBRARY_HEAD, Net, Nets, netlist, netlist_with, nets, on_wire, ours};
pub use parts::{Shape, Symbol, symbol};

pub type Point = (i32, i32);

/// The grid that pins and wires stand on.
pub const GRID: i32 = 16;

/// How a part is turned: by quarter turns, and then mirrored left to right. LTspice does it in that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Turn {
    pub mirror: bool,
    /// 0 to 3, clockwise on the screen.
    pub quarters: u8,
}

impl Turn {
    pub fn parse(word: &str) -> Option<Turn> {
        let (mirror, degrees) = (word.starts_with('M'), word.get(1..)?.parse::<u16>().ok()?);
        (word.starts_with(['R', 'M']) && degrees.is_multiple_of(90) && degrees < 360).then_some(Turn { mirror, quarters: (degrees / 90) as u8 })
    }

    pub fn word(self) -> String {
        format!("{}{}", if self.mirror { 'M' } else { 'R' }, u16::from(self.quarters) * 90)
    }

    /// Where a place of the symbol goes.
    pub fn apply(self, (x, y): (f32, f32)) -> (f32, f32) {
        let (x, y) = match self.quarters {
            0 => (x, y),
            1 => (-y, x),
            2 => (-x, -y),
            _ => (y, -x),
        };
        (if self.mirror { -x } else { x }, y)
    }

    pub fn point(self, (x, y): Point) -> Point {
        let (x, y) = self.apply((x as f32, y as f32));
        (x as i32, y as i32)
    }

    /// One quarter more, clockwise as it stands on the screen.
    pub fn next(self) -> Turn {
        Turn { quarters: (self.quarters + if self.mirror { 3 } else { 1 }) % 4, ..self }
    }

    /// Mirrored left to right as it stands on the screen.
    pub fn flip(self) -> Turn {
        Turn { mirror: !self.mirror, ..self }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    /// The symbol as the file names it: "res", "OpAmps\\opamp".
    pub symbol: String,
    pub at: Point,
    pub turn: Turn,
    /// `InstName`, `Value`, `Value2`, `SpiceLine` and so on, in the order of the file.
    pub attrs: Vec<(String, String)>,
    /// Where LTspice puts the words beside the part. Kept, not used.
    pub windows: Vec<String>,
}

impl Placed {
    pub fn new(symbol: &str, at: Point, turn: Turn, name: &str, value: &str) -> Placed {
        let mut attrs = vec![("InstName".to_string(), name.to_string())];
        if !value.is_empty() {
            attrs.push(("Value".into(), value.into()));
        }
        Placed { symbol: symbol.into(), at, turn, attrs, windows: vec![] }
    }

    pub fn get(&self, key: &str) -> &str {
        self.attrs.iter().find(|a| a.0.eq_ignore_ascii_case(key)).map_or("", |a| a.1.as_str())
    }

    /// An empty value takes the attribute away.
    pub fn set(&mut self, key: &str, value: &str) {
        let at = self.attrs.iter().position(|a| a.0.eq_ignore_ascii_case(key));
        match (at, value.is_empty()) {
            (Some(i), true) => _ = self.attrs.remove(i),
            (Some(i), false) => self.attrs[i].1 = value.into(),
            (None, true) => {}
            (None, false) => self.attrs.push((key.into(), value.into())),
        }
    }

    pub fn name(&self) -> &str {
        self.get("InstName")
    }

    pub fn value(&self) -> &str {
        self.get("Value")
    }

    /// Where its pins are on the sheet.
    pub fn pins(&self) -> Vec<Point> {
        symbol(&self.symbol).map(|s| s.pins.iter().map(|p| self.place(p.at)).collect()).unwrap_or_default()
    }

    pub fn place(&self, p: Point) -> Point {
        let (x, y) = self.turn.point(p);
        (self.at.0 + x, self.at.1 + y)
    }

    /// The space it takes: left, top, right, bottom.
    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        let (l, t, r, b) = symbol(&self.symbol).map_or((-32, 0, 32, 64), |s| s.bounds);
        let (p, q) = (self.place((l, t)), self.place((r, b)));
        (p.0.min(q.0), p.1.min(q.1), p.0.max(q.0), p.1.max(q.1))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Wire(Point, Point),
    /// A name on a wire. "0" is ground.
    Flag(Point, String),
    Part(Placed),
    /// Words on the sheet. A command, such as `.tran 5m`, is for the simulator.
    Text { at: Point, text: String, command: bool, look: String },
    /// A line that is kept and not understood.
    Other(String),
}

/// How the letters of a drawing were coded in its file. It is written back the same way, so that a "µ" stays one for LTspice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Coding {
    #[default]
    Utf8,
    /// One byte for each letter, as older LTspice writes "µ": 0xB5.
    Latin1,
    /// Two bytes for each, low byte first, with or without the mark FF FE in front.
    Utf16 { mark: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    pub version: String,
    pub items: Vec<Item>,
    /// How the file was coded that it was read from. A new drawing is UTF-8.
    pub coding: Coding,
}

impl Default for Sheet {
    fn default() -> Self {
        Sheet { version: "4".into(), items: vec![Item::Other("SHEET 1 880 680".into())], coding: Coding::Utf8 }
    }
}

/// The text of a file of a circuit program, and how its letters were coded. Model files come in the same three ways as drawings.
pub fn decode(bytes: &[u8]) -> (String, Coding) {
    match bytes {
        [0xff, 0xfe, rest @ ..] => (utf16(rest), Coding::Utf16 { mark: true }),
        // UTF-16 without its mark: every second byte of plain words is zero.
        [_, 0, _, 0, ..] => (utf16(bytes), Coding::Utf16 { mark: false }),
        _ => match std::str::from_utf8(bytes) {
            Ok(t) => (t.to_string(), Coding::Utf8),
            Err(_) => (bytes.iter().map(|b| *b as char).collect(), Coding::Latin1),
        },
    }
}

/// The version of a sheet that is a netlist: a text and no drawing.
const DECK: &str = "netlist";

/// Whether a file is a netlist by its name, as LTspice, PSpice and ngspice call theirs.
pub fn is_deck(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| ["cir", "net", "sp", "spi", "spice", "ckt", "cki"].contains(&e.to_ascii_lowercase().as_str()))
}

impl Sheet {
    /// A netlist as a sheet of one text, which holds the file as it is, its title line too. Every check and every run that takes
    /// a drawing takes it as well.
    pub fn deck(text: &str) -> Sheet {
        Sheet { version: DECK.into(), items: vec![Item::Text { at: (0, 0), text: text.into(), command: true, look: "Left 2".into() }], coding: Coding::Utf8 }
    }

    /// The text of a netlist. None for a drawing.
    pub fn deck_text(&self) -> Option<&str> {
        (self.version == DECK).then(|| self.items.iter().find_map(|i| if let Item::Text { text, .. } = i { Some(text.as_str()) } else { None }).unwrap_or_default())
    }

    /// The same netlist with another text.
    pub fn with_deck_text(&self, text: &str) -> Sheet {
        Sheet { coding: self.coding, ..Sheet::deck(text) }
    }

    /// Reads a file by its name: a netlist (`.cir`, `.net`, `.sp`), or a drawing.
    pub fn open(name: &str, bytes: &[u8]) -> Result<Sheet, String> {
        if !is_deck(name) {
            return Sheet::read(bytes);
        }
        let (text, coding) = decode(bytes);
        let first = text.trim_start_matches('\u{feff}').trim_start();
        if first.starts_with('(') {
            return Err("this is a list of parts for a board, as KiCad writes it, and no circuit to simulate. Export the netlist for SPICE".into());
        }
        if first.is_empty() {
            return Err("the file is empty".into());
        }
        if text.contains('\0') {
            return Err("this is no text file".into());
        }
        Ok(Sheet { coding, ..Sheet::deck(&text) })
    }

    /// Reads a drawing. LTspice has written these files in three ways of coding letters.
    pub fn read(bytes: &[u8]) -> Result<Sheet, String> {
        let (text, coding) = decode(bytes);
        Sheet::parse(&text).map(|s| Sheet { coding, ..s })
    }

    /// The file as bytes, coded as the file was that it was read from. A letter that one byte cannot hold, typed into a
    /// drawing that was read as one byte a letter, makes it UTF-16 with its mark: LTspice reads that, and nothing is lost.
    pub fn bytes(&self) -> Vec<u8> {
        let text = self.deck_text().map_or_else(|| self.write(), String::from);
        let utf16 = |mark: bool| (if mark { vec![0xff, 0xfe] } else { vec![] }).into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        match self.coding {
            Coding::Utf8 => text.into_bytes(),
            Coding::Latin1 if text.chars().all(|c| (c as u32) < 0x100) => text.chars().map(|c| c as u8).collect(),
            Coding::Latin1 => utf16(true),
            Coding::Utf16 { mark } => utf16(mark),
        }
    }

    pub fn parse(text: &str) -> Result<Sheet, String> {
        // A netlist that was kept as unsaved work: what follows is the file as it is.
        if let Some(rest) = text.strip_prefix("Version netlist\n") {
            return Ok(Sheet::deck(rest));
        }
        let mut lines = text.trim_start_matches('\u{feff}').lines().map(str::trim_end).filter(|l| !l.trim().is_empty());
        let version = lines.next().and_then(|l| l.strip_prefix("Version ")).ok_or("this is not an LTspice drawing: it does not begin with Version")?.trim().to_string();
        let mut items: Vec<Item> = vec![];
        for l in lines {
            let w: Vec<&str> = l.split_whitespace().collect();
            let n = |i: usize| w.get(i).and_then(|x| x.parse::<i32>().ok()).filter(|x| x.abs() < 10_000_000);
            // What is left of the line after some words, as it is written.
            let rest = |words: usize| {
                let mut r = l;
                for _ in 0..words {
                    r = r.trim_start();
                    r = &r[r.find(char::is_whitespace).unwrap_or(r.len())..];
                }
                r.trim_start()
            };
            let item = match w.first().copied() {
                Some("WIRE") => n(1).zip(n(2)).zip(n(3).zip(n(4))).map(|(a, b)| Item::Wire(a, b)),
                Some("FLAG") => n(1).zip(n(2)).map(|p| Item::Flag(p, rest(3).to_string())),
                Some("SYMBOL") => {
                    // A name may hold spaces, so the numbers are counted from the end.
                    let k = w.len();
                    let turn = w.last().and_then(|t| Turn::parse(t));
                    (k >= 5).then(|| n(k - 3).zip(n(k - 2)).zip(turn)).flatten().map(|(at, turn)| Item::Part(Placed { symbol: w[1..k - 3].join(" "), at, turn, attrs: vec![], windows: vec![] }))
                }
                Some("WINDOW") => match items.last_mut() {
                    Some(Item::Part(p)) => {
                        p.windows.push(l.to_string());
                        continue;
                    }
                    _ => None,
                },
                Some("SYMATTR") => match (items.last_mut(), w.get(1)) {
                    (Some(Item::Part(p)), Some(key)) => {
                        p.attrs.push(((*key).to_string(), rest(2).to_string()));
                        continue;
                    }
                    _ => None,
                },
                Some("TEXT") => n(1).zip(n(2)).and_then(|at| {
                    let t = rest(5);
                    let command = t.starts_with('!');
                    let body = t.strip_prefix(['!', ';']).unwrap_or(t);
                    (w.len() > 5).then(|| Item::Text { at, text: body.replace("\\n", "\n"), command, look: format!("{} {}", w[3], w[4]) })
                }),
                _ => None,
            };
            items.push(item.unwrap_or_else(|| Item::Other(l.to_string())));
        }
        Ok(Sheet { version, items, coding: Coding::Utf8 })
    }

    /// The file, as LTspice writes it.
    pub fn write(&self) -> String {
        if let Some(text) = self.deck_text() {
            return format!("Version {DECK}\n{text}");
        }
        let mut o = format!("Version {}\n", self.version);
        for i in &self.items {
            match i {
                Item::Wire(a, b) => o += &format!("WIRE {} {} {} {}\n", a.0, a.1, b.0, b.1),
                Item::Flag(p, n) => o += &format!("FLAG {} {} {n}\n", p.0, p.1),
                Item::Part(p) => {
                    o += &format!("SYMBOL {} {} {} {}\n", p.symbol, p.at.0, p.at.1, p.turn.word());
                    for w in &p.windows {
                        o += &format!("{w}\n");
                    }
                    for (k, v) in &p.attrs {
                        o += format!("SYMATTR {k} {v}").trim_end();
                        o.push('\n');
                    }
                }
                Item::Text { at, text, command, look } => o += &format!("TEXT {} {} {look} {}{}\n", at.0, at.1, if *command { '!' } else { ';' }, text.replace('\n', "\\n")),
                Item::Other(l) => o += &format!("{l}\n"),
            }
        }
        o
    }

    pub fn parts(&self) -> impl Iterator<Item = (usize, &Placed)> {
        self.items.iter().enumerate().filter_map(|(i, x)| if let Item::Part(p) = x { Some((i, p)) } else { None })
    }

    pub fn wires(&self) -> impl Iterator<Item = (usize, Point, Point)> {
        self.items.iter().enumerate().filter_map(|(i, x)| if let Item::Wire(a, b) = x { Some((i, *a, *b)) } else { None })
    }

    /// The first free name for a kind of part: R1, R2 and so on.
    pub fn free_name(&self, prefix: &str) -> String {
        let taken = |n: &str| self.parts().any(|(_, p)| p.name().eq_ignore_ascii_case(n));
        (1..).map(|i| format!("{prefix}{i}")).find(|n| !taken(n)).unwrap_or_default()
    }

    /// Where the drawing is: left, top, right, bottom.
    pub fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let boxes = self.items.iter().filter_map(|i| match i {
            Item::Wire(a, b) => Some((a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))),
            Item::Flag(p, _) => Some((p.0 - 16, p.1 - 16, p.0 + 16, p.1 + 16)),
            Item::Part(p) => Some(p.bounds()),
            Item::Text { at, text, .. } => Some((at.0, at.1 - 12, at.0 + 9 * text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as i32, at.1 + 20 * text.lines().count() as i32)),
            Item::Other(_) => None,
        });
        boxes.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
    }
}

fn utf16(b: &[u8]) -> String {
    String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drawing of older LTspice, one byte a letter, came back as UTF-8: "1µ" became "1Âµ" for LTspice, another value.
    /// UTF-16 came back as UTF-8 too. Each is written back as it was read.
    #[test]
    fn a_drawing_is_written_back_in_the_coding_it_was_read_in() {
        let text = "Version 4\nSHEET 1 880 680\nSYMBOL cap 224 112 R0\nSYMATTR InstName C1\nSYMATTR Value 1µ\n";
        let latin: Vec<u8> = text.chars().map(|c| c as u8).collect();
        let utf16 = |mark: bool| (if mark { vec![0xff, 0xfe] } else { vec![] }).into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect::<Vec<u8>>();
        for file in [text.as_bytes().to_vec(), latin, utf16(true), utf16(false)] {
            let s = Sheet::read(&file).unwrap();
            assert_eq!(s.parts().next().unwrap().1.value(), "1µ");
            assert_eq!(s.bytes(), file, "{:?}", s.coding);
        }
        // An ohm typed into a drawing of one byte a letter cannot be one byte: the file becomes UTF-16, and keeps it.
        let mut s = Sheet::read(&text.chars().map(|c| c as u8).collect::<Vec<u8>>()).unwrap();
        if let Item::Part(p) = &mut s.items[1] {
            p.set("Value", "1Ω");
        }
        assert_eq!(Sheet::read(&s.bytes()).unwrap().parts().next().unwrap().1.value(), "1Ω");
    }

    pub const RC: &str = "Version 4\nSHEET 1 880 680\nWIRE 96 80 0 80\nWIRE 240 80 176 80\nWIRE 0 112 0 80\nWIRE 240 112 240 80\nFLAG 0 192 0\nFLAG 240 176 0\nFLAG 240 80 out\nSYMBOL voltage 0 96 R0\nWINDOW 123 0 0 Left 0\nSYMATTR InstName V1\nSYMATTR Value PULSE(0 1 0 1n 1n 1 2)\nSYMBOL res 192 64 R90\nWINDOW 0 0 56 VBottom 2\nSYMATTR InstName R1\nSYMATTR Value 1k\nSYMBOL cap 224 112 R0\nSYMATTR InstName C1\nSYMATTR Value 1µ\nTEXT -32 216 Left 2 !.tran 5m\nTEXT -32 250 Left 2 ;An RC\\nin two lines\nRECTANGLE Normal 300 300 400 400 2\n";

    #[test]
    fn a_drawing_goes_back_to_the_same_bytes() {
        let s = Sheet::parse(RC).unwrap();
        assert_eq!(s.write(), RC);
        assert_eq!(s.parts().map(|(_, p)| p.name()).collect::<Vec<_>>(), ["V1", "R1", "C1"]);
        assert!(s.items.contains(&Item::Text { at: (-32, 250), text: "An RC\nin two lines".into(), command: false, look: "Left 2".into() }));
        assert_eq!(s.free_name("R"), "R2");
        let coded: Vec<u8> = [0xff, 0xfe].into_iter().chain(RC.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(Sheet::read(&coded).unwrap(), Sheet { coding: Coding::Utf16 { mark: true }, ..s.clone() });
        let latin: Vec<u8> = RC.chars().map(|c| c as u8).collect();
        assert_eq!(Sheet::read(&latin).unwrap(), Sheet { coding: Coding::Latin1, ..s.clone() });
        assert!(Sheet::parse("hello").is_err());
    }

    /// A netlist keeps every byte, also a path with `\n` in it, which a text on a drawing takes for a line break.
    #[test]
    fn a_netlist_is_a_sheet_and_goes_back_to_the_same_bytes() {
        let text = "filter\r\nR1 a b 1k\r\n.lib C:\\models\\new.lib\r\n.end\r\n";
        let latin: Vec<u8> = "t\nC1 a 0 1µ\n".chars().map(|c| c as u8).collect();
        for file in [text.as_bytes().to_vec(), latin, [0xff, 0xfe].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect()] {
            let s = Sheet::open("Filter.CIR", &file).unwrap();
            assert!(s.deck_text().is_some() && s.parts().next().is_none());
            assert_eq!(s.bytes(), file);
            assert_eq!(Sheet::parse(&s.write()).unwrap().deck_text(), s.deck_text());
        }
        assert!(Sheet::open("board.net", b"(export (version E)").unwrap_err().contains("KiCad"));
        assert!(Sheet::open("a.cir", b" \n").is_err());
        assert_eq!(Sheet::open("rc.asc", RC.as_bytes()).unwrap().deck_text(), None);
        assert!(is_deck("a.net") && is_deck("X.SP") && !is_deck("a.asc") && !is_deck("cir"));
    }

    #[test]
    fn every_turn_comes_back_after_four_and_flips_after_two() {
        for m in [false, true] {
            for quarters in 0..4 {
                let t = Turn { mirror: m, quarters };
                assert_eq!(Turn::parse(&t.word()), Some(t));
                assert_eq!(t.next().next().next().next(), t);
                assert_eq!(t.flip().flip(), t);
                // A flip is a mirror on the screen, whatever way the part stands.
                let (p, q) = (t.point((3, 5)), t.flip().point((3, 5)));
                assert_eq!((p.0, p.1), (-q.0, q.1), "{t:?}");
                let n = t.next().point((3, 5));
                assert_eq!(n, (-p.1, p.0), "{t:?}");
            }
        }
    }

    #[test]
    fn any_text_is_read_without_harm() {
        for t in ["Version 4\nSYMBOL\nWIRE 1 2\nTEXT 1 2\nFLAG\nSYMATTR X\nWINDOW", "Version 4\nSYMBOL my part 1 2 R45", "Version 4\nWIRE 99999999999 1 2 3\nFLAG 1 2"] {
            let s = Sheet::parse(t).unwrap();
            let _ = (s.bounds(), nets(&s), netlist(&s, "t"));
            assert_eq!(Sheet::parse(&s.write()).unwrap(), s);
        }
    }
}
